use crate::player::PlayerController;
use serde_json::json;
use std::io::{Read, Write};
use std::sync::Arc;
use tracing::debug;

pub fn spawn_discord_rpc(controller: Arc<PlayerController>) {
    std::thread::Builder::new()
        .name("ytmusic-discord-rpc".to_string())
        .spawn(move || {
            run_discord_rpc_loop(controller);
        })
        .ok();
}

#[cfg(windows)]
fn open_discord_pipe() -> Option<std::fs::File> {
    use std::fs::OpenOptions;
    for i in 0..10 {
        let path = format!(r"\\.\pipe\discord-ipc-{i}");
        if let Ok(f) = OpenOptions::new().read(true).write(true).open(&path) {
            return Some(f);
        }
    }
    None
}

#[cfg(not(windows))]
fn open_discord_pipe() -> Option<std::fs::File> {
    None
}

fn write_frame(pipe: &mut std::fs::File, opcode: u32, payload: &serde_json::Value) -> std::io::Result<()> {
    let data = serde_json::to_vec(payload)?;
    let mut header = [0u8; 8];
    header[..4].copy_from_slice(&opcode.to_le_bytes());
    header[4..].copy_from_slice(&(data.len() as u32).to_le_bytes());
    pipe.write_all(&header)?;
    pipe.write_all(&data)?;
    pipe.flush()?;
    Ok(())
}

fn drain_reply(pipe: &mut std::fs::File) {
    let mut header = [0u8; 8];
    if pipe.read_exact(&mut header).is_ok() {
        let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
        if len > 0 && len < 65536 {
            let mut buf = vec![0u8; len];
            let _ = pipe.read_exact(&mut buf);
        }
    }
}

fn run_discord_rpc_loop(controller: Arc<PlayerController>) {
    let mut pipe: Option<std::fs::File> = None;
    let mut last_sig = String::new();

    loop {
        std::thread::sleep(std::time::Duration::from_secs(3));

        let cfg = controller.config();
        let app_id = cfg
            .discord_rpc_app_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());

        if !cfg.discord_rpc_enabled || app_id.is_none() {
            if let Some(mut p) = pipe.take() {
                let clear = json!({
                    "cmd": "SET_ACTIVITY",
                    "args": { "pid": std::process::id(), "activity": null },
                    "nonce": uuid::Uuid::new_v4().to_string()
                });
                let _ = write_frame(&mut p, 1, &clear);
            }
            last_sig.clear();
            continue;
        }
        let app_id = app_id.unwrap();

        let snap = controller.snapshot();
        let should_show = snap.current_track.is_some()
            && (snap.is_playing || cfg.discord_rpc_show_paused);

        let sig = match (&snap.current_track, should_show) {
            (Some(t), true) => format!("{}|{}", t.video_id, snap.is_playing),
            _ => "NONE".to_string(),
        };

        if sig == last_sig {
            continue;
        }

        if pipe.is_none() {
            if let Some(mut p) = open_discord_pipe() {
                let hs = json!({ "v": 1, "client_id": app_id });
                if write_frame(&mut p, 0, &hs).is_ok() {
                    drain_reply(&mut p);
                    pipe = Some(p);
                    debug!("Connected to Discord IPC pipe");
                }
            }
        }

        let Some(ref mut p) = pipe else {
            continue;
        };

        let payload = if let (Some(track), true) = (&snap.current_track, should_show) {
            let now = chrono::Utc::now().timestamp();
            let start = now - snap.position_secs as i64;
            let end = start + snap.duration_secs.max(1.0) as i64;
            let mut activity = json!({
                "type": 2, // Listening
                "details": track.title,
                "state": format!("by {}", track.artist_display()),
                "assets": {
                    "large_image": track.thumbnail_url.clone().unwrap_or_default(),
                    "large_text": track.album.as_ref().map(|a| a.name.clone()).unwrap_or_else(|| "YTM Desktop".to_string())
                }
            });
            if snap.is_playing && snap.duration_secs > 1.0 {
                activity["timestamps"] = json!({ "start": start, "end": end });
            }
            json!({
                "cmd": "SET_ACTIVITY",
                "args": { "pid": std::process::id(), "activity": activity },
                "nonce": uuid::Uuid::new_v4().to_string()
            })
        } else {
            json!({
                "cmd": "SET_ACTIVITY",
                "args": { "pid": std::process::id(), "activity": null },
                "nonce": uuid::Uuid::new_v4().to_string()
            })
        };

        if write_frame(p, 1, &payload).is_ok() {
            drain_reply(p);
            last_sig = sig;
        } else {
            pipe = None;
            last_sig.clear();
        }
    }
}
