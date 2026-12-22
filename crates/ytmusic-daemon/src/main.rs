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
use std::sync::Arc;
use tokio::sync::{mpsc, Notify};
use tracing::{error, info};
use ytmusic_core::config::AppConfig;
use ytmusic_core::logging::init_logging;
use ytmusic_core::secrets::load_or_create_ipc_token;

#[cfg(windows)]
fn set_app_user_model_id() {
    use windows::core::w;
    use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
    unsafe {
        let _ = SetCurrentProcessExplicitAppUserModelID(w!("Grav.YTMDesktop"));
    }
}

/// Zeroes and removes any orphaned temporary cookie files left behind after an abrupt power loss.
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
                if let Ok(meta) = std::fs::metadata(&path) {
                    let _ = std::fs::write(&path, vec![0u8; meta.len() as usize]);
                }
                let _ = std::fs::remove_file(&path);
            }
        }
    }
}

#[tokio::main]
async fn main() {
    #[cfg(windows)]
    set_app_user_model_id();

    init_logging("ytmusic-background");
    sweep_orphaned_temp_cookies();
    info!("Starting YTM Desktop Background daemon v{}", env!("CARGO_PKG_VERSION"));

    let config = AppConfig::load_or_default().unwrap_or_default();
    let token = match load_or_create_ipc_token() {
        Ok(t) => t,
        Err(e) => {
            error!("Failed creating IPC token: {e}");
            return;
        }
    };

    let (shutdown_tx, mut shutdown_rx) = mpsc::unbounded_channel();
    let scrobbler_reload = Arc::new(Notify::new());
    let (controller, mut audio_events) =
        PlayerController::new(config, shutdown_tx, scrobbler_reload.clone());

    // Background OS integrations
    let rt = tokio::runtime::Handle::current();
    tray::spawn_tray(controller.clone(), rt.clone());
    smtc::spawn_smtc(controller.clone(), rt.clone());
    hotkeys::spawn_hotkeys(controller.clone(), rt.clone());
    discord_rpc::spawn_discord_rpc(controller.clone());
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

    // Run hardened localhost IPC + SSE server until shutdown
    let ctrl_ipc = controller.clone();
    tokio::select! {
        res = ipc_server::run_ipc_server(ctrl_ipc, token) => {
            if let Err(e) = res {
                error!("IPC server exited with error: {e}");
            }
        }
        _ = shutdown_rx.recv() => {
            info!("YTM Desktop Background daemon received shutdown command");
        }
    }
}
