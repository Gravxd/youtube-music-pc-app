#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod discord_rpc;
mod hotkeys;
mod ipc_server;
mod notify;
mod player;
mod resolver;
mod scrobbler;
mod smtc;
mod tray;

use crate::player::PlayerController;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::sync::{mpsc, Notify};
use tracing::{error, info};
use ytmusic_core::config::AppConfig;
use ytmusic_core::ipc::{DAEMON_IPC_HOST, DAEMON_IPC_PORT};
use ytmusic_core::logging::init_logging;
use ytmusic_core::secrets::{create_fresh_ipc_token, secure_remove_file};

#[cfg(windows)]
fn set_app_user_model_id() {
    use windows::core::w;
    use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
    unsafe {
        let _ = SetCurrentProcessExplicitAppUserModelID(w!("Grav.YTMDesktop"));
    }
}

#[cfg(windows)]
struct SingleInstanceGuard(windows::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(self.0);
            }
        }
    }
}

/// Ensures only one daemon instance can run per Windows user session before sweeping temp files
/// or creating tray/audio/hotkey resources.
#[cfg(windows)]
fn acquire_single_instance() -> Option<SingleInstanceGuard> {
    use windows::core::w;
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;

    unsafe {
        let handle = CreateMutexW(None, false, w!("Local\\GravYTMDesktopDaemonInstance")).ok()?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = windows::Win32::Foundation::CloseHandle(handle);
            return None;
        }
        Some(SingleInstanceGuard(handle))
    }
}

/// Zeroes in-place and removes any orphaned temporary cookie files left behind after an abrupt power loss.
fn sweep_orphaned_temp_cookies() {
    let dir = ytmusic_core::data_dir();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let is_orphan = path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(".yt_ck_") && n.ends_with(".tmp"));
            if is_orphan {
                let _ = secure_remove_file(&path);
            }
        }
    }
}

fn main() {
    #[cfg(windows)]
    set_app_user_model_id();

    #[cfg(windows)]
    let _single_instance = match acquire_single_instance() {
        Some(g) => g,
        None => return,
    };

    init_logging("ytmusic-background");

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("failed to build tokio runtime");

    rt.block_on(async_main());
    // Ensure a slow blocking task can never prevent daemon exit on Quit
    rt.shutdown_timeout(std::time::Duration::from_secs(2));
}

async fn async_main() {
    // Bind localhost IPC port BEFORE sweeping cookies or initializing tray/audio/hotkeys
    let addr: SocketAddr = format!("{DAEMON_IPC_HOST}:{DAEMON_IPC_PORT}")
        .parse()
        .expect("valid IPC socket address");
    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(e) => {
            error!("Could not bind {addr} (another daemon may be running): {e}");
            return;
        }
    };

    sweep_orphaned_temp_cookies();
    info!(
        "Starting YTM Desktop Background daemon v{}",
        env!("CARGO_PKG_VERSION")
    );

    let config = AppConfig::load_or_default().unwrap_or_default();
    let token = match create_fresh_ipc_token() {
        Ok(t) => t,
        Err(e) => {
            error!("Failed creating IPC token: {e}");
            return;
        }
    };

    let shutdown_flag = Arc::new(AtomicBool::new(false));
    let (shutdown_tx, mut shutdown_rx) = mpsc::unbounded_channel();
    let scrobbler_reload = Arc::new(Notify::new());
    let (controller, mut audio_events) =
        PlayerController::new(config, shutdown_tx, scrobbler_reload.clone());

    // Background OS integrations
    let rt = tokio::runtime::Handle::current();
    tray::spawn_tray(controller.clone(), rt.clone(), shutdown_flag.clone());
    smtc::spawn_smtc(controller.clone(), rt.clone(), shutdown_flag.clone());
    hotkeys::spawn_hotkeys(controller.clone(), rt.clone(), shutdown_flag.clone());
    discord_rpc::spawn_discord_rpc(controller.clone(), shutdown_flag.clone());
    scrobbler::spawn_scrobbler(controller.clone(), scrobbler_reload);
    notify::spawn_notifications(controller.clone());

    // Audio event dispatcher
    let ctrl_audio = controller.clone();
    tokio::spawn(async move {
        while let Some(ev) = audio_events.recv().await {
            ctrl_audio.handle_audio_event(ev).await;
        }
    });

    // Periodic progress, sleep timer, gapless staging, and session checkpoint ticker (250ms)
    let ctrl_tick = controller.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_millis(250));
        loop {
            interval.tick().await;
            ctrl_tick.tick().await;
        }
    });

    let ctrl_ipc = controller.clone();
    tokio::select! {
        res = ipc_server::run_ipc_server(listener, ctrl_ipc, token) => {
            if let Err(e) = res {
                error!("IPC server exited with error: {e}");
            }
        }
        _ = shutdown_rx.recv() => {
            info!("YTM Desktop Background daemon received shutdown command");
        }
    }

    // Signal OS integration threads to release tray icon and unregister hotkeys cleanly
    shutdown_flag.store(true, Ordering::Relaxed);
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
}
