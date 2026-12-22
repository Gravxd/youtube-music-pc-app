use crate::player::PlayerController;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::runtime::Handle;
use tracing::{info, warn};
use ytmusic_core::ipc::DaemonCommand;

#[cfg(windows)]
pub fn spawn_hotkeys(controller: Arc<PlayerController>, rt: Handle, shutdown: Arc<AtomicBool>) {
    std::thread::Builder::new()
        .name("ytmusic-hotkeys".to_string())
        .spawn(move || {
            run_hotkey_loop(controller, rt, shutdown);
        })
        .ok();
}

#[cfg(not(windows))]
pub fn spawn_hotkeys(
    _controller: Arc<PlayerController>,
    _rt: Handle,
    _shutdown: Arc<AtomicBool>,
) {
}

#[cfg(windows)]
fn parse_hotkey(spec: &str) -> Option<(u32, u32)> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, VK_DOWN, VK_LEFT,
        VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK, VK_RIGHT, VK_SPACE, VK_UP,
    };
    let mut mods = MOD_NOREPEAT.0;
    let mut vk: Option<u32> = None;

    for raw in spec.split('+') {
        let token = raw.trim().to_uppercase();
        match token.as_str() {
            "CTRL" | "CONTROL" => mods |= MOD_CONTROL.0,
            "ALT" => mods |= MOD_ALT.0,
            "SHIFT" => mods |= MOD_SHIFT.0,
            "WIN" | "SUPER" => mods |= MOD_WIN.0,
            "SPACE" => vk = Some(VK_SPACE.0 as u32),
            "LEFT" => vk = Some(VK_LEFT.0 as u32),
            "RIGHT" => vk = Some(VK_RIGHT.0 as u32),
            "UP" => vk = Some(VK_UP.0 as u32),
            "DOWN" => vk = Some(VK_DOWN.0 as u32),
            "MEDIAPLAYPAUSE" => vk = Some(VK_MEDIA_PLAY_PAUSE.0 as u32),
            "MEDIANEXT" => vk = Some(VK_MEDIA_NEXT_TRACK.0 as u32),
            "MEDIAPREV" => vk = Some(VK_MEDIA_PREV_TRACK.0 as u32),
            s if s.len() == 1 => {
                let ch = s.chars().next().unwrap();
                if ch.is_ascii_alphanumeric() {
                    vk = Some(ch as u32);
                }
            }
            s if s.starts_with('F') => {
                if let Ok(n) = s[1..].parse::<u32>() {
                    if (1..=12).contains(&n) {
                        vk = Some(0x70 + (n - 1));
                    }
                }
            }
            _ => {}
        }
    }
    vk.map(|k| (mods, k))
}

#[cfg(windows)]
fn run_hotkey_loop(controller: Arc<PlayerController>, rt: Handle, shutdown: Arc<AtomicBool>) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS,
    };
    use windows::Win32::UI::WindowsAndMessaging::{PeekMessageW, MSG, PM_REMOVE, WM_HOTKEY};

    const ID_PLAY_PAUSE: i32 = 101;
    const ID_NEXT: i32 = 102;
    const ID_PREV: i32 = 103;
    const ID_VOL_UP: i32 = 104;
    const ID_VOL_DOWN: i32 = 105;
    const ID_LIKE: i32 = 106;
    const ID_MUTE: i32 = 107;
    const ALL_IDS: [i32; 7] = [
        ID_PLAY_PAUSE,
        ID_NEXT,
        ID_PREV,
        ID_VOL_UP,
        ID_VOL_DOWN,
        ID_LIKE,
        ID_MUTE,
    ];

    let mut registered_sig = String::new();
    let mut msg = MSG::default();

    while !shutdown.load(Ordering::Relaxed) {
        let cfg = controller.config().hotkeys;
        let sig = format!(
            "{}|{}|{}|{}|{}|{}|{}|{}",
            cfg.enabled,
            cfg.play_pause,
            cfg.next_track,
            cfg.prev_track,
            cfg.volume_up,
            cfg.volume_down,
            cfg.toggle_like,
            cfg.toggle_mute
        );

        if sig != registered_sig {
            registered_sig = sig;
            unsafe {
                for id in ALL_IDS {
                    let _ = UnregisterHotKey(HWND(std::ptr::null_mut()), id);
                }
                if cfg.enabled {
                    let bindings = [
                        (ID_PLAY_PAUSE, &cfg.play_pause),
                        (ID_NEXT, &cfg.next_track),
                        (ID_PREV, &cfg.prev_track),
                        (ID_VOL_UP, &cfg.volume_up),
                        (ID_VOL_DOWN, &cfg.volume_down),
                        (ID_LIKE, &cfg.toggle_like),
                        (ID_MUTE, &cfg.toggle_mute),
                    ];
                    for (id, spec) in bindings {
                        if let Some((mods, vk)) = parse_hotkey(spec) {
                            if RegisterHotKey(
                                HWND(std::ptr::null_mut()),
                                id,
                                HOT_KEY_MODIFIERS(mods),
                                vk,
                            )
                            .is_err()
                            {
                                warn!("Could not register global hotkey '{spec}' (already in use)");
                            }
                        }
                    }
                    info!("Registered YTM Desktop global hotkeys");
                }
            }
        }

        unsafe {
            while PeekMessageW(&mut msg, HWND(std::ptr::null_mut()), 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_HOTKEY {
                    let cmd = match msg.wParam.0 as i32 {
                        ID_PLAY_PAUSE => Some(DaemonCommand::TogglePlay),
                        ID_NEXT => Some(DaemonCommand::Next),
                        ID_PREV => Some(DaemonCommand::Previous),
                        ID_VOL_UP => Some(DaemonCommand::AdjustVolume { delta: 0.05 }),
                        ID_VOL_DOWN => Some(DaemonCommand::AdjustVolume { delta: -0.05 }),
                        ID_LIKE => Some(DaemonCommand::ToggleLike),
                        ID_MUTE => Some(DaemonCommand::ToggleMute),
                        _ => None,
                    };
                    if let Some(c) = cmd {
                        let ctrl = controller.clone();
                        rt.spawn(async move {
                            let _ = ctrl.execute(c).await;
                        });
                    }
                }
            }
        }

        std::thread::sleep(std::time::Duration::from_millis(60));
    }

    unsafe {
        for id in ALL_IDS {
            let _ = UnregisterHotKey(HWND(std::ptr::null_mut()), id);
        }
    }
}
