use crate::data_dir;
use crate::models::{AudioQuality, EqSettings};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HotkeyConfig {
    pub enabled: bool,
    pub play_pause: String,
    pub next_track: String,
    pub prev_track: String,
    pub volume_up: String,
    pub volume_down: String,
    pub toggle_like: String,
    pub toggle_mute: String,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            play_pause: "Ctrl+Alt+Space".to_string(),
            next_track: "Ctrl+Alt+Right".to_string(),
            prev_track: "Ctrl+Alt+Left".to_string(),
            volume_up: "Ctrl+Alt+Up".to_string(),
            volume_down: "Ctrl+Alt+Down".to_string(),
            toggle_like: "Ctrl+Alt+L".to_string(),
            toggle_mute: "Ctrl+Alt+M".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowBounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub maximized: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub setup_completed: bool,
    pub output_device: Option<String>,
    pub volume: f32,
    pub muted: bool,
    pub audio_quality: AudioQuality,
    pub loudness_normalization: bool,
    pub target_loudness_lufs: f32,
    pub gapless_playback: bool,
    pub crossfade_secs: u8,
    pub playback_speed: f32,
    pub autoplay_radio: bool,
    pub resume_last_session: bool,
    pub eq: EqSettings,
    pub smtc_enabled: bool,
    pub discord_rpc_enabled: bool,
    pub discord_rpc_show_paused: bool,
    pub discord_rpc_app_id: Option<String>,
    pub now_playing_notifications: bool,
    pub scrobble_lastfm_enabled: bool,
    pub scrobble_listenbrainz_enabled: bool,
    pub hotkeys: HotkeyConfig,
    pub close_to_tray: bool,
    pub launch_on_startup: bool,
    pub start_minimized: bool,
    pub ui_scale: f32,
    pub accent_color: String,
    pub dynamic_accent: bool,
    pub reduced_motion: bool,
    pub high_contrast_borders: bool,
    pub stream_deck_enabled: bool,
    pub prefer_ytdlp_fallback: bool,
    pub custom_ytdlp_path: Option<String>,
    pub cache_limit_mb: u64,
    pub report_playback_history: bool,
    pub auto_check_updates: bool,
    pub window_bounds: Option<WindowBounds>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            setup_completed: false,
            output_device: None,
            volume: 0.75,
            muted: false,
            audio_quality: AudioQuality::High,
            loudness_normalization: true,
            target_loudness_lufs: -14.0,
            gapless_playback: true,
            crossfade_secs: 0,
            playback_speed: 1.0,
            autoplay_radio: true,
            resume_last_session: true,
            eq: EqSettings::default(),
            smtc_enabled: true,
            discord_rpc_enabled: true,
            discord_rpc_show_paused: false,
            discord_rpc_app_id: None,
            now_playing_notifications: false,
            scrobble_lastfm_enabled: false,
            scrobble_listenbrainz_enabled: false,
            hotkeys: HotkeyConfig::default(),
            close_to_tray: true,
            launch_on_startup: false,
            start_minimized: false,
            ui_scale: 1.0,
            accent_color: "#ff0033".to_string(),
            dynamic_accent: true,
            reduced_motion: false,
            high_contrast_borders: false,
            stream_deck_enabled: true,
            prefer_ytdlp_fallback: true,
            custom_ytdlp_path: None,
            cache_limit_mb: 512,
            report_playback_history: true,
            auto_check_updates: true,
            window_bounds: None,
        }
    }
}

impl AppConfig {
    pub fn path() -> PathBuf {
        data_dir().join("config.json")
    }

    pub fn load_or_default() -> Result<Self> {
        let path = Self::path();
        if !path.exists() {
            let cfg = Self::default();
            cfg.save()?;
            return Ok(cfg);
        }
        let raw = std::fs::read_to_string(&path)?;
        let cfg: Self = serde_json::from_str(&raw).unwrap_or_default();
        Ok(cfg)
    }

    pub fn save(&self) -> Result<()> {
        let path = Self::path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("json.tmp");
        let serialized = serde_json::to_string_pretty(self)?;
        std::fs::write(&tmp, serialized)?;
        std::fs::rename(&tmp, &path)?;
        Ok(())
    }
}
