mod auth_window;
mod stream_deck;
mod updater;

use futures_util::StreamExt;
use serde::Serialize;
use std::path::PathBuf;
use std::process::Command;
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_opener::OpenerExt;
use updater::{UpdateState, UpdaterManager, CURRENT_VERSION, GITHUB_REPO_URL};
use ytmusic_core::audio_devices::list_output_devices;
use ytmusic_core::config::{AppConfig, WindowBounds};
use ytmusic_core::db::AppDb;
use ytmusic_core::innertube::InnerTubeClient;
use ytmusic_core::ipc::{DaemonCommand, DAEMON_IPC_ADDR, IPC_TOKEN_HEADER};
use ytmusic_core::logging::init_logging;
use ytmusic_core::models::{
    AccountInfo, ArtistDetail, AudioDeviceInfo, HistoryEntry, HomeFeed, HomeShelf, LikeStatus,
    ListeningStats, LyricsResult, PlaybackProgress, PlayerSnapshot, PlaylistDetail,
    PlaylistSummary, ScrobblerStatus, SearchResults, ShelfItem, Track,
};
use ytmusic_core::scrobbler::{
    lastfm_get_session, lastfm_get_token, listenbrainz_validate_token,
};
use ytmusic_core::secrets::{
    clear_auth_session, load_auth_session, load_or_create_ipc_token, load_scrobbler_credentials,
    read_ipc_token, save_scrobbler_credentials, scrobbler_vault_path, vault_path,
};
use tracing::{info, warn};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn build_innertube() -> Result<InnerTubeClient, String> {
    let auth = load_auth_session().ok().flatten();
    InnerTubeClient::new(auth).map_err(|e| e.to_string())
}

fn ipc_client() -> &'static reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .pool_max_idle_per_host(4)
            .timeout(std::time::Duration::from_secs(6))
            .build()
            .unwrap_or_default()
    })
}

pub async fn send_daemon_cmd_internal(cmd: DaemonCommand) -> Result<PlayerSnapshot, String> {
    let token = read_ipc_token()
        .or_else(|| load_or_create_ipc_token().ok())
        .ok_or_else(|| "Missing daemon IPC token".to_string())?;
    let mut attempt = ipc_client()
        .post(format!("http://{DAEMON_IPC_ADDR}/command"))
        .header(IPC_TOKEN_HEADER, &token)
        .json(&cmd)
        .send()
        .await;

    if attempt.is_err() {
        ensure_daemon_running();
        tokio::time::sleep(std::time::Duration::from_millis(650)).await;
        attempt = ipc_client()
            .post(format!("http://{DAEMON_IPC_ADDR}/command"))
            .header(IPC_TOKEN_HEADER, &token)
            .json(&cmd)
            .send()
            .await;
    }

    let resp = attempt.map_err(|e| format!("Daemon unreachable: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Daemon returned HTTP {}", resp.status()));
    }
    resp.json::<PlayerSnapshot>()
        .await
        .map_err(|e| format!("Invalid daemon snapshot: {e}"))
}

async fn fetch_daemon_status() -> Option<PlayerSnapshot> {
    let token = read_ipc_token()?;
    let resp = ipc_client()
        .get(format!("http://{DAEMON_IPC_ADDR}/status"))
        .header(IPC_TOKEN_HEADER, token)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.json::<PlayerSnapshot>().await.ok()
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
    tauri::async_runtime::spawn(async {
        if fetch_daemon_status().await.is_some() {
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
    });
}

fn start_daemon_sse_bridge(app: AppHandle) {
    let app_snap = app.clone();
    tauri::async_runtime::spawn(async move {
        let client = reqwest::Client::builder().build().unwrap_or_default();
        loop {
            let Some(token) = read_ipc_token().or_else(|| load_or_create_ipc_token().ok()) else {
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                continue;
            };
            let req = client
                .get(format!("http://{DAEMON_IPC_ADDR}/events"))
                .header(IPC_TOKEN_HEADER, token)
                .send()
                .await;

            match req {
                Ok(resp) if resp.status().is_success() => {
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
                                if let Ok(snap) = serde_json::from_str::<PlayerSnapshot>(trimmed) {
                                    let _ = app_snap.emit("daemon-snapshot", snap);
                                }
                            }
                        }
                    }
                }
                _ => {
                    let _ = app_snap.emit("daemon-snapshot", PlayerSnapshot::default());
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(900)).await;
        }
    });

    // Separate lightweight playback progress drift-correction stream (~75 bytes every 2s while playing)
    tauri::async_runtime::spawn(async move {
        let client = reqwest::Client::builder().build().unwrap_or_default();
        loop {
            let Some(token) = read_ipc_token().or_else(|| load_or_create_ipc_token().ok()) else {
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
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
    Ok(fetch_daemon_status().await.unwrap_or_default())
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

#[tauri::command]
async fn get_account_info(app: AppHandle) -> Result<AccountInfo, String> {
    let client = build_innertube()?;
    if client.is_authenticated() {
        if let Ok(info) = client.get_account_info().await {
            if info.signed_in {
                return Ok(info);
            }
        }
    }
    // If cookies rotated/expired while app was closed, silently refresh from isolated auth_profile
    if let Ok(refreshed) = auth_window::silent_refresh_cookies(&app).await {
        if refreshed.signed_in {
            return Ok(refreshed);
        }
    }
    Ok(AccountInfo::default())
}

#[tauri::command]
async fn sign_out(app: AppHandle) -> Result<(), String> {
    clear_auth_session().map_err(|e| e.to_string())?;
    auth_window::wipe_auth_profile_dir();
    if let Ok(db) = AppDb::open() {
        let _ = db.clear_all_cache();
    }
    let _ = send_daemon_cmd_internal(DaemonCommand::ReloadAuth).await;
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
            if let Some(raw) = db.get_cache_json(&cache_key, 300) {
                if let Ok(parsed) = serde_json::from_str::<HomeFeed>(&raw) {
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
    if !force_refresh.unwrap_or(false) {
        if let Ok(db) = AppDb::open() {
            if let Some(raw) = db.get_cache_json("library:playlists", 180) {
                if let Ok(parsed) = serde_json::from_str::<Vec<PlaylistSummary>>(&raw) {
                    if !parsed.is_empty() {
                        return Ok(parsed);
                    }
                }
            }
        }
    }
    let client = build_innertube()?;
    let mut list = client
        .get_library_playlists()
        .await
        .map_err(|e| e.to_string())?;

    // If empty despite having an auth profile, silently rotate Google cookies and retry once
    if list.is_empty() {
        if let Ok(info) = auth_window::silent_refresh_cookies(&app).await {
            if info.signed_in {
                let fresh_client = build_innertube()?;
                list = fresh_client
                    .get_library_playlists()
                    .await
                    .unwrap_or_default();
            }
        }
    }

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
                let key = format!("playlist:{bid}");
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
    let cache_key = format!("playlist:{browse_id}");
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
    if let Ok(db) = AppDb::open() {
        if let Ok(raw) = serde_json::to_string(&detail) {
            let _ = db.set_cache_json(&cache_key, &raw);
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
    let cache_key = format!("lyrics:{video_id}");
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
    // Route through daemon if available so active queue stays synced, otherwise call directly
    if send_daemon_cmd_internal(DaemonCommand::SetLikeStatus {
        video_id: video_id.clone(),
        status: status.clone(),
    })
    .await
    .is_ok()
    {
        return Ok(());
    }
    let client = build_innertube()?;
    client
        .set_like_status(&video_id, status)
        .await
        .map_err(|e| e.to_string())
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
    sync_windows_startup(config.launch_on_startup);
    config.save().map_err(|e| e.to_string())?;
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

#[derive(Serialize)]
struct YtdlpStatus {
    installed: bool,
    path: Option<String>,
    version: Option<String>,
}

#[tauri::command]
fn get_ytdlp_status() -> YtdlpStatus {
    let cfg = AppConfig::load_or_default().unwrap_or_default();
    let managed = ytmusic_core::bin_dir().join(if cfg!(windows) { "yt-dlp.exe" } else { "yt-dlp" });
    let candidate = cfg
        .custom_ytdlp_path
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .or_else(|| managed.exists().then_some(managed));

    if let Some(p) = candidate {
        let mut cmd = Command::new(&p);
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);
        let ver = cmd
            .arg("--version")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
        YtdlpStatus {
            installed: true,
            path: Some(p.to_string_lossy().to_string()),
            version: ver,
        }
    } else {
        YtdlpStatus {
            installed: false,
            path: None,
            version: None,
        }
    }
}

#[tauri::command]
async fn install_ytdlp() -> Result<YtdlpStatus, String> {
    let url = if cfg!(windows) {
        "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe"
    } else {
        "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp"
    };
    let dest = ytmusic_core::bin_dir().join(if cfg!(windows) { "yt-dlp.exe" } else { "yt-dlp" });
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(120))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client.get(url).send().await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("Download failed: HTTP {}", resp.status()));
    }
    let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
    let tmp = dest.with_extension("download");
    std::fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &dest).map_err(|e| e.to_string())?;
    Ok(get_ytdlp_status())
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
fn get_cache_stats() -> CacheStats {
    let db_bytes = std::fs::metadata(AppDb::db_path())
        .map(|m| m.len())
        .unwrap_or(0);
    let artwork_bytes =
        dir_size(&ytmusic_core::artwork_cache_dir()) + dir_size(&ytmusic_core::audio_cache_dir());
    CacheStats {
        db_bytes,
        artwork_bytes,
        data_dir: ytmusic_core::data_dir().to_string_lossy().to_string(),
    }
}

#[tauri::command]
fn clear_cache() -> Result<(), String> {
    if let Ok(db) = AppDb::open() {
        db.clear_all_cache().map_err(|e| e.to_string())?;
    }
    for d in [ytmusic_core::artwork_cache_dir(), ytmusic_core::audio_cache_dir()] {
        if d.exists() {
            let _ = std::fs::remove_dir_all(&d);
            let _ = std::fs::create_dir_all(&d);
        }
    }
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
    updater.spawn_check(app, true);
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
fn get_stream_deck_status() -> stream_deck::StreamDeckStatus {
    stream_deck::get_status()
}

#[tauri::command]
fn install_stream_deck_plugin() -> Result<stream_deck::StreamDeckStatus, String> {
    stream_deck::install_or_update().map_err(|e| e.to_string())
}

#[tauri::command]
fn uninstall_stream_deck_plugin() -> Result<stream_deck::StreamDeckStatus, String> {
    stream_deck::uninstall().map_err(|e| e.to_string())
}

pub fn run() {
    init_logging("ytmusic-ui");
    tauri::Builder::default()
        .manage(UpdaterManager::default())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.show();
                let _ = win.unminimize();
                let _ = win.set_focus();
            }
        }))
        .setup(|app| {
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
            ensure_daemon_running();
            start_daemon_sse_bridge(app.handle().clone());
            // Smart cookie freshness check: every 25 minutes, verify in pure Rust whether the
            // session is still valid, and only spin up the hidden WebView2 if rotation is needed.
            let app_refresh = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let mut interval = tokio::time::interval(std::time::Duration::from_secs(25 * 60));
                interval.tick().await; // skip immediate tick
                loop {
                    interval.tick().await;
                    let Ok(Some(sess)) = load_auth_session() else {
                        continue;
                    };
                    let still_valid = InnerTubeClient::new(Some(sess))
                        .ok()
                        .map(|c| async move { c.get_account_info().await.is_ok_and(|i| i.signed_in) });
                    let is_ok = match still_valid {
                        Some(fut) => fut.await,
                        None => false,
                    };
                    if !is_ok {
                        let _ = auth_window::silent_refresh_cookies(&app_refresh).await;
                    }
                }
            });
            // Keep an already-installed Stream Deck plugin silently in sync across app updates
            let sd = stream_deck::get_status();
            if sd.plugin_installed && sd.update_available {
                let _ = stream_deck::install_or_update();
            }
            // Silent background update check ~5s after launch, then every 4 hours while open
            let app_upd = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                loop {
                    let cfg = AppConfig::load_or_default().unwrap_or_default();
                    if cfg.auto_check_updates {
                        let mgr = app_upd.state::<UpdaterManager>();
                        mgr.spawn_check(app_upd.clone(), true);
                    }
                    tokio::time::sleep(std::time::Duration::from_secs(4 * 60 * 60)).await;
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "main" {
                if let tauri::WindowEvent::CloseRequested { .. } = event {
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

                    // When close_to_tray is enabled, the UI process exits cleanly (0 MB UI RAM!)
                    // while ytmusic-background keeps playing audio uninterrupted in the tray.
                    let cfg = AppConfig::load_or_default().unwrap_or_default();
                    if !cfg.close_to_tray {
                        tauri::async_runtime::spawn(async {
                            let _ = send_daemon_cmd_internal(DaemonCommand::Shutdown).await;
                        });
                    }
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
            move_playlist_item,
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
