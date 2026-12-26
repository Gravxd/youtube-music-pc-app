use crate::models::{LikeStatus, RepeatMode, Track};
use serde::{Deserialize, Serialize};

pub const DAEMON_IPC_HOST: &str = "127.0.0.1";
pub const DAEMON_IPC_PORT: u16 = 47831;
pub const DAEMON_IPC_ADDR: &str = "127.0.0.1:47831";
pub const IPC_TOKEN_HEADER: &str = "X-YTMV2-Token";
pub const DAEMON_MUTEX_NAME: &str = "Local\\GravYTMDesktopDaemonInstance";

/// Fast (<0.05 ms) OS-level check for whether the background daemon process is running,
/// avoiding Windows' ~2000 ms loopback TCP SYN-retry delay on an unbound port.
#[cfg(windows)]
pub fn is_daemon_process_running() -> bool {
    use windows::core::w;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_ACCESS_RIGHTS};

    const SYNCHRONIZE: SYNCHRONIZATION_ACCESS_RIGHTS = SYNCHRONIZATION_ACCESS_RIGHTS(0x0010_0000);
    unsafe {
        match OpenMutexW(SYNCHRONIZE, false, w!("Local\\GravYTMDesktopDaemonInstance")) {
            Ok(handle) => {
                let _ = CloseHandle(handle);
                true
            }
            Err(_) => false,
        }
    }
}

#[cfg(not(windows))]
pub fn is_daemon_process_running() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DaemonCommand {
    PlayTrack {
        track: Track,
        #[serde(default)]
        context_tracks: Option<Vec<Track>>,
        #[serde(default)]
        start_index: Option<usize>,
        #[serde(default)]
        shuffle: Option<bool>,
    },
    PlayQueueIndex {
        index: usize,
    },
    PlayPlaylist {
        playlist_id: String,
        #[serde(default)]
        shuffle: bool,
    },
    StartRadio {
        track: Track,
    },
    AddToQueue {
        track: Track,
        #[serde(default)]
        play_next: bool,
    },
    RemoveFromQueue {
        index: usize,
    },
    MoveQueueItem {
        from: usize,
        to: usize,
    },
    ClearQueue,
    TogglePlay,
    Play,
    Pause,
    Next,
    Previous,
    Seek {
        position_secs: f64,
    },
    SetVolume {
        volume: f32,
    },
    AdjustVolume {
        delta: f32,
    },
    ToggleMute,
    ToggleShuffle,
    CycleRepeat,
    SetRepeat {
        mode: RepeatMode,
    },
    SetAutoplay {
        enabled: bool,
    },
    ToggleLike,
    SetLikeStatus {
        video_id: String,
        status: LikeStatus,
    },
    SetPlaybackSpeed {
        speed: f32,
    },
    SetSleepTimer {
        minutes: Option<u32>,
        #[serde(default)]
        end_of_track: bool,
    },
    ReloadConfig,
    ReloadAuth,
    ReloadScrobblers,
    PrewarmTracks {
        video_ids: Vec<String>,
    },
    ClearAudioCache,
    ShowWindow,
    Shutdown,
}
