mod auth_window;
mod stream_deck;
mod updater;

use futures_util::StreamExt;
use serde::Serialize;
use std::path::PathBuf;
use std::process::Command;
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_opener::OpenerExt;
use tracing::{info, warn};
use updater::{UpdateState, UpdaterManager, CURRENT_VERSION, GITHUB_REPO_URL};
use ytmusic_core::audio_devices::list_output_devices;
use ytmusic_core::config::{AppConfig, WindowBounds};
use ytmusic_core::db::AppDb;
use ytmusic_core::importer::{
    fetch_external_playlist_url, match_external_track, parse_external_playlist_file,
    ExternalPlaylist, ExternalTrack, MatchedImportTrack, PlaylistSyncLink,
};
use ytmusic_core::innertube::InnerTubeClient;
use ytmusic_core::ipc::{
    is_daemon_process_running, DaemonCommand, DAEMON_IPC_ADDR, IPC_TOKEN_HEADER,
};
use ytmusic_core::logging::init_logging;
use ytmusic_core::models::{
    AccountInfo, ArtistDetail, AudioDeviceInfo, HistoryEntry, HomeFeed, HomeShelf, LikeStatus,
    ListeningStats, LyricsResult, PlaybackProgress, PlayerSnapshot, PlaylistDetail,
    PlaylistSummary, PositionTick, ScrobblerStatus, SearchResults, ShelfItem, Track,
};
use ytmusic_core::scrobbler::{
    lastfm_get_session, lastfm_get_token, listenbrainz_validate_token,
};
use ytmusic_core::secrets::{
    bump_auth_epoch, clear_auth_session, load_or_create_ipc_token, load_scrobbler_credentials,
    read_ipc_token, save_scrobbler_credentials, scrobbler_vault_path, vault_path,
};
use ytmusic_core::ytdlp::{
    ensure_ytdlp_installed, find_ytdlp_path, get_ytdlp_status_blocking, install_or_update_ytdlp,
    YtdlpStatus,
};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn build_innertube() -> Result<InnerTubeClient, String> {
    InnerTubeClient::from_vault().map_err(|e| e.to_string())
}

fn ipc_client() -> &'static reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .pool_max_idle_per_host(4)
            .timeout(std::time::Duration::from_secs(25))
            .build()
            .unwrap_or_default()
    })
}

pub async fn send_daemon_cmd_internal(cmd: DaemonCommand) -> Result<PlayerSnapshot, String> {
    let is_shutdown = matches!(cmd, DaemonCommand::Shutdown);
    let token = read_ipc_token()
        .or_else(|| (!is_shutdown).then(|| load_or_create_ipc_token().ok()).flatten())
        .ok_or_else(|| "Missing daemon IPC token".to_string())?;

    let mut attempt = ipc_client()
        .post(format!("http://{DAEMON_IPC_ADDR}/command"))
        .header(IPC_TOKEN_HEADER, &token)
        .json(&cmd)
        .send()
        .await;

    // Retry ONLY on connection failure and NEVER auto-start daemon on Shutdown
    if !is_shutdown && attempt.as_ref().is_err_and(|e| e.is_connect()) {
        ensure_daemon_running();
        tokio::time::sleep(std::time::Duration::from_millis(650)).await;
        let fresh_token = read_ipc_token().unwrap_or(token);
        attempt = ipc_client()
            .post(format!("http://{DAEMON_IPC_ADDR}/command"))
            .header(IPC_TOKEN_HEADER, &fresh_token)
            .json(&cmd)
            .send()
            .await;
    }

    let resp = attempt.map_err(|e| format!("Daemon unreachable: {}", e.without_url()))?;
    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&body) {
            if let Some(msg) = v.get("error").and_then(|m| m.as_str()) {
                return Err(msg.to_string());
            }
        }
        return Err(format!("Daemon returned HTTP {status}"));
    }
    resp.json::<PlayerSnapshot>()
        .await
        .map_err(|e| format!("Invalid daemon snapshot: {e}"))
}

async fn fetch_daemon_status() -> Option<PlayerSnapshot> {
    // Avoid Windows' ~2s loopback TCP SYN-retry stall when the daemon hasn't launched yet
    if !is_daemon_process_running() {
        return None;
    }
    let token = read_ipc_token()?;
    let resp = ipc_client()
        .get(format!("http://{DAEMON_IPC_ADDR}/status"))
        .header(IPC_TOKEN_HEADER, token)
        .timeout(std::time::Duration::from_millis(800))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.json::<PlayerSnapshot>().await.ok()
}

/// Builds an instant (<1 ms) paused PlayerSnapshot from SQLite session memory so the
/// last-played song, artwork, duration, and position render on Frame 1 before the daemon finishes booting.
fn build_instant_cached_snapshot() -> PlayerSnapshot {
    let cfg = AppConfig::load_or_default().unwrap_or_default();
    let mut snap = PlayerSnapshot {
        daemon_running: false,
        volume: cfg.volume,
        muted: cfg.muted,
        autoplay: cfg.autoplay_radio,
        playback_speed: cfg.playback_speed.clamp(0.5, 2.0),
        ..Default::default()
    };
    if !cfg.resume_last_session {
        return snap;
    }
    if let Some(saved) = AppDb::open().ok().and_then(|db| db.load_session_state()) {
        if !saved.queue.is_empty() {
            let idx = saved
                .index
                .filter(|&i| i < saved.queue.len())
                .unwrap_or(0);
            let track = saved.queue[idx].clone();
            let track_dur = track.duration_secs.map(|d| d as f64).unwrap_or(0.0);
            let dur = if saved.duration_secs.is_finite() && saved.duration_secs > 0.5 {
                saved.duration_secs
            } else {
                track_dur
            };
            let pos = if saved.position_secs.is_finite() && saved.position_secs > 0.0 {
                if dur > 0.0 {
                    saved.position_secs.min((dur - 1.0).max(0.0))
                } else {
                    saved.position_secs
                }
            } else {
                0.0
            };
            snap.current_track = Some(track);
            snap.queue_index = Some(idx);
            snap.queue = saved.queue;
            snap.position_secs = pos;
            snap.duration_secs = dur;
            snap.shuffle = saved.shuffle;
            snap.repeat = saved.repeat;
            snap.autoplay = saved.autoplay;
        }
    }
    snap
}

fn find_daemon_executable() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join(if cfg!(windows) {
                "ytmusic-background.exe"
            } else {
                "ytmusic-background"
            });
            if sibling.exists() {
                return Some(sibling);
            }
            // Dev mode: check workspace target/debug and target/release
            if let Some(parent) = dir.parent() {
                for sub in ["debug", "release"] {
                    let cand = parent.join(sub).join(if cfg!(windows) {
                        "ytmusic-background.exe"
                    } else {
                        "ytmusic-background"
                    });
                    if cand.exists() {
                        return Some(cand);
                    }
                }
            }
        }
    }
    None
}

fn ensure_daemon_running() {
    let _ = load_or_create_ipc_token();
    // Instant (<0.05 ms) OS mutex check avoids Windows' 2s loopback ConnectionRefused stall
    if is_daemon_process_running() {
        return;
    }
    if let Some(bin) = find_daemon_executable() {
        info!("Starting ytmusic-background daemon from {:?}", bin);
        let mut cmd = Command::new(bin);
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);
        if let Err(e) = cmd.spawn() {
            warn!("Could not spawn ytmusic-background: {e}");
        }
    } else {
        warn!("ytmusic-background binary not found next to UI executable");
    }
}

fn start_daemon_sse_bridge(app: AppHandle) {
    let app_snap = app.clone();
    tauri::async_runtime::spawn(async move {
        let client = reqwest::Client::builder().build().unwrap_or_default();
        let mut consecutive_failures: u32 = 0;
        let mut ever_connected = false;

        loop {
            // While the daemon is still booting, wait in fast 50ms increments instead of hitting
            // Windows' 2s TCP ConnectionRefused timeout.
            if !is_daemon_process_running() {
                if ever_connected {
                    consecutive_failures = consecutive_failures.saturating_add(1);
                    let _ = app_snap.emit("daemon-snapshot", PlayerSnapshot::default());
                    if consecutive_failures == 3 || consecutive_failures.is_multiple_of(15) {
                        ensure_daemon_running();
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                } else {
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                }
                continue;
            }

            let Some(token) = read_ipc_token().or_else(|| load_or_create_ipc_token().ok()) else {
                tokio::time::sleep(std::time::Duration::from_millis(80)).await;
                continue;
            };
            let req = client
                .get(format!("http://{DAEMON_IPC_ADDR}/events"))
                .header(IPC_TOKEN_HEADER, token)
                .send()
                .await;

            match req {
                Ok(resp) if resp.status().is_success() => {
                    consecutive_failures = 0;
                    ever_connected = true;
                    let mut stream = resp.bytes_stream();
                    // Buffer raw bytes until '\n' so multi-byte UTF-8 characters split across
                    // TCP chunks are never corrupted into replacement characters.
                    let mut raw_buf: Vec<u8> = Vec::with_capacity(8192);
                    let mut current_event = String::new();
                    let mut data_lines: Vec<String> = Vec::new();

                    while let Some(chunk_res) = stream.next().await {
                        let Ok(bytes) = chunk_res else {
                            break;
                        };
                        raw_buf.extend_from_slice(&bytes);
                        while let Some(nl_pos) = raw_buf.iter().position(|&b| b == b'\n') {
                            let line_bytes: Vec<u8> = raw_buf.drain(..=nl_pos).collect();
                            let line = String::from_utf8_lossy(&line_bytes);
                            let line = line.trim_end_matches(&['\r', '\n'][..]);

                            if line.is_empty() {
                                if !data_lines.is_empty() {
                                    let payload = data_lines.join("\n");
                                    if current_event == "position" {
                                        if let Ok(tick) =
                                            serde_json::from_str::<PositionTick>(&payload)
                                        {
                                            let _ = app_snap.emit("daemon-position", tick);
                                        }
                                    } else if let Ok(snap) =
                                        serde_json::from_str::<PlayerSnapshot>(&payload)
                                    {
                                        let _ = app_snap.emit("daemon-snapshot", snap);
                                    }
                                    data_lines.clear();
                                }
                                current_event.clear();
                            } else if let Some(ev_name) = line.strip_prefix("event:") {
                                current_event = ev_name.trim().to_string();
                            } else if let Some(data_part) = line.strip_prefix("data:") {
                                let part = data_part.strip_prefix(' ').unwrap_or(data_part);
                                data_lines.push(part.to_string());
                            }
                        }
                    }
                }
                _ => {
                    consecutive_failures = consecutive_failures.saturating_add(1);
                    if ever_connected {
                        let _ = app_snap.emit("daemon-snapshot", PlayerSnapshot::default());
                    }
                    if consecutive_failures == 5 || consecutive_failures.is_multiple_of(15) {
                        ensure_daemon_running();
                    }
                }
            }
            let retry_ms = if ever_connected { 600 } else { 80 };
            tokio::time::sleep(std::time::Duration::from_millis(retry_ms)).await;
        }
    });

    // Separate lightweight playback progress drift-correction stream (~75 bytes every 2s while playing)
    tauri::async_runtime::spawn(async move {
        let client = reqwest::Client::builder().build().unwrap_or_default();
        loop {
            if !is_daemon_process_running() {
                tokio::time::sleep(std::time::Duration::from_millis(150)).await;
                continue;
            }
            let Some(token) = read_ipc_token().or_else(|| load_or_create_ipc_token().ok()) else {
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                continue;
            };
            let req = client
                .get(format!("http://{DAEMON_IPC_ADDR}/progress"))
                .header(IPC_TOKEN_HEADER, token)
                .send()
                .await;

            if let Ok(resp) = req {
                if resp.status().is_success() {
                    let mut stream = resp.bytes_stream();
                    let mut buf = String::new();
                    while let Some(chunk_res) = stream.next().await {
                        let Ok(bytes) = chunk_res else {
                            break;
                        };
                        buf.push_str(&String::from_utf8_lossy(&bytes));
                        while let Some(pos) = buf.find('\n') {
                            let line = buf[..pos].trim().to_string();
                            buf.drain(..=pos);
                            if let Some(json_str) = line.strip_prefix("data:") {
                                let trimmed = json_str.trim();
                                if let Ok(prog) = serde_json::from_str::<PlaybackProgress>(trimmed) {
                                    let _ = app.emit("daemon-progress", prog);
                                }
                            }
                        }
                    }
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        }
    });
}

// --- Playback & Daemon Commands ---

#[tauri::command]
async fn get_player_snapshot() -> Result<PlayerSnapshot, String> {
    if let Some(live) = fetch_daemon_status().await {
        return Ok(live);
    }
    // Instant (<1 ms) SQLite fallback while daemon finishes its ~100ms cold boot
    Ok(tokio::task::spawn_blocking(build_instant_cached_snapshot)
        .await
        .unwrap_or_default())
}

#[tauri::command]
async fn send_daemon_command(command: DaemonCommand) -> Result<PlayerSnapshot, String> {
    send_daemon_cmd_internal(command).await
}

#[tauri::command]
async fn restart_daemon() -> Result<(), String> {
    let _ = send_daemon_cmd_internal(DaemonCommand::Shutdown).await;
    tokio::time::sleep(std::time::Duration::from_millis(450)).await;
    ensure_daemon_running();
    Ok(())
}

// --- Auth & Security Commands ---

#[tauri::command]
async fn start_google_login(app: AppHandle) -> Result<(), String> {
    auth_window::open_google_login(app)
        .await
        .map_err(|e| e.to_string())
}

async fn fetch_and_cache_account_info(app: &AppHandle) -> Result<AccountInfo, String> {
    let client = build_innertube()?;
    let mut fetch_err: Option<String> = None;
    if client.is_authenticated() {
        match client.get_account_info().await {
            Ok(info) if info.signed_in => {
                if let Ok(db) = AppDb::open() {
                    if let Ok(raw) = serde_json::to_string(&info) {
                        let _ = db.set_cache_json("account:info", &raw);
                    }
                }
                return Ok(info);
            }
            Ok(_) => {
                // Server explicitly indicated session cookies expired; attempt silent refresh below
            }
            Err(e) => {
                fetch_err = Some(e.to_string());
            }
        }
    }
    // If cookies rotated/expired (or returned 401/403), silently refresh from isolated auth_profile
    if let Ok(refreshed) = auth_window::silent_refresh_cookies(app).await {
        if refreshed.signed_in {
            if let Ok(db) = AppDb::open() {
                if let Ok(raw) = serde_json::to_string(&refreshed) {
                    let _ = db.set_cache_json("account:info", &raw);
                }
            }
            return Ok(refreshed);
        }
    }
    if let Some(err) = fetch_err {
        // Offline / transient network errors should not mark a cached session as signed out;
        // explicit HTTP 401/403 rejections that persist after refresh are treated as signed out.
        let is_auth_rejection = err.contains("HTTP 401") || err.contains("HTTP 403");
        if !is_auth_rejection {
            return Err(err);
        }
    }
    Ok(AccountInfo::default())
}

#[tauri::command]
async fn get_account_info(app: AppHandle) -> Result<AccountInfo, String> {
    let client = build_innertube()?;
    // Instant (<1 ms) cached account on cold boot when vault is present, with background verification
    if client.is_authenticated() {
        if let Ok(db) = AppDb::open() {
            if let Some((raw, age)) = db.get_cache_json_with_age("account:info", 86_400 * 14) {
                if let Ok(cached) = serde_json::from_str::<AccountInfo>(&raw) {
                    if cached.signed_in {
                        if age > 300 {
                            let app_bg = app.clone();
                            let prev_key = (
                                cached.signed_in,
                                cached.name.clone(),
                                cached.avatar_url.clone(),
                                cached.is_premium,
                            );
                            tauri::async_runtime::spawn(async move {
                                if let Ok(fresh) = fetch_and_cache_account_info(&app_bg).await {
                                    let next_key = (
                                        fresh.signed_in,
                                        fresh.name.clone(),
                                        fresh.avatar_url.clone(),
                                        fresh.is_premium,
                                    );
                                    if next_key != prev_key {
                                        let _ = app_bg.emit("auth-changed", fresh);
                                    }
                                }
                            });
                        }
                        return Ok(cached);
                    }
                }
            }
        }
    }
    fetch_and_cache_account_info(&app).await
}

#[tauri::command]
async fn sign_out(app: AppHandle) -> Result<(), String> {
    // 1. Bump epoch first so any in-flight refresh or InnerTube cookie rotation cannot write back
    let _ = bump_auth_epoch();
    // 2. Close auth WebViews so WebView2 releases file locks on auth_profile
    auth_window::close_auth_windows(&app);
    // 3. Zero & remove DPAPI vault and reload daemon auth immediately
    clear_auth_session().map_err(|e| e.to_string())?;
    let _ = send_daemon_cmd_internal(DaemonCommand::ReloadAuth).await;
    // 4. Wipe isolated WebView2 auth_profile with retries
    auth_window::wipe_auth_profile_dir_retry()
        .await
        .map_err(|e| e.to_string())?;
    // 5. Clear cached library feeds AND local search/play history
    if let Ok(db) = AppDb::open() {
        let _ = db.clear_all_cache();
        let _ = db.clear_user_history();
    }
    let _ = app.emit("auth-changed", AccountInfo::default());
    Ok(())
}

#[derive(Serialize)]
struct VaultStatus {
    dpapi_encrypted: bool,
    vault_exists: bool,
    vault_path: String,
    scrobbler_vault_path: String,
    ipc_endpoint: String,
    origin_header_blocked: bool,
}

#[tauri::command]
fn get_vault_status() -> VaultStatus {
    let vp = vault_path();
    VaultStatus {
        dpapi_encrypted: cfg!(windows),
        vault_exists: vp.exists(),
        vault_path: vp.to_string_lossy().to_string(),
        scrobbler_vault_path: scrobbler_vault_path().to_string_lossy().to_string(),
        ipc_endpoint: format!("http://{DAEMON_IPC_ADDR}"),
        origin_header_blocked: true,
    }
}

// --- YouTube Music Browse / Search / Library / Mutate ---

#[tauri::command]
async fn get_home(params: Option<String>, force_refresh: Option<bool>) -> Result<HomeFeed, String> {
    let cache_key = format!("home:{}", params.as_deref().unwrap_or("default"));
    if !force_refresh.unwrap_or(false) {
        if let Ok(db) = AppDb::open() {
            if let Some((raw, age)) = db.get_cache_json_with_age(&cache_key, 86_400 * 7) {
                if let Ok(parsed) = serde_json::from_str::<HomeFeed>(&raw) {
                    // Stale-while-revalidate: return cached Home immediately and refresh quietly in background
                    if age > 300 {
                        let key_bg = cache_key.clone();
                        let params_bg = params.clone();
                        tauri::async_runtime::spawn(async move {
                            if let Ok(client) = build_innertube() {
                                if let Ok(feed) = client.get_home(params_bg.as_deref(), None).await
                                {
                                    if let Ok(db) = AppDb::open() {
                                        if let Ok(raw) = serde_json::to_string(&feed) {
                                            let _ = db.set_cache_json(&key_bg, &raw);
                                        }
                                    }
                                }
                            }
                        });
                    }
                    return Ok(parsed);
                }
            }
        }
    }
    let client = build_innertube()?;
    let feed = client
        .get_home(params.as_deref(), None)
        .await
        .map_err(|e| e.to_string())?;
    if let Ok(db) = AppDb::open() {
        if let Ok(raw) = serde_json::to_string(&feed) {
            let _ = db.set_cache_json(&cache_key, &raw);
        }
    }
    Ok(feed)
}

#[tauri::command]
async fn get_explore(force_refresh: Option<bool>) -> Result<HomeFeed, String> {
    if !force_refresh.unwrap_or(false) {
        if let Ok(db) = AppDb::open() {
            if let Some(raw) = db.get_cache_json("explore", 600) {
                if let Ok(parsed) = serde_json::from_str::<HomeFeed>(&raw) {
                    return Ok(parsed);
                }
            }
        }
    }
    let client = build_innertube()?;
    let feed = client.get_explore().await.map_err(|e| e.to_string())?;
    if let Ok(db) = AppDb::open() {
        if let Ok(raw) = serde_json::to_string(&feed) {
            let _ = db.set_cache_json("explore", &raw);
        }
    }
    Ok(feed)
}

#[tauri::command]
async fn get_mood_page(browse_id: String, params: Option<String>) -> Result<HomeFeed, String> {
    let client = build_innertube()?;
    client
        .get_mood_page(&browse_id, params.as_deref())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_library_playlists(
    app: AppHandle,
    force_refresh: Option<bool>,
) -> Result<Vec<PlaylistSummary>, String> {
    let client = build_innertube()?;
    if !client.is_authenticated() {
        return Ok(Vec::new());
    }

    if !force_refresh.unwrap_or(false) {
        if let Ok(db) = AppDb::open() {
            if let Some((raw, age)) = db.get_cache_json_with_age("library:playlists", 86_400 * 14) {
                if let Ok(parsed) = serde_json::from_str::<Vec<PlaylistSummary>>(&raw) {
                    if !parsed.is_empty() {
                        // Return cached playlists in <1 ms on cold boot and refresh silently if stale
                        if age > 180 {
                            let app_bg = app.clone();
                            tauri::async_runtime::spawn(async move {
                                let Ok(bg_client) = build_innertube() else {
                                    return;
                                };
                                let mut fresh = bg_client
                                    .get_library_playlists()
                                    .await
                                    .unwrap_or_default();
                                if fresh.is_empty() {
                                    if let Ok(info) =
                                        auth_window::silent_refresh_cookies(&app_bg).await
                                    {
                                        if info.signed_in {
                                            if let Ok(fresh_client) = build_innertube() {
                                                fresh = fresh_client
                                                    .get_library_playlists()
                                                    .await
                                                    .unwrap_or_default();
                                            }
                                        }
                                    }
                                }
                                if !fresh.is_empty() {
                                    if let Ok(db) = AppDb::open() {
                                        if let Ok(new_raw) = serde_json::to_string(&fresh) {
                                            let _ = db.set_cache_json("library:playlists", &new_raw);
                                        }
                                    }
                                    let _ = app_bg.emit("playlists-updated", fresh);
                                }
                            });
                        }
                        return Ok(parsed);
                    }
                }
            }
        }
    }

    let first_attempt = client.get_library_playlists().await;
    let list = match first_attempt {
        Ok(l) if !l.is_empty() => l,
        first_res => {
            // If empty or rejected despite having an auth profile, silently rotate cookies and retry once
            if let Ok(info) = auth_window::silent_refresh_cookies(&app).await {
                if info.signed_in {
                    let fresh_client = build_innertube()?;
                    fresh_client
                        .get_library_playlists()
                        .await
                        .map_err(|e| e.to_string())?
                } else {
                    first_res.map_err(|e| e.to_string())?
                }
            } else {
                first_res.map_err(|e| e.to_string())?
            }
        }
    };

    if !list.is_empty() {
        if let Ok(db) = AppDb::open() {
            if let Ok(raw) = serde_json::to_string(&list) {
                let _ = db.set_cache_json("library:playlists", &raw);
            }
        }
        // Silently warm Liked Music + top 2 playlists into SQLite so clicking them is instant
        let mut to_prewarm: Vec<String> = vec!["VLLM".to_string()];
        for pl in list.iter().take(2) {
            if !to_prewarm.contains(&pl.browse_id) {
                to_prewarm.push(pl.browse_id.clone());
            }
        }
        tauri::async_runtime::spawn(async move {
            let Ok(bg_client) = build_innertube() else {
                return;
            };
            for bid in to_prewarm {
                let key = format!("playlist:v2:{bid}");
                let already_fresh = AppDb::open()
                    .ok()
                    .and_then(|db| db.get_cache_json(&key, 600))
                    .is_some();
                if already_fresh {
                    continue;
                }
                if let Ok(detail) = bg_client.get_playlist(&bid).await {
                    if let Ok(db) = AppDb::open() {
                        if let Ok(raw) = serde_json::to_string(&detail) {
                            let _ = db.set_cache_json(&key, &raw);
                        }
                    }
                }
            }
        });
    }
    Ok(list)
}

#[tauri::command]
async fn get_library_albums() -> Result<Vec<ShelfItem>, String> {
    let client = build_innertube()?;
    client
        .get_library_albums()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_library_artists() -> Result<Vec<ShelfItem>, String> {
    let client = build_innertube()?;
    client
        .get_library_artists()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_history() -> Result<Vec<Track>, String> {
    let client = build_innertube()?;
    let mut remote = client.get_history().await.unwrap_or_default();
    if remote.is_empty() {
        if let Ok(db) = AppDb::open() {
            remote = db.list_local_history(100).unwrap_or_default();
        }
    }
    Ok(remote)
}

#[tauri::command]
async fn get_playlist(browse_id: String, force_refresh: Option<bool>) -> Result<PlaylistDetail, String> {
    let cache_key = format!("playlist:v2:{browse_id}");
    if !force_refresh.unwrap_or(false) {
        if let Ok(db) = AppDb::open() {
            // Stale-while-revalidate: serve cached playlist instantly (<5ms) up to 24h old
            if let Some(raw) = db.get_cache_json(&cache_key, 86_400) {
                if let Ok(parsed) = serde_json::from_str::<PlaylistDetail>(&raw) {
                    // Silently revalidate in background if older than 5 minutes
                    let is_fresh = db.get_cache_json(&cache_key, 300).is_some();
                    if !is_fresh {
                        let bid_bg = browse_id.clone();
                        let key_bg = cache_key.clone();
                        tauri::async_runtime::spawn(async move {
                            if let Ok(client) = build_innertube() {
                                if let Ok(fresh) = client.get_playlist(&bid_bg).await {
                                    if let Ok(db2) = AppDb::open() {
                                        if let Ok(raw2) = serde_json::to_string(&fresh) {
                                            let _ = db2.set_cache_json(&key_bg, &raw2);
                                        }
                                    }
                                }
                            }
                        });
                    }
                    return Ok(parsed);
                }
            }
        }
    }
    let client = build_innertube()?;
    let detail = client
        .get_playlist(&browse_id)
        .await
        .map_err(|e| e.to_string())?;
    // Never cache an empty playlist — newly created playlists can briefly return empty while YouTube indexes them
    if !detail.tracks.is_empty() {
        if let Ok(db) = AppDb::open() {
            if let Ok(raw) = serde_json::to_string(&detail) {
                let _ = db.set_cache_json(&cache_key, &raw);
            }
        }
    }
    Ok(detail)
}

#[tauri::command]
async fn get_playlist_continuation(
    continuation: String,
    playlist_id: Option<String>,
) -> Result<(Vec<Track>, Option<String>), String> {
    let client = build_innertube()?;
    client
        .get_playlist_continuation(&continuation, playlist_id.as_deref())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_artist(browse_id: String) -> Result<ArtistDetail, String> {
    let client = build_innertube()?;
    client.get_artist(&browse_id).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn search_music(query: String, filter: Option<String>) -> Result<SearchResults, String> {
    if let Ok(db) = AppDb::open() {
        let _ = db.add_search_query(&query);
    }
    let client = build_innertube()?;
    client
        .search(&query, filter.as_deref())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn search_suggestions(query: String) -> Result<Vec<String>, String> {
    let client = build_innertube()?;
    client
        .search_suggestions(&query)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_search_history() -> Result<Vec<String>, String> {
    let db = AppDb::open().map_err(|e| e.to_string())?;
    db.list_search_history(12).map_err(|e| e.to_string())
}

#[tauri::command]
fn remove_search_history(query: String) -> Result<(), String> {
    let db = AppDb::open().map_err(|e| e.to_string())?;
    db.remove_search_query(&query).map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_lyrics(
    video_id: String,
    title: Option<String>,
    artist: Option<String>,
    album: Option<String>,
    duration_secs: Option<u64>,
) -> Result<LyricsResult, String> {
    let cache_key = format!("lyrics:v2:{video_id}");
    if let Ok(db) = AppDb::open() {
        if let Some(raw) = db.get_cache_json(&cache_key, 86_400 * 7) {
            if let Ok(parsed) = serde_json::from_str::<LyricsResult>(&raw) {
                if parsed.has_timestamps || parsed.lyrics.is_some() {
                    return Ok(parsed);
                }
            }
        }
    }

    // 1. Try LRCLIB first for real millisecond-synced lyrics
    if let (Some(t), Some(a)) = (title.as_deref(), artist.as_deref()) {
        if let Ok(Some(synced)) =
            ytmusic_core::lyrics::fetch_synced_lyrics(t, a, album.as_deref(), duration_secs).await
        {
            if synced.has_timestamps {
                if let Ok(db) = AppDb::open() {
                    if let Ok(raw) = serde_json::to_string(&synced) {
                        let _ = db.set_cache_json(&cache_key, &raw);
                    }
                }
                return Ok(synced);
            }
            // Keep plain LRCLIB result as fallback if YouTube Music returns none
            let client = build_innertube()?;
            if let Ok(yt_res) = client.get_lyrics(&video_id).await {
                if yt_res.has_timestamps {
                    if let Ok(db) = AppDb::open() {
                        if let Ok(raw) = serde_json::to_string(&yt_res) {
                            let _ = db.set_cache_json(&cache_key, &raw);
                        }
                    }
                    return Ok(yt_res);
                }
            }
            if let Ok(db) = AppDb::open() {
                if let Ok(raw) = serde_json::to_string(&synced) {
                    let _ = db.set_cache_json(&cache_key, &raw);
                }
            }
            return Ok(synced);
        }
    }

    // 2. Fallback to YouTube Music lyrics
    let client = build_innertube()?;
    let res = client.get_lyrics(&video_id).await.map_err(|e| e.to_string())?;
    if res.lyrics.is_some() || res.has_timestamps {
        if let Ok(db) = AppDb::open() {
            if let Ok(raw) = serde_json::to_string(&res) {
                let _ = db.set_cache_json(&cache_key, &raw);
            }
        }
    }
    Ok(res)
}

#[tauri::command]
async fn get_related(video_id: String) -> Result<Vec<HomeShelf>, String> {
    let client = build_innertube()?;
    client
        .get_related(&video_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn set_like_status(video_id: String, status: LikeStatus) -> Result<(), String> {
    // Route through daemon if reachable so active queue stays synced; propagate real errors
    if fetch_daemon_status().await.is_some() {
        send_daemon_cmd_internal(DaemonCommand::SetLikeStatus { video_id, status })
            .await
            .map(|_| ())
    } else {
        let client = build_innertube()?;
        client
            .set_like_status(&video_id, status)
            .await
            .map_err(|e| e.to_string())
    }
}

#[tauri::command]
async fn create_playlist(
    title: String,
    description: String,
    privacy: String,
    video_ids: Vec<String>,
) -> Result<String, String> {
    let client = build_innertube()?;
    let id = client
        .create_playlist(&title, &description, &privacy, &video_ids)
        .await
        .map_err(|e| e.to_string())?;
    if let Ok(db) = AppDb::open() {
        let _ = db.invalidate_cache_prefix("library:");
    }
    Ok(id)
}

#[tauri::command]
async fn delete_playlist(playlist_id: String) -> Result<(), String> {
    let client = build_innertube()?;
    client
        .delete_playlist(&playlist_id)
        .await
        .map_err(|e| e.to_string())?;
    if let Ok(db) = AppDb::open() {
        let _ = db.invalidate_cache_prefix("library:");
        let _ = db.invalidate_cache_prefix("playlist:");
    }
    Ok(())
}

#[tauri::command]
async fn add_to_playlist(playlist_id: String, video_id: String) -> Result<(), String> {
    let client = build_innertube()?;
    client
        .add_to_playlist(&playlist_id, &video_id)
        .await
        .map_err(|e| e.to_string())?;
    if let Ok(db) = AppDb::open() {
        let _ = db.invalidate_cache_prefix("playlist:");
    }
    Ok(())
}

#[derive(serde::Deserialize)]
struct PlaylistRemoveItem {
    video_id: String,
    set_video_id: String,
}

#[tauri::command]
async fn remove_from_playlist(
    playlist_id: String,
    video_id: String,
    set_video_id: String,
) -> Result<(), String> {
    let client = build_innertube()?;
    client
        .remove_from_playlist(&playlist_id, &video_id, &set_video_id)
        .await
        .map_err(|e| e.to_string())?;
    if let Ok(db) = AppDb::open() {
        let _ = db.invalidate_cache_prefix("playlist:");
    }
    Ok(())
}

#[tauri::command]
async fn remove_many_from_playlist(
    playlist_id: String,
    items: Vec<PlaylistRemoveItem>,
) -> Result<usize, String> {
    let client = build_innertube()?;
    let pairs: Vec<(String, String)> = items
        .into_iter()
        .map(|it| (it.video_id, it.set_video_id))
        .collect();
    let res = client
        .remove_many_from_playlist(&playlist_id, &pairs)
        .await
        .map_err(|e| e.to_string());
    if let Ok(db) = AppDb::open() {
        let _ = db.invalidate_cache_prefix("playlist:");
        let _ = db.invalidate_cache_prefix("library:");
    }
    res
}

#[tauri::command]
async fn move_playlist_item(
    playlist_id: String,
    set_video_id: String,
    successor_set_video_id: Option<String>,
) -> Result<(), String> {
    let client = build_innertube()?;
    client
        .move_playlist_item(
            &playlist_id,
            &set_video_id,
            successor_set_video_id.as_deref(),
        )
        .await
        .map_err(|e| e.to_string())?;
    if let Ok(db) = AppDb::open() {
        let _ = db.invalidate_cache_prefix("playlist:");
    }
    Ok(())
}

#[tauri::command]
fn get_local_history(limit: Option<usize>) -> Result<Vec<HistoryEntry>, String> {
    let db = AppDb::open().map_err(|e| e.to_string())?;
    db.list_local_history_entries(limit.unwrap_or(60).min(200))
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_listening_stats(days: Option<i64>) -> Result<ListeningStats, String> {
    let db = AppDb::open().map_err(|e| e.to_string())?;
    db.get_listening_stats(days).map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_current_artwork_data_url() -> Result<Option<String>, String> {
    let Some(token) = read_ipc_token() else {
        return Ok(None);
    };
    let resp = match ipc_client()
        .get(format!("http://{DAEMON_IPC_ADDR}/artwork/current"))
        .header(IPC_TOKEN_HEADER, token)
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        _ => return Ok(None),
    };
    let ct = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("image/jpeg")
        .to_string();
    let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
    if bytes.is_empty() {
        return Ok(None);
    }
    let encoded = base64_encode(&bytes);
    Ok(Some(format!("data:{ct};base64,{encoded}")))
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let mut i = 0;
    while i < input.len() {
        let b0 = input[i] as u32;
        let b1 = if i + 1 < input.len() { input[i + 1] as u32 } else { 0 };
        let b2 = if i + 2 < input.len() { input[i + 2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        out.push(if i + 1 < input.len() {
            TABLE[((triple >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if i + 2 < input.len() {
            TABLE[(triple & 0x3f) as usize] as char
        } else {
            '='
        });
        i += 3;
    }
    out
}

// --- Scrobbling (DPAPI Encrypted Vault) ---

#[tauri::command]
fn get_scrobbler_status() -> ScrobblerStatus {
    load_scrobbler_credentials()
        .unwrap_or_default()
        .status()
}

#[tauri::command]
async fn connect_listenbrainz(token: String) -> Result<ScrobblerStatus, String> {
    let username = listenbrainz_validate_token(&token)
        .await
        .map_err(|e| e.to_string())?;
    let mut creds = load_scrobbler_credentials().unwrap_or_default();
    creds.listenbrainz_token = Some(token.trim().to_string());
    creds.listenbrainz_username = Some(username);
    save_scrobbler_credentials(&creds).map_err(|e| e.to_string())?;
    let mut cfg = AppConfig::load_or_default().unwrap_or_default();
    cfg.scrobble_listenbrainz_enabled = true;
    let _ = cfg.save();
    let _ = send_daemon_cmd_internal(DaemonCommand::ReloadConfig).await;
    let _ = send_daemon_cmd_internal(DaemonCommand::ReloadScrobblers).await;
    Ok(creds.status())
}

#[tauri::command]
async fn disconnect_listenbrainz() -> Result<ScrobblerStatus, String> {
    let mut creds = load_scrobbler_credentials().unwrap_or_default();
    creds.listenbrainz_token = None;
    creds.listenbrainz_username = None;
    save_scrobbler_credentials(&creds).map_err(|e| e.to_string())?;
    let mut cfg = AppConfig::load_or_default().unwrap_or_default();
    cfg.scrobble_listenbrainz_enabled = false;
    let _ = cfg.save();
    let _ = send_daemon_cmd_internal(DaemonCommand::ReloadConfig).await;
    let _ = send_daemon_cmd_internal(DaemonCommand::ReloadScrobblers).await;
    Ok(creds.status())
}

#[tauri::command]
async fn start_lastfm_auth(
    app: AppHandle,
    api_key: String,
    api_secret: String,
) -> Result<String, String> {
    let key = api_key.trim().to_string();
    let secret = api_secret.trim().to_string();
    if key.is_empty() || secret.is_empty() {
        return Err("Enter both Last.fm API Key and Shared Secret".to_string());
    }
    let token = lastfm_get_token(&key, &secret)
        .await
        .map_err(|e| e.to_string())?;
    let mut creds = load_scrobbler_credentials().unwrap_or_default();
    creds.lastfm_api_key = Some(key.clone());
    creds.lastfm_api_secret = Some(secret);
    save_scrobbler_credentials(&creds).map_err(|e| e.to_string())?;

    let auth_url = format!("https://www.last.fm/api/auth/?api_key={key}&token={token}");
    let _ = app.opener().open_url(&auth_url, None::<&str>);
    Ok(token)
}

#[tauri::command]
async fn complete_lastfm_auth(token: String) -> Result<ScrobblerStatus, String> {
    let mut creds = load_scrobbler_credentials().map_err(|e| e.to_string())?;
    let key = creds
        .lastfm_api_key
        .clone()
        .ok_or_else(|| "Missing saved Last.fm API key".to_string())?;
    let secret = creds
        .lastfm_api_secret
        .clone()
        .ok_or_else(|| "Missing saved Last.fm API secret".to_string())?;
    let (session_key, username) = lastfm_get_session(&key, &secret, &token)
        .await
        .map_err(|e| e.to_string())?;
    creds.lastfm_session_key = Some(session_key);
    creds.lastfm_username = Some(username);
    save_scrobbler_credentials(&creds).map_err(|e| e.to_string())?;
    let mut cfg = AppConfig::load_or_default().unwrap_or_default();
    cfg.scrobble_lastfm_enabled = true;
    let _ = cfg.save();
    let _ = send_daemon_cmd_internal(DaemonCommand::ReloadConfig).await;
    let _ = send_daemon_cmd_internal(DaemonCommand::ReloadScrobblers).await;
    Ok(creds.status())
}

#[tauri::command]
async fn save_lastfm_session(
    api_key: String,
    api_secret: String,
    session_key: String,
    username: Option<String>,
) -> Result<ScrobblerStatus, String> {
    let key = api_key.trim().to_string();
    let secret = api_secret.trim().to_string();
    let sk = session_key.trim().to_string();
    if key.is_empty() || secret.is_empty() || sk.is_empty() {
        return Err("API key, shared secret, and session key are required".to_string());
    }
    let mut creds = load_scrobbler_credentials().unwrap_or_default();
    creds.lastfm_api_key = Some(key);
    creds.lastfm_api_secret = Some(secret);
    creds.lastfm_session_key = Some(sk);
    creds.lastfm_username = username
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or(Some("Last.fm User".to_string()));
    save_scrobbler_credentials(&creds).map_err(|e| e.to_string())?;
    let mut cfg = AppConfig::load_or_default().unwrap_or_default();
    cfg.scrobble_lastfm_enabled = true;
    let _ = cfg.save();
    let _ = send_daemon_cmd_internal(DaemonCommand::ReloadConfig).await;
    let _ = send_daemon_cmd_internal(DaemonCommand::ReloadScrobblers).await;
    Ok(creds.status())
}

#[tauri::command]
async fn disconnect_lastfm() -> Result<ScrobblerStatus, String> {
    let mut creds = load_scrobbler_credentials().unwrap_or_default();
    creds.lastfm_api_key = None;
    creds.lastfm_api_secret = None;
    creds.lastfm_session_key = None;
    creds.lastfm_username = None;
    save_scrobbler_credentials(&creds).map_err(|e| e.to_string())?;
    let mut cfg = AppConfig::load_or_default().unwrap_or_default();
    cfg.scrobble_lastfm_enabled = false;
    let _ = cfg.save();
    let _ = send_daemon_cmd_internal(DaemonCommand::ReloadConfig).await;
    let _ = send_daemon_cmd_internal(DaemonCommand::ReloadScrobblers).await;
    Ok(creds.status())
}

// --- Mini-Player Always-on-Top Window ---

#[tauri::command]
async fn open_mini_player(app: AppHandle) -> Result<(), String> {
    if let Some(existing) = app.get_webview_window("mini") {
        let _ = existing.show();
        let _ = existing.unminimize();
        let _ = existing.set_always_on_top(true);
        let _ = existing.set_focus();
        return Ok(());
    }

    let builder = WebviewWindowBuilder::new(
        &app,
        "mini",
        WebviewUrl::App("index.html?mode=mini".into()),
    )
    .title("YTM Desktop — Mini Player")
    .inner_size(368.0, 128.0)
    .min_inner_size(340.0, 118.0)
    .resizable(false)
    .decorations(false)
    .always_on_top(true)
    .shadow(true)
    .drag_and_drop(false)
    .focused(true);

    let win = builder.build().map_err(|e| e.to_string())?;

    // Position neatly in bottom-right of primary monitor on launch
    if let Ok(Some(mon)) = win.primary_monitor() {
        let scale = mon.scale_factor().max(1.0);
        let mon_pos = mon.position();
        let mon_w = (mon.size().width as f64) / scale;
        let mon_h = (mon.size().height as f64) / scale;
        let x = (mon_pos.x as f64) / scale + (mon_w - 368.0 - 24.0).max(16.0);
        let y = (mon_pos.y as f64) / scale + (mon_h - 128.0 - 72.0).max(16.0);
        let _ = win.set_position(tauri::LogicalPosition::new(x, y));
    }
    Ok(())
}

#[tauri::command]
fn close_mini_player(app: AppHandle) {
    if let Some(win) = app.get_webview_window("mini") {
        let _ = win.close();
    }
}

#[tauri::command]
fn restore_main_from_mini(app: AppHandle) {
    if let Some(main_win) = app.get_webview_window("main") {
        let _ = main_win.show();
        let _ = main_win.unminimize();
        let _ = main_win.set_focus();
    }
    if let Some(mini_win) = app.get_webview_window("mini") {
        let _ = mini_win.close();
    }
}

#[tauri::command]
async fn set_artist_subscription(channel_id: String, subscribe: bool) -> Result<(), String> {
    let client = build_innertube()?;
    client
        .set_artist_subscription(&channel_id, subscribe)
        .await
        .map_err(|e| e.to_string())
}

// --- Playlist Import & Sync (Apple Music, Spotify, XML/TXT/CSV/M3U) ---

#[derive(Default)]
struct ImportMatchState {
    active_request_id: parking_lot::Mutex<Option<String>>,
    cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

#[derive(Clone, Serialize)]
struct ImportMatchProgress {
    request_id: String,
    completed: usize,
    total: usize,
    current_title: String,
}

#[derive(Serialize)]
struct ImportCommitResult {
    playlist_id: String,
    browse_id: String,
    added_count: usize,
    skipped_duplicates: usize,
    thumbnail_url: Option<String>,
}

#[tauri::command]
async fn parse_import_playlist_url(url: String) -> Result<ExternalPlaylist, String> {
    fetch_external_playlist_url(&url)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn parse_import_playlist_file(
    file_name: String,
    content: String,
) -> Result<ExternalPlaylist, String> {
    parse_external_playlist_file(&file_name, &content).map_err(|e| e.to_string())
}

#[tauri::command]
fn cancel_import_match(state: State<'_, ImportMatchState>, request_id: Option<String>) {
    let cur = state.active_request_id.lock();
    if request_id.is_none() || cur.as_deref() == request_id.as_deref() {
        state
            .cancelled
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

#[tauri::command]
async fn match_import_tracks(
    app: AppHandle,
    state: State<'_, ImportMatchState>,
    tracks: Vec<ExternalTrack>,
    target_playlist_id: Option<String>,
    request_id: String,
) -> Result<Vec<MatchedImportTrack>, String> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    {
        let mut active = state.active_request_id.lock();
        *active = Some(request_id.clone());
        state.cancelled.store(false, Ordering::SeqCst);
    }

    let client = build_innertube()?;

    // When syncing into an existing playlist, fetch its full track list so existing songs are skipped
    let existing_ids: Arc<std::collections::HashSet<String>> =
        if let Some(ref pid) = target_playlist_id {
            let ids = client
                .get_all_playlist_video_ids(pid)
                .await
                .unwrap_or_default();
            Arc::new(ids.into_iter().collect())
        } else {
            Arc::new(std::collections::HashSet::new())
        };

    let total = tracks.len();
    let completed = Arc::new(AtomicUsize::new(0));
    let indexed: Vec<(usize, ExternalTrack)> = tracks.into_iter().enumerate().collect();

    // Bounded concurrency (3) keeps matching fast while staying polite to YouTube Music rate limits
    let mut results: Vec<(usize, MatchedImportTrack)> = futures_util::stream::iter(indexed)
        .map(|(idx, src)| {
            let client = client.clone();
            let existing = existing_ids.clone();
            let app_c = app.clone();
            let req_id = request_id.clone();
            let completed_c = completed.clone();
            let cancelled = state.cancelled.clone();
            async move {
                if cancelled.load(Ordering::SeqCst) {
                    return None;
                }
                let matched = match_external_track(&client, &src, &existing).await;
                let done = completed_c.fetch_add(1, Ordering::Relaxed) + 1;
                let _ = app_c.emit(
                    "import-match-progress",
                    ImportMatchProgress {
                        request_id: req_id,
                        completed: done,
                        total,
                        current_title: src.title,
                    },
                );
                Some((idx, matched))
            }
        })
        .buffer_unordered(3)
        .filter_map(|item| async move { item })
        .collect()
        .await;

    if state.cancelled.load(Ordering::SeqCst) {
        return Err("Import cancelled".to_string());
    }

    results.sort_by_key(|(idx, _)| *idx);
    Ok(results.into_iter().map(|(_, m)| m).collect())
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn commit_import_playlist(
    target_playlist_id: Option<String>,
    title: String,
    description: String,
    privacy: String,
    video_ids: Vec<String>,
    tracks: Option<Vec<Track>>,
    source_kind: Option<String>,
    source_url: Option<String>,
    source_title: Option<String>,
    auto_sync: Option<bool>,
    sync_interval_mins: Option<u32>,
) -> Result<ImportCommitResult, String> {
    let client = build_innertube()?;
    if !client.is_authenticated() {
        return Err("Sign in with your Google account to import playlists".to_string());
    }

    // Deduplicate video IDs while preserving track order
    let mut seen = std::collections::HashSet::new();
    let mut unique_ids = Vec::with_capacity(video_ids.len());
    for vid in video_ids {
        if seen.insert(vid.clone()) {
            unique_ids.push(vid);
        }
    }

    let (playlist_id, added_count, skipped_duplicates) = if let Some(ref existing_pid) =
        target_playlist_id
    {
        let clean_pid = existing_pid
            .strip_prefix("VL")
            .unwrap_or(existing_pid)
            .to_string();
        let existing_set: std::collections::HashSet<String> = client
            .get_all_playlist_video_ids(&clean_pid)
            .await
            .unwrap_or_default()
            .into_iter()
            .collect();
        let before = unique_ids.len();
        let to_add: Vec<String> = unique_ids
            .into_iter()
            .filter(|vid| !existing_set.contains(vid))
            .collect();
        let skipped = before.saturating_sub(to_add.len());
        let added = if to_add.is_empty() {
            0
        } else {
            client
                .add_many_to_playlist(&clean_pid, &to_add)
                .await
                .map_err(|e| e.to_string())?
        };
        (clean_pid, added, skipped)
    } else {
        let clean_title = title.trim();
        if clean_title.is_empty() {
            return Err("Enter a name for the new playlist".to_string());
        }
        // Create playlist with first batch (or empty), then add remaining in chunks of 25
        let first_batch: Vec<String> = unique_ids.iter().take(25).cloned().collect();
        let rest: Vec<String> = unique_ids.iter().skip(25).cloned().collect();
        let created_id = client
            .create_playlist(clean_title, description.trim(), &privacy, &first_batch)
            .await
            .map_err(|e| e.to_string())?;
        let mut added = first_batch.len();
        if !rest.is_empty() {
            added += client
                .add_many_to_playlist(&created_id, &rest)
                .await
                .map_err(|e| e.to_string())?;
        }
        (created_id, added, 0)
    };

    if let Ok(db) = AppDb::open() {
        let _ = db.invalidate_cache_prefix("library:");
        let _ = db.invalidate_cache_prefix("playlist:");
        if let (Some(kind), Some(url)) = (source_kind, source_url) {
            if !url.trim().is_empty() {
                let prev = db.get_playlist_sync_link(&playlist_id);
                let link = PlaylistSyncLink {
                    playlist_id: playlist_id.clone(),
                    source_kind: kind,
                    source_url: url,
                    source_title: source_title.unwrap_or_else(|| title.clone()),
                    last_synced_at: chrono::Utc::now().timestamp(),
                    auto_sync: auto_sync.unwrap_or_else(|| prev.as_ref().is_some_and(|p| p.auto_sync)),
                    sync_interval_mins: sync_interval_mins
                        .unwrap_or_else(|| prev.as_ref().map_or(60, |p| p.sync_interval_mins)),
                };
                let _ = db.save_playlist_sync_link(&link);
            }
        }
    }

    let browse_id = if playlist_id.starts_with("VL") {
        playlist_id.clone()
    } else {
        format!("VL{playlist_id}")
    };

    // Wait briefly for YouTube Music to finish indexing the new/updated playlist and pre-cache it
    // so PlaylistView opens immediately with all tracks instead of a transient empty page.
    let mut hydrated_detail: Option<PlaylistDetail> = None;
    if added_count > 0 {
        for delay_ms in [350u64, 500, 750, 1000] {
            tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
            if let Ok(detail) = client.get_playlist(&browse_id).await {
                if !detail.tracks.is_empty() {
                    hydrated_detail = Some(detail);
                    break;
                }
            }
        }
    }

    // If YouTube's eventual consistency is still catching up on a brand-new playlist, seed the
    // local cache from the matched tracks so the UI opens populated right away.
    if hydrated_detail.is_none() && target_playlist_id.is_none() {
        if let Some(imported_tracks) = tracks.filter(|t| !t.is_empty()) {
            let thumb = imported_tracks
                .iter()
                .find_map(|t| t.thumbnail_url.clone());
            let count = imported_tracks.len();
            hydrated_detail = Some(PlaylistDetail {
                id: playlist_id.clone(),
                browse_id: browse_id.clone(),
                title: title.trim().to_string(),
                description: (!description.trim().is_empty()).then(|| description.trim().to_string()),
                author: None,
                year: None,
                track_count_text: Some(format!("{count} song{}", if count == 1 { "" } else { "s" })),
                duration_text: None,
                thumbnail_url: thumb,
                is_album: false,
                is_editable: true,
                tracks: imported_tracks,
                continuation: None,
            });
        }
    }

    let thumbnail_url = hydrated_detail
        .as_ref()
        .and_then(|d| d.thumbnail_url.clone().or_else(|| d.tracks.first().and_then(|t| t.thumbnail_url.clone())));

    if let Some(ref detail) = hydrated_detail {
        if let Ok(db) = AppDb::open() {
            if let Ok(raw) = serde_json::to_string(detail) {
                let _ = db.set_cache_json(&format!("playlist:v2:{browse_id}"), &raw);
            }
        }
    }

    Ok(ImportCommitResult {
        playlist_id,
        browse_id,
        added_count,
        skipped_duplicates,
        thumbnail_url,
    })
}

#[tauri::command]
fn get_playlist_sync_link(playlist_id: String) -> Option<PlaylistSyncLink> {
    AppDb::open()
        .ok()
        .and_then(|db| db.get_playlist_sync_link(&playlist_id))
}

#[tauri::command]
fn update_playlist_sync_settings(
    playlist_id: String,
    auto_sync: bool,
    sync_interval_mins: u32,
) -> Result<Option<PlaylistSyncLink>, String> {
    let db = AppDb::open().map_err(|e| e.to_string())?;
    db.update_playlist_sync_settings(&playlist_id, auto_sync, sync_interval_mins)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn remove_playlist_sync_link(playlist_id: String) -> Result<(), String> {
    let db = AppDb::open().map_err(|e| e.to_string())?;
    db.remove_playlist_sync_link(&playlist_id)
        .map_err(|e| e.to_string())
}

#[derive(Clone, Serialize)]
struct PlaylistAutoSyncedEvent {
    playlist_id: String,
    browse_id: String,
    source_title: String,
    source_kind: String,
    added_count: usize,
}

/// Non-destructive one-way sync: adds newly discovered high-confidence tracks from the
/// linked Apple Music / Spotify playlist without removing anything already in YTM.
async fn run_one_way_auto_sync(link: &PlaylistSyncLink) -> Result<usize, String> {
    use std::sync::Arc;

    let client = build_innertube()?;
    if !client.is_authenticated() {
        return Ok(0);
    }

    let external = fetch_external_playlist_url(&link.source_url)
        .await
        .map_err(|e| e.to_string())?;
    if external.tracks.is_empty() {
        return Ok(0);
    }

    let existing_ids: Arc<std::collections::HashSet<String>> = Arc::new(
        client
            .get_all_playlist_video_ids(&link.playlist_id)
            .await
            .map_err(|e| e.to_string())?
            .into_iter()
            .collect(),
    );

    let indexed: Vec<(usize, ExternalTrack)> = external.tracks.into_iter().enumerate().collect();
    let mut matched: Vec<(usize, MatchedImportTrack)> = futures_util::stream::iter(indexed)
        .map(|(idx, src)| {
            let c = client.clone();
            let ex = existing_ids.clone();
            async move { (idx, match_external_track(&c, &src, &ex).await) }
        })
        .buffer_unordered(2)
        .collect()
        .await;
    matched.sort_by_key(|(idx, _)| *idx);

    let mut seen_new = std::collections::HashSet::new();
    let mut to_add = Vec::new();
    for (_, item) in matched {
        if item.already_in_target {
            continue;
        }
        // Only auto-add confident matches in background; ambiguous ones stay for manual sync review
        if let Some(best) = item.best {
            if best.score >= 70
                && !existing_ids.contains(&best.track.video_id)
                && seen_new.insert(best.track.video_id.clone())
            {
                to_add.push(best.track.video_id);
            }
        }
    }

    let added = if to_add.is_empty() {
        0
    } else {
        client
            .add_many_to_playlist(&link.playlist_id, &to_add)
            .await
            .map_err(|e| e.to_string())?
    };

    if let Ok(db) = AppDb::open() {
        let _ = db.touch_playlist_sync_timestamp(&link.playlist_id, chrono::Utc::now().timestamp());
        if added > 0 {
            let _ = db.invalidate_cache_prefix("playlist:");
            let _ = db.invalidate_cache_prefix("library:");
        }
    }

    Ok(added)
}

// --- Settings, Audio Devices, yt-dlp Manager, Cache ---

#[tauri::command]
fn get_config() -> Result<AppConfig, String> {
    AppConfig::load_or_default().map_err(|e| e.to_string())
}

#[tauri::command]
async fn save_config(mut config: AppConfig) -> Result<(), String> {
    // Preserve live volume/mute managed by the background daemon and saved window bounds
    // so saving unrelated settings never overwrites them.
    let disk = AppConfig::load_or_default().ok();
    if let Some(snap) = fetch_daemon_status().await {
        config.volume = snap.volume;
        config.muted = snap.muted;
    } else if let Some(ref d) = disk {
        config.volume = d.volume;
        config.muted = d.muted;
    }
    if config.window_bounds.is_none() {
        config.window_bounds = disk.and_then(|d| d.window_bounds);
    }
    let launch_on_startup = config.launch_on_startup;
    let cfg_save = config.clone();
    tokio::task::spawn_blocking(move || {
        sync_windows_startup(launch_on_startup);
        cfg_save.save()
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;
    let _ = send_daemon_cmd_internal(DaemonCommand::ReloadConfig).await;
    Ok(())
}

#[cfg(windows)]
fn sync_windows_startup(enabled: bool) {
    if enabled {
        if let Some(bg) = find_daemon_executable() {
            let val = format!("\"{}\"", bg.to_string_lossy());
            let _ = Command::new("reg")
                .args([
                    "add",
                    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                    "/v",
                    "YTM Desktop",
                    "/t",
                    "REG_SZ",
                    "/d",
                    &val,
                    "/f",
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .status();
        }
    } else {
        let _ = Command::new("reg")
            .args([
                "delete",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                "/v",
                "YTM Desktop",
                "/f",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }
}

#[cfg(not(windows))]
fn sync_windows_startup(_enabled: bool) {}

#[tauri::command]
fn list_audio_devices() -> Vec<AudioDeviceInfo> {
    list_output_devices()
}

#[tauri::command]
async fn get_ytdlp_status() -> YtdlpStatus {
    tokio::task::spawn_blocking(get_ytdlp_status_blocking)
        .await
        .unwrap_or(YtdlpStatus {
            installed: false,
            path: None,
            version: None,
        })
}

#[tauri::command]
async fn install_ytdlp(app: AppHandle) -> Result<YtdlpStatus, String> {
    let _ = app.emit("ytdlp-installing", true);
    let res = install_or_update_ytdlp(&format!("YTMDesktop/{CURRENT_VERSION}"))
        .await
        .map_err(|e| e.to_string());
    let _ = app.emit("ytdlp-installing", false);
    if let Ok(ref status) = res {
        let _ = app.emit("ytdlp-status", status);
    }
    res
}

#[derive(Serialize)]
struct CacheStats {
    db_bytes: u64,
    artwork_bytes: u64,
    data_dir: String,
}

fn dir_size(p: &std::path::Path) -> u64 {
    std::fs::read_dir(p)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| {
            let meta = e.metadata().ok();
            match meta {
                Some(m) if m.is_dir() => dir_size(&e.path()),
                Some(m) => m.len(),
                None => 0,
            }
        })
        .sum()
}

#[tauri::command]
async fn get_cache_stats() -> CacheStats {
    tokio::task::spawn_blocking(|| {
        let db_bytes = std::fs::metadata(AppDb::db_path())
            .map(|m| m.len())
            .unwrap_or(0);
        let artwork_bytes = dir_size(&ytmusic_core::artwork_cache_dir())
            + dir_size(&ytmusic_core::audio_cache_dir());
        CacheStats {
            db_bytes,
            artwork_bytes,
            data_dir: ytmusic_core::data_dir().to_string_lossy().to_string(),
        }
    })
    .await
    .unwrap_or(CacheStats {
        db_bytes: 0,
        artwork_bytes: 0,
        data_dir: ytmusic_core::data_dir().to_string_lossy().to_string(),
    })
}

#[tauri::command]
async fn clear_cache() -> Result<(), String> {
    if let Ok(db) = AppDb::open() {
        db.clear_all_cache().map_err(|e| e.to_string())?;
    }
    // Ask daemon to clear audio cache safely (skipping any actively playing file); fall back if offline
    let daemon_cleared = send_daemon_cmd_internal(DaemonCommand::ClearAudioCache)
        .await
        .is_ok();
    tokio::task::spawn_blocking(move || {
        let art = ytmusic_core::artwork_cache_dir();
        if art.exists() {
            let _ = std::fs::remove_dir_all(&art);
            let _ = std::fs::create_dir_all(&art);
        }
        if !daemon_cleared {
            let audio = ytmusic_core::audio_cache_dir();
            if audio.exists() {
                let _ = std::fs::remove_dir_all(&audio);
                let _ = std::fs::create_dir_all(&audio);
            }
        }
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

// --- Auto-Updater & External Links ---

#[tauri::command]
fn get_app_version() -> String {
    CURRENT_VERSION.to_string()
}

#[tauri::command]
fn get_github_url() -> String {
    GITHUB_REPO_URL.to_string()
}

#[tauri::command]
fn get_update_state(updater: State<'_, UpdaterManager>) -> UpdateState {
    updater.current_state()
}

#[tauri::command]
fn check_for_updates(app: AppHandle, updater: State<'_, UpdaterManager>) -> UpdateState {
    updater.spawn_check(app, true, true);
    updater.current_state()
}

#[tauri::command]
async fn install_update(
    app: AppHandle,
    updater: State<'_, UpdaterManager>,
) -> Result<(), String> {
    updater.install_and_restart(&app).await
}

#[tauri::command]
fn reveal_main_window(app: AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
    }
}

#[tauri::command]
fn open_external_url(app: AppHandle, url: String) -> Result<(), String> {
    let parsed = url::Url::parse(&url).map_err(|e| format!("Invalid URL: {e}"))?;
    if parsed.scheme() != "https" {
        return Err("Only https:// links can be opened".to_string());
    }
    app.opener()
        .open_url(parsed.as_str(), None::<&str>)
        .map_err(|e| e.to_string())
}

// --- Stream Deck Plugin Commands ---

#[tauri::command]
async fn get_stream_deck_status() -> stream_deck::StreamDeckStatus {
    tokio::task::spawn_blocking(stream_deck::get_status)
        .await
        .unwrap_or_else(|_| stream_deck::get_status())
}

#[tauri::command]
async fn install_stream_deck_plugin() -> Result<stream_deck::StreamDeckStatus, String> {
    tokio::task::spawn_blocking(|| stream_deck::install_or_update(true))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn uninstall_stream_deck_plugin() -> Result<stream_deck::StreamDeckStatus, String> {
    tokio::task::spawn_blocking(stream_deck::uninstall)
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

pub fn run() {
    init_logging("ytmusic-ui");
    tauri::Builder::default()
        .manage(UpdaterManager::default())
        .manage(ImportMatchState::default())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.show();
                let _ = win.unminimize();
                let _ = win.set_focus();
            }
        }))
        .setup(|app| {
            // Spawn background daemon immediately (<0.05 ms mutex check) so it boots in parallel with WebView2
            ensure_daemon_running();
            // Restore previous window size/position if valid on a connected monitor,
            // otherwise scale comfortably to the active monitor (Spotify-style desktop footprint).
            if let Some(win) = app.get_webview_window("main") {
                let saved_bounds = AppConfig::load_or_default()
                    .ok()
                    .and_then(|c| c.window_bounds);
                let mut restored = false;

                if let Some(bounds) = saved_bounds {
                    let valid_size = bounds.width >= 960 && bounds.height >= 600;
                    let on_screen = win
                        .available_monitors()
                        .ok()
                        .is_some_and(|mons| {
                            mons.iter().any(|m| {
                                let mp = m.position();
                                let ms = m.size();
                                let right = mp.x + ms.width as i32;
                                let bottom = mp.y + ms.height as i32;
                                let cx = bounds.x + (bounds.width as i32) / 2;
                                let cy = bounds.y + 40;
                                cx >= mp.x && cx <= right && cy >= mp.y && cy <= bottom
                            })
                        });
                    if valid_size && on_screen {
                        let _ = win.set_size(tauri::PhysicalSize::new(bounds.width, bounds.height));
                        let _ = win.set_position(tauri::PhysicalPosition::new(bounds.x, bounds.y));
                        if bounds.maximized {
                            let _ = win.maximize();
                        }
                        restored = true;
                    }
                }

                if !restored {
                    if let Ok(Some(mon)) = win.current_monitor().or_else(|_| win.primary_monitor()) {
                        let scale = mon.scale_factor().max(1.0);
                        let mon_w = (mon.size().width as f64) / scale;
                        let mon_h = (mon.size().height as f64) / scale;
                        let max_w = (mon_w - 48.0).max(1000.0);
                        let max_h = (mon_h - 72.0).max(640.0);
                        let target_w = (mon_w * 0.84).clamp(1280.0, 2160.0).min(max_w);
                        let target_h = (mon_h * 0.86).clamp(800.0, 1260.0).min(max_h);
                        let _ = win.set_size(tauri::LogicalSize::new(target_w, target_h));
                        let _ = win.center();
                    }
                }
            }
            // Safety fallback: reveal window even if WebView startup takes longer than expected
            let app_reveal = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
                if let Some(win) = app_reveal.get_webview_window("main") {
                    if !win.is_visible().unwrap_or(true) {
                        let _ = win.show();
                        let _ = win.set_focus();
                    }
                }
            });
            start_daemon_sse_bridge(app.handle().clone());
            // Auto-bootstrap yt-dlp on first launch so brand-new installs play music immediately
            let app_ytdlp = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let cfg = AppConfig::load_or_default().unwrap_or_default();
                if cfg.prefer_ytdlp_fallback && find_ytdlp_path(&cfg).is_none() {
                    let _ = app_ytdlp.emit("ytdlp-installing", true);
                    match ensure_ytdlp_installed(&format!("YTMDesktop/{CURRENT_VERSION}")).await {
                        Ok(status) => {
                            info!("Auto-installed yt-dlp {:?}", status.version);
                            let _ = app_ytdlp.emit("ytdlp-status", status);
                        }
                        Err(e) => {
                            warn!("Background yt-dlp auto-install failed: {e}");
                        }
                    }
                    let _ = app_ytdlp.emit("ytdlp-installing", false);
                }
            });
            // Smart cookie freshness check: every 25 minutes, verify in pure Rust whether the
            // session is still valid, and only spin up the hidden WebView2 if rotation is needed.
            let app_refresh = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let mut interval = tokio::time::interval(std::time::Duration::from_secs(25 * 60));
                interval.tick().await; // skip immediate tick
                loop {
                    interval.tick().await;
                    let Ok(client) = InnerTubeClient::from_vault() else {
                        continue;
                    };
                    if !client.is_authenticated() {
                        continue;
                    }
                    let is_ok = client.get_account_info().await.is_ok_and(|i| i.signed_in);
                    if !is_ok {
                        let _ = auth_window::silent_refresh_cookies(&app_refresh).await;
                    }
                }
            });
            // Keep an already-installed Stream Deck plugin silently updated on disk without
            // force-killing Stream Deck unexpectedly at app startup.
            tauri::async_runtime::spawn_blocking(|| {
                let sd = stream_deck::get_status();
                if sd.plugin_installed && sd.update_available {
                    let _ = stream_deck::install_or_update(false);
                }
            });
            // Silent background update check ~5s after launch, then every 4 hours while open
            let app_upd = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                loop {
                    let cfg = AppConfig::load_or_default().unwrap_or_default();
                    if cfg.auto_check_updates {
                        let mgr = app_upd.state::<UpdaterManager>();
                        mgr.spawn_check(app_upd.clone(), true, false);
                    }
                    tokio::time::sleep(std::time::Duration::from_secs(4 * 60 * 60)).await;
                }
            });
            // Optional one-way background playlist auto-sync (only runs for playlists the user opted into)
            let app_sync = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs(20)).await;
                loop {
                    let links = AppDb::open()
                        .map(|db| db.list_playlist_sync_links())
                        .unwrap_or_default();
                    let now = chrono::Utc::now().timestamp();
                    for link in links {
                        if !link.auto_sync {
                            continue;
                        }
                        let interval_secs = (link.sync_interval_mins.max(15) as i64) * 60;
                        if now.saturating_sub(link.last_synced_at) < interval_secs {
                            continue;
                        }
                        match run_one_way_auto_sync(&link).await {
                            Ok(added) if added > 0 => {
                                info!(
                                    "Auto-synced {added} new track(s) into playlist {} from {}",
                                    link.playlist_id, link.source_kind
                                );
                                let browse_id = if link.playlist_id.starts_with("VL") {
                                    link.playlist_id.clone()
                                } else {
                                    format!("VL{}", link.playlist_id)
                                };
                                let _ = app_sync.emit(
                                    "playlist-auto-synced",
                                    PlaylistAutoSyncedEvent {
                                        playlist_id: link.playlist_id,
                                        browse_id,
                                        source_title: link.source_title,
                                        source_kind: link.source_kind,
                                        added_count: added,
                                    },
                                );
                            }
                            Ok(_) => {}
                            Err(e) => {
                                warn!("Auto-sync failed for {}: {e}", link.playlist_id);
                            }
                        }
                    }
                    tokio::time::sleep(std::time::Duration::from_secs(5 * 60)).await;
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "main" {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    // Save current window bounds cleanly when closing (ignore minimized sentinel coords)
                    let is_min = window.is_minimized().unwrap_or(false);
                    if !is_min {
                        let maximized = window.is_maximized().unwrap_or(false);
                        if let (Ok(pos), Ok(size)) = (window.outer_position(), window.inner_size()) {
                            if size.width >= 960 && size.height >= 600 && pos.x > -10_000 {
                                if let Ok(mut cfg) = AppConfig::load_or_default() {
                                    cfg.window_bounds = Some(WindowBounds {
                                        x: pos.x,
                                        y: pos.y,
                                        width: size.width,
                                        height: size.height,
                                        maximized,
                                    });
                                    let _ = cfg.save();
                                }
                            }
                        }
                    }

                    // Close mini-player if open so UI process exits cleanly
                    if let Some(mini) = window.app_handle().get_webview_window("mini") {
                        let _ = mini.close();
                    }

                    // Closing the app always saves the current track/position and shuts down the daemon cleanly.
                    api.prevent_close();
                    let win = window.clone();
                    tauri::async_runtime::spawn(async move {
                        let _ = tokio::time::timeout(
                            std::time::Duration::from_millis(1500),
                            send_daemon_cmd_internal(DaemonCommand::Shutdown),
                        )
                        .await;
                        let _ = win.destroy();
                    });
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_player_snapshot,
            send_daemon_command,
            restart_daemon,
            start_google_login,
            get_account_info,
            sign_out,
            get_vault_status,
            get_home,
            get_explore,
            get_mood_page,
            get_library_playlists,
            get_library_albums,
            get_library_artists,
            get_history,
            get_local_history,
            get_listening_stats,
            get_current_artwork_data_url,
            get_playlist,
            get_playlist_continuation,
            get_artist,
            search_music,
            search_suggestions,
            get_search_history,
            remove_search_history,
            get_lyrics,
            get_related,
            set_like_status,
            create_playlist,
            delete_playlist,
            add_to_playlist,
            remove_from_playlist,
            remove_many_from_playlist,
            move_playlist_item,
            parse_import_playlist_url,
            parse_import_playlist_file,
            cancel_import_match,
            match_import_tracks,
            commit_import_playlist,
            get_playlist_sync_link,
            update_playlist_sync_settings,
            remove_playlist_sync_link,
            set_artist_subscription,
            get_scrobbler_status,
            connect_listenbrainz,
            disconnect_listenbrainz,
            start_lastfm_auth,
            complete_lastfm_auth,
            save_lastfm_session,
            disconnect_lastfm,
            open_mini_player,
            close_mini_player,
            restore_main_from_mini,
            get_config,
            save_config,
            list_audio_devices,
            get_ytdlp_status,
            install_ytdlp,
            get_cache_stats,
            clear_cache,
            get_stream_deck_status,
            install_stream_deck_plugin,
            uninstall_stream_deck_plugin,
            get_app_version,
            get_github_url,
            get_update_state,
            check_for_updates,
            install_update,
            reveal_main_window,
            open_external_url,
        ])
        .run(tauri::generate_context!())
        .expect("error while running YTM Desktop UI");
}
