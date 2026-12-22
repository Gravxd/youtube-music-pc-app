use crate::player::{launch_ui_window, PlayerController};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::runtime::Handle;
use tracing::{info, warn};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIconBuilder, TrayIconEvent};
use ytmusic_core::ipc::DaemonCommand;

pub fn spawn_tray(controller: Arc<PlayerController>, rt: Handle, shutdown: Arc<AtomicBool>) {
    std::thread::Builder::new()
        .name("ytmusic-tray".to_string())
        .spawn(move || {
            if let Err(e) = run_tray_loop(controller, rt, shutdown) {
                warn!("System tray could not initialize: {e}");
            }
        })
        .ok();
}

fn generate_tray_icon() -> Icon {
    // Crisp 32x32 YouTube Music red circle with white inner ring and play triangle
    let w = 32u32;
    let h = 32u32;
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let idx = ((y * w + x) * 4) as usize;
            let dx = x as f32 - 15.5;
            let dy = y as f32 - 15.5;
            let dist = dx.hypot(dy);
            if dist <= 14.8 {
                let mut r = 0xffu8;
                let mut g = 0x00u8;
                let mut b = 0x33u8;

                let in_ring = (9.2..=10.6).contains(&dist);
                let px = dx + 1.0;
                let in_tri = (-3.5..=5.5).contains(&px) && dy.abs() <= (5.5 - px) * 0.62;
                if in_ring || in_tri {
                    r = 255;
                    g = 255;
                    b = 255;
                }
                rgba[idx] = r;
                rgba[idx + 1] = g;
                rgba[idx + 2] = b;
                rgba[idx + 3] = 255;
            }
        }
    }
    Icon::from_rgba(rgba, w, h).expect("valid tray icon RGBA")
}

fn run_tray_loop(
    controller: Arc<PlayerController>,
    rt: Handle,
    shutdown: Arc<AtomicBool>,
) -> anyhow::Result<()> {
    let menu = Menu::new();
    let item_open = MenuItem::new("Open YTM Desktop", true, None);
    let item_play = MenuItem::new("Play / Pause", true, None);
    let item_next = MenuItem::new("Next Track", true, None);
    let item_prev = MenuItem::new("Previous Track", true, None);
    let item_quit = MenuItem::new("Quit YTM Desktop", true, None);

    let id_open = item_open.id().clone();
    let id_play = item_play.id().clone();
    let id_next = item_next.id().clone();
    let id_prev = item_prev.id().clone();
    let id_quit = item_quit.id().clone();

    let _ = menu.append(&item_open);
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&item_play);
    let _ = menu.append(&item_next);
    let _ = menu.append(&item_prev);
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&item_quit);

    let _tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("YTM Desktop")
        .with_icon(generate_tray_icon())
        .build()?;

    info!("YTM Desktop system tray initialized");

    #[cfg(windows)]
    {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{
            DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE,
        };
        let mut msg = MSG::default();
        while !shutdown.load(Ordering::Relaxed) {
            unsafe {
                while PeekMessageW(&mut msg, HWND(std::ptr::null_mut()), 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            while let Ok(ev) = MenuEvent::receiver().try_recv() {
                if ev.id == id_open {
                    launch_ui_window();
                } else if ev.id == id_play {
                    let c = controller.clone();
                    rt.spawn(async move {
                        let _ = c.execute(DaemonCommand::TogglePlay).await;
                    });
                } else if ev.id == id_next {
                    let c = controller.clone();
                    rt.spawn(async move {
                        let _ = c.execute(DaemonCommand::Next).await;
                    });
                } else if ev.id == id_prev {
                    let c = controller.clone();
                    rt.spawn(async move {
                        let _ = c.execute(DaemonCommand::Previous).await;
                    });
                } else if ev.id == id_quit {
                    let c = controller.clone();
                    rt.spawn(async move {
                        let _ = c.execute(DaemonCommand::Shutdown).await;
                    });
                }
            }
            while let Ok(ev) = TrayIconEvent::receiver().try_recv() {
                if matches!(ev, TrayIconEvent::DoubleClick { .. }) {
                    launch_ui_window();
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
    }

    #[cfg(not(windows))]
    {
        while !shutdown.load(Ordering::Relaxed) {
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    }

    // `_tray` drops here, removing the notification icon cleanly on daemon exit
    Ok(())
}
