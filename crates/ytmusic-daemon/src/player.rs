use crate::audio::{compute_loudness_gain, AudioCommand, AudioEngineHandle, AudioEvent};
use crate::resolver::{ResolvedAudio, StreamResolver};
use chrono::Utc;
use parking_lot::RwLock;
use rand::seq::SliceRandom;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tokio::sync::{broadcast, mpsc, Notify};
use tracing::{info, warn};
use ytmusic_core::config::AppConfig;
use ytmusic_core::db::AppDb;
use ytmusic_core::innertube::InnerTubeClient;
use ytmusic_core::ipc::DaemonCommand;
use ytmusic_core::models::{
    LikeStatus, PlaybackProgress, PlayerSnapshot, RepeatMode, SavedSessionState, Track,
};
use ytmusic_core::secrets::load_auth_session;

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
    pending_resume_position: Option<f64>,
    prepared_next: Option<PreparedNext>,
    staging_for_gen: Option<u64>,
    codec_label: Option<String>,
    bitrate_kbps: Option<u32>,
    resolver_label: Option<String>,
    loudness_db: Option<f32>,
    last_error: Option<String>,
    queue_notice: Option<String>,
    resolving: bool,
    revision: u64,
    current_artwork_bytes: Option<(String, Vec<u8>, String)>, // (video_id, bytes, content_type)
}

pub struct PlayerController {
    state: RwLock<QueueState>,
    config: RwLock<AppConfig>,
    innertube: RwLock<InnerTubeClient>,
    audio: AudioEngineHandle,
    generation: AtomicU64,
    next_gen_seq: AtomicU64,
    last_session_save: AtomicU64,
    last_progress_emit: AtomicU64,
    updates_tx: broadcast::Sender<PlayerSnapshot>,
    progress_tx: broadcast::Sender<PlaybackProgress>,
    shutdown_tx: mpsc::UnboundedSender<()>,
    scrobbler_reload: Arc<Notify>,
}

impl PlayerController {
    pub fn new(
        config: AppConfig,
        shutdown_tx: mpsc::UnboundedSender<()>,
        scrobbler_reload: Arc<Notify>,
    ) -> (Arc<Self>, mpsc::UnboundedReceiver<AudioEvent>) {
        let auth = load_auth_session().ok().flatten();
        let innertube = InnerTubeClient::new(auth).expect("failed to init InnerTubeClient");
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

        let restored = if config.resume_last_session {
            AppDb::open()
                .ok()
                .and_then(|db| db.load_session_state())
                .filter(|s| !s.queue.is_empty())
        } else {
            None
        };

        let (updates_tx, _) = broadcast::channel(64);
        let (progress_tx, _) = broadcast::channel(16);
        let mut initial_state = QueueState {
            queue: Vec::new(),
            original_queue: Vec::new(),
            index: None,
            shuffle: false,
            repeat: RepeatMode::Off,
            autoplay: config.autoplay_radio,
            volume: config.volume,
            muted: config.muted,
            playback_speed: initial_speed,
            sleep_timer_ends_at: None,
            sleep_timer_end_of_track: false,
            pending_resume_position: None,
            prepared_next: None,
            staging_for_gen: None,
            codec_label: None,
            bitrate_kbps: None,
            resolver_label: None,
            loudness_db: None,
            last_error: None,
            queue_notice: None,
            resolving: false,
            revision: 1,
            current_artwork_bytes: None,
        };

        if let Some(saved) = restored {
            let valid_idx = saved.index.filter(|&i| i < saved.queue.len());
            if let Some(idx) = valid_idx {
                let dur = saved.queue[idx].duration_secs.unwrap_or(0) as f64;
                let pos = saved.position_secs.max(0.0).min(dur.max(saved.position_secs));
                audio.set_restored_position(pos, dur);
                initial_state.pending_resume_position = Some(pos);
            }
            initial_state.queue = saved.queue;
            initial_state.original_queue = if saved.original_queue.is_empty() {
                initial_state.queue.clone()
            } else {
                saved.original_queue
            };
            initial_state.index = valid_idx;
            initial_state.shuffle = saved.shuffle;
            initial_state.repeat = saved.repeat;
            initial_state.autoplay = saved.autoplay;
            info!(
                "Restored last session paused ({} tracks, index {:?})",
                initial_state.queue.len(),
                initial_state.index
            );
        }

        let controller = Arc::new(Self {
            state: RwLock::new(initial_state),
            config: RwLock::new(config),
            innertube: RwLock::new(innertube),
            audio,
            generation: AtomicU64::new(0),
            next_gen_seq: AtomicU64::new(1_000_000),
            last_session_save: AtomicU64::new(0),
            last_progress_emit: AtomicU64::new(0),
            updates_tx,
            progress_tx,
            shutdown_tx,
            scrobbler_reload,
        });
        (controller, audio_ev_rx)
    }

    pub fn subscribe(&self) -> broadcast::Receiver<PlayerSnapshot> {
        self.updates_tx.subscribe()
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

    pub fn persist_session_state(&self) {
        if !self.config.read().resume_last_session {
            return;
        }
        let saved = {
            let st = self.state.read();
            if st.queue.is_empty() {
                None
            } else {
                Some(SavedSessionState {
                    queue: st.queue.clone(),
                    original_queue: st.original_queue.clone(),
                    index: st.index,
                    position_secs: st
                        .pending_resume_position
                        .unwrap_or_else(|| self.audio.position_secs()),
                    shuffle: st.shuffle,
                    repeat: st.repeat.clone(),
                    autoplay: st.autoplay,
                })
            }
        };
        if let Ok(db) = AppDb::open() {
            match saved {
                Some(s) => {
                    let _ = db.save_session_state(&s);
                }
                None => {
                    let _ = db.clear_session_state();
                }
            }
        }
        self.last_session_save
            .store(Utc::now().timestamp() as u64, Ordering::Relaxed);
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
            self.audio.send(AudioCommand::Pause);
            {
                let mut st = self.state.write();
                st.sleep_timer_ends_at = None;
                st.sleep_timer_end_of_track = false;
                st.queue_notice = Some("Sleep timer paused playback".to_string());
            }
            self.persist_session_state();
            self.broadcast();
            return;
        }

        let is_playing = self.audio.is_playing();
        if !is_playing {
            return;
        }

        // Emit lightweight ~75-byte progress heartbeat every 2s for drift correction
        // instead of broadcasting the entire queue snapshot 4x/sec.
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
        let now = Utc::now().timestamp() as u64;
        let last = self.last_session_save.load(Ordering::Relaxed);
        if now.saturating_sub(last) >= 10 {
            self.persist_session_state();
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
            if st.staging_for_gen == Some(active_gen) || st.prepared_next.is_some() {
                return;
            }
            let Some(next_idx) = Self::resolve_next_index(&st) else {
                return;
            };
            let Some(track) = st.queue.get(next_idx).cloned() else {
                return;
            };
            st.staging_for_gen = Some(active_gen);
            (next_idx, track)
        };

        let (next_idx, track) = target;
        let unique_next_gen = self.next_gen_seq.fetch_add(1, Ordering::Relaxed);

        let me = self.clone();
        tokio::spawn(async move {
            let client = me.innertube.read().clone();
            let cfg = me.config.read().clone();
            let resolved = StreamResolver::resolve_instant(&track.video_id, &client, &cfg).await;

            // Abort if active track changed or sleep timer end-of-track was armed while resolving
            if me.generation.load(Ordering::Relaxed) != active_gen {
                return;
            }
            if me.state.read().sleep_timer_end_of_track {
                return;
            }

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
                    me.state.write().prepared_next = Some(prep);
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
                    full_path,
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
                    me.state.write().prepared_next = Some(prep);
                    me.audio.send(AudioCommand::PrepareNextHybrid {
                        head_bytes,
                        total_len,
                        full_path,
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

        let resp = reqwest::get(&current.1).await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let ct = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("image/jpeg")
            .to_string();
        let bytes = resp.bytes().await.ok()?.to_vec();
        {
            let mut st = self.state.write();
            st.current_artwork_bytes = Some((current.0, bytes.clone(), ct.clone()));
        }
        Some((bytes, ct))
    }

    pub async fn handle_audio_event(self: &Arc<Self>, ev: AudioEvent) {
        match ev {
            AudioEvent::Started {
                generation,
                duration_secs,
            } => {
                if generation == self.generation.load(Ordering::Relaxed) {
                    info!("Playback started (gen {generation}, dur {duration_secs:.1}s)");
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
                    let Some(prep) = st.prepared_next.take() else {
                        return;
                    };
                    if prep.generation != generation {
                        return;
                    }
                    self.generation.store(generation, Ordering::Relaxed);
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
                    if let Ok(db) = AppDb::open() {
                        let _ = db.record_local_play(&track);
                    }
                }
                self.persist_session_state();
                self.broadcast();
                self.schedule_post_start_tasks();
            }
            AudioEvent::TrackEnded { generation } => {
                if generation == self.generation.load(Ordering::Relaxed) {
                    self.advance_on_track_end().await;
                }
            }
            AudioEvent::Error {
                generation,
                message,
            } => {
                if generation == self.generation.load(Ordering::Relaxed) {
                    warn!("Audio engine error: {message}");
                    {
                        let mut st = self.state.write();
                        st.last_error = Some(message);
                    }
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
        // Single-track delayed prefetch when gapless or crossfade is active
        let cfg = self.config.read();
        if cfg.gapless_playback || cfg.crossfade_secs > 0 {
            let me = self.clone();
            tokio::spawn(async move {
                me.prefetch_next_track().await;
            });
        }
    }

    async fn advance_on_track_end(self: &Arc<Self>) {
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
            self.audio.send(AudioCommand::Pause);
            self.persist_session_state();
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
                    self.append_radio_and_play_next().await;
                } else {
                    self.audio.send(AudioCommand::Stop);
                    self.broadcast();
                }
            }
        }
    }

    async fn extend_queue_with_radio(self: &Arc<Self>) {
        let seed_vid = {
            let st = self.state.read();
            st.queue.last().map(|t| t.video_id.clone())
        };
        let Some(vid) = seed_vid else {
            return;
        };
        let client = self.innertube.read().clone();
        if let Ok(up_next) = client.get_up_next(&vid, None).await {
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
                self.persist_session_state();
                self.broadcast();
                if self.config.read().gapless_playback {
                    self.prefetch_next_track().await;
                }
            }
        }
    }

    async fn append_radio_and_play_next(self: &Arc<Self>) {
        let last_vid = {
            let st = self.state.read();
            st.index
                .and_then(|i| st.queue.get(i))
                .map(|t| t.video_id.clone())
        };
        let Some(vid) = last_vid else {
            return;
        };
        let client = self.innertube.read().clone();
        if let Ok(up_next) = client.get_up_next(&vid, None).await {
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
        self.audio.send(AudioCommand::Stop);
        self.broadcast();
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
        st.prepared_next = None;
        st.staging_for_gen = None;
        drop(st);
        self.audio.send(AudioCommand::CancelNext);
    }

    pub async fn execute(self: &Arc<Self>, cmd: DaemonCommand) {
        match cmd {
            DaemonCommand::PlayTrack {
                track,
                context_tracks,
                start_index,
            } => {
                let target_idx = {
                    let mut st = self.state.write();
                    st.last_error = None;
                    st.pending_resume_position = None;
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
                self.play_index(target_idx).await;
                // If playing a single track with autoplay on, populate Up Next radio in background
                if self.state.read().queue.len() == 1 && self.state.read().autoplay {
                    let me = self.clone();
                    let vid = track.video_id.clone();
                    let pid = track.playlist_id.clone();
                    tokio::spawn(async move {
                        let client = me.innertube.read().clone();
                        if let Ok(up) = client.get_up_next(&vid, pid.as_deref()).await {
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
                                me.persist_session_state();
                                me.broadcast();
                            }
                        }
                    });
                }
            }
            DaemonCommand::PlayQueueIndex { index } => {
                let len = self.state.read().queue.len();
                if index < len {
                    self.state.write().pending_resume_position = None;
                    self.play_index(index).await;
                }
            }
            DaemonCommand::PlayPlaylist {
                playlist_id,
                shuffle,
            } => {
                {
                    let mut st = self.state.write();
                    st.resolving = true;
                    st.last_error = None;
                    st.pending_resume_position = None;
                }
                self.broadcast();
                let me = self.clone();
                tokio::spawn(async move {
                    let client = me.innertube.read().clone();
                    let tracks_res = match client.get_playlist(&playlist_id).await {
                        Ok(detail) if !detail.tracks.is_empty() => Ok(detail.tracks),
                        _ => client
                            .get_up_next("", Some(&playlist_id))
                            .await
                            .map(|up| up.tracks),
                    };
                    match tracks_res {
                        Ok(tracks) if !tracks.is_empty() => {
                            {
                                let mut st = me.state.write();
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
                        }
                        Ok(_) => {
                            let mut st = me.state.write();
                            st.resolving = false;
                            st.last_error = Some("Playlist is empty".to_string());
                            drop(st);
                            me.broadcast();
                        }
                        Err(e) => {
                            let mut st = me.state.write();
                            st.resolving = false;
                            st.last_error = Some(format!("Failed loading playlist: {e}"));
                            drop(st);
                            me.broadcast();
                        }
                    }
                });
            }
            DaemonCommand::AddToQueue { track, play_next } => {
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
                self.persist_session_state();
                self.broadcast();
            }
            DaemonCommand::RemoveFromQueue { index } => {
                let mut should_play_new = None;
                {
                    let mut st = self.state.write();
                    if index < st.queue.len() {
                        st.queue.remove(index);
                        if let Some(cur) = st.index {
                            if index < cur {
                                st.index = Some(cur - 1);
                            } else if index == cur {
                                if st.queue.is_empty() {
                                    st.index = None;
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
                    self.persist_session_state();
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
                self.persist_session_state();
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
                    }
                }
                self.invalidate_staged_next();
                self.persist_session_state();
                self.broadcast();
            }
            DaemonCommand::TogglePlay => {
                if self.audio.is_playing() {
                    self.audio.send(AudioCommand::Pause);
                    self.persist_session_state();
                    self.broadcast();
                } else {
                    let resume = {
                        let mut st = self.state.write();
                        match (st.index, st.pending_resume_position.take()) {
                            (Some(idx), Some(pos)) => Some((idx, pos)),
                            _ => None,
                        }
                    };
                    if let Some((idx, pos)) = resume {
                        self.play_index_at(idx, Some(pos)).await;
                    } else if self.state.read().index.is_some() {
                        self.audio.send(AudioCommand::Play);
                        self.broadcast();
                    }
                }
            }
            DaemonCommand::Play => {
                let resume = {
                    let mut st = self.state.write();
                    match (st.index, st.pending_resume_position.take()) {
                        (Some(idx), Some(pos)) => Some((idx, pos)),
                        _ => None,
                    }
                };
                if let Some((idx, pos)) = resume {
                    self.play_index_at(idx, Some(pos)).await;
                } else if self.state.read().index.is_some() {
                    self.audio.send(AudioCommand::Play);
                    self.broadcast();
                }
            }
            DaemonCommand::Pause => {
                self.audio.send(AudioCommand::Pause);
                self.persist_session_state();
                self.broadcast();
            }
            DaemonCommand::Next => {
                self.state.write().pending_resume_position = None;
                self.skip_next().await;
            }
            DaemonCommand::Previous => {
                self.state.write().pending_resume_position = None;
                if self.audio.position_secs() > 3.5 {
                    self.audio.send(AudioCommand::Seek(0.0));
                    self.broadcast();
                    return;
                }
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
                let was_pending_resume = {
                    let mut st = self.state.write();
                    if st.pending_resume_position.is_some() {
                        st.pending_resume_position = Some(position_secs.max(0.0));
                        let dur = self.audio.duration_secs();
                        self.audio
                            .set_restored_position(position_secs.max(0.0), dur);
                        true
                    } else {
                        st.prepared_next = None;
                        st.staging_for_gen = None;
                        false
                    }
                };
                if !was_pending_resume {
                    self.audio.send(AudioCommand::Seek(position_secs));
                }
                self.persist_session_state();
                self.broadcast();
            }
            DaemonCommand::SetVolume { volume } => {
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
                self.persist_volume_state();
                self.broadcast();
            }
            DaemonCommand::AdjustVolume { delta } => {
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
                self.persist_volume_state();
                self.broadcast();
            }
            DaemonCommand::ToggleMute => {
                let muted = {
                    let mut st = self.state.write();
                    st.muted = !st.muted;
                    st.muted
                };
                self.audio.send(AudioCommand::SetMuted(muted));
                self.persist_volume_state();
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
                self.persist_session_state();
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
                self.persist_session_state();
                self.broadcast();
            }
            DaemonCommand::SetRepeat { mode } => {
                self.state.write().repeat = mode;
                self.invalidate_staged_next();
                self.persist_session_state();
                self.broadcast();
            }
            DaemonCommand::SetAutoplay { enabled } => {
                self.state.write().autoplay = enabled;
                self.persist_session_state();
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
                    self.apply_like_status(&vid, next);
                }
            }
            DaemonCommand::SetLikeStatus { video_id, status } => {
                let should_skip = status == LikeStatus::Disliked
                    && {
                        let st = self.state.read();
                        st.index
                            .and_then(|i| st.queue.get(i))
                            .is_some_and(|t| t.video_id == video_id)
                    };
                self.apply_like_status(&video_id, status);
                if should_skip {
                    self.skip_next().await;
                }
            }
            DaemonCommand::SetPlaybackSpeed { speed } => {
                let clamped = (speed.clamp(0.5, 2.0) * 20.0).round() / 20.0;
                self.state.write().playback_speed = clamped;
                self.audio.send(AudioCommand::SetPlaybackSpeed(clamped));
                {
                    let mut cfg = self.config.write();
                    cfg.playback_speed = clamped;
                    let _ = cfg.save();
                }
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
                let auth = load_auth_session().ok().flatten();
                if let Ok(client) = InnerTubeClient::new(auth) {
                    *self.innertube.write() = client;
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
                    if let Some(vid) = video_ids.into_iter().next() {
                        tokio::spawn(async move {
                            StreamResolver::prewarm(vid, client, cfg).await;
                        });
                    }
                }
            }
            DaemonCommand::ShowWindow => {
                launch_ui_window();
            }
            DaemonCommand::Shutdown => {
                self.persist_session_state();
                self.audio.send(AudioCommand::Stop);
                let _ = self.shutdown_tx.send(());
            }
        }
    }

    async fn skip_next(self: &Arc<Self>) {
        let (next_idx, autoplay) = {
            let st = self.state.read();
            let next = match st.index {
                Some(i) if i + 1 < st.queue.len() => Some(i + 1),
                Some(_) if st.repeat == RepeatMode::All && !st.queue.is_empty() => Some(0),
                _ => None,
            };
            (next, st.autoplay)
        };
        if let Some(idx) = next_idx {
            self.play_index(idx).await;
        } else if autoplay {
            self.append_radio_and_play_next().await;
        }
    }

    /// Optimistic Like/Dislike: updates queue & broadcasts immediately (<1ms) so both the UI
    /// and Stream Deck react instantaneously, then syncs with YouTube Music in the background
    /// and rolls back cleanly if the remote request fails.
    fn apply_like_status(self: &Arc<Self>, video_id: &str, status: LikeStatus) {
        let previous = {
            let mut st = self.state.write();
            let prev = st
                .queue
                .iter()
                .find(|t| t.video_id == video_id)
                .or_else(|| st.original_queue.iter().find(|t| t.video_id == video_id))
                .map(|t| t.like_status.clone())
                .unwrap_or(LikeStatus::Indifferent);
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
            prev
        };
        self.broadcast();

        let me = self.clone();
        let vid = video_id.to_string();
        let target_status = status.clone();
        tokio::spawn(async move {
            let client = me.innertube.read().clone();
            if let Err(e) = client.set_like_status(&vid, target_status.clone()).await {
                {
                    let mut st = me.state.write();
                    for t in &mut st.queue {
                        if t.video_id == vid && t.like_status == target_status {
                            t.like_status = previous.clone();
                        }
                    }
                    for t in &mut st.original_queue {
                        if t.video_id == vid && t.like_status == target_status {
                            t.like_status = previous.clone();
                        }
                    }
                    st.last_error = Some(e.to_string());
                }
                me.broadcast();
            }
        });
    }

    async fn play_index(self: &Arc<Self>, index: usize) {
        self.play_index_at(index, None).await;
    }

    async fn play_index_at(self: &Arc<Self>, index: usize, initial_seek_secs: Option<f64>) {
        let track = {
            let mut st = self.state.write();
            if index >= st.queue.len() {
                return;
            }
            st.index = Some(index);
            st.resolving = true;
            st.last_error = None;
            st.queue_notice = None;
            st.pending_resume_position = None;
            st.prepared_next = None;
            st.staging_for_gen = None;
            st.queue[index].clone()
        };

        let gen = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        // Stop previous track audio immediately so UI feels snappy
        self.audio.send(AudioCommand::Stop);
        self.persist_session_state();
        self.broadcast();

        // Delayed 1-track prefetch (respects rate limits while keeping next skips fast)
        let want_prefetch = {
            let cfg = self.config.read();
            cfg.gapless_playback || cfg.crossfade_secs > 0
        };
        if want_prefetch {
            let me_pre = self.clone();
            tokio::spawn(async move {
                me_pre.prefetch_next_track().await;
            });
        }

        let me = self.clone();
        tokio::spawn(async move {
            let client = me.innertube.read().clone();
            let cfg = me.config.read().clone();

            let resolved = StreamResolver::resolve_instant(&track.video_id, &client, &cfg).await;

            // Abort if user skipped to another track while resolving
            if me.generation.load(Ordering::Relaxed) != gen {
                return;
            }

            match resolved {
                Ok(ResolvedAudio::Direct(stream)) => {
                    let gain = compute_loudness_gain(
                        stream.loudness_db,
                        cfg.loudness_normalization,
                        cfg.target_loudness_lufs,
                    );
                    {
                        let mut st = me.state.write();
                        st.resolving = false;
                        st.codec_label = Some(stream.codec.clone());
                        st.bitrate_kbps = Some((stream.bitrate / 1000) as u32);
                        st.resolver_label = Some(stream.resolver.clone());
                        st.loudness_db = stream.loudness_db;
                        st.last_error = None;
                    }
                    if let Ok(db) = AppDb::open() {
                        let _ = db.record_local_play(&track);
                    }
                    me.audio.send(AudioCommand::LoadAndPlay {
                        stream_url: stream.url,
                        mime_type: stream.mime_type,
                        user_agent: stream.user_agent,
                        loudness_gain: gain,
                        duration_hint: stream
                            .duration_secs
                            .or_else(|| track.duration_secs.map(|d| d as f64)),
                        initial_seek_secs,
                        generation: gen,
                    });
                    me.broadcast();
                }
                Ok(ResolvedAudio::Hybrid {
                    head_bytes,
                    total_len,
                    full_path,
                    ready,
                    info,
                }) => {
                    let gain = compute_loudness_gain(
                        info.loudness_db,
                        cfg.loudness_normalization,
                        cfg.target_loudness_lufs,
                    );
                    {
                        let mut st = me.state.write();
                        st.resolving = false;
                        st.codec_label = Some(info.codec.clone());
                        st.bitrate_kbps = Some((info.bitrate / 1000) as u32);
                        st.resolver_label = Some(info.resolver.clone());
                        st.loudness_db = info.loudness_db;
                        st.last_error = None;
                    }
                    if let Ok(db) = AppDb::open() {
                        let _ = db.record_local_play(&track);
                    }
                    me.audio.send(AudioCommand::LoadAndPlayHybrid {
                        head_bytes,
                        total_len,
                        full_path,
                        ready,
                        mime_type: info.mime_type,
                        loudness_gain: gain,
                        duration_hint: info
                            .duration_secs
                            .or_else(|| track.duration_secs.map(|d| d as f64)),
                        initial_seek_secs,
                        generation: gen,
                    });
                    me.broadcast();
                }
                Err(e) => {
                    warn!("Failed to resolve stream for {}: {e}", track.video_id);
                    {
                        let mut st = me.state.write();
                        st.resolving = false;
                        st.last_error = Some(e.to_string());
                    }
                    me.audio.send(AudioCommand::Stop);
                    me.broadcast();
                }
            }
        });
    }

    fn persist_volume_state(&self) {
        let (vol, muted) = {
            let st = self.state.read();
            (st.volume, st.muted)
        };
        let mut cfg = self.config.write();
        cfg.volume = vol;
        cfg.muted = muted;
        let _ = cfg.save();
    }
}

pub fn launch_ui_window() {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let p = dir.join("ytmusic-ui.exe");
            if p.exists() {
                let _ = std::process::Command::new(p).spawn();
            }
        }
    }
}
