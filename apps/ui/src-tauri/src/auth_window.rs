use anyhow::{anyhow, Result};
use chrono::Utc;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tracing::{info, warn};
use url::Url;
use ytmusic_core::innertube::InnerTubeClient;
use ytmusic_core::models::AccountInfo;
use ytmusic_core::secrets::{
    current_auth_epoch, save_auth_session, save_auth_session_if_epoch, vault_path,
    GoogleAuthSession,
};

const LOGIN_WINDOW_LABEL: &str = "google-login";
const REFRESH_WINDOW_LABEL: &str = "google-cookie-refresh";

static REFRESH_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

struct RefreshFlagGuard;

impl Drop for RefreshFlagGuard {
    fn drop(&mut self) {
        REFRESH_IN_FLIGHT.store(false, Ordering::SeqCst);
    }
}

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

fn is_exact_ytm_url(u: &Url) -> bool {
    u.scheme() == "https"
        && u.host_str()
            .is_some_and(|h| h.eq_ignore_ascii_case("music.youtube.com"))
}

fn is_allowed_auth_navigation(u: &Url) -> bool {
    if u.as_str() == "about:blank" {
        return true;
    }
    if u.scheme() != "https" {
        return false;
    }
    let Some(host) = u.host_str() else {
        return false;
    };
    let lower = host.to_ascii_lowercase();
    lower == "google.com"
        || lower.ends_with(".google.com")
        || lower == "youtube.com"
        || lower.ends_with(".youtube.com")
        || lower == "gstatic.com"
        || lower.ends_with(".gstatic.com")
        || lower == "googleapis.com"
        || lower.ends_with(".googleapis.com")
        || lower == "googleusercontent.com"
        || lower.ends_with(".googleusercontent.com")
}

/// Persistent, isolated WebView2 profile used solely for Google sign-in and
/// silent background cookie rotation. Separate from the main UI WebView so the UI never
/// touches Google cookies or third-party scripts.
pub fn persistent_auth_profile_dir() -> PathBuf {
    let dir = ytmusic_core::data_dir().join("auth_profile");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn close_auth_windows(app: &AppHandle) {
    for label in [LOGIN_WINDOW_LABEL, REFRESH_WINDOW_LABEL] {
        if let Some(win) = app.get_webview_window(label) {
            let _ = win.close();
        }
    }
}

pub async fn wipe_auth_profile_dir_retry() -> Result<()> {
    let dir = ytmusic_core::data_dir().join("auth_profile");
    if !dir.exists() {
        return Ok(());
    }
    let mut last_err = None;
    for delay_ms in [150u64, 300, 600, 1000] {
        match std::fs::remove_dir_all(&dir) {
            Ok(()) => return Ok(()),
            Err(e) => {
                last_err = Some(e);
                tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
            }
        }
    }
    if dir.exists() {
        if let Some(e) = last_err {
            return Err(anyhow!("Could not completely wipe auth_profile: {e}"));
        }
    }
    Ok(())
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
    expected_epoch: Option<u64>,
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

    match expected_epoch {
        Some(epoch) => {
            if !save_auth_session_if_epoch(&session, epoch)? {
                return Err(anyhow!("Auth session changed during refresh; discarded stale cookies"));
            }
        }
        None => {
            save_auth_session(&session)?;
        }
    }

    info!(
        "Encrypted and saved Google auth session ({} cookies) via Windows DPAPI",
        session.cookies.len(),
    );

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
    .on_navigation(is_allowed_auth_navigation)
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

            let on_ytm = win.url().map(|u| is_exact_ytm_url(&u)).unwrap_or(false);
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
            if let Err(e) = save_and_broadcast_session(&app_c, session, None, true).await {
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
/// the fresh cookies into the DPAPI vault, and closes the hidden WebView2.
/// Only runs when a DPAPI vault already exists so signed-out users never spawn hidden WebViews.
pub async fn silent_refresh_cookies(app: &AppHandle) -> Result<AccountInfo> {
    if !vault_path().exists() {
        return Ok(AccountInfo::default());
    }
    let profile = ytmusic_core::data_dir().join("auth_profile");
    if !profile.exists() {
        return Ok(AccountInfo::default());
    }
    if REFRESH_IN_FLIGHT
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        if let Ok(c) = InnerTubeClient::from_vault() {
            if let Ok(info) = c.get_account_info().await {
                return Ok(info);
            }
        }
        return Ok(AccountInfo::default());
    }
    let _guard = RefreshFlagGuard;
    let start_epoch = current_auth_epoch();

    run_silent_refresh(app, profile, start_epoch).await
}

async fn run_silent_refresh(
    app: &AppHandle,
    profile: PathBuf,
    start_epoch: u64,
) -> Result<AccountInfo> {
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
    .on_navigation(is_allowed_auth_navigation)
    .build()
    .map_err(|e| anyhow!("Silent cookie refresh window failed: {e}"))?;

    let mut refreshed: Option<AccountInfo> = None;
    for attempt in 0..8 {
        tokio::time::sleep(std::time::Duration::from_millis(900)).await;
        if current_auth_epoch() != start_epoch {
            break;
        }
        let Some(win) = app.get_webview_window(REFRESH_WINDOW_LABEL) else {
            break;
        };
        let on_ytm = win.url().map(|u| is_exact_ytm_url(&u)).unwrap_or(false);
        if !on_ytm {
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
            match save_and_broadcast_session(app, candidate, Some(start_epoch), false).await {
                Ok(info) => {
                    info!("Silent Google cookie rotation succeeded");
                    refreshed = Some(info);
                    break;
                }
                Err(_) => break,
            }
        }
    }

    if let Some(win) = app.get_webview_window(REFRESH_WINDOW_LABEL) {
        let _ = win.close();
    }

    Ok(refreshed.unwrap_or_default())
}
