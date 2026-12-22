use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum RepeatMode {
    #[default]
    Off,
    All,
    One,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum LikeStatus {
    Liked,
    Disliked,
    #[default]
    Indifferent,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum AudioQuality {
    Low,
    Normal,
    #[default]
    High,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ArtistRef {
    pub name: String,
    pub browse_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AlbumRef {
    pub name: String,
    pub browse_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Track {
    pub video_id: String,
    pub title: String,
    pub artists: Vec<ArtistRef>,
    pub album: Option<AlbumRef>,
    pub duration_secs: Option<u64>,
    pub duration_text: Option<String>,
    pub thumbnail_url: Option<String>,
    pub is_explicit: bool,
    pub like_status: LikeStatus,
    pub set_video_id: Option<String>,
    pub playlist_id: Option<String>,
}

impl Track {
    pub fn artist_display(&self) -> String {
        if self.artists.is_empty() {
            "Unknown Artist".to_string()
        } else {
            self.artists
                .iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ShelfItem {
    pub id: String,
    pub kind: String, // "track" | "playlist" | "album" | "artist" | "video"
    pub title: String,
    pub subtitle: String,
    pub thumbnail_url: Option<String>,
    pub video_id: Option<String>,
    pub browse_id: Option<String>,
    pub playlist_id: Option<String>,
    pub track: Option<Track>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct HomeShelf {
    pub title: String,
    pub subtitle: Option<String>,
    pub browse_id: Option<String>,
    pub layout: String, // "carousel" | "quick_picks" | "moods"
    pub items: Vec<ShelfItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MoodPill {
    pub title: String,
    pub browse_id: String,
    pub params: Option<String>,
    pub color: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct HomeFeed {
    pub moods: Vec<MoodPill>,
    pub shelves: Vec<HomeShelf>,
    pub continuation: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PlaylistSummary {
    pub id: String,
    pub browse_id: String,
    pub title: String,
    pub subtitle: String,
    pub track_count: Option<String>,
    pub thumbnail_url: Option<String>,
    pub is_editable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PlaylistDetail {
    pub id: String,
    pub browse_id: String,
    pub title: String,
    pub description: Option<String>,
    pub author: Option<String>,
    pub year: Option<String>,
    pub track_count_text: Option<String>,
    pub duration_text: Option<String>,
    pub thumbnail_url: Option<String>,
    pub is_album: bool,
    pub is_editable: bool,
    pub tracks: Vec<Track>,
    pub continuation: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ArtistDetail {
    pub browse_id: String,
    pub channel_id: Option<String>,
    pub name: String,
    pub description: Option<String>,
    pub subscribers: Option<String>,
    pub subscribed: bool,
    pub thumbnail_url: Option<String>,
    pub shuffle_playlist_id: Option<String>,
    pub radio_playlist_id: Option<String>,
    pub top_songs: Vec<Track>,
    pub shelves: Vec<HomeShelf>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SearchSection {
    pub title: String,
    pub items: Vec<ShelfItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SearchResults {
    pub query: String,
    pub filter: Option<String>,
    pub top_result: Option<ShelfItem>,
    pub sections: Vec<SearchSection>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct LyricsResult {
    pub lyrics: Option<String>,
    pub source: Option<String>,
    pub has_timestamps: bool,
    pub lines: Vec<LyricLine>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct LyricLine {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UpNextResult {
    pub tracks: Vec<Track>,
    pub lyrics_browse_id: Option<String>,
    pub related_browse_id: Option<String>,
    pub current_like_status: Option<LikeStatus>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AccountInfo {
    pub signed_in: bool,
    pub name: Option<String>,
    pub handle: Option<String>,
    pub avatar_url: Option<String>,
    pub is_premium: bool,
    pub cookie_count: usize,
}

/// Validates that a YouTube video ID is a safe 11-character base64url token (prevents path traversal).
pub fn is_valid_video_id(video_id: &str) -> bool {
    video_id.len() == 11
        && video_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct EqSettings {
    pub enabled: bool,
    pub preset: String,
    /// 10 bands in dB (-12.0 to +12.0): 31, 62, 125, 250, 500, 1k, 2k, 4k, 8k, 16k Hz
    pub bands: [f32; 10],
}

impl Default for EqSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            preset: "Flat".to_string(),
            bands: [0.0; 10],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct StreamInfo {
    pub video_id: String,
    pub url: String,
    pub mime_type: String,
    pub bitrate: u64,
    pub sample_rate: u32,
    pub loudness_db: Option<f32>,
    pub duration_secs: Option<f64>,
    pub codec: String,
    pub resolver: String, // "innertube" | "yt-dlp"
    pub expires_at: i64,
    #[serde(default)]
    pub user_agent: Option<String>,
}

fn default_playback_speed() -> f32 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerSnapshot {
    pub daemon_running: bool,
    pub is_playing: bool,
    pub is_buffering: bool,
    pub current_track: Option<Track>,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub volume: f32, // 0.0..=1.0
    pub muted: bool,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    pub autoplay: bool,
    pub queue: Vec<Track>,
    pub queue_index: Option<usize>,
    pub codec_label: Option<String>,
    pub bitrate_kbps: Option<u32>,
    pub resolver_label: Option<String>,
    pub loudness_db: Option<f32>,
    pub output_device: Option<String>,
    pub last_error: Option<String>,
    #[serde(default)]
    pub error_seq: u64,
    #[serde(default)]
    pub queue_notice: Option<String>,
    #[serde(default = "default_playback_speed")]
    pub playback_speed: f32,
    #[serde(default)]
    pub sleep_timer_ends_at: Option<i64>,
    #[serde(default)]
    pub sleep_timer_end_of_track: bool,
    #[serde(default)]
    pub crossfade_secs: u8,
    pub revision: u64,
}

impl Default for PlayerSnapshot {
    fn default() -> Self {
        Self {
            daemon_running: false,
            is_playing: false,
            is_buffering: false,
            current_track: None,
            position_secs: 0.0,
            duration_secs: 0.0,
            volume: 0.75,
            muted: false,
            shuffle: false,
            repeat: RepeatMode::Off,
            autoplay: true,
            queue: Vec::new(),
            queue_index: None,
            codec_label: None,
            bitrate_kbps: None,
            resolver_label: None,
            loudness_db: None,
            output_device: None,
            last_error: None,
            error_seq: 0,
            queue_notice: None,
            playback_speed: 1.0,
            sleep_timer_ends_at: None,
            sleep_timer_end_of_track: false,
            crossfade_secs: 0,
            revision: 0,
        }
    }
}

/// Lightweight 250ms SSE tick payload so playing updates never clone or serialize the full queue.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PositionTick {
    pub position_secs: f64,
    pub duration_secs: f64,
    pub is_playing: bool,
    pub is_buffering: bool,
    #[serde(default = "default_playback_speed")]
    pub playback_speed: f32,
    pub revision: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaybackProgress {
    pub position_secs: f64,
    pub duration_secs: f64,
    pub is_playing: bool,
    pub playback_speed: f32,
}

/// Snapshot of the player's queue and playback position persisted across restarts.
/// Restored paused on next launch so the user sees their last track & timestamp without auto-playing.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SavedSessionState {
    pub queue: Vec<Track>,
    pub original_queue: Vec<Track>,
    pub index: Option<usize>,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    pub autoplay: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub track: Track,
    pub played_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TopTrackStat {
    pub track: Track,
    pub play_count: u64,
    pub total_secs: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TopArtistStat {
    pub name: String,
    pub browse_id: Option<String>,
    pub thumbnail_url: Option<String>,
    pub play_count: u64,
    pub total_secs: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DailyPlayStat {
    pub date: String,
    pub play_count: u64,
    pub duration_secs: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ListeningStats {
    pub total_plays: u64,
    pub total_duration_secs: u64,
    pub unique_tracks: u64,
    pub unique_artists: u64,
    pub top_tracks: Vec<TopTrackStat>,
    pub top_artists: Vec<TopArtistStat>,
    pub daily_plays: Vec<DailyPlayStat>,
    pub peak_hour: Option<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ScrobblerStatus {
    pub lastfm_connected: bool,
    pub lastfm_username: Option<String>,
    pub lastfm_has_keys: bool,
    pub listenbrainz_connected: bool,
    pub listenbrainz_username: Option<String>,
    pub dpapi_encrypted: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_session_state_roundtrip() {
        let track = Track {
            video_id: "dQw4w9WgXcQ".to_string(),
            title: "Test Track".to_string(),
            duration_secs: Some(212),
            ..Default::default()
        };
        let state = SavedSessionState {
            queue: vec![track.clone()],
            original_queue: vec![track],
            index: Some(0),
            position_secs: 93.5,
            duration_secs: 212.0,
            shuffle: true,
            repeat: RepeatMode::All,
            autoplay: false,
        };
        let json = serde_json::to_string(&state).unwrap();
        let parsed: SavedSessionState = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.queue.len(), 1);
        assert_eq!(parsed.queue[0].video_id, "dQw4w9WgXcQ");
        assert_eq!(parsed.index, Some(0));
        assert!((parsed.position_secs - 93.5).abs() < 1e-6);
        assert!((parsed.duration_secs - 212.0).abs() < 1e-6);
        assert!(parsed.shuffle);
        assert_eq!(parsed.repeat, RepeatMode::All);
        assert!(!parsed.autoplay);
    }
}
