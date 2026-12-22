use crate::player::PlayerController;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::runtime::Handle;
use tracing::{info, warn};
use ytmusic_core::ipc::DaemonCommand;

/// Spawns Windows System Media Transport Controls (SMTC) integration on a dedicated STA thread.
/// Connects hardware Play/Pause/Next/Previous keys and Windows 11 media flyout metadata.
#[cfg(windows)]
pub fn spawn_smtc(controller: Arc<PlayerController>, rt: Handle, shutdown: Arc<AtomicBool>) {
    std::thread::Builder::new()
        .name("ytmusic-smtc".to_string())
        .spawn(move || {
            if let Err(e) = run_smtc_loop(controller, rt, shutdown) {
                warn!("SMTC unavailable (continuing without media flyout): {e}");
            }
        })
        .ok();
}

#[cfg(not(windows))]
pub fn spawn_smtc(_controller: Arc<PlayerController>, _rt: Handle, _shutdown: Arc<AtomicBool>) {}

#[cfg(windows)]
fn run_smtc_loop(
    controller: Arc<PlayerController>,
    rt: Handle,
    shutdown: Arc<AtomicBool>,
) -> anyhow::Result<()> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Foundation::{TypedEventHandler, Uri};
    use windows::Media::{
        MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControls,
        SystemMediaTransportControlsButton, SystemMediaTransportControlsButtonPressedEventArgs,
    };
    use windows::Storage::Streams::RandomAccessStreamReference;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::WinRT::{
        ISystemMediaTransportControlsInterop, RoInitialize, RO_INIT_SINGLETHREADED,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, PeekMessageW,
        RegisterClassW, TranslateMessage, MSG, PM_REMOVE, WINDOW_EX_STYLE, WINDOW_STYLE, WNDCLASSW,
    };

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }

    unsafe {
        let _ = RoInitialize(RO_INIT_SINGLETHREADED);
        let hinstance = GetModuleHandleW(None)?;
        let class_name = HSTRING::from("YtMusicV2SmtcHiddenWindow");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class_name.as_ptr()),
            PCWSTR(HSTRING::from("YTM Desktop").as_ptr()),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            hinstance,
            None,
        )?;

        let interop: ISystemMediaTransportControlsInterop = windows::core::factory::<
            SystemMediaTransportControls,
            ISystemMediaTransportControlsInterop,
        >()?;
        let smtc: SystemMediaTransportControls = interop.GetForWindow(hwnd)?;

        smtc.SetIsPlayEnabled(true)?;
        smtc.SetIsPauseEnabled(true)?;
        smtc.SetIsNextEnabled(true)?;
        smtc.SetIsPreviousEnabled(true)?;

        let ctrl_cb = controller.clone();
        let rt_cb = rt.clone();
        smtc.ButtonPressed(&TypedEventHandler::new(
            move |_: &Option<SystemMediaTransportControls>,
                  args: &Option<SystemMediaTransportControlsButtonPressedEventArgs>| {
                if let Some(a) = args {
                    if let Ok(btn) = a.Button() {
                        let cmd = match btn {
                            SystemMediaTransportControlsButton::Play => Some(DaemonCommand::Play),
                            SystemMediaTransportControlsButton::Pause => Some(DaemonCommand::Pause),
                            SystemMediaTransportControlsButton::Next => Some(DaemonCommand::Next),
                            SystemMediaTransportControlsButton::Previous => {
                                Some(DaemonCommand::Previous)
                            }
                            _ => None,
                        };
                        if let Some(c) = cmd {
                            let ctrl = ctrl_cb.clone();
                            rt_cb.spawn(async move {
                                let _ = ctrl.execute(c).await;
                            });
                        }
                    }
                }
                Ok(())
            },
        ))?;

        info!("Windows SMTC initialized");

        let mut last_enabled: Option<bool> = None;
        let mut last_vid: Option<String> = None;
        let mut last_playing: Option<bool> = None;
        let mut msg = MSG::default();

        while !shutdown.load(Ordering::Relaxed) {
            while PeekMessageW(&mut msg, HWND(std::ptr::null_mut()), 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            let enabled = controller.config().smtc_enabled;
            if last_enabled != Some(enabled) {
                last_enabled = Some(enabled);
                let _ = smtc.SetIsEnabled(enabled);
                if !enabled {
                    let _ = smtc.SetPlaybackStatus(MediaPlaybackStatus::Closed);
                    last_vid = None;
                    last_playing = None;
                }
            }

            if enabled {
                let (is_playing, current_track) = controller.smtc_state();
                let cur_vid = current_track.as_ref().map(|t| t.video_id.clone());

                if last_playing != Some(is_playing) || last_vid != cur_vid {
                    last_playing = Some(is_playing);
                    let status = if current_track.is_none() {
                        MediaPlaybackStatus::Stopped
                    } else if is_playing {
                        MediaPlaybackStatus::Playing
                    } else {
                        MediaPlaybackStatus::Paused
                    };
                    let _ = smtc.SetPlaybackStatus(status);
                }

                if last_vid != cur_vid {
                    last_vid = cur_vid;
                    if let Ok(updater) = smtc.DisplayUpdater() {
                        let _ = updater.ClearAll();
                        if let Some(track) = &current_track {
                            let _ = updater.SetType(MediaPlaybackType::Music);
                            if let Ok(music) = updater.MusicProperties() {
                                let _ = music.SetTitle(&HSTRING::from(&track.title));
                                let _ = music.SetArtist(&HSTRING::from(track.artist_display()));
                                let album_title = track
                                    .album
                                    .as_ref()
                                    .map(|a| a.name.as_str())
                                    .unwrap_or("");
                                let _ = music.SetAlbumTitle(&HSTRING::from(album_title));
                            }
                            if let Some(ref thumb) = track.thumbnail_url {
                                if let Ok(uri) = Uri::CreateUri(&HSTRING::from(thumb)) {
                                    if let Ok(stream_ref) =
                                        RandomAccessStreamReference::CreateFromUri(&uri)
                                    {
                                        let _ = updater.SetThumbnail(&stream_ref);
                                    }
                                }
                            }
                        }
                        let _ = updater.Update();
                    }
                }
            }

            std::thread::sleep(std::time::Duration::from_millis(200));
        }

        let _ = smtc.SetIsEnabled(false);
        let _ = DestroyWindow(hwnd);
        Ok(())
    }
}
