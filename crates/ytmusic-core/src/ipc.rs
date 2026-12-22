use crate::models::{LikeStatus, RepeatMode, Track};
use serde::{Deserialize, Serialize};

pub const DAEMON_IPC_HOST: &str = "127.0.0.1";
pub const DAEMON_IPC_PORT: u16 = 47831;
pub const DAEMON_IPC_ADDR: &str = "127.0.0.1:47831";
pub const IPC_TOKEN_HEADER: &str = "X-YTMV2-Token";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DaemonCommand {
    PlayTrack {
        track: Track,
        #[serde(default)]
        context_tracks: Option<Vec<Track>>,
        #[serde(default)]
        start_index: Option<usize>,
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
