use anyhow::{anyhow, Result};
use chrono::Utc;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use ytmusic_core::innertube::InnerTubeClient;
use ytmusic_core::models::AccountInfo;
use ytmusic_core::secrets::{save_auth_session, GoogleAuthSession};
use tracing::{info, warn};
use url::Url;

const LOGIN_WINDOW_LABEL: &str = "google-login";
const REFRESH_WINDOW_LABEL: &str = "google-cookie-refresh";

static REFRESH_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

const ALLOWED_COOKIE_NAMES: &[&str] = &[
    "SAPISID",
    "APISID",
    "HSID",
    "SSID",
    "SID",
    "SIDCC",
    "LOGIN_INFO",
    "SOCS",
    "VISITOR_INFO1_LIVE",
    "YSC",
    "PREF",
    "__Secure-1PAPISID",
    "__Secure-3PAPISID",
    "__Secure-1PSID",
    "__Secure-3PSID",
    "__Secure-1PSIDTS",
    "__Secure-3PSIDTS",
    "__Secure-1PSIDCC",
    "__Secure-3PSIDCC",
];

/// Persistent, isolated WebView2 profile used solely for Google sign-in and
/// silent background cookie rotation (Google's __Secure-1PSIDTS / SIDCC tokens
/// rotate every ~10-15 min). Separate from the main UI WebView so the UI never
/// touches Google cookies or third-party scripts.
pub fn persistent_auth_profile_dir() -> PathBuf {
    let dir = ytmusic_core::data_dir().join("auth_profile");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn wipe_auth_profile_dir() {
    let dir = ytmusic_core::data_dir().join("auth_profile");
    if dir.exists() {
        let _ = std::fs::remove_dir_all(&dir);
    }
}

fn harvest_cookies_from_window(win: &WebviewWindow) -> GoogleAuthSession {
    let ytm_url = Url::parse("https://music.youtube.com/").unwrap();
    let yt_url = Url::parse("https://www.youtube.com/").unwrap();

    let mut map = BTreeMap::new();
    for target_url in [&yt_url, &ytm_url] {
        if let Ok(cookies) = win.cookies_for_url(target_url.clone()) {
            for c in cookies {
                let name = c.name().to_string();
                if ALLOWED_COOKIE_NAMES.contains(&name.as_str()) {
                    map.insert(name, c.value().to_string());
                }
            }
        }
    }

    GoogleAuthSession {
        cookies: map,
        updated_at: Utc::now().to_rfc3339(),
        ..Default::default()
    }
}

async fn save_and_broadcast_session(
    app: &AppHandle,
    mut session: GoogleAuthSession,
    emit_event: bool,
) -> Result<AccountInfo> {
    let mut verified_info = AccountInfo::default();
    if let Ok(client) = InnerTubeClient::new(Some(session.clone())) {
        if let Ok(info) = client.get_account_info().await {
            session.account_name = info.name.clone();
            session.account_handle = info.handle.clone();
            session.avatar_url = info.avatar_url.clone();
            session.is_premium = info.is_premium;
            verified_info = info;
        }
    }

    if !verified_info.signed_in {
        return Err(anyhow!("Captured cookies were not accepted as signed in"));
    }

    save_auth_session(&session)?;
    info!(
        "Encrypted and saved Google auth session ({} cookies, account={:?}) via Windows DPAPI",
        session.cookies.len(),
        session.account_name
    );

    // Clear stale empty library cache and reload daemon vault
    if let Ok(db) = ytmusic_core::db::AppDb::open() {
        let _ = db.invalidate_cache_prefix("library:");
        let _ = db.invalidate_cache_prefix("home:");
    }
    let _ = crate::send_daemon_cmd_internal(ytmusic_core::ipc::DaemonCommand::ReloadAuth).await;

    if emit_event {
        let _ = app.emit("auth-changed", verified_info.clone());
    }
    Ok(verified_info)
}

/// Opens the isolated WebView2 Google sign-in window on YouTube Music.
/// Preserves the isolated `auth_profile` directory so Google's rotating
/// __Secure-1PSIDTS / SIDCC cookies can be silently refreshed in the background.
pub async fn open_google_login(app: AppHandle) -> Result<()> {
    if let Some(existing) = app.get_webview_window(LOGIN_WINDOW_LABEL) {
        let _ = existing.set_focus();
        return Ok(());
    }

    let profile = persistent_auth_profile_dir();
    let login_url = Url::parse(
        "https://accounts.google.com/ServiceLogin?service=youtube&uilel=3&passive=true&continue=https%3A%2F%2Fmusic.youtube.com%2F",
    )?;

    let window = WebviewWindowBuilder::new(
        &app,
        LOGIN_WINDOW_LABEL,
        WebviewUrl::External(login_url),
    )
    .title("Sign in with Google — YTM Desktop")
    .inner_size(520.0, 720.0)
    .center()
    .resizable(true)
    .data_directory(profile)
    .build()
    .map_err(|e| anyhow!("Could not open Google sign-in window: {e}"))?;

    let app_c = app.clone();

    tauri::async_runtime::spawn(async move {
        let mut captured: Option<GoogleAuthSession> = None;

        // Poll cookies every 700ms until login completes or window closes (max 5 min)
        for _ in 0..430 {
            tokio::time::sleep(std::time::Duration::from_millis(700)).await;
            let Some(win) = app_c.get_webview_window(LOGIN_WINDOW_LABEL) else {
                break;
            };

            let on_ytm = win
                .url()
                .map(|u| u.host_str().is_some_and(|h| h.ends_with("music.youtube.com")))
                .unwrap_or(false);
            if !on_ytm {
                continue;
            }

            let candidate = harvest_cookies_from_window(&win);
            if candidate.is_valid() {
                // Give music.youtube.com 1.5s to finish its initial RotateCookies handshake
                tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
                let final_sess = app_c
                    .get_webview_window(LOGIN_WINDOW_LABEL)
                    .map(|w| harvest_cookies_from_window(&w))
                    .filter(|s| s.is_valid())
                    .unwrap_or(candidate);
                captured = Some(final_sess);
                if let Some(w) = app_c.get_webview_window(LOGIN_WINDOW_LABEL) {
                    let _ = w.close();
                }
                break;
            }
        }

        if let Some(session) = captured {
            if let Err(e) = save_and_broadcast_session(&app_c, session, true).await {
                warn!("Failed saving verified DPAPI auth session: {e}");
                let _ = app_c.emit("auth-error", e.to_string());
            }
        }
        let _ = window;
    });

    Ok(())
}

/// Silently spins up a hidden WebView2 against the persistent `auth_profile`
/// for a few seconds so Google rotates `__Secure-1PSIDTS` / `SIDCC`, harvests
/// the fresh cookies into the DPAPI vault, and closes the hidden WebView2
/// (returning to 0 MB extra RAM).
pub async fn silent_refresh_cookies(app: &AppHandle) -> Result<AccountInfo> {
    let profile = ytmusic_core::data_dir().join("auth_profile");
    if !profile.exists() {
        return Ok(AccountInfo::default());
    }
    if REFRESH_IN_FLIGHT
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        // Another refresh is already in progress; wait briefly and check vault
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        let auth = ytmusic_core::secrets::load_auth_session().ok().flatten();
        if let Ok(c) = InnerTubeClient::new(auth) {
            if let Ok(info) = c.get_account_info().await {
                return Ok(info);
            }
        }
        return Ok(AccountInfo::default());
    }

    let result = run_silent_refresh(app, profile).await;
    REFRESH_IN_FLIGHT.store(false, Ordering::SeqCst);
    result
}

async fn run_silent_refresh(app: &AppHandle, profile: PathBuf) -> Result<AccountInfo> {
    if let Some(existing) = app.get_webview_window(REFRESH_WINDOW_LABEL) {
        let _ = existing.close();
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    }

    let ytm_url = Url::parse("https://music.youtube.com/")?;
    let _win = WebviewWindowBuilder::new(
        app,
        REFRESH_WINDOW_LABEL,
        WebviewUrl::External(ytm_url),
    )
    .title("YTM Desktop Auth Sync")
    .inner_size(320.0, 240.0)
    .visible(false)
    .skip_taskbar(true)
    .data_directory(profile)
    .build()
    .map_err(|e| anyhow!("Silent cookie refresh window failed: {e}"))?;

    // Allow WebView2 to load music.youtube.com and run Google's RotateCookies handshake
    let mut refreshed: Option<AccountInfo> = None;
    for attempt in 0..8 {
        tokio::time::sleep(std::time::Duration::from_millis(900)).await;
        let Some(win) = app.get_webview_window(REFRESH_WINDOW_LABEL) else {
            break;
        };
        let on_ytm = win
            .url()
            .map(|u| u.host_str().is_some_and(|h| h.ends_with("music.youtube.com")))
            .unwrap_or(false);
        if !on_ytm {
            // Redirected to accounts.google.com login page -> session genuinely expired
            if attempt >= 3 {
                break;
            }
            continue;
        }
        if attempt < 2 {
            continue;
        }
        let candidate = harvest_cookies_from_window(&win);
        if candidate.is_valid() {
            if let Ok(info) = save_and_broadcast_session(app, candidate, false).await {
                info!("Silent Google cookie rotation succeeded");
                refreshed = Some(info);
                break;
            }
        }
    }

    if let Some(win) = app.get_webview_window(REFRESH_WINDOW_LABEL) {
        let _ = win.close();
    }

    Ok(refreshed.unwrap_or_default())
}
