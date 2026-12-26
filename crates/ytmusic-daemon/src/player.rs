use crate::audio::{compute_loudness_gain, AudioCommand, AudioEngineHandle, AudioEvent};
use crate::resolver::{ResolvedAudio, StreamResolver};
use chrono::Utc;
use parking_lot::RwLock;
use rand::seq::SliceRandom;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use tokio::sync::{broadcast, mpsc, Notify};
use tracing::{debug, info, warn};
use ytmusic_core::audio_cache_dir;
use ytmusic_core::config::AppConfig;
use ytmusic_core::db::AppDb;
use ytmusic_core::innertube::InnerTubeClient;
use ytmusic_core::ipc::DaemonCommand;
use ytmusic_core::models::{
    is_valid_video_id, LikeStatus, PlaybackProgress, PlayerSnapshot, PositionTick, RepeatMode,
    SavedSessionState, Track,
};

const MAX_ARTWORK_BYTES: usize = 5 * 1024 * 1024;
const MAX_PLAYLIST_CONTINUATION_PAGES: usize = 25;

fn artwork_http_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(8))
            .pool_max_idle_per_host(2)
            .build()
            .expect("failed to build artwork http client")
    })
}

fn is_allowed_artwork_url(raw: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(raw) else {
        return false;
    };
    if url.scheme() != "https" {
        return false;
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    let lower = host.to_ascii_lowercase();
    lower == "music.youtube.com"
        || lower == "www.gstatic.com"
        || lower.ends_with(".ytimg.com")
        || lower == "ytimg.com"
        || lower.ends_with(".googleusercontent.com")
        || lower.ends_with(".ggpht.com")
        || lower == "ggpht.com"
}

#[derive(Clone)]
struct PreparedNext {
    generation: u64,
    index: usize,
    video_id: String,
    codec_label: Option<String>,
    bitrate_kbps: Option<u32>,
    resolver_label: Option<String>,
    loudness_db: Option<f32>,
}

struct QueueState {
    queue: Vec<Track>,
    original_queue: Vec<Track>,
    index: Option<usize>,
    shuffle: bool,
    repeat: RepeatMode,
    autoplay: bool,
    volume: f32,
    muted: bool,
    playback_speed: f32,
    sleep_timer_ends_at: Option<i64>,
    sleep_timer_end_of_track: bool,
    prepared_next: Option<PreparedNext>,
    cancelled_prepared: Option<PreparedNext>,
    staging_for_gen: Option<u64>,
    stage_token: u64,
    codec_label: Option<String>,
    bitrate_kbps: Option<u32>,
    resolver_label: Option<String>,
    loudness_db: Option<f32>,
    last_error: Option<String>,
    error_seq: u64,
    queue_notice: Option<String>,
    resolving: bool,
    revision: u64,
    playlist_load_id: u64,
    pending_resume: Option<(String, f64)>,
    current_artwork_bytes: Option<(String, Vec<u8>, String)>,
}

pub struct PlayerController {
    state: RwLock<QueueState>,
    config: RwLock<AppConfig>,
    innertube: RwLock<InnerTubeClient>,
    audio: AudioEngineHandle,
    generation: AtomicU64,
    loaded_generation: AtomicU64,
    gen_seq: AtomicU64,
    last_session_save: AtomicU64,
    last_progress_emit: AtomicU64,
    has_loaded_source: AtomicBool,
    want_playing: AtomicBool,
    radio_in_flight: AtomicBool,
    updates_tx: broadcast::Sender<PlayerSnapshot>,
    position_tx: broadcast::Sender<PositionTick>,
    progress_tx: broadcast::Sender<PlaybackProgress>,
    config_save_notify: Arc<Notify>,
    playback_save_notify: Arc<Notify>,
    shutdown_tx: mpsc::UnboundedSender<()>,
    scrobbler_reload: Arc<Notify>,
}

impl PlayerController {
    pub fn new(
        config: AppConfig,
        shutdown_tx: mpsc::UnboundedSender<()>,
        scrobbler_reload: Arc<Notify>,
    ) -> (Arc<Self>, mpsc::UnboundedReceiver<AudioEvent>) {
        let innertube = InnerTubeClient::from_vault().expect("failed to init InnerTubeClient");
        let (audio_ev_tx, audio_ev_rx) = mpsc::unbounded_channel();
        let initial_speed = config.playback_speed.clamp(0.5, 2.0);
        let initial_crossfade = config.crossfade_secs.min(12);
        let audio = AudioEngineHandle::spawn(
            config.output_device.clone(),
            config.volume,
            config.muted,
            config.eq.clone(),
            initial_speed,
            initial_crossfade,
            audio_ev_tx,
        );

        let (updates_tx, _) = broadcast::channel(64);
        let (position_tx, _) = broadcast::channel(32);
        let (progress_tx, _) = broadcast::channel(16);
        let config_save_notify = Arc::new(Notify::new());
        let playback_save_notify = Arc::new(Notify::new());

        // Restore last-played track, timestamp, and queue paused (never auto-plays)
        let mut restored_queue = Vec::new();
        let mut restored_original = Vec::new();
        let mut restored_index = None;
        let mut restored_shuffle = false;
        let mut restored_repeat = RepeatMode::Off;
        let mut restored_autoplay = config.autoplay_radio;
        let mut pending_resume = None;

        if config.resume_last_session {
            if let Some(saved) = AppDb::open().ok().and_then(|db| db.load_session_state()) {
                if !saved.queue.is_empty() {
                    let valid_idx = saved.index.filter(|&i| i < saved.queue.len()).or(Some(0));
                    if let Some(idx) = valid_idx {
                        let track = &saved.queue[idx];
                        let track_dur = track.duration_secs.map(|d| d as f64).unwrap_or(0.0);
                        let dur = if saved.duration_secs.is_finite() && saved.duration_secs > 0.5 {
                            saved.duration_secs
                        } else {
                            track_dur
                        };
                        let mut pos =
                            if saved.position_secs.is_finite() && saved.position_secs > 0.0 {
                                saved.position_secs
                            } else {
                                0.0
                            };
                        if dur > 0.5 && pos >= dur - 1.5 {
                            pos = 0.0;
                        }
                        audio.seed_restored_position(pos, dur);
                        if pos > 1.0 {
                            pending_resume = Some((track.video_id.clone(), pos));
                        }
                        restored_queue = saved.queue;
                        restored_original = if saved.original_queue.is_empty() {
                            restored_queue.clone()
                        } else {
                            saved.original_queue
                        };
                        restored_index = Some(idx);
                        restored_shuffle = saved.shuffle;
                        restored_repeat = saved.repeat;
                        restored_autoplay = saved.autoplay;
                        info!(
                            "Restored last session paused ({} tracks, index {:?})",
                            restored_queue.len(),
                            restored_index
                        );
                    }
                }
            }
        }

        let initial_state = QueueState {
            queue: restored_queue,
            original_queue: restored_original,
            index: restored_index,
            shuffle: restored_shuffle,
            repeat: restored_repeat,
            autoplay: restored_autoplay,
            volume: config.volume,
            muted: config.muted,
            playback_speed: initial_speed,
            sleep_timer_ends_at: None,
            sleep_timer_end_of_track: false,
            prepared_next: None,
            cancelled_prepared: None,
            staging_for_gen: None,
            stage_token: 0,
            codec_label: None,
            bitrate_kbps: None,
            resolver_label: None,
            loudness_db: None,
            last_error: None,
            error_seq: 0,
            queue_notice: None,
            resolving: false,
            revision: 1,
            playlist_load_id: 0,
            pending_resume,
            current_artwork_bytes: None,
        };

        let controller = Arc::new(Self {
            state: RwLock::new(initial_state),
            config: RwLock::new(config),
            innertube: RwLock::new(innertube),
            audio,
            generation: AtomicU64::new(0),
            loaded_generation: AtomicU64::new(0),
            gen_seq: AtomicU64::new(1),
            last_session_save: AtomicU64::new(0),
            last_progress_emit: AtomicU64::new(0),
            has_loaded_source: AtomicBool::new(false),
            want_playing: AtomicBool::new(false),
            radio_in_flight: AtomicBool::new(false),
            updates_tx,
            position_tx,
            progress_tx,
            config_save_notify,
            playback_save_notify,
            shutdown_tx,
            scrobbler_reload,
        });

        // Debounced background config saver (coalesces volume drags, speed & autoplay toggles off async threads)
        let me_save = controller.clone();
        tokio::spawn(async move {
            loop {
                me_save.config_save_notify.notified().await;
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                let (vol, muted, autoplay, speed) = {
                    let st = me_save.state.read();
                    (st.volume, st.muted, st.autoplay, st.playback_speed)
                };
                let cfg_snapshot = {
                    let mut cfg = me_save.config.write();
                    cfg.volume = vol;
                    cfg.muted = muted;
                    cfg.autoplay_radio = autoplay;
                    cfg.playback_speed = speed;
                    cfg.clone()
                };
                let _ = tokio::task::spawn_blocking(move || cfg_snapshot.save()).await;
            }
        });

        // Debounced background playback session saver so restarts remember the last track & position
        let me_pb = controller.clone();
        tokio::spawn(async move {
            loop {
                me_pb.playback_save_notify.notified().await;
                tokio::time::sleep(std::time::Duration::from_millis(600)).await;
                if !me_pb.config.read().resume_last_session {
                    continue;
                }
                let snapshot = me_pb.build_saved_session_state();
                let _ = tokio::task::spawn_blocking(move || {
                    if let Ok(db) = AppDb::open() {
                        match snapshot {
                            Some(s) => {
                                let _ = db.save_session_state(&s);
                            }
                            None => {
                                let _ = db.clear_session_state();
                            }
                        }
                    }
                })
                .await;
                me_pb
                    .last_session_save
                    .store(Utc::now().timestamp() as u64, Ordering::Relaxed);
            }
        });

        (controller, audio_ev_rx)
    }

    /// Allocates a strictly monotonic generation ID shared by manual loads and gapless transitions
    /// so `generation` never rewinds below `audio.rs`'s `latest_gen`.
    fn alloc_generation(&self) -> u64 {
        self.gen_seq.fetch_add(1, Ordering::Relaxed)
    }

    fn advance_generation(&self) -> u64 {
        let gen = self.alloc_generation();
        self.generation.store(gen, Ordering::Relaxed);
        gen
    }

    fn build_saved_session_state(&self) -> Option<SavedSessionState> {
        let st = self.state.read();
        if st.queue.is_empty() {
            return None;
        }
        let track_dur = st
            .index
            .and_then(|i| st.queue.get(i))
            .and_then(|t| t.duration_secs)
            .map(|d| d as f64)
            .unwrap_or(0.0);
        let dur_audio = self.audio.duration_secs();
        let duration_secs = if dur_audio > 0.5 { dur_audio } else { track_dur };
        let raw_pos = self.audio.position_secs().max(0.0);
        let position_secs = if duration_secs > 0.5 {
            raw_pos.min(duration_secs)
        } else {
            raw_pos
        };
        Some(SavedSessionState {
            queue: st.queue.clone(),
            original_queue: st.original_queue.clone(),
            index: st.index,
            position_secs,
            duration_secs,
            shuffle: st.shuffle,
            repeat: st.repeat.clone(),
            autoplay: st.autoplay,
        })
    }

    pub fn schedule_playback_persist(&self) {
        if self.config.read().resume_last_session {
            self.playback_save_notify.notify_one();
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<PlayerSnapshot> {
        self.updates_tx.subscribe()
    }

    pub fn subscribe_position(&self) -> broadcast::Receiver<PositionTick> {
        self.position_tx.subscribe()
    }

    pub fn subscribe_progress(&self) -> broadcast::Receiver<PlaybackProgress> {
        self.progress_tx.subscribe()
    }

    pub fn current_progress(&self) -> PlaybackProgress {
        let st = self.state.read();
        let dur_from_audio = self.audio.duration_secs();
        let duration_secs = if dur_from_audio > 0.5 {
            dur_from_audio
        } else {
            st.index
                .and_then(|i| st.queue.get(i))
                .and_then(|t| t.duration_secs)
                .unwrap_or(0) as f64
        };
        PlaybackProgress {
            position_secs: self.audio.position_secs().min(duration_secs.max(1.0)),
            duration_secs,
            is_playing: self.audio.is_playing(),
            playback_speed: st.playback_speed,
        }
    }

    pub fn config(&self) -> AppConfig {
        self.config.read().clone()
    }

    /// Lightweight metadata snapshot for SMTC so it never clones the full queue.
    pub fn smtc_state(&self) -> (bool, Option<Track>) {
        let st = self.state.read();
        let current = st.index.and_then(|i| st.queue.get(i)).cloned();
        (self.audio.is_playing(), current)
    }

    /// Lightweight playback snapshot for Discord RPC without cloning the queue.
    pub fn discord_state(&self) -> (bool, f64, f64, Option<Track>) {
        let st = self.state.read();
        let current = st.index.and_then(|i| st.queue.get(i)).cloned();
        let dur_audio = self.audio.duration_secs();
        let dur = if dur_audio > 0.5 {
            dur_audio
        } else {
            current.as_ref().and_then(|t| t.duration_secs).unwrap_or(0) as f64
        };
        (
            self.audio.is_playing(),
            self.audio.position_secs().min(dur.max(1.0)),
            dur,
            current,
        )
    }

    /// Lightweight playback snapshot for scrobbling without cloning the queue.
    pub fn scrobbler_state(&self) -> (bool, f32, f64, Option<Track>) {
        let st = self.state.read();
        let current = st.index.and_then(|i| st.queue.get(i)).cloned();
        let dur_audio = self.audio.duration_secs();
        let dur = if dur_audio > 0.5 {
            dur_audio
        } else {
            current.as_ref().and_then(|t| t.duration_secs).unwrap_or(0) as f64
        };
        (self.audio.is_playing(), st.playback_speed, dur, current)
    }

    pub fn snapshot(&self) -> PlayerSnapshot {
        let st = self.state.read();
        let cfg = self.config.read();
        let current_track = st.index.and_then(|i| st.queue.get(i)).cloned();
        let dur_from_audio = self.audio.duration_secs();
        let duration_secs = if dur_from_audio > 0.5 {
            dur_from_audio
        } else {
            current_track
                .as_ref()
                .and_then(|t| t.duration_secs)
                .unwrap_or(0) as f64
        };

        PlayerSnapshot {
            daemon_running: true,
            is_playing: self.audio.is_playing(),
            is_buffering: st.resolving || self.audio.is_buffering(),
            current_track,
            position_secs: self.audio.position_secs().min(duration_secs.max(1.0)),
            duration_secs,
            volume: st.volume,
            muted: st.muted,
            shuffle: st.shuffle,
            repeat: st.repeat.clone(),
            autoplay: st.autoplay,
            queue: st.queue.clone(),
            queue_index: st.index,
            codec_label: st.codec_label.clone(),
            bitrate_kbps: st.bitrate_kbps,
            resolver_label: st.resolver_label.clone(),
            loudness_db: st.loudness_db,
            output_device: cfg.output_device.clone(),
            last_error: st.last_error.clone(),
            error_seq: st.error_seq,
            queue_notice: st.queue_notice.clone(),
            playback_speed: st.playback_speed,
            sleep_timer_ends_at: st.sleep_timer_ends_at,
            sleep_timer_end_of_track: st.sleep_timer_end_of_track,
            crossfade_secs: cfg.crossfade_secs.min(12),
            revision: st.revision,
        }
    }

    pub fn broadcast(&self) {
        {
            let mut st = self.state.write();
            st.revision += 1;
        }
        let snap = self.snapshot();
        let _ = self.updates_tx.send(snap);
    }

    /// Emits a tiny position tick every 250ms while playing without cloning or serializing the queue.
    pub fn broadcast_position_tick(&self) {
        if !self.audio.is_playing() {
            return;
        }
        let (revision, fallback_dur, resolving, speed) = {
            let st = self.state.read();
            let dur = st
                .index
                .and_then(|i| st.queue.get(i))
                .and_then(|t| t.duration_secs)
                .unwrap_or(0) as f64;
            (st.revision, dur, st.resolving, st.playback_speed)
        };
        let dur_audio = self.audio.duration_secs();
        let duration_secs = if dur_audio > 0.5 {
            dur_audio
        } else {
            fallback_dur
        };
        let tick = PositionTick {
            position_secs: self.audio.position_secs().min(duration_secs.max(1.0)),
            duration_secs,
            is_playing: self.audio.is_playing(),
            is_buffering: resolving || self.audio.is_buffering(),
            playback_speed: speed,
            revision,
        };
        let _ = self.position_tx.send(tick);
    }

    fn set_error(&self, message: String) {
        let mut st = self.state.write();
        st.last_error = Some(message);
        st.error_seq = st.error_seq.saturating_add(1);
    }

    /// Periodic 250ms housekeeping tick: broadcasts playback progress, enforces the sleep timer,
    /// stages the next track for true gapless/crossfade transitions, and checkpoints session state.
    pub async fn tick(self: &Arc<Self>) {
        // 1. Check wall-clock sleep timer expiration
        let timer_expired = {
            let st = self.state.read();
            st.sleep_timer_ends_at
                .is_some_and(|ends_at| Utc::now().timestamp() >= ends_at)
        };
        if timer_expired {
            self.want_playing.store(false, Ordering::Relaxed);
            self.audio.send(AudioCommand::Pause);
            {
                let mut st = self.state.write();
                st.sleep_timer_ends_at = None;
                st.sleep_timer_end_of_track = false;
                st.queue_notice = Some("Sleep timer paused playback".to_string());
            }
            self.schedule_playback_persist();
            self.broadcast();
            return;
        }

        let is_playing = self.audio.is_playing();
        if !is_playing {
            return;
        }

        // Emit lightweight 250ms position tick for real-time lyrics/scrubber sync
        self.broadcast_position_tick();

        // Also emit `/progress` heartbeat every 2s for drift-correction listeners
        let now_secs = Utc::now().timestamp() as u64;
        let last_prog = self.last_progress_emit.load(Ordering::Relaxed);
        if now_secs.saturating_sub(last_prog) >= 2 {
            self.last_progress_emit.store(now_secs, Ordering::Relaxed);
            let _ = self.progress_tx.send(self.current_progress());
        }

        // 2. Stage single next track into audio engine when approaching end of current track
        let (should_stage, active_gen) = {
            let cfg = self.config.read();
            let st = self.state.read();
            let active_gen = self.generation.load(Ordering::Relaxed);
            let want_seamless = cfg.gapless_playback || cfg.crossfade_secs > 0;
            let dur = self.audio.duration_secs();
            let pos = self.audio.position_secs();
            let lead_secs = (cfg.crossfade_secs as f64 + 4.0).max(8.0);
            let near_end = dur > 5.0 && (dur - pos) <= lead_secs;
            let ready_to_stage = want_seamless
                && near_end
                && !st.resolving
                && !st.sleep_timer_end_of_track
                && st.prepared_next.is_none()
                && st.staging_for_gen != Some(active_gen)
                && active_gen > 0;
            (ready_to_stage, active_gen)
        };

        if should_stage {
            self.stage_next_track_for_seamless(active_gen);
        }

        // 3. Periodically checkpoint playback position every 10s
        let last = self.last_session_save.load(Ordering::Relaxed);
        if now_secs.saturating_sub(last) >= 10 {
            self.last_session_save.store(now_secs, Ordering::Relaxed);
            self.schedule_playback_persist();
        }
    }

    fn resolve_next_index(st: &QueueState) -> Option<usize> {
        match st.repeat {
            RepeatMode::One => st.index,
            RepeatMode::All => match st.index {
                Some(i) if i + 1 < st.queue.len() => Some(i + 1),
                Some(_) if !st.queue.is_empty() => Some(0),
                _ => None,
            },
            RepeatMode::Off => match st.index {
                Some(i) if i + 1 < st.queue.len() => Some(i + 1),
                _ => None,
            },
        }
    }

    fn stage_next_track_for_seamless(self: &Arc<Self>, active_gen: u64) {
        let target = {
            let mut st = self.state.write();
            if st.resolving || st.staging_for_gen == Some(active_gen) || st.prepared_next.is_some()
            {
                return;
            }
            let Some(next_idx) = Self::resolve_next_index(&st) else {
                return;
            };
            let Some(track) = st.queue.get(next_idx).cloned() else {
                return;
            };
            st.staging_for_gen = Some(active_gen);
            st.stage_token = st.stage_token.wrapping_add(1);
            (next_idx, track, st.stage_token)
        };

        let (next_idx, track, my_stage_token) = target;
        let unique_next_gen = self.alloc_generation();

        let me = self.clone();
        tokio::spawn(async move {
            let client = me.innertube.read().clone();
            let cfg = me.config.read().clone();
            let resolved = StreamResolver::resolve_instant(&track.video_id, &client, &cfg).await;

            match resolved {
                Ok(ResolvedAudio::Direct(stream)) => {
                    let gain = compute_loudness_gain(
                        stream.loudness_db,
                        cfg.loudness_normalization,
                        cfg.target_loudness_lufs,
                    );
                    let prep = PreparedNext {
                        generation: unique_next_gen,
                        index: next_idx,
                        video_id: track.video_id.clone(),
                        codec_label: Some(stream.codec.clone()),
                        bitrate_kbps: Some((stream.bitrate / 1000) as u32),
                        resolver_label: Some(stream.resolver.clone()),
                        loudness_db: stream.loudness_db,
                    };
                    let mut st = me.state.write();
                    if me.generation.load(Ordering::Relaxed) != active_gen
                        || st.stage_token != my_stage_token
                        || st.resolving
                        || st.sleep_timer_end_of_track
                    {
                        return;
                    }
                    st.prepared_next = Some(prep);
                    // Send under the state lock so a concurrent CancelNext cannot overtake PrepareNext
                    me.audio.send(AudioCommand::PrepareNext {
                        stream_url: stream.url,
                        mime_type: stream.mime_type,
                        user_agent: stream.user_agent,
                        loudness_gain: gain,
                        duration_hint: stream
                            .duration_secs
                            .or_else(|| track.duration_secs.map(|d| d as f64)),
                        generation: unique_next_gen,
                    });
                }
                Ok(ResolvedAudio::Hybrid {
                    head_bytes,
                    total_len,
                    ready,
                    info,
                }) => {
                    let gain = compute_loudness_gain(
                        info.loudness_db,
                        cfg.loudness_normalization,
                        cfg.target_loudness_lufs,
                    );
                    let prep = PreparedNext {
                        generation: unique_next_gen,
                        index: next_idx,
                        video_id: track.video_id.clone(),
                        codec_label: Some(info.codec.clone()),
                        bitrate_kbps: Some((info.bitrate / 1000) as u32),
                        resolver_label: Some(info.resolver.clone()),
                        loudness_db: info.loudness_db,
                    };
                    let mut st = me.state.write();
                    if me.generation.load(Ordering::Relaxed) != active_gen
                        || st.stage_token != my_stage_token
                        || st.resolving
                        || st.sleep_timer_end_of_track
                    {
                        return;
                    }
                    st.prepared_next = Some(prep);
                    me.audio.send(AudioCommand::PrepareNextHybrid {
                        head_bytes,
                        total_len,
                        ready,
                        mime_type: info.mime_type,
                        loudness_gain: gain,
                        duration_hint: info
                            .duration_secs
                            .or_else(|| track.duration_secs.map(|d| d as f64)),
                        generation: unique_next_gen,
                    });
                }
                Err(e) => {
                    warn!("Seamless next-track stage failed for {}: {e}", track.video_id);
                }
            }
        });
    }

    pub async fn get_current_artwork(&self) -> Option<(Vec<u8>, String)> {
        let current = {
            let st = self.state.read();
            let track = st.index.and_then(|i| st.queue.get(i))?;
            if let Some((ref cached_vid, ref bytes, ref ct)) = st.current_artwork_bytes {
                if cached_vid == &track.video_id {
                    return Some((bytes.clone(), ct.clone()));
                }
            }
            (track.video_id.clone(), track.thumbnail_url.clone()?)
        };

        if !is_allowed_artwork_url(&current.1) {
            warn!("Blocked artwork fetch for non-allowlisted URL host");
            return None;
        }

        let resp = artwork_http_client().get(&current.1).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        if resp
            .content_length()
            .is_some_and(|len| len as usize > MAX_ARTWORK_BYTES)
        {
            return None;
        }
        let ct = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .filter(|v| v.to_ascii_lowercase().starts_with("image/"))
            .unwrap_or("image/jpeg")
            .to_string();
        let bytes = resp.bytes().await.ok()?;
        if bytes.len() > MAX_ARTWORK_BYTES {
            return None;
        }
        let vec = bytes.to_vec();
        {
            let mut st = self.state.write();
            st.current_artwork_bytes = Some((current.0, vec.clone(), ct.clone()));
        }
        Some((vec, ct))
    }

    pub async fn handle_audio_event(self: &Arc<Self>, ev: AudioEvent) {
        match ev {
            AudioEvent::Started {
                generation,
                duration_secs,
            } => {
                if generation == self.generation.load(Ordering::Relaxed) {
                    debug!("Playback started (gen {generation}, dur {duration_secs:.1}s)");
                    self.has_loaded_source.store(true, Ordering::Relaxed);
                    self.schedule_playback_persist();
                    self.broadcast();
                    self.schedule_post_start_tasks();
                }
            }
            AudioEvent::GaplessTransitioned {
                generation,
                duration_secs,
            } => {
                let transitioned_track = {
                    let mut st = self.state.write();
                    let prep = if st
                        .prepared_next
                        .as_ref()
                        .is_some_and(|p| p.generation == generation)
                    {
                        st.cancelled_prepared = None;
                        st.prepared_next.take()
                    } else if st
                        .cancelled_prepared
                        .as_ref()
                        .is_some_and(|p| p.generation == generation)
                    {
                        // CPAL promoted r.next just before CancelNext arrived — stay in sync
                        st.cancelled_prepared.take()
                    } else {
                        None
                    };
                    let Some(prep) = prep else {
                        return;
                    };
                    self.generation.store(generation, Ordering::Relaxed);
                    self.loaded_generation.store(generation, Ordering::Relaxed);
                    self.has_loaded_source.store(true, Ordering::Relaxed);
                    let resolved_idx = if st
                        .queue
                        .get(prep.index)
                        .is_some_and(|t| t.video_id == prep.video_id)
                    {
                        Some(prep.index)
                    } else {
                        st.queue.iter().position(|t| t.video_id == prep.video_id)
                    };
                    if let Some(idx) = resolved_idx {
                        st.index = Some(idx);
                    }
                    st.staging_for_gen = None;
                    st.codec_label = prep.codec_label;
                    st.bitrate_kbps = prep.bitrate_kbps;
                    st.resolver_label = prep.resolver_label;
                    st.loudness_db = prep.loudness_db;
                    st.last_error = None;
                    st.queue_notice = None;
                    st.index.and_then(|i| st.queue.get(i)).cloned()
                };
                info!("Seamless gapless/crossfade transition (gen {generation}, dur {duration_secs:.1}s)");
                if let Some(track) = transitioned_track {
                    tokio::task::spawn_blocking(move || {
                        if let Ok(db) = AppDb::open() {
                            let _ = db.record_local_play(&track);
                        }
                    });
                }
                self.schedule_playback_persist();
                self.broadcast();
                self.schedule_post_start_tasks();
            }
            AudioEvent::TrackEnded { generation } => {
                if generation == self.loaded_generation.load(Ordering::Relaxed) {
                    self.loaded_generation.store(0, Ordering::Relaxed);
                    self.has_loaded_source.store(false, Ordering::Relaxed);
                }
                if generation == self.generation.load(Ordering::Relaxed) {
                    self.has_loaded_source.store(false, Ordering::Relaxed);
                    // Spawn track advancement so slow radio fetches never block the audio event dispatcher
                    let me = self.clone();
                    tokio::spawn(async move {
                        me.advance_on_track_end(generation).await;
                    });
                }
            }
            AudioEvent::Error {
                generation,
                message,
            } => {
                if generation == self.loaded_generation.load(Ordering::Relaxed) {
                    self.loaded_generation.store(0, Ordering::Relaxed);
                    self.has_loaded_source.store(false, Ordering::Relaxed);
                }
                if generation == self.generation.load(Ordering::Relaxed) {
                    warn!("Audio engine error: {message}");
                    self.has_loaded_source.store(false, Ordering::Relaxed);
                    self.want_playing.store(false, Ordering::Relaxed);
                    self.audio.send(AudioCommand::Stop);
                    self.set_error(message);
                    self.broadcast();
                }
            }
        }
    }

    fn schedule_post_start_tasks(self: &Arc<Self>) {
        // Proactively extend Up Next via YouTube Music radio when approaching the end of a playlist
        let should_extend = {
            let st = self.state.read();
            st.autoplay
                && st.repeat == RepeatMode::Off
                && st.index.is_some_and(|i| i + 2 >= st.queue.len())
        };
        if should_extend {
            let me_ext = self.clone();
            tokio::spawn(async move {
                me_ext.extend_queue_with_radio().await;
            });
        }
        let cfg = self.config.read();
        if cfg.gapless_playback || cfg.crossfade_secs > 0 {
            let me = self.clone();
            tokio::spawn(async move {
                me.prefetch_next_track().await;
            });
        }
    }

    async fn advance_on_track_end(self: &Arc<Self>, ended_gen: u64) {
        if self.generation.load(Ordering::Relaxed) != ended_gen {
            return;
        }
        // Sleep timer "End of Track": pause cleanly at the end of the finishing song
        let stop_for_sleep = {
            let mut st = self.state.write();
            if st.sleep_timer_end_of_track {
                st.sleep_timer_end_of_track = false;
                st.sleep_timer_ends_at = None;
                st.queue_notice = Some("Sleep timer paused at end of track".to_string());
                true
            } else {
                false
            }
        };
        if stop_for_sleep {
            self.want_playing.store(false, Ordering::Relaxed);
            self.audio.send(AudioCommand::Pause);
            self.schedule_playback_persist();
            self.broadcast();
            return;
        }
        let repeat = self.state.read().repeat.clone();
        match repeat {
            RepeatMode::One => {
                let idx = self.state.read().index;
                if let Some(idx) = idx {
                    self.play_index(idx).await;
                }
            }
            RepeatMode::All | RepeatMode::Off => {
                let (next_idx, should_fetch_radio) = {
                    let st = self.state.read();
                    match st.index {
                        Some(i) if i + 1 < st.queue.len() => (Some(i + 1), false),
                        Some(_) if repeat == RepeatMode::All && !st.queue.is_empty() => {
                            (Some(0), false)
                        }
                        Some(_) if st.autoplay => (None, true),
                        _ => (None, false),
                    }
                };

                if let Some(idx) = next_idx {
                    self.play_index(idx).await;
                } else if should_fetch_radio {
                    self.append_radio_and_play_next(ended_gen).await;
                } else {
                    self.has_loaded_source.store(false, Ordering::Relaxed);
                    self.want_playing.store(false, Ordering::Relaxed);
                    self.audio.send(AudioCommand::Stop);
                    self.broadcast();
                }
            }
        }
    }

    async fn extend_queue_with_radio(self: &Arc<Self>) {
        if self
            .radio_in_flight
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        let seed_vid = {
            let st = self.state.read();
            st.queue.last().map(|t| t.video_id.clone())
        };
        let Some(vid) = seed_vid else {
            self.radio_in_flight.store(false, Ordering::SeqCst);
            return;
        };
        let client = self.innertube.read().clone();
        let res = client.get_up_next(&vid, None).await;
        self.radio_in_flight.store(false, Ordering::SeqCst);

        if let Ok(up_next) = res {
            let added = {
                let mut st = self.state.write();
                let existing: std::collections::HashSet<String> =
                    st.queue.iter().map(|t| t.video_id.clone()).collect();
                let before = st.queue.len();
                for t in up_next.tracks {
                    if !existing.contains(&t.video_id) {
                        st.queue.push(t.clone());
                        st.original_queue.push(t);
                    }
                }
                let count = st.queue.len().saturating_sub(before);
                if count > 0 {
                    st.queue_notice = Some("We've updated your upcoming music".to_string());
                }
                count
            };
            if added > 0 {
                self.schedule_playback_persist();
                self.broadcast();
                let want_prefetch = {
                    let cfg = self.config.read();
                    cfg.gapless_playback || cfg.crossfade_secs > 0
                };
                if want_prefetch {
                    self.prefetch_next_track().await;
                }
            }
        }
    }

    async fn append_radio_and_play_next(self: &Arc<Self>, expected_gen: u64) {
        if self
            .radio_in_flight
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        let last_vid = {
            let st = self.state.read();
            st.index
                .and_then(|i| st.queue.get(i))
                .map(|t| t.video_id.clone())
        };
        let Some(vid) = last_vid else {
            self.radio_in_flight.store(false, Ordering::SeqCst);
            return;
        };
        let client = self.innertube.read().clone();
        let res = client.get_up_next(&vid, None).await;
        self.radio_in_flight.store(false, Ordering::SeqCst);

        if self.generation.load(Ordering::Relaxed) != expected_gen {
            return;
        }

        if let Ok(up_next) = res {
            let next_idx = {
                let mut st = self.state.write();
                let existing: std::collections::HashSet<String> =
                    st.queue.iter().map(|t| t.video_id.clone()).collect();
                let added_start = st.queue.len();
                for t in up_next.tracks {
                    if !existing.contains(&t.video_id) {
                        st.queue.push(t.clone());
                        st.original_queue.push(t);
                    }
                }
                if st.queue.len() > added_start {
                    st.queue_notice = Some("We've updated your upcoming music".to_string());
                    Some(added_start)
                } else {
                    None
                }
            };
            if let Some(idx) = next_idx {
                self.play_index(idx).await;
                return;
            }
        }
        if self.generation.load(Ordering::Relaxed) == expected_gen {
            self.has_loaded_source.store(false, Ordering::Relaxed);
            self.want_playing.store(false, Ordering::Relaxed);
            self.audio.send(AudioCommand::Stop);
            self.broadcast();
        }
    }

    async fn prefetch_next_track(self: &Arc<Self>) {
        // Wait briefly before prefetching the single immediate next track so rapid skipping
        // never triggers unnecessary YouTube requests.
        let gen = self.generation.load(Ordering::Relaxed);
        tokio::time::sleep(std::time::Duration::from_secs(6)).await;
        if self.generation.load(Ordering::Relaxed) != gen || !self.audio.is_playing() {
            return;
        }
        let next_vid: Option<String> = {
            let st = self.state.read();
            Self::resolve_next_index(&st)
                .and_then(|i| st.queue.get(i))
                .map(|t| t.video_id.clone())
        };
        if let Some(vid) = next_vid {
            let client = self.innertube.read().clone();
            let cfg = self.config.read().clone();
            StreamResolver::prewarm(vid, client, cfg).await;
        }
    }

    fn invalidate_staged_next(&self) {
        let mut st = self.state.write();
        if let Some(prev) = st.prepared_next.take() {
            st.cancelled_prepared = Some(prev);
        }
        st.staging_for_gen = None;
        st.stage_token = st.stage_token.wrapping_add(1);
        self.audio.send(AudioCommand::CancelNext);
    }

    fn spawn_radio_population(self: &Arc<Self>, track: &Track, expected_gen: u64) {
        let me = self.clone();
        let vid = track.video_id.clone();
        let pid = track.playlist_id.clone();
        tokio::spawn(async move {
            let client = me.innertube.read().clone();
            if let Ok(up) = client.get_up_next(&vid, pid.as_deref()).await {
                if me.generation.load(Ordering::Relaxed) != expected_gen {
                    return;
                }
                let mut changed = false;
                {
                    let mut st = me.state.write();
                    if let Some(like_st) = up.current_like_status {
                        if let Some(cur) = st.index.and_then(|i| st.queue.get_mut(i)) {
                            if cur.video_id == vid {
                                cur.like_status = like_st;
                                changed = true;
                            }
                        }
                    }
                    let existing: std::collections::HashSet<String> =
                        st.queue.iter().map(|t| t.video_id.clone()).collect();
                    for t in up.tracks {
                        if !existing.contains(&t.video_id) {
                            st.queue.push(t.clone());
                            st.original_queue.push(t);
                            changed = true;
                        }
                    }
                }
                if changed {
                    me.schedule_playback_persist();
                    me.broadcast();
                }
            }
        });
    }

    pub async fn execute(self: &Arc<Self>, cmd: DaemonCommand) -> Result<(), String> {
        match cmd {
            DaemonCommand::PlayTrack {
                track,
                context_tracks,
                start_index,
                shuffle,
            } => {
                if !is_valid_video_id(&track.video_id) {
                    return Err("Invalid track video ID".to_string());
                }
                let target_idx = {
                    let mut st = self.state.write();
                    st.last_error = None;
                    st.pending_resume = None;
                    st.playlist_load_id = st.playlist_load_id.wrapping_add(1);
                    if let Some(shuf) = shuffle {
                        st.shuffle = shuf;
                    }
                    if let Some(ctx) = context_tracks {
                        if !ctx.is_empty() {
                            st.original_queue = ctx.clone();
                            let idx = start_index
                                .or_else(|| ctx.iter().position(|t| t.video_id == track.video_id))
                                .unwrap_or(0);
                            if st.shuffle {
                                let mut shuffled = ctx;
                                let chosen = shuffled.remove(idx.min(shuffled.len() - 1));
                                shuffled.shuffle(&mut rand::thread_rng());
                                shuffled.insert(0, chosen);
                                st.queue = shuffled;
                                0
                            } else {
                                st.queue = ctx;
                                idx.min(st.queue.len() - 1)
                            }
                        } else {
                            st.original_queue = vec![track.clone()];
                            st.queue = vec![track.clone()];
                            0
                        }
                    } else {
                        st.original_queue = vec![track.clone()];
                        st.queue = vec![track.clone()];
                        0
                    }
                };
                let gen = self.play_index(target_idx).await;
                if self.state.read().queue.len() == 1 && self.state.read().autoplay {
                    self.spawn_radio_population(&track, gen);
                }
            }
            DaemonCommand::StartRadio { track } => {
                if !is_valid_video_id(&track.video_id) {
                    return Err("Invalid track video ID".to_string());
                }
                {
                    let mut st = self.state.write();
                    st.last_error = None;
                    st.pending_resume = None;
                    st.playlist_load_id = st.playlist_load_id.wrapping_add(1);
                    st.original_queue = vec![track.clone()];
                    st.queue = vec![track.clone()];
                }
                let gen = self.play_index(0).await;
                // Explicit radio ignores autoplay toggle and always populates Up Next
                self.spawn_radio_population(&track, gen);
            }
            DaemonCommand::PlayQueueIndex { index } => {
                let len = self.state.read().queue.len();
                if index < len {
                    self.state.write().pending_resume = None;
                    self.play_index(index).await;
                }
            }
            DaemonCommand::PlayPlaylist {
                playlist_id,
                shuffle,
            } => {
                let (expected_gen, load_id) = {
                    let mut st = self.state.write();
                    st.resolving = true;
                    st.last_error = None;
                    st.pending_resume = None;
                    st.prepared_next = None;
                    st.cancelled_prepared = None;
                    st.staging_for_gen = None;
                    st.stage_token = st.stage_token.wrapping_add(1);
                    st.playlist_load_id = st.playlist_load_id.wrapping_add(1);
                    let gen = self.advance_generation();
                    self.audio.send(AudioCommand::CancelNext);
                    (gen, st.playlist_load_id)
                };
                self.broadcast();
                let me = self.clone();
                tokio::spawn(async move {
                    let client = me.innertube.read().clone();
                    let page1 = client.get_playlist(&playlist_id).await;
                    let (tracks_res, continuation, detail_id) = match page1 {
                        Ok(detail) if !detail.tracks.is_empty() => {
                            (Ok(detail.tracks), detail.continuation, Some(detail.id))
                        }
                        _ => (
                            client
                                .get_up_next("", Some(&playlist_id))
                                .await
                                .map(|up| up.tracks),
                            None,
                            None,
                        ),
                    };

                    if me.generation.load(Ordering::Relaxed) != expected_gen {
                        return;
                    }

                    match tracks_res {
                        Ok(tracks) if !tracks.is_empty() => {
                            {
                                let mut st = me.state.write();
                                if st.playlist_load_id != load_id {
                                    return;
                                }
                                st.shuffle = shuffle;
                                st.original_queue = tracks.clone();
                                let mut q = tracks;
                                if shuffle {
                                    q.shuffle(&mut rand::thread_rng());
                                }
                                st.queue = q;
                                st.last_error = None;
                            }
                            me.play_index(0).await;

                            // Load remaining continuation pages in background so large playlists/Liked Music aren't capped at 100 tracks
                            if let Some(mut next_token) = continuation {
                                let mut pages = 0usize;
                                while pages < MAX_PLAYLIST_CONTINUATION_PAGES {
                                    if me.state.read().playlist_load_id != load_id {
                                        break;
                                    }
                                    pages += 1;
                                    match client
                                        .get_playlist_continuation(
                                            &next_token,
                                            detail_id.as_deref(),
                                        )
                                        .await
                                    {
                                        Ok((mut more, next)) => {
                                            if !more.is_empty() {
                                                let mut added = false;
                                                {
                                                    let mut st = me.state.write();
                                                    if st.playlist_load_id != load_id {
                                                        break;
                                                    }
                                                    let existing: std::collections::HashSet<String> =
                                                        st.original_queue
                                                            .iter()
                                                            .map(|t| t.video_id.clone())
                                                            .collect();
                                                    more.retain(|t| !existing.contains(&t.video_id));
                                                    if !more.is_empty() {
                                                        st.original_queue.extend(more.clone());
                                                        if st.shuffle {
                                                            // Interleave new tracks into upcoming unplayed tail
                                                            let cur = st.index.unwrap_or(0);
                                                            let tail_start = (cur + 1).min(st.queue.len());
                                                            let mut tail = st.queue.split_off(tail_start);
                                                            tail.extend(more);
                                                            tail.shuffle(&mut rand::thread_rng());
                                                            st.queue.extend(tail);
                                                        } else {
                                                            st.queue.extend(more);
                                                        }
                                                        added = true;
                                                    }
                                                }
                                                if added {
                                                    me.schedule_playback_persist();
                                                    me.broadcast();
                                                }
                                            }
                                            match next {
                                                Some(tok) if tok != next_token => next_token = tok,
                                                _ => break,
                                            }
                                        }
                                        Err(_) => break,
                                    }
                                }
                            }
                        }
                        Ok(_) => {
                            let mut st = me.state.write();
                            if me.generation.load(Ordering::Relaxed) != expected_gen {
                                return;
                            }
                            let loaded_gen = me.loaded_generation.load(Ordering::Relaxed);
                            if me.has_loaded_source.load(Ordering::Relaxed) && loaded_gen > 0 {
                                me.generation.store(loaded_gen, Ordering::Relaxed);
                            }
                            st.resolving = false;
                            st.last_error = Some("Playlist is empty".to_string());
                            st.error_seq = st.error_seq.saturating_add(1);
                            drop(st);
                            me.broadcast();
                        }
                        Err(e) => {
                            let mut st = me.state.write();
                            if me.generation.load(Ordering::Relaxed) != expected_gen {
                                return;
                            }
                            let loaded_gen = me.loaded_generation.load(Ordering::Relaxed);
                            if me.has_loaded_source.load(Ordering::Relaxed) && loaded_gen > 0 {
                                me.generation.store(loaded_gen, Ordering::Relaxed);
                            }
                            st.resolving = false;
                            st.last_error = Some(format!("Failed loading playlist: {e}"));
                            st.error_seq = st.error_seq.saturating_add(1);
                            drop(st);
                            me.broadcast();
                        }
                    }
                });
            }
            DaemonCommand::AddToQueue { track, play_next } => {
                if !is_valid_video_id(&track.video_id) {
                    return Err("Invalid track video ID".to_string());
                }
                {
                    let mut st = self.state.write();
                    if play_next {
                        let insert_at = st.index.map(|i| i + 1).unwrap_or(0).min(st.queue.len());
                        st.queue.insert(insert_at, track.clone());
                        st.original_queue.push(track);
                    } else {
                        st.queue.push(track.clone());
                        st.original_queue.push(track);
                    }
                }
                if play_next {
                    self.invalidate_staged_next();
                }
                self.schedule_playback_persist();
                self.broadcast();
            }
            DaemonCommand::RemoveFromQueue { index } => {
                let mut should_play_new = None;
                {
                    let mut st = self.state.write();
                    if index < st.queue.len() {
                        let removed = st.queue.remove(index);
                        if let Some(pos) = st
                            .original_queue
                            .iter()
                            .position(|t| t.video_id == removed.video_id)
                        {
                            st.original_queue.remove(pos);
                        }
                        if let Some(cur) = st.index {
                            if index < cur {
                                st.index = Some(cur - 1);
                            } else if index == cur {
                                st.pending_resume = None;
                                if st.queue.is_empty() {
                                    self.advance_generation();
                                    self.loaded_generation.store(0, Ordering::Relaxed);
                                    st.index = None;
                                    st.resolving = false;
                                    self.has_loaded_source.store(false, Ordering::Relaxed);
                                    self.want_playing.store(false, Ordering::Relaxed);
                                    self.audio.send(AudioCommand::Stop);
                                } else {
                                    let next_i = cur.min(st.queue.len() - 1);
                                    should_play_new = Some(next_i);
                                }
                            }
                        }
                    }
                }
                self.invalidate_staged_next();
                if let Some(i) = should_play_new {
                    self.play_index(i).await;
                } else {
                    self.schedule_playback_persist();
                    self.broadcast();
                }
            }
            DaemonCommand::MoveQueueItem { from, to } => {
                {
                    let mut st = self.state.write();
                    let len = st.queue.len();
                    if from < len && to < len && from != to {
                        let item = st.queue.remove(from);
                        st.queue.insert(to, item);
                        if !st.shuffle {
                            st.original_queue = st.queue.clone();
                        }
                        if let Some(cur) = st.index {
                            st.index = Some(if cur == from {
                                to
                            } else if from < cur && cur <= to {
                                cur - 1
                            } else if to <= cur && cur < from {
                                cur + 1
                            } else {
                                cur
                            });
                        }
                    }
                }
                self.invalidate_staged_next();
                self.schedule_playback_persist();
                self.broadcast();
            }
            DaemonCommand::ClearQueue => {
                {
                    let mut st = self.state.write();
                    if let Some(cur) = st.index.and_then(|i| st.queue.get(i)).cloned() {
                        st.queue = vec![cur.clone()];
                        st.original_queue = vec![cur];
                        st.index = Some(0);
                    } else {
                        st.queue.clear();
                        st.original_queue.clear();
                        st.index = None;
                        st.pending_resume = None;
                    }
                }
                self.invalidate_staged_next();
                self.schedule_playback_persist();
                self.broadcast();
            }
            DaemonCommand::TogglePlay => {
                if self.audio.is_playing() {
                    self.want_playing.store(false, Ordering::Relaxed);
                    self.audio.send(AudioCommand::Pause);
                    self.schedule_playback_persist();
                    self.broadcast();
                } else {
                    let (idx, resolving) = {
                        let st = self.state.read();
                        (st.index, st.resolving)
                    };
                    if resolving {
                        let next = !self.want_playing.load(Ordering::Relaxed);
                        self.want_playing.store(next, Ordering::Relaxed);
                        self.broadcast();
                    } else if let Some(i) = idx {
                        if self.has_loaded_source.load(Ordering::Relaxed) {
                            self.want_playing.store(true, Ordering::Relaxed);
                            self.audio.send(AudioCommand::Play);
                            self.broadcast();
                        } else {
                            // Recover from Stop / restored paused session / decode error by loading fresh
                            self.play_index(i).await;
                        }
                    }
                }
            }
            DaemonCommand::Play => {
                let (idx, resolving) = {
                    let st = self.state.read();
                    (st.index, st.resolving)
                };
                if resolving {
                    self.want_playing.store(true, Ordering::Relaxed);
                    self.broadcast();
                } else if let Some(i) = idx {
                    if self.has_loaded_source.load(Ordering::Relaxed) {
                        self.want_playing.store(true, Ordering::Relaxed);
                        self.audio.send(AudioCommand::Play);
                        self.broadcast();
                    } else {
                        self.play_index(i).await;
                    }
                }
            }
            DaemonCommand::Pause => {
                self.want_playing.store(false, Ordering::Relaxed);
                self.audio.send(AudioCommand::Pause);
                self.schedule_playback_persist();
                self.broadcast();
            }
            DaemonCommand::Next => {
                self.state.write().pending_resume = None;
                self.skip_next().await;
            }
            DaemonCommand::Previous => {
                if self.audio.position_secs() > 3.5 {
                    if self.has_loaded_source.load(Ordering::Relaxed) {
                        self.invalidate_staged_next();
                        self.audio.send(AudioCommand::Seek(0.0));
                    } else {
                        let dur = {
                            let mut st = self.state.write();
                            st.pending_resume = None;
                            let d = self.audio.duration_secs();
                            if d > 0.5 {
                                d
                            } else {
                                st.index
                                    .and_then(|i| st.queue.get(i))
                                    .and_then(|t| t.duration_secs)
                                    .unwrap_or(0) as f64
                            }
                        };
                        self.audio.seed_restored_position(0.0, dur);
                    }
                    self.schedule_playback_persist();
                    self.broadcast();
                    return Ok(());
                }
                self.state.write().pending_resume = None;
                let prev_idx = {
                    let st = self.state.read();
                    match st.index {
                        Some(i) if i > 0 => Some(i - 1),
                        Some(_) if st.repeat == RepeatMode::All && !st.queue.is_empty() => {
                            Some(st.queue.len() - 1)
                        }
                        Some(0) => Some(0),
                        _ => None,
                    }
                };
                if let Some(idx) = prev_idx {
                    self.play_index(idx).await;
                }
            }
            DaemonCommand::Seek { position_secs } => {
                if position_secs.is_finite() {
                    let clamped = position_secs.max(0.0);
                    if self.has_loaded_source.load(Ordering::Relaxed) {
                        self.invalidate_staged_next();
                        self.audio.send(AudioCommand::Seek(clamped));
                    } else {
                        let (target, effective_dur) = {
                            let mut st = self.state.write();
                            let d = self.audio.duration_secs();
                            let cur = st.index.and_then(|i| st.queue.get(i));
                            let track_dur =
                                cur.and_then(|t| t.duration_secs).unwrap_or(0) as f64;
                            let effective_dur = if d > 0.5 { d } else { track_dur };
                            let target = if effective_dur > 0.5 {
                                clamped.min((effective_dur - 0.5).max(0.0))
                            } else {
                                clamped
                            };
                            st.pending_resume = cur.and_then(|t| {
                                (target > 0.5).then(|| (t.video_id.clone(), target))
                            });
                            (target, effective_dur)
                        };
                        self.audio.seed_restored_position(target, effective_dur);
                    }
                    self.schedule_playback_persist();
                    self.broadcast();
                }
            }
            DaemonCommand::SetVolume { volume } => {
                if !volume.is_finite() {
                    return Err("Invalid volume value".to_string());
                }
                let v = volume.clamp(0.0, 1.0);
                {
                    let mut st = self.state.write();
                    st.volume = v;
                    if v > 0.0 && st.muted {
                        st.muted = false;
                        self.audio.send(AudioCommand::SetMuted(false));
                    }
                }
                self.audio.send(AudioCommand::SetVolume(v));
                self.schedule_config_persist();
                self.broadcast();
            }
            DaemonCommand::AdjustVolume { delta } => {
                if !delta.is_finite() {
                    return Err("Invalid volume delta".to_string());
                }
                let cur = self.state.read().volume;
                let next = (cur + delta).clamp(0.0, 1.0);
                {
                    let mut st = self.state.write();
                    st.volume = next;
                    if next > 0.0 && st.muted {
                        st.muted = false;
                        self.audio.send(AudioCommand::SetMuted(false));
                    }
                }
                self.audio.send(AudioCommand::SetVolume(next));
                self.schedule_config_persist();
                self.broadcast();
            }
            DaemonCommand::ToggleMute => {
                let muted = {
                    let mut st = self.state.write();
                    st.muted = !st.muted;
                    st.muted
                };
                self.audio.send(AudioCommand::SetMuted(muted));
                self.schedule_config_persist();
                self.broadcast();
            }
            DaemonCommand::ToggleShuffle => {
                {
                    let mut st = self.state.write();
                    st.shuffle = !st.shuffle;
                    if let Some(cur_idx) = st.index {
                        if let Some(cur_track) = st.queue.get(cur_idx).cloned() {
                            if st.shuffle {
                                let mut rest: Vec<Track> = st
                                    .queue
                                    .iter()
                                    .enumerate()
                                    .filter(|(i, _)| *i != cur_idx)
                                    .map(|(_, t)| t.clone())
                                    .collect();
                                rest.shuffle(&mut rand::thread_rng());
                                rest.insert(0, cur_track);
                                st.queue = rest;
                                st.index = Some(0);
                            } else if !st.original_queue.is_empty() {
                                let pos = st
                                    .original_queue
                                    .iter()
                                    .position(|t| t.video_id == cur_track.video_id)
                                    .unwrap_or(0);
                                st.queue = st.original_queue.clone();
                                st.index = Some(pos);
                            }
                        }
                    }
                }
                self.invalidate_staged_next();
                self.schedule_playback_persist();
                self.broadcast();
            }
            DaemonCommand::CycleRepeat => {
                {
                    let mut st = self.state.write();
                    st.repeat = match st.repeat {
                        RepeatMode::Off => RepeatMode::All,
                        RepeatMode::All => RepeatMode::One,
                        RepeatMode::One => RepeatMode::Off,
                    };
                }
                self.invalidate_staged_next();
                self.schedule_playback_persist();
                self.broadcast();
            }
            DaemonCommand::SetRepeat { mode } => {
                self.state.write().repeat = mode;
                self.invalidate_staged_next();
                self.schedule_playback_persist();
                self.broadcast();
            }
            DaemonCommand::SetAutoplay { enabled } => {
                self.state.write().autoplay = enabled;
                self.schedule_config_persist();
                self.schedule_playback_persist();
                self.broadcast();
            }
            DaemonCommand::ToggleLike => {
                let target = {
                    let st = self.state.read();
                    st.index.and_then(|i| st.queue.get(i)).map(|t| {
                        let next = match t.like_status {
                            LikeStatus::Liked => LikeStatus::Indifferent,
                            _ => LikeStatus::Liked,
                        };
                        (t.video_id.clone(), next)
                    })
                };
                if let Some((vid, next)) = target {
                    self.apply_like_status(&vid, next).await?;
                }
            }
            DaemonCommand::SetLikeStatus { video_id, status } => {
                let should_skip = status == LikeStatus::Disliked && {
                    let st = self.state.read();
                    st.index
                        .and_then(|i| st.queue.get(i))
                        .is_some_and(|t| t.video_id == video_id)
                };
                self.apply_like_status(&video_id, status).await?;
                if should_skip {
                    self.skip_next().await;
                }
            }
            DaemonCommand::SetPlaybackSpeed { speed } => {
                if !speed.is_finite() {
                    return Err("Invalid playback speed".to_string());
                }
                let clamped = (speed.clamp(0.5, 2.0) * 20.0).round() / 20.0;
                self.state.write().playback_speed = clamped;
                self.audio.send(AudioCommand::SetPlaybackSpeed(clamped));
                self.schedule_config_persist();
                self.broadcast();
            }
            DaemonCommand::SetSleepTimer {
                minutes,
                end_of_track,
            } => {
                {
                    let mut st = self.state.write();
                    if end_of_track {
                        st.sleep_timer_end_of_track = true;
                        st.sleep_timer_ends_at = None;
                        st.queue_notice = Some("Sleep timer set for end of track".to_string());
                    } else if let Some(mins) = minutes.filter(|&m| m > 0) {
                        st.sleep_timer_end_of_track = false;
                        st.sleep_timer_ends_at =
                            Some(Utc::now().timestamp() + (mins as i64) * 60);
                        st.queue_notice = Some(format!("Sleep timer set for {mins} min"));
                    } else {
                        st.sleep_timer_end_of_track = false;
                        st.sleep_timer_ends_at = None;
                        st.queue_notice = Some("Sleep timer cancelled".to_string());
                    }
                }
                if end_of_track {
                    self.invalidate_staged_next();
                }
                self.broadcast();
            }
            DaemonCommand::ReloadConfig => {
                if let Ok(new_cfg) = AppConfig::load_or_default() {
                    let old_device = self.config.read().output_device.clone();
                    let loudness_db = self.state.read().loudness_db;
                    let gain = compute_loudness_gain(
                        loudness_db,
                        new_cfg.loudness_normalization,
                        new_cfg.target_loudness_lufs,
                    );
                    let speed = new_cfg.playback_speed.clamp(0.5, 2.0);
                    let crossfade = new_cfg.crossfade_secs.min(12);
                    self.audio.send(AudioCommand::SetEq(new_cfg.eq.clone()));
                    self.audio.send(AudioCommand::SetLoudnessGain(gain));
                    self.audio.send(AudioCommand::SetPlaybackSpeed(speed));
                    self.audio.send(AudioCommand::SetCrossfadeSecs(crossfade));
                    if old_device != new_cfg.output_device {
                        self.audio
                            .send(AudioCommand::SetOutputDevice(new_cfg.output_device.clone()));
                    }
                    {
                        let mut st = self.state.write();
                        st.autoplay = new_cfg.autoplay_radio;
                        st.playback_speed = speed;
                    }
                    *self.config.write() = new_cfg;
                    self.scrobbler_reload.notify_one();
                    self.broadcast();
                }
            }
            DaemonCommand::ReloadAuth => {
                if let Ok(client) = InnerTubeClient::from_vault() {
                    let authed = client.is_authenticated();
                    *self.innertube.write() = client;
                    if !authed {
                        // Signed out: stop playback and clear in-memory session so it isn't re-persisted
                        self.advance_generation();
                        self.loaded_generation.store(0, Ordering::Relaxed);
                        self.has_loaded_source.store(false, Ordering::Relaxed);
                        self.want_playing.store(false, Ordering::Relaxed);
                        self.audio.send(AudioCommand::Stop);
                        self.audio.seed_restored_position(0.0, 0.0);
                        {
                            let mut st = self.state.write();
                            st.queue.clear();
                            st.original_queue.clear();
                            st.index = None;
                            st.resolving = false;
                            st.prepared_next = None;
                            st.cancelled_prepared = None;
                            st.staging_for_gen = None;
                            st.stage_token = st.stage_token.wrapping_add(1);
                            st.pending_resume = None;
                            st.current_artwork_bytes = None;
                        }
                        self.schedule_playback_persist();
                        self.broadcast();
                    }
                    info!("Daemon reloaded Google auth session from DPAPI vault");
                }
            }
            DaemonCommand::ReloadScrobblers => {
                self.scrobbler_reload.notify_one();
            }
            DaemonCommand::PrewarmTracks { video_ids } => {
                if self.config.read().gapless_playback {
                    let client = self.innertube.read().clone();
                    let cfg = self.config.read().clone();
                    if let Some(vid) = video_ids.into_iter().find(|v| is_valid_video_id(v)) {
                        tokio::spawn(async move {
                            StreamResolver::prewarm(vid, client, cfg).await;
                        });
                    }
                }
            }
            DaemonCommand::ClearAudioCache => {
                let active_vid = {
                    let st = self.state.read();
                    st.index
                        .and_then(|i| st.queue.get(i))
                        .map(|t| t.video_id.clone())
                };
                let _ = tokio::task::spawn_blocking(move || {
                    let dir = audio_cache_dir();
                    if let Ok(entries) = std::fs::read_dir(&dir) {
                        for entry in entries.flatten() {
                            let path = entry.path();
                            let is_active = active_vid.as_deref().is_some_and(|vid| {
                                path.file_name()
                                    .and_then(|n| n.to_str())
                                    .is_some_and(|n| n.starts_with(vid))
                            });
                            if !is_active {
                                let _ = std::fs::remove_file(&path);
                            }
                        }
                    }
                })
                .await;
            }
            DaemonCommand::ShowWindow => {
                launch_ui_window();
            }
            DaemonCommand::Shutdown => {
                // Save current track, position, and queue before Stop zeroes position_ms
                if self.config.read().resume_last_session {
                    let snapshot = self.build_saved_session_state();
                    let _ = tokio::task::spawn_blocking(move || {
                        if let Ok(db) = AppDb::open() {
                            match snapshot {
                                Some(s) => {
                                    let _ = db.save_session_state(&s);
                                }
                                None => {
                                    let _ = db.clear_session_state();
                                }
                            }
                        }
                    })
                    .await;
                }
                self.has_loaded_source.store(false, Ordering::Relaxed);
                self.want_playing.store(false, Ordering::Relaxed);
                self.audio.send(AudioCommand::Stop);
                let _ = self.shutdown_tx.send(());
            }
        }
        Ok(())
    }

    async fn skip_next(self: &Arc<Self>) {
        let (next_idx, autoplay, cur_gen) = {
            let st = self.state.read();
            let next = match st.index {
                Some(i) if i + 1 < st.queue.len() => Some(i + 1),
                Some(_) if st.repeat == RepeatMode::All && !st.queue.is_empty() => Some(0),
                _ => None,
            };
            (next, st.autoplay, self.generation.load(Ordering::Relaxed))
        };
        if let Some(idx) = next_idx {
            self.play_index(idx).await;
        } else if autoplay {
            self.append_radio_and_play_next(cur_gen).await;
        }
    }

    async fn apply_like_status(&self, video_id: &str, status: LikeStatus) -> Result<(), String> {
        let client = self.innertube.read().clone();
        match client.set_like_status(video_id, status.clone()).await {
            Ok(()) => {
                {
                    let mut st = self.state.write();
                    for t in &mut st.queue {
                        if t.video_id == video_id {
                            t.like_status = status.clone();
                        }
                    }
                    for t in &mut st.original_queue {
                        if t.video_id == video_id {
                            t.like_status = status.clone();
                        }
                    }
                }
                self.broadcast();
                Ok(())
            }
            Err(e) => {
                let msg = e.to_string();
                self.set_error(msg.clone());
                self.broadcast();
                Err(msg)
            }
        }
    }

    async fn play_index(self: &Arc<Self>, index: usize) -> u64 {
        let (track, gen, resume_secs, resume_dur) = {
            let mut st = self.state.write();
            if index >= st.queue.len() {
                return self.generation.load(Ordering::Relaxed);
            }
            let track = st.queue[index].clone();
            // Only apply saved resume position when playing the exact restored paused track
            let resume = st.pending_resume.take().and_then(|(vid, pos)| {
                (vid == track.video_id && !self.has_loaded_source.load(Ordering::Relaxed))
                    .then_some(pos)
            });
            // Bump generation under the state write lock so index and generation always match
            let gen = self.advance_generation();
            st.index = Some(index);
            st.resolving = true;
            st.last_error = None;
            st.queue_notice = None;
            st.prepared_next = None;
            st.cancelled_prepared = None;
            st.staging_for_gen = None;
            st.stage_token = st.stage_token.wrapping_add(1);
            let dur = {
                let d = self.audio.duration_secs();
                if d > 0.5 && resume.is_some() {
                    d
                } else {
                    track.duration_secs.unwrap_or(0) as f64
                }
            };
            (track, gen, resume, dur)
        };

        self.loaded_generation.store(0, Ordering::Relaxed);
        self.has_loaded_source.store(false, Ordering::Relaxed);
        self.want_playing.store(true, Ordering::Relaxed);
        self.audio.send(AudioCommand::Stop);
        // Always reset duration_ms to the incoming track so UI/lyrics never see the previous song's duration
        self.audio
            .seed_restored_position(resume_secs.unwrap_or(0.0), resume_dur);
        self.schedule_playback_persist();
        self.broadcast();

        let me = self.clone();
        tokio::spawn(async move {
            let client = me.innertube.read().clone();
            let cfg = me.config.read().clone();

            let resolved = StreamResolver::resolve_instant(&track.video_id, &client, &cfg).await;

            if me.generation.load(Ordering::Relaxed) != gen {
                return;
            }

            let start_playing = me.want_playing.load(Ordering::Relaxed);

            match resolved {
                Ok(ResolvedAudio::Direct(stream)) => {
                    let gain = compute_loudness_gain(
                        stream.loudness_db,
                        cfg.loudness_normalization,
                        cfg.target_loudness_lufs,
                    );
                    let effective_seek = {
                        let mut st = me.state.write();
                        if me.generation.load(Ordering::Relaxed) != gen {
                            return;
                        }
                        st.resolving = false;
                        st.codec_label = Some(stream.codec.clone());
                        st.bitrate_kbps = Some((stream.bitrate / 1000) as u32);
                        st.resolver_label = Some(stream.resolver.clone());
                        st.loudness_db = stream.loudness_db;
                        st.last_error = None;
                        st.pending_resume
                            .take()
                            .and_then(|(vid, pos)| (vid == track.video_id).then_some(pos))
                            .or(resume_secs)
                    };
                    me.loaded_generation.store(gen, Ordering::Relaxed);
                    me.has_loaded_source.store(true, Ordering::Relaxed);
                    me.audio.send(AudioCommand::LoadAndPlay {
                        stream_url: stream.url,
                        mime_type: stream.mime_type,
                        user_agent: stream.user_agent,
                        loudness_gain: gain,
                        duration_hint: stream
                            .duration_secs
                            .or_else(|| track.duration_secs.map(|d| d as f64)),
                        initial_seek_secs: effective_seek,
                        generation: gen,
                        start_playing,
                    });
                    me.broadcast();

                    // Record local play history off the critical audio-start path
                    let track_hist = track.clone();
                    tokio::task::spawn_blocking(move || {
                        if let Ok(db) = AppDb::open() {
                            let _ = db.record_local_play(&track_hist);
                        }
                    });
                }
                Ok(ResolvedAudio::Hybrid {
                    head_bytes,
                    total_len,
                    ready,
                    info,
                }) => {
                    let gain = compute_loudness_gain(
                        info.loudness_db,
                        cfg.loudness_normalization,
                        cfg.target_loudness_lufs,
                    );
                    let effective_seek = {
                        let mut st = me.state.write();
                        if me.generation.load(Ordering::Relaxed) != gen {
                            return;
                        }
                        st.resolving = false;
                        st.codec_label = Some(info.codec.clone());
                        st.bitrate_kbps = Some((info.bitrate / 1000) as u32);
                        st.resolver_label = Some(info.resolver.clone());
                        st.loudness_db = info.loudness_db;
                        st.last_error = None;
                        st.pending_resume
                            .take()
                            .and_then(|(vid, pos)| (vid == track.video_id).then_some(pos))
                            .or(resume_secs)
                    };
                    me.loaded_generation.store(gen, Ordering::Relaxed);
                    me.has_loaded_source.store(true, Ordering::Relaxed);
                    me.audio.send(AudioCommand::LoadAndPlayHybrid {
                        head_bytes,
                        total_len,
                        ready,
                        mime_type: info.mime_type,
                        loudness_gain: gain,
                        duration_hint: info
                            .duration_secs
                            .or_else(|| track.duration_secs.map(|d| d as f64)),
                        initial_seek_secs: effective_seek,
                        generation: gen,
                        start_playing,
                    });
                    me.broadcast();

                    let track_hist = track.clone();
                    tokio::task::spawn_blocking(move || {
                        if let Ok(db) = AppDb::open() {
                            let _ = db.record_local_play(&track_hist);
                        }
                    });
                }
                Err(e) => {
                    warn!("Failed to resolve stream: {e}");
                    {
                        let mut st = me.state.write();
                        if me.generation.load(Ordering::Relaxed) != gen {
                            return;
                        }
                        st.resolving = false;
                        st.last_error = Some(e.to_string());
                        st.error_seq = st.error_seq.saturating_add(1);
                    }
                    me.has_loaded_source.store(false, Ordering::Relaxed);
                    me.want_playing.store(false, Ordering::Relaxed);
                    me.audio.send(AudioCommand::Stop);
                    me.broadcast();
                }
            }
        });

        gen
    }

    fn schedule_config_persist(&self) {
        self.config_save_notify.notify_one();
    }
}

pub fn launch_ui_window() {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let p = dir.join(if cfg!(windows) {
                "ytmusic-ui.exe"
            } else {
                "ytmusic-ui"
            });
            if p.exists() {
                let _ = std::process::Command::new(p).spawn();
            }
        }
    }
}
