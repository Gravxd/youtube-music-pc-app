use anyhow::{anyhow, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use crossbeam_channel::{bounded, Receiver, Sender};
use parking_lot::{Condvar, Mutex};
use std::collections::VecDeque;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, SeekMode, SeekTo};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;
use tracing::{error, info, warn};
use ytmusic_core::models::EqSettings;

const EQ_FREQS: [f32; 10] = [
    31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];

const DEFAULT_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

fn shared_blocking_http() -> &'static reqwest::blocking::Client {
    static CLIENT: OnceLock<reqwest::blocking::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(20))
            .pool_max_idle_per_host(4)
            .build()
            .expect("failed to build blocking audio http client")
    })
}

/// Soft knee limiter: linear up to ±0.92, then smooth tanh compression to ±1.0 so EQ+loudness boosts never harsh-clip.
#[inline]
pub fn soft_limit(x: f32) -> f32 {
    if !x.is_finite() {
        return 0.0;
    }
    const KNEE: f32 = 0.92;
    const HEADROOM: f32 = 1.0 - KNEE;
    let ax = x.abs();
    if ax <= KNEE {
        x
    } else {
        let compressed = KNEE + HEADROOM * ((ax - KNEE) / HEADROOM).tanh();
        x.signum() * compressed.min(1.0)
    }
}

#[derive(Clone, Copy)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1_l: f32,
    z2_l: f32,
    z1_r: f32,
    z2_r: f32,
}

impl Biquad {
    fn identity() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            z1_l: 0.0,
            z2_l: 0.0,
            z1_r: 0.0,
            z2_r: 0.0,
        }
    }

    fn reset(&mut self) {
        self.z1_l = 0.0;
        self.z2_l = 0.0;
        self.z1_r = 0.0;
        self.z2_r = 0.0;
    }

    fn set_peaking(&mut self, sample_rate: f32, freq: f32, q: f32, gain_db: f32) {
        if gain_db.abs() < 0.05 || freq >= sample_rate * 0.48 {
            self.b0 = 1.0;
            self.b1 = 0.0;
            self.b2 = 0.0;
            self.a1 = 0.0;
            self.a2 = 0.0;
            return;
        }
        let a = 10f32.powf(gain_db / 40.0);
        let w0 = 2.0 * std::f32::consts::PI * freq / sample_rate;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q);

        let b0 = 1.0 + alpha * a;
        let b1 = -2.0 * cos_w0;
        let b2 = 1.0 - alpha * a;
        let a0 = 1.0 + alpha / a;
        let a1 = -2.0 * cos_w0;
        let a2 = 1.0 - alpha / a;

        self.b0 = b0 / a0;
        self.b1 = b1 / a0;
        self.b2 = b2 / a0;
        self.a1 = a1 / a0;
        self.a2 = a2 / a0;
    }

    #[inline]
    fn process_stereo(&mut self, l: f32, r: f32) -> (f32, f32) {
        let out_l = self.b0 * l + self.z1_l;
        self.z1_l = self.b1 * l - self.a1 * out_l + self.z2_l;
        self.z2_l = self.b2 * l - self.a2 * out_l;

        let out_r = self.b0 * r + self.z1_r;
        self.z1_r = self.b1 * r - self.a1 * out_r + self.z2_r;
        self.z2_r = self.b2 * r - self.a2 * out_r;
        (out_l, out_r)
    }
}

struct DspState {
    volume: f32,
    muted: bool,
    loudness_gain: f32,
    speed: f32,
    crossfade_secs: u8,
    eq_enabled: bool,
    eq_bands: [f32; 10],
    filters: [Biquad; 10],
    sample_rate: f32,
}

impl DspState {
    fn new(sample_rate: f32) -> Self {
        Self {
            volume: 0.75,
            muted: false,
            loudness_gain: 1.0,
            speed: 1.0,
            crossfade_secs: 0,
            eq_enabled: false,
            eq_bands: [0.0; 10],
            filters: [Biquad::identity(); 10],
            sample_rate,
        }
    }

    fn reset_filters(&mut self) {
        for f in &mut self.filters {
            f.reset();
        }
    }

    fn update_eq(&mut self, eq: &EqSettings) {
        self.eq_enabled = eq.enabled;
        self.eq_bands = eq.bands;
        for (i, &freq) in EQ_FREQS.iter().enumerate() {
            self.filters[i].set_peaking(self.sample_rate, freq, 1.41, eq.bands[i]);
        }
    }

    fn rebuild_for_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        for (i, &freq) in EQ_FREQS.iter().enumerate() {
            self.filters[i].set_peaking(sample_rate, freq, 1.41, self.eq_bands[i]);
            self.filters[i].reset();
        }
    }
}

/// Stateful 4-point Catmull-Rom (cubic Hermite) stereo resampler that preserves phase
/// continuity and boundary history across AAC packet boundaries.
struct StereoResampler {
    src_rate: u32,
    dst_rate: u32,
    /// Interleaved stereo history/staging frames (always keeps 3 trailing frames between packets).
    history: Vec<[f32; 2]>,
    /// Fractional sample index into `history`.
    src_pos: f64,
    initialized: bool,
}

impl StereoResampler {
    fn new(src_rate: u32, dst_rate: u32) -> Self {
        Self {
            src_rate,
            dst_rate,
            history: Vec::with_capacity(2048),
            src_pos: 1.0,
            initialized: false,
        }
    }

    fn reset(&mut self, src_rate: u32, dst_rate: u32) {
        self.src_rate = src_rate;
        self.dst_rate = dst_rate;
        self.history.clear();
        self.src_pos = 1.0;
        self.initialized = false;
    }

    fn process(&mut self, stereo_in: &[f32], src_rate: u32, dst_rate: u32) -> Vec<f32> {
        if src_rate == dst_rate {
            return stereo_in.to_vec();
        }
        if src_rate != self.src_rate || dst_rate != self.dst_rate {
            self.reset(src_rate, dst_rate);
        }

        let in_frames = stereo_in.len() / 2;
        if in_frames == 0 {
            return Vec::new();
        }

        if !self.initialized {
            // Prime one leading frame for index 0 of Catmull-Rom stencil
            self.history.push([stereo_in[0], stereo_in[1]]);
            self.src_pos = 1.0;
            self.initialized = true;
        }

        self.history.reserve(in_frames);
        for f in 0..in_frames {
            self.history.push([stereo_in[f * 2], stereo_in[f * 2 + 1]]);
        }

        let ratio = src_rate as f64 / dst_rate as f64;
        let est_out = ((in_frames as f64) / ratio).ceil() as usize + 4;
        let mut out = Vec::with_capacity(est_out * 2);

        // Need idx + 2 < history.len() for the 4-point stencil (idx-1, idx, idx+1, idx+2)
        while self.src_pos + 2.0 < self.history.len() as f64 {
            let idx = self.src_pos.floor() as usize;
            let t = (self.src_pos - idx as f64) as f32;

            let p0 = self.history[idx - 1];
            let p1 = self.history[idx];
            let p2 = self.history[idx + 1];
            let p3 = self.history[idx + 2];

            out.push(catmull_rom(p0[0], p1[0], p2[0], p3[0], t));
            out.push(catmull_rom(p0[1], p1[1], p2[1], p3[1], t));

            self.src_pos += ratio;
        }

        // Discard fully consumed frames while retaining 1 frame before floor(src_pos)
        let keep_from = (self.src_pos.floor() as usize).saturating_sub(1);
        if keep_from > 0 && keep_from < self.history.len() {
            self.history.drain(..keep_from);
            self.src_pos -= keep_from as f64;
        }

        out
    }
}

#[inline]
fn catmull_rom(y0: f32, y1: f32, y2: f32, y3: f32, t: f32) -> f32 {
    let t2 = t * t;
    let t3 = t2 * t;
    0.5 * ((2.0 * y1)
        + (-y0 + y2) * t
        + (2.0 * y0 - 5.0 * y1 + 4.0 * y2 - y3) * t2
        + (-y0 + 3.0 * y1 - 3.0 * y2 + y3) * t3)
}

/// Chunked HTTP Range MediaSource for instant playback start and instant seeking.
struct HttpRangeSource {
    client: reqwest::blocking::Client,
    url: String,
    user_agent: String,
    len: Option<u64>,
    pos: u64,
    buf_start: u64,
    buf: Vec<u8>,
    cancel: Arc<AtomicBool>,
}

const CHUNK_SIZE: u64 = 512 * 1024;

fn extract_clen_from_url(url: &str) -> Option<u64> {
    url.split(&['?', '&'][..])
        .find_map(|kv| kv.strip_prefix("clen="))
        .and_then(|v| v.parse::<u64>().ok())
}

fn is_googlevideo_url(url: &str) -> bool {
    url.contains("googlevideo.com/videoplayback")
}

fn strip_range_param(url: &str) -> String {
    let Some((base, query)) = url.split_once('?') else {
        return url.to_string();
    };
    let filtered: Vec<&str> = query
        .split('&')
        .filter(|kv| !kv.starts_with("range="))
        .collect();
    if filtered.is_empty() {
        base.to_string()
    } else {
        format!("{base}?{}", filtered.join("&"))
    }
}

impl HttpRangeSource {
    fn open(url: String, user_agent: Option<String>, cancel: Arc<AtomicBool>) -> Result<Self> {
        let clean_url = strip_range_param(&url);
        let mut src = Self {
            client: shared_blocking_http().clone(),
            len: extract_clen_from_url(&clean_url),
            url: clean_url,
            user_agent: user_agent.unwrap_or_else(|| DEFAULT_UA.to_string()),
            pos: 0,
            buf_start: 0,
            buf: Vec::new(),
            cancel,
        };

        src.fetch_chunk(0)?;
        Ok(src)
    }

    fn open_at(
        url: String,
        user_agent: Option<String>,
        start_pos: u64,
        cancel: Arc<AtomicBool>,
    ) -> Result<Self> {
        let clean_url = strip_range_param(&url);
        let mut src = Self {
            client: shared_blocking_http().clone(),
            len: extract_clen_from_url(&clean_url),
            url: clean_url,
            user_agent: user_agent.unwrap_or_else(|| DEFAULT_UA.to_string()),
            pos: start_pos,
            buf_start: 0,
            buf: Vec::new(),
            cancel,
        };
        src.fetch_chunk(start_pos)?;
        Ok(src)
    }

    fn fetch_chunk(&mut self, offset: u64) -> std::io::Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "cancelled",
            ));
        }
        if let Some(len) = self.len {
            if offset >= len {
                self.buf.clear();
                self.buf_start = offset;
                return Ok(());
            }
        }
        let end = match self.len {
            Some(len) => (offset + CHUNK_SIZE - 1).min(len.saturating_sub(1)),
            None => offset + CHUNK_SIZE - 1,
        };

        let resp = if is_googlevideo_url(&self.url) {
            let sep = if self.url.contains('?') { '&' } else { '?' };
            let ranged_url = format!("{}{sep}range={offset}-{end}", self.url);
            self.client
                .get(&ranged_url)
                .header(reqwest::header::USER_AGENT, &self.user_agent)
                .send()
                .map_err(|e| std::io::Error::other(e.without_url().to_string()))?
        } else {
            self.client
                .get(&self.url)
                .header(reqwest::header::USER_AGENT, &self.user_agent)
                .header("Range", format!("bytes={offset}-{end}"))
                .send()
                .map_err(|e| std::io::Error::other(e.without_url().to_string()))?
        };

        if !resp.status().is_success() && resp.status().as_u16() != 206 {
            return Err(std::io::Error::other(format!("HTTP {}", resp.status())));
        }

        if self.len.is_none() {
            self.len = resp
                .headers()
                .get("content-range")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.rsplit('/').next())
                .and_then(|n| n.parse::<u64>().ok())
                .or_else(|| {
                    if !is_googlevideo_url(&self.url) {
                        resp.headers()
                            .get("content-length")
                            .and_then(|v| v.to_str().ok())
                            .and_then(|s| s.parse::<u64>().ok())
                    } else {
                        None
                    }
                });
        }

        let bytes = resp
            .bytes()
            .map_err(|e| std::io::Error::other(e.without_url().to_string()))?;
        self.buf_start = offset;
        self.buf = bytes.to_vec();
        Ok(())
    }
}

impl Read for HttpRangeSource {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.cancel.load(Ordering::Relaxed) {
            return Ok(0);
        }
        if let Some(len) = self.len {
            if self.pos >= len {
                return Ok(0);
            }
        }
        let buf_end = self.buf_start + self.buf.len() as u64;
        if self.pos < self.buf_start || self.pos >= buf_end {
            self.fetch_chunk(self.pos)?;
        }
        if self.buf.is_empty() {
            return Ok(0);
        }
        let rel = (self.pos - self.buf_start) as usize;
        let avail = self.buf.len().saturating_sub(rel);
        let to_copy = avail.min(out.len());
        out[..to_copy].copy_from_slice(&self.buf[rel..rel + to_copy]);
        self.pos += to_copy as u64;
        Ok(to_copy)
    }
}

impl Seek for HttpRangeSource {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        let new_pos = match pos {
            SeekFrom::Start(n) => n as i64,
            SeekFrom::Current(d) => self.pos as i64 + d,
            SeekFrom::End(d) => {
                let len = self.len.ok_or_else(|| {
                    std::io::Error::new(std::io::ErrorKind::Unsupported, "unknown stream length")
                })?;
                len as i64 + d
            }
        };
        if new_pos < 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "negative seek",
            ));
        }
        self.pos = new_pos as u64;
        Ok(self.pos)
    }
}

impl MediaSource for HttpRangeSource {
    fn is_seekable(&self) -> bool {
        self.len.is_some()
    }
    fn byte_len(&self) -> Option<u64> {
        self.len
    }
}

/// Outcome of the background download paired with `HybridInstantSource`.
#[derive(Debug, Clone)]
pub enum HybridReady {
    LocalFile(PathBuf),
    HttpFallback {
        url: String,
        user_agent: Option<String>,
    },
    Failed(String),
}

/// Shared completion signal between background download and `HybridInstantSource`.
pub type FullFileReady = Arc<(Mutex<Option<HybridReady>>, Condvar)>;

pub fn new_full_file_ready() -> FullFileReady {
    Arc::new((Mutex::new(None), Condvar::new()))
}

enum HybridTail {
    File(std::fs::File),
    Http(HttpRangeSource),
}

/// Bit-exact two-stage MediaSource:
/// - Bytes `0..head.len()` (~1 MB / ~64s of AAC) serve instantly from RAM (<0.01ms).
/// - Bytes `>= head.len()` seamlessly read from the bit-identical local file on disk, or
///   fall back to direct HTTP range streaming if yt-dlp was unavailable.
struct HybridInstantSource {
    head: Vec<u8>,
    total_len: u64,
    pos: u64,
    tail: Option<HybridTail>,
    ready: FullFileReady,
    cancel: Arc<AtomicBool>,
}

impl HybridInstantSource {
    fn ensure_tail(&mut self, pos: u64) -> std::io::Result<&mut HybridTail> {
        if self.tail.is_none() {
            let (lock, cvar) = &*self.ready;
            let mut guard = lock.lock();
            while guard.is_none() {
                if self.cancel.load(Ordering::Relaxed) {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::Interrupted,
                        "cancelled",
                    ));
                }
                cvar.wait_for(&mut guard, std::time::Duration::from_millis(80));
            }
            let outcome = guard.clone();
            drop(guard);
            match outcome {
                Some(HybridReady::LocalFile(path)) => {
                    let file = std::fs::File::open(&path)?;
                    self.tail = Some(HybridTail::File(file));
                }
                Some(HybridReady::HttpFallback { url, user_agent }) => {
                    let http = HttpRangeSource::open_at(url, user_agent, pos, self.cancel.clone())
                        .map_err(|e| std::io::Error::other(e.to_string()))?;
                    self.tail = Some(HybridTail::Http(http));
                }
                Some(HybridReady::Failed(msg)) => {
                    return Err(std::io::Error::other(msg));
                }
                None => {
                    return Err(std::io::Error::other("background stream unavailable"));
                }
            }
        }
        Ok(self.tail.as_mut().unwrap())
    }
}

impl Read for HybridInstantSource {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.cancel.load(Ordering::Relaxed) || self.pos >= self.total_len {
            return Ok(0);
        }
        let head_len = self.head.len() as u64;
        if self.pos < head_len {
            let start = self.pos as usize;
            let avail = self.head.len() - start;
            let n = avail.min(out.len());
            out[..n].copy_from_slice(&self.head[start..start + n]);
            self.pos += n as u64;
            return Ok(n);
        }

        let pos = self.pos;
        let tail = self.ensure_tail(pos)?;
        let n = match tail {
            HybridTail::File(file) => {
                file.seek(SeekFrom::Start(pos))?;
                file.read(out)?
            }
            HybridTail::Http(http) => {
                http.seek(SeekFrom::Start(pos))?;
                http.read(out)?
            }
        };
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for HybridInstantSource {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        let new_pos = match pos {
            SeekFrom::Start(n) => n as i64,
            SeekFrom::Current(d) => self.pos as i64 + d,
            SeekFrom::End(d) => self.total_len as i64 + d,
        };
        if new_pos < 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "negative seek",
            ));
        }
        self.pos = (new_pos as u64).min(self.total_len);
        Ok(self.pos)
    }
}

impl MediaSource for HybridInstantSource {
    // Return false during initial streaming so symphonia_format_isomp4 starts decoding from
    // moov+sidx in ~2ms instead of scanning all top-level MP4 boxes to EOF.
    // Seeking upgrades cleanly to a seekable local file or HttpRangeSource in decode_media_source_loop.
    fn is_seekable(&self) -> bool {
        false
    }
    fn byte_len(&self) -> Option<u64> {
        Some(self.total_len)
    }
}

pub enum AudioCommand {
    LoadAndPlay {
        stream_url: String,
        mime_type: String,
        user_agent: Option<String>,
        loudness_gain: f32,
        duration_hint: Option<f64>,
        initial_seek_secs: Option<f64>,
        generation: u64,
        start_playing: bool,
    },
    LoadAndPlayHybrid {
        head_bytes: Vec<u8>,
        total_len: u64,
        ready: FullFileReady,
        mime_type: String,
        loudness_gain: f32,
        duration_hint: Option<f64>,
        initial_seek_secs: Option<f64>,
        generation: u64,
        start_playing: bool,
    },
    PrepareNext {
        stream_url: String,
        mime_type: String,
        user_agent: Option<String>,
        loudness_gain: f32,
        duration_hint: Option<f64>,
        generation: u64,
    },
    PrepareNextHybrid {
        head_bytes: Vec<u8>,
        total_len: u64,
        ready: FullFileReady,
        mime_type: String,
        loudness_gain: f32,
        duration_hint: Option<f64>,
        generation: u64,
    },
    CancelNext,
    Play,
    Pause,
    Seek(f64),
    Stop,
    SetVolume(f32),
    SetMuted(bool),
    SetEq(EqSettings),
    SetLoudnessGain(f32),
    SetPlaybackSpeed(f32),
    SetCrossfadeSecs(u8),
    SetOutputDevice(Option<String>),
    StreamFailed,
}

pub enum AudioEvent {
    Started { generation: u64, duration_secs: f64 },
    GaplessTransitioned { generation: u64, duration_secs: f64 },
    TrackEnded { generation: u64 },
    Error { generation: u64, message: String },
}

pub struct AudioEngineHandle {
    cmd_tx: Sender<AudioCommand>,
    position_ms: Arc<AtomicU64>,
    duration_ms: Arc<AtomicU64>,
    playing: Arc<AtomicBool>,
    buffering: Arc<AtomicBool>,
}

impl AudioEngineHandle {
    pub fn spawn(
        initial_device: Option<String>,
        initial_volume: f32,
        initial_muted: bool,
        initial_eq: EqSettings,
        initial_speed: f32,
        initial_crossfade_secs: u8,
        event_tx: tokio::sync::mpsc::UnboundedSender<AudioEvent>,
    ) -> Self {
        let (cmd_tx, cmd_rx) = bounded::<AudioCommand>(128);
        let position_ms = Arc::new(AtomicU64::new(0));
        let duration_ms = Arc::new(AtomicU64::new(0));
        let playing = Arc::new(AtomicBool::new(false));
        let buffering = Arc::new(AtomicBool::new(false));

        let pos_c = position_ms.clone();
        let dur_c = duration_ms.clone();
        let play_c = playing.clone();
        let buf_c = buffering.clone();
        let cmd_tx_c = cmd_tx.clone();

        std::thread::Builder::new()
            .name("ytmusic-audio-engine".to_string())
            .spawn(move || {
                audio_controller_loop(
                    cmd_rx,
                    cmd_tx_c,
                    event_tx,
                    initial_device,
                    initial_volume,
                    initial_muted,
                    initial_eq,
                    initial_speed,
                    initial_crossfade_secs,
                    pos_c,
                    dur_c,
                    play_c,
                    buf_c,
                );
            })
            .expect("failed to spawn audio thread");

        Self {
            cmd_tx,
            position_ms,
            duration_ms,
            playing,
            buffering,
        }
    }

    pub fn send(&self, cmd: AudioCommand) {
        match &cmd {
            AudioCommand::Play => self.playing.store(true, Ordering::Relaxed),
            AudioCommand::Pause => self.playing.store(false, Ordering::Relaxed),
            AudioCommand::Stop => {
                self.playing.store(false, Ordering::Relaxed);
                self.buffering.store(false, Ordering::Relaxed);
                self.position_ms.store(0, Ordering::Relaxed);
            }
            AudioCommand::Seek(secs) => {
                self.position_ms
                    .store((secs.max(0.0) * 1000.0) as u64, Ordering::Relaxed);
            }
            _ => {}
        }
        let _ = self.cmd_tx.send(cmd);
    }

    /// Seeds position and duration without starting audio (used when restoring a saved session paused).
    pub fn seed_restored_position(&self, position_secs: f64, duration_secs: f64) {
        let pos_ms = (position_secs.max(0.0) * 1000.0) as u64;
        let dur_ms = (duration_secs.max(0.0) * 1000.0) as u64;
        self.position_ms.store(pos_ms, Ordering::Relaxed);
        self.duration_ms.store(dur_ms, Ordering::Relaxed);
    }

    pub fn position_secs(&self) -> f64 {
        self.position_ms.load(Ordering::Relaxed) as f64 / 1000.0
    }

    pub fn duration_secs(&self) -> f64 {
        self.duration_ms.load(Ordering::Relaxed) as f64 / 1000.0
    }

    pub fn is_playing(&self) -> bool {
        self.playing.load(Ordering::Relaxed)
    }

    pub fn is_buffering(&self) -> bool {
        self.buffering.load(Ordering::Relaxed)
    }
}

fn select_cpal_device(preferred_name: Option<&str>) -> Result<cpal::Device> {
    let host = cpal::default_host();
    if let Some(pref) = preferred_name {
        if !pref.is_empty() && pref != "default" {
            if let Ok(devices) = host.output_devices() {
                for dev in devices {
                    if let Ok(name) = dev.name() {
                        if name == pref || name.contains(pref) {
                            return Ok(dev);
                        }
                    }
                }
            }
        }
    }
    host.default_output_device()
        .ok_or_else(|| anyhow!("No audio output device available"))
}

struct DeckBuffer {
    samples: VecDeque<f32>,
    eof: bool,
    generation: u64,
    loudness_gain: f32,
    duration_ms: u64,
    position_frames: u64,
    frac_pos: f64,
}

impl DeckBuffer {
    fn new(generation: u64, loudness_gain: f32, duration_ms: u64) -> Self {
        Self {
            samples: VecDeque::with_capacity(48000 * 4),
            eof: false,
            generation,
            loudness_gain,
            duration_ms,
            position_frames: 0,
            frac_pos: 0.0,
        }
    }

    fn is_drained(&self) -> bool {
        self.eof && self.samples.len() < 4
    }

    /// Reads one stereo frame at the requested playback speed (0.5..=2.0),
    /// returning `(left, right, source_frames_consumed)`.
    fn read_stereo_frame(&mut self, speed: f32) -> Option<(f32, f32, u64)> {
        let avail_frames = self.samples.len() / 2;
        if avail_frames == 0 {
            return None;
        }
        if (speed - 1.0).abs() < 0.005 {
            let l = self.samples.pop_front()?;
            let r = self.samples.pop_front()?;
            self.position_frames += 1;
            return Some((l, r, 1));
        }

        let frac = self.frac_pos as f32;
        let l0 = self.samples[0];
        let r0 = self.samples[1];
        let (l, r) = if avail_frames >= 2 {
            let l1 = self.samples[2];
            let r1 = self.samples[3];
            (l0 + (l1 - l0) * frac, r0 + (r1 - r0) * frac)
        } else {
            (l0, r0)
        };

        self.frac_pos += speed as f64;
        let advance = self.frac_pos.floor() as usize;
        self.frac_pos -= advance as f64;
        let to_drop = advance.min(avail_frames);
        for _ in 0..(to_drop * 2) {
            self.samples.pop_front();
        }
        let consumed = to_drop as u64;
        self.position_frames += consumed;
        Some((l, r, consumed))
    }
}

struct SharedRing {
    active: DeckBuffer,
    next: Option<DeckBuffer>,
    crossfading: bool,
    crossfade_pos: u64,
    crossfade_total: u64,
}

impl SharedRing {
    fn deck_mut(&mut self, generation: u64) -> Option<&mut DeckBuffer> {
        if self.active.generation == generation {
            Some(&mut self.active)
        } else if let Some(ref mut nxt) = self.next {
            if nxt.generation == generation {
                Some(nxt)
            } else {
                None
            }
        } else {
            None
        }
    }

    fn deck_len(&self, generation: u64) -> Option<usize> {
        if self.active.generation == generation {
            Some(self.active.samples.len())
        } else if let Some(ref nxt) = self.next {
            if nxt.generation == generation {
                Some(nxt.samples.len())
            } else {
                None
            }
        } else {
            None
        }
    }
}

struct DecoderSlot {
    generation: u64,
    cancel: Arc<AtomicBool>,
    seek_slot: SeekSlot,
}

type SeekSlot = Arc<Mutex<Option<f64>>>;

#[allow(clippy::too_many_arguments)]
fn audio_controller_loop(
    cmd_rx: Receiver<AudioCommand>,
    cmd_tx: Sender<AudioCommand>,
    event_tx: tokio::sync::mpsc::UnboundedSender<AudioEvent>,
    mut device_name: Option<String>,
    initial_volume: f32,
    initial_muted: bool,
    initial_eq: EqSettings,
    initial_speed: f32,
    initial_crossfade_secs: u8,
    position_ms: Arc<AtomicU64>,
    duration_ms: Arc<AtomicU64>,
    playing: Arc<AtomicBool>,
    buffering: Arc<AtomicBool>,
) {
    let ring = Arc::new(Mutex::new(SharedRing {
        active: DeckBuffer::new(0, 1.0, 0),
        next: None,
        crossfading: false,
        crossfade_pos: 0,
        crossfade_total: 0,
    }));
    let dsp = Arc::new(Mutex::new(DspState::new(48000.0)));
    {
        let mut d = dsp.lock();
        d.volume = initial_volume.clamp(0.0, 1.0);
        d.muted = initial_muted;
        d.speed = initial_speed.clamp(0.5, 2.0);
        d.crossfade_secs = initial_crossfade_secs.min(12);
        d.update_eq(&initial_eq);
    }

    let output_rate = Arc::new(AtomicU32::new(48000));
    let rate_gen = Arc::new(AtomicU64::new(0));

    let make_stream = |dev: Option<&str>| {
        build_output_stream(
            dev,
            ring.clone(),
            dsp.clone(),
            playing.clone(),
            buffering.clone(),
            position_ms.clone(),
            duration_ms.clone(),
            event_tx.clone(),
            cmd_tx.clone(),
        )
    };

    let mut active_stream: Option<(cpal::Stream, u32)> = make_stream(device_name.as_deref()).ok();
    if let Some((_, sr)) = active_stream.as_ref() {
        output_rate.store(*sr, Ordering::Relaxed);
    }

    let mut decoders: Vec<DecoderSlot> = Vec::new();
    let mut latest_gen: u64 = 0;

    let cancel_all_decoders = |slots: &mut Vec<DecoderSlot>| {
        for s in slots.drain(..) {
            s.cancel.store(true, Ordering::Relaxed);
        }
    };

    let cancel_next_decoder = |slots: &mut Vec<DecoderSlot>, active_gen: u64| {
        slots.retain(|s| {
            if s.generation != active_gen {
                s.cancel.store(true, Ordering::Relaxed);
                false
            } else {
                true
            }
        });
    };

    while let Ok(cmd) = cmd_rx.recv() {
        match cmd {
            AudioCommand::LoadAndPlay {
                stream_url,
                mime_type,
                user_agent,
                loudness_gain,
                duration_hint,
                initial_seek_secs,
                generation,
                start_playing,
            } => {
                if generation < latest_gen {
                    continue;
                }
                latest_gen = generation;

                cancel_all_decoders(&mut decoders);

                if active_stream.is_none() {
                    active_stream = make_stream(device_name.as_deref()).ok();
                    if let Some((_, sr)) = active_stream.as_ref() {
                        output_rate.store(*sr, Ordering::Relaxed);
                    }
                }

                let target_rate = output_rate.load(Ordering::Relaxed).max(1);
                {
                    let mut d = dsp.lock();
                    d.loudness_gain = loudness_gain;
                    d.reset_filters();
                }
                let dur_ms = duration_hint.map(|dh| (dh * 1000.0) as u64).unwrap_or(0);
                let start_pos_secs = initial_seek_secs.filter(|s| *s > 0.5).unwrap_or(0.0);
                let init_pos_ms = (start_pos_secs * 1000.0) as u64;
                {
                    let mut r = ring.lock();
                    r.active = DeckBuffer::new(generation, loudness_gain, dur_ms);
                    r.active.position_frames = (init_pos_ms * target_rate as u64) / 1000;
                    r.next = None;
                    r.crossfading = false;
                    r.crossfade_pos = 0;
                    r.crossfade_total = 0;
                }
                position_ms.store(init_pos_ms, Ordering::Relaxed);
                duration_ms.store(dur_ms, Ordering::Relaxed);
                buffering.store(true, Ordering::Relaxed);
                playing.store(start_playing, Ordering::Relaxed);

                let cancel = Arc::new(AtomicBool::new(false));
                let slot: SeekSlot = Arc::new(Mutex::new(
                    initial_seek_secs.filter(|s| *s > 0.5),
                ));
                decoders.push(DecoderSlot {
                    generation,
                    cancel: cancel.clone(),
                    seek_slot: slot.clone(),
                });

                let ring_c = ring.clone();
                let dsp_c = dsp.clone();
                let ev_c = event_tx.clone();
                let pos_c = position_ms.clone();
                let dur_c = duration_ms.clone();
                let buf_c = buffering.clone();
                let rate_c = output_rate.clone();
                let rate_gen_c = rate_gen.clone();

                std::thread::Builder::new()
                    .name(format!("ytmusic-decode-{generation}"))
                    .spawn(move || {
                        let source_res: Result<Box<dyn MediaSource>> =
                            if let Some(local_path) = stream_url.strip_prefix("file://") {
                                std::fs::File::open(local_path)
                                    .map(|f| Box::new(f) as Box<dyn MediaSource>)
                                    .map_err(Into::into)
                            } else {
                                HttpRangeSource::open(stream_url, user_agent, cancel.clone())
                                    .map(|s| Box::new(s) as Box<dyn MediaSource>)
                            };
                        let res = source_res.and_then(|src| {
                            decode_media_source_loop(
                                src,
                                None,
                                mime_type,
                                rate_c,
                                rate_gen_c,
                                generation,
                                duration_hint,
                                false,
                                cancel.clone(),
                                slot,
                                ring_c,
                                dsp_c,
                                pos_c,
                                dur_c,
                                buf_c.clone(),
                                ev_c.clone(),
                            )
                        });
                        if let Err(e) = res {
                            if !cancel.load(Ordering::Relaxed) {
                                error!("Decode error (gen {generation}): {e}");
                                buf_c.store(false, Ordering::Relaxed);
                                let _ = ev_c.send(AudioEvent::Error {
                                    generation,
                                    message: e.to_string(),
                                });
                            }
                        }
                    })
                    .ok();
            }
            AudioCommand::LoadAndPlayHybrid {
                head_bytes,
                total_len,
                ready,
                mime_type,
                loudness_gain,
                duration_hint,
                initial_seek_secs,
                generation,
                start_playing,
            } => {
                if generation < latest_gen {
                    continue;
                }
                latest_gen = generation;

                cancel_all_decoders(&mut decoders);

                if active_stream.is_none() {
                    active_stream = make_stream(device_name.as_deref()).ok();
                    if let Some((_, sr)) = active_stream.as_ref() {
                        output_rate.store(*sr, Ordering::Relaxed);
                    }
                }

                let target_rate = output_rate.load(Ordering::Relaxed).max(1);
                {
                    let mut d = dsp.lock();
                    d.loudness_gain = loudness_gain;
                    d.reset_filters();
                }
                let dur_ms = duration_hint.map(|dh| (dh * 1000.0) as u64).unwrap_or(0);
                let start_pos_secs = initial_seek_secs.filter(|s| *s > 0.5).unwrap_or(0.0);
                let init_pos_ms = (start_pos_secs * 1000.0) as u64;
                {
                    let mut r = ring.lock();
                    r.active = DeckBuffer::new(generation, loudness_gain, dur_ms);
                    r.active.position_frames = (init_pos_ms * target_rate as u64) / 1000;
                    r.next = None;
                    r.crossfading = false;
                    r.crossfade_pos = 0;
                    r.crossfade_total = 0;
                }
                position_ms.store(init_pos_ms, Ordering::Relaxed);
                duration_ms.store(dur_ms, Ordering::Relaxed);
                buffering.store(true, Ordering::Relaxed);
                playing.store(start_playing, Ordering::Relaxed);

                let cancel = Arc::new(AtomicBool::new(false));
                let slot: SeekSlot = Arc::new(Mutex::new(
                    initial_seek_secs.filter(|s| *s > 0.5),
                ));
                decoders.push(DecoderSlot {
                    generation,
                    cancel: cancel.clone(),
                    seek_slot: slot.clone(),
                });

                let ring_c = ring.clone();
                let dsp_c = dsp.clone();
                let ev_c = event_tx.clone();
                let pos_c = position_ms.clone();
                let dur_c = duration_ms.clone();
                let buf_c = buffering.clone();
                let rate_c = output_rate.clone();
                let rate_gen_c = rate_gen.clone();

                std::thread::Builder::new()
                    .name(format!("ytmusic-decode-hybrid-{generation}"))
                    .spawn(move || {
                        let seek_upgrade = Some(ready.clone());
                        let hybrid = HybridInstantSource {
                            head: head_bytes,
                            total_len,
                            pos: 0,
                            tail: None,
                            ready,
                            cancel: cancel.clone(),
                        };
                        if let Err(e) = decode_media_source_loop(
                            Box::new(hybrid),
                            seek_upgrade,
                            mime_type,
                            rate_c,
                            rate_gen_c,
                            generation,
                            duration_hint,
                            false,
                            cancel.clone(),
                            slot,
                            ring_c,
                            dsp_c,
                            pos_c,
                            dur_c,
                            buf_c.clone(),
                            ev_c.clone(),
                        ) {
                            if !cancel.load(Ordering::Relaxed) {
                                error!("Hybrid decode error (gen {generation}): {e}");
                                buf_c.store(false, Ordering::Relaxed);
                                let _ = ev_c.send(AudioEvent::Error {
                                    generation,
                                    message: e.to_string(),
                                });
                            }
                        }
                    })
                    .ok();
            }
            AudioCommand::PrepareNext {
                stream_url,
                mime_type,
                user_agent,
                loudness_gain,
                duration_hint,
                generation,
            } => {
                let active_gen = ring.lock().active.generation;
                if active_gen == 0 || generation <= latest_gen || generation <= active_gen {
                    continue;
                }
                cancel_next_decoder(&mut decoders, active_gen);

                let dur_ms = duration_hint.map(|dh| (dh * 1000.0) as u64).unwrap_or(0);
                {
                    let mut r = ring.lock();
                    r.next = Some(DeckBuffer::new(generation, loudness_gain, dur_ms));
                    r.crossfading = false;
                    r.crossfade_pos = 0;
                    r.crossfade_total = 0;
                }

                let cancel = Arc::new(AtomicBool::new(false));
                let slot: SeekSlot = Arc::new(Mutex::new(None));
                decoders.push(DecoderSlot {
                    generation,
                    cancel: cancel.clone(),
                    seek_slot: slot.clone(),
                });

                let ring_c = ring.clone();
                let dsp_c = dsp.clone();
                let ev_c = event_tx.clone();
                let pos_c = position_ms.clone();
                let dur_c = duration_ms.clone();
                let buf_c = buffering.clone();
                let rate_c = output_rate.clone();
                let rate_gen_c = rate_gen.clone();

                std::thread::Builder::new()
                    .name(format!("ytmusic-next-{generation}"))
                    .spawn(move || {
                        let source_res: Result<Box<dyn MediaSource>> =
                            if let Some(local_path) = stream_url.strip_prefix("file://") {
                                std::fs::File::open(local_path)
                                    .map(|f| Box::new(f) as Box<dyn MediaSource>)
                                    .map_err(Into::into)
                            } else {
                                HttpRangeSource::open(stream_url, user_agent, cancel.clone())
                                    .map(|s| Box::new(s) as Box<dyn MediaSource>)
                            };
                        if let Err(e) = source_res.and_then(|src| {
                            decode_media_source_loop(
                                src,
                                None,
                                mime_type,
                                rate_c,
                                rate_gen_c,
                                generation,
                                duration_hint,
                                true,
                                cancel.clone(),
                                slot,
                                ring_c,
                                dsp_c,
                                pos_c,
                                dur_c,
                                buf_c,
                                ev_c,
                            )
                        }) {
                            if !cancel.load(Ordering::Relaxed) {
                                warn!("Next-deck prepare failed (gen {generation}): {e}");
                            }
                        }
                    })
                    .ok();
            }
            AudioCommand::PrepareNextHybrid {
                head_bytes,
                total_len,
                ready,
                mime_type,
                loudness_gain,
                duration_hint,
                generation,
            } => {
                let active_gen = ring.lock().active.generation;
                if active_gen == 0 || generation <= latest_gen || generation <= active_gen {
                    continue;
                }
                cancel_next_decoder(&mut decoders, active_gen);

                let dur_ms = duration_hint.map(|dh| (dh * 1000.0) as u64).unwrap_or(0);
                {
                    let mut r = ring.lock();
                    r.next = Some(DeckBuffer::new(generation, loudness_gain, dur_ms));
                    r.crossfading = false;
                    r.crossfade_pos = 0;
                    r.crossfade_total = 0;
                }

                let cancel = Arc::new(AtomicBool::new(false));
                let slot: SeekSlot = Arc::new(Mutex::new(None));
                decoders.push(DecoderSlot {
                    generation,
                    cancel: cancel.clone(),
                    seek_slot: slot.clone(),
                });

                let ring_c = ring.clone();
                let dsp_c = dsp.clone();
                let ev_c = event_tx.clone();
                let pos_c = position_ms.clone();
                let dur_c = duration_ms.clone();
                let buf_c = buffering.clone();
                let rate_c = output_rate.clone();
                let rate_gen_c = rate_gen.clone();

                std::thread::Builder::new()
                    .name(format!("ytmusic-next-hybrid-{generation}"))
                    .spawn(move || {
                        let seek_upgrade = Some(ready.clone());
                        let hybrid = HybridInstantSource {
                            head: head_bytes,
                            total_len,
                            pos: 0,
                            tail: None,
                            ready,
                            cancel: cancel.clone(),
                        };
                        if let Err(e) = decode_media_source_loop(
                            Box::new(hybrid),
                            seek_upgrade,
                            mime_type,
                            rate_c,
                            rate_gen_c,
                            generation,
                            duration_hint,
                            true,
                            cancel.clone(),
                            slot,
                            ring_c,
                            dsp_c,
                            pos_c,
                            dur_c,
                            buf_c,
                            ev_c,
                        ) {
                            if !cancel.load(Ordering::Relaxed) {
                                warn!("Next-deck hybrid prepare failed (gen {generation}): {e}");
                            }
                        }
                    })
                    .ok();
            }
            AudioCommand::CancelNext => {
                let active_gen = ring.lock().active.generation;
                cancel_next_decoder(&mut decoders, active_gen);
                let mut r = ring.lock();
                r.next = None;
                r.crossfading = false;
                r.crossfade_pos = 0;
                r.crossfade_total = 0;
            }
            AudioCommand::Play => {
                playing.store(true, Ordering::Relaxed);
            }
            AudioCommand::Pause => {
                playing.store(false, Ordering::Relaxed);
            }
            AudioCommand::Seek(secs) => {
                let target = secs.max(0.0);
                let target_rate = output_rate.load(Ordering::Relaxed).max(1) as f64;
                let active_gen = {
                    let mut r = ring.lock();
                    let gen = r.active.generation;
                    // Immediately flush stale pre-seek audio & lock position_frames so CPAL never
                    // overwrites position_ms back to the old timestamp while seeking/upgrading.
                    r.active.samples.clear();
                    r.active.eof = false;
                    r.active.position_frames = (target * target_rate) as u64;
                    r.active.frac_pos = 0.0;
                    r.next = None;
                    r.crossfading = false;
                    r.crossfade_pos = 0;
                    r.crossfade_total = 0;
                    gen
                };
                cancel_next_decoder(&mut decoders, active_gen);
                dsp.lock().reset_filters();
                position_ms.store((target * 1000.0) as u64, Ordering::Relaxed);
                if playing.load(Ordering::Relaxed) && active_gen != 0 {
                    buffering.store(true, Ordering::Relaxed);
                }
                if let Some(slot) = decoders.iter().find(|s| s.generation == active_gen) {
                    *slot.seek_slot.lock() = Some(target);
                }
            }
            AudioCommand::Stop => {
                cancel_all_decoders(&mut decoders);
                playing.store(false, Ordering::Relaxed);
                buffering.store(false, Ordering::Relaxed);
                position_ms.store(0, Ordering::Relaxed);
                dsp.lock().reset_filters();
                let mut r = ring.lock();
                r.active = DeckBuffer::new(0, 1.0, 0);
                r.next = None;
                r.crossfading = false;
                r.crossfade_pos = 0;
                r.crossfade_total = 0;
            }
            AudioCommand::SetVolume(v) => {
                if v.is_finite() {
                    dsp.lock().volume = v.clamp(0.0, 1.0);
                }
            }
            AudioCommand::SetMuted(m) => {
                dsp.lock().muted = m;
            }
            AudioCommand::SetEq(eq) => {
                dsp.lock().update_eq(&eq);
            }
            AudioCommand::SetLoudnessGain(g) => {
                if g.is_finite() {
                    let clamped = g.clamp(0.1, 4.0);
                    dsp.lock().loudness_gain = clamped;
                    ring.lock().active.loudness_gain = clamped;
                }
            }
            AudioCommand::SetPlaybackSpeed(speed) => {
                if speed.is_finite() {
                    dsp.lock().speed = speed.clamp(0.5, 2.0);
                }
            }
            AudioCommand::SetCrossfadeSecs(secs) => {
                dsp.lock().crossfade_secs = secs.min(12);
            }
            AudioCommand::SetOutputDevice(new_dev) => {
                device_name = new_dev;
                let old_rate = output_rate.load(Ordering::Relaxed);
                active_stream = None;
                match make_stream(device_name.as_deref()) {
                    Ok((s, new_rate)) => {
                        info!("Switched WASAPI audio output device ({new_rate} Hz)");
                        active_stream = Some((s, new_rate));
                        if new_rate != old_rate {
                            output_rate.store(new_rate, Ordering::Relaxed);
                            rate_gen.fetch_add(1, Ordering::Relaxed);
                            let mut r = ring.lock();
                            r.active.samples.clear();
                            if let Some(ref mut nxt) = r.next {
                                nxt.samples.clear();
                            }
                        }
                    }
                    Err(e) => warn!("Failed switching audio device: {e}"),
                }
            }
            AudioCommand::StreamFailed => {
                warn!("WASAPI output stream disconnected; attempting recovery");
                let old_rate = output_rate.load(Ordering::Relaxed);
                active_stream = None;
                let mut rebuilt = None;
                for delay_ms in [150u64, 400, 1000] {
                    std::thread::sleep(std::time::Duration::from_millis(delay_ms));
                    if let Ok(s) = make_stream(device_name.as_deref())
                        .or_else(|_| make_stream(None))
                    {
                        rebuilt = Some(s);
                        break;
                    }
                }
                if let Some((s, new_rate)) = rebuilt {
                    info!("Recovered WASAPI output stream ({new_rate} Hz)");
                    active_stream = Some((s, new_rate));
                    if new_rate != old_rate {
                        output_rate.store(new_rate, Ordering::Relaxed);
                        rate_gen.fetch_add(1, Ordering::Relaxed);
                        let mut r = ring.lock();
                        r.active.samples.clear();
                        if let Some(ref mut nxt) = r.next {
                            nxt.samples.clear();
                        }
                    }
                } else {
                    warn!("No audio output device available during recovery");
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn build_output_stream(
    preferred_device: Option<&str>,
    ring: Arc<Mutex<SharedRing>>,
    dsp: Arc<Mutex<DspState>>,
    playing: Arc<AtomicBool>,
    buffering: Arc<AtomicBool>,
    position_ms: Arc<AtomicU64>,
    duration_ms: Arc<AtomicU64>,
    event_tx: tokio::sync::mpsc::UnboundedSender<AudioEvent>,
    cmd_tx: Sender<AudioCommand>,
) -> Result<(cpal::Stream, u32)> {
    let device = select_cpal_device(preferred_device)?;
    let supported = device.default_output_config()?;
    let sample_format = supported.sample_format();
    let sample_rate = supported.sample_rate().0;
    let channels = supported.channels() as usize;
    dsp.lock().rebuild_for_rate(sample_rate as f32);

    let config: cpal::StreamConfig = supported.into();
    let stream = match sample_format {
        SampleFormat::F32 => build_stream_typed::<f32>(
            &device,
            &config,
            sample_rate,
            channels,
            ring,
            dsp,
            playing,
            buffering,
            position_ms,
            duration_ms,
            event_tx,
            cmd_tx,
        )?,
        SampleFormat::I16 => build_stream_typed::<i16>(
            &device,
            &config,
            sample_rate,
            channels,
            ring,
            dsp,
            playing,
            buffering,
            position_ms,
            duration_ms,
            event_tx,
            cmd_tx,
        )?,
        SampleFormat::U16 => build_stream_typed::<u16>(
            &device,
            &config,
            sample_rate,
            channels,
            ring,
            dsp,
            playing,
            buffering,
            position_ms,
            duration_ms,
            event_tx,
            cmd_tx,
        )?,
        other => return Err(anyhow!("Unsupported audio output sample format: {other:?}")),
    };
    stream.play()?;
    Ok((stream, sample_rate))
}

#[allow(clippy::too_many_arguments)]
fn build_stream_typed<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    sample_rate: u32,
    channels: usize,
    ring: Arc<Mutex<SharedRing>>,
    dsp: Arc<Mutex<DspState>>,
    playing: Arc<AtomicBool>,
    buffering: Arc<AtomicBool>,
    position_ms: Arc<AtomicU64>,
    duration_ms: Arc<AtomicU64>,
    event_tx: tokio::sync::mpsc::UnboundedSender<AudioEvent>,
    cmd_tx: Sender<AudioCommand>,
) -> Result<cpal::Stream>
where
    T: SizedSample + FromSample<f32>,
{
    let mut ended_gen_sent: u64 = 0;
    let mut fade_gain: f32 = 0.0;
    // ~6 ms smooth ramp on play/pause to eliminate clicks
    let fade_step: f32 = 1.0 / (sample_rate as f32 * 0.006).max(1.0);
    let err_notified = Arc::new(AtomicBool::new(false));
    let err_notified_cb = err_notified.clone();

    let stream = device.build_output_stream(
        config,
        move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
            let is_playing = playing.load(Ordering::Relaxed);
            if !is_playing && fade_gain <= 0.0001 {
                data.fill(T::from_sample(0.0f32));
                return;
            }

            let mut r = ring.lock();
            let mut d = dsp.lock();
            // Perceptual volume curve (quadratic feels natural across 0..100%)
            let master_vol = if d.muted { 0.0 } else { d.volume * d.volume };
            let speed = d.speed.clamp(0.5, 2.0);
            let cf_secs = d.crossfade_secs.min(12) as u64;
            let sr = sample_rate.max(1) as u64;

            let frames = data.len() / channels.max(1);
            let mut produced_any = false;
            let mut underrun = false;

            for f in 0..frames {
                if is_playing {
                    fade_gain = (fade_gain + fade_step).min(1.0);
                } else {
                    fade_gain = (fade_gain - fade_step).max(0.0);
                }

                // Check whether to begin equal-power PCM crossfade into staged next deck
                if !r.crossfading && cf_secs > 0 {
                    let next_ready = r
                        .next
                        .as_ref()
                        .is_some_and(|n| n.samples.len() >= 2048 || (n.eof && n.samples.len() >= 4));
                    if next_ready {
                        let active_pos_ms = (r.active.position_frames * 1000) / sr;
                        let cf_ms = cf_secs * 1000;
                        let near_end_by_dur = r.active.duration_ms > cf_ms + 1000
                            && active_pos_ms + cf_ms >= r.active.duration_ms;
                        let near_end_by_eof = r.active.eof
                            && ((r.active.samples.len() / 2) as u64) <= cf_secs * sr;
                        if near_end_by_dur || near_end_by_eof {
                            let avail_frames = if r.active.eof {
                                ((r.active.samples.len() / 2) as u64).max(1)
                            } else {
                                cf_secs * sr
                            };
                            r.crossfading = true;
                            r.crossfade_pos = 0;
                            r.crossfade_total = (cf_secs * sr).min(avail_frames.max(sr / 4));
                        }
                    }
                }

                // True gapless swap when active finishes and next is staged
                if !r.crossfading && r.active.is_drained() {
                    if let Some(promoted) = r.next.take() {
                        let new_gen = promoted.generation;
                        let new_dur_ms = promoted.duration_ms;
                        r.active = promoted;
                        position_ms.store(0, Ordering::Relaxed);
                        if new_dur_ms > 0 {
                            duration_ms.store(new_dur_ms, Ordering::Relaxed);
                        }
                        let _ = event_tx.send(AudioEvent::GaplessTransitioned {
                            generation: new_gen,
                            duration_secs: new_dur_ms as f64 / 1000.0,
                        });
                    }
                }

                let stereo_sample = if fade_gain <= 0.0001 {
                    None
                } else if r.crossfading {
                    let total = r.crossfade_total.max(1);
                    let t = (r.crossfade_pos as f32 / total as f32).clamp(0.0, 1.0);
                    let angle = t * std::f32::consts::FRAC_PI_2;
                    let fade_out = angle.cos();
                    let fade_in = angle.sin();

                    let gain_a = r.active.loudness_gain;
                    let a_frame = r.active.read_stereo_frame(speed);

                    let b_frame = r.next.as_mut().and_then(|n| {
                        let gb = n.loudness_gain;
                        n.read_stereo_frame(speed).map(|(l, ri, _)| (l * gb, ri * gb))
                    });

                    r.crossfade_pos += 1;

                    let done = r.crossfade_pos >= total || a_frame.is_none();
                    if done {
                        r.crossfading = false;
                        r.crossfade_pos = 0;
                        r.crossfade_total = 0;
                        if let Some(promoted) = r.next.take() {
                            let new_gen = promoted.generation;
                            let new_dur_ms = promoted.duration_ms;
                            let new_pos_ms = (promoted.position_frames * 1000) / sr;
                            r.active = promoted;
                            position_ms.store(new_pos_ms, Ordering::Relaxed);
                            if new_dur_ms > 0 {
                                duration_ms.store(new_dur_ms, Ordering::Relaxed);
                            }
                            let _ = event_tx.send(AudioEvent::GaplessTransitioned {
                                generation: new_gen,
                                duration_secs: new_dur_ms as f64 / 1000.0,
                            });
                        }
                    }

                    match (a_frame, b_frame) {
                        (Some((la, ra, _)), Some((lb, rb))) => {
                            Some((la * gain_a * fade_out + lb * fade_in, ra * gain_a * fade_out + rb * fade_in))
                        }
                        (Some((la, ra, _)), None) => Some((la * gain_a * fade_out, ra * gain_a * fade_out)),
                        (None, Some((lb, rb))) => Some((lb, rb)),
                        (None, None) => None,
                    }
                } else {
                    let gain_a = r.active.loudness_gain;
                    r.active
                        .read_stereo_frame(speed)
                        .map(|(l, ri, _)| (l * gain_a, ri * gain_a))
                };

                let base = f * channels;
                if let Some((mut l, mut ri)) = stereo_sample {
                    produced_any = true;
                    if d.eq_enabled {
                        for filt in &mut d.filters {
                            (l, ri) = filt.process_stereo(l, ri);
                        }
                    }
                    let gain = master_vol * fade_gain;
                    l = soft_limit(l * gain);
                    ri = soft_limit(ri * gain);

                    if channels == 1 {
                        data[base] = T::from_sample((l + ri) * 0.5);
                    } else {
                        data[base] = T::from_sample(l);
                        data[base + 1] = T::from_sample(ri);
                        for ch in 2..channels {
                            data[base + ch] = T::from_sample(0.0f32);
                        }
                    }
                } else {
                    if is_playing
                        && r.active.generation != 0
                        && !r.active.eof
                        && r.active.samples.len() < 2
                    {
                        underrun = true;
                    }
                    for ch in 0..channels {
                        data[base + ch] = T::from_sample(0.0f32);
                    }
                }
            }

            if produced_any {
                buffering.store(false, Ordering::Relaxed);
            } else if underrun {
                buffering.store(true, Ordering::Relaxed);
            }

            if r.active.generation != 0 {
                let pos = (r.active.position_frames * 1000) / sr;
                position_ms.store(pos, Ordering::Relaxed);
            }

            if !r.crossfading
                && r.next.is_none()
                && r.active.is_drained()
                && r.active.generation != 0
                && ended_gen_sent != r.active.generation
            {
                ended_gen_sent = r.active.generation;
                buffering.store(false, Ordering::Relaxed);
                let _ = event_tx.send(AudioEvent::TrackEnded {
                    generation: r.active.generation,
                });
            }
        },
        move |err| {
            error!("Audio output stream error: {err}");
            if !err_notified_cb.swap(true, Ordering::Relaxed) {
                let _ = cmd_tx.try_send(AudioCommand::StreamFailed);
            }
        },
        None,
    )?;
    Ok(stream)
}

#[allow(clippy::too_many_arguments)]
fn decode_media_source_loop(
    source: Box<dyn MediaSource>,
    mut seek_upgrade: Option<FullFileReady>,
    mime_type: String,
    output_rate: Arc<AtomicU32>,
    rate_gen: Arc<AtomicU64>,
    generation: u64,
    duration_hint: Option<f64>,
    is_next_deck: bool,
    cancel: Arc<AtomicBool>,
    seek_slot: SeekSlot,
    ring: Arc<Mutex<SharedRing>>,
    dsp: Arc<Mutex<DspState>>,
    position_ms: Arc<AtomicU64>,
    duration_ms: Arc<AtomicU64>,
    buffering: Arc<AtomicBool>,
    event_tx: tokio::sync::mpsc::UnboundedSender<AudioEvent>,
) -> Result<()> {
    let mss = MediaSourceStream::new(source, Default::default());

    let mut hint = Hint::new();
    if mime_type.contains("mp4") || mime_type.contains("m4a") {
        hint.with_extension("m4a");
    } else if mime_type.contains("ogg") {
        hint.with_extension("ogg");
    } else if mime_type.contains("mpeg") || mime_type.contains("mp3") {
        hint.with_extension("mp3");
    } else if mime_type.contains("flac") {
        hint.with_extension("flac");
    }

    let probed = symphonia::default::get_probe().format(
        &hint,
        mss,
        &FormatOptions::default(),
        &MetadataOptions::default(),
    )?;

    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(|| anyhow!("No decodable audio track in stream"))?;

    let mut track_id = track.id;
    let src_rate = track.codec_params.sample_rate.unwrap_or(44100);
    let time_base = track.codec_params.time_base;
    let computed_dur = track
        .codec_params
        .n_frames
        .map(|n| n as f64 / src_rate as f64)
        .or(duration_hint)
        .unwrap_or(0.0);

    let computed_dur_ms = (computed_dur.max(0.0) * 1000.0) as u64;
    if computed_dur_ms > 0 {
        let mut r = ring.lock();
        if let Some(deck) = r.deck_mut(generation) {
            deck.duration_ms = computed_dur_ms;
        }
        if r.active.generation == generation {
            duration_ms.store(computed_dur_ms, Ordering::Relaxed);
        }
    }

    let mut decoder =
        symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default())?;

    let mut started_notified = is_next_deck;
    let mut target_rate = output_rate.load(Ordering::Relaxed);
    let mut seen_rate_gen = rate_gen.load(Ordering::Relaxed);
    let mut resampler = StereoResampler::new(src_rate, target_rate);
    let mut reached_eof = false;

    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(());
        }

        // Detect mid-track output device sample-rate changes and re-sync decoder cleanly
        let cur_rate_gen = rate_gen.load(Ordering::Relaxed);
        if cur_rate_gen != seen_rate_gen {
            seen_rate_gen = cur_rate_gen;
            target_rate = output_rate.load(Ordering::Relaxed);
            resampler.reset(src_rate, target_rate);
            let cur_secs = position_ms.load(Ordering::Relaxed) as f64 / 1000.0;
            let mut slot = seek_slot.lock();
            if slot.is_none() {
                *slot = Some(cur_secs);
            }
        }

        // Check for latest seek request (also handles initial resume seek on active deck)
        let pending_seek = seek_slot.lock().take();
        if let Some(mut target_secs) = pending_seek {
            // If currently on non-seekable HybridInstantSource, upgrade once to the seekable backing source
            if let Some(ready) = seek_upgrade.as_ref() {
                let (lock, cvar) = &**ready;
                let mut guard = lock.lock();
                while guard.is_none() && !cancel.load(Ordering::Relaxed) {
                    cvar.wait_for(&mut guard, std::time::Duration::from_millis(80));
                }
                let outcome = guard.clone();
                drop(guard);
                if cancel.load(Ordering::Relaxed) {
                    return Ok(());
                }
                let upgraded_src: Option<Box<dyn MediaSource>> = match outcome {
                    Some(HybridReady::LocalFile(path)) => std::fs::File::open(&path)
                        .ok()
                        .map(|f| Box::new(f) as Box<dyn MediaSource>),
                    Some(HybridReady::HttpFallback { url, user_agent }) => {
                        HttpRangeSource::open(url, user_agent, cancel.clone())
                            .ok()
                            .map(|s| Box::new(s) as Box<dyn MediaSource>)
                    }
                    _ => None,
                };
                if let Some(src) = upgraded_src {
                    let full_mss = MediaSourceStream::new(src, Default::default());
                    if let Ok(new_probed) = symphonia::default::get_probe().format(
                        &hint,
                        full_mss,
                        &FormatOptions::default(),
                        &MetadataOptions::default(),
                    ) {
                        if let Some(new_tr) = new_probed
                            .format
                            .tracks()
                            .iter()
                            .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
                        {
                            if let Ok(new_dec) = symphonia::default::get_codecs()
                                .make(&new_tr.codec_params, &DecoderOptions::default())
                            {
                                track_id = new_tr.id;
                                decoder = new_dec;
                                format = new_probed.format;
                                seek_upgrade = None;
                            }
                        }
                    }
                }
                // Pick up any newer seek target submitted while waiting for the backing file
                if let Some(newer) = seek_slot.lock().take() {
                    target_secs = newer;
                }
            }

            let secs_u = target_secs.max(0.0).floor() as u64;
            let frac = target_secs.max(0.0) - secs_u as f64;
            if let Ok(seeked) = format.seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time: Time::new(secs_u, frac),
                    track_id: Some(track_id),
                },
            ) {
                let actual_secs = time_base
                    .map(|tb| {
                        let t = tb.calc_time(seeked.actual_ts);
                        t.seconds as f64 + t.frac
                    })
                    .filter(|s| s.is_finite() && *s >= 0.0)
                    .unwrap_or_else(|| target_secs.max(0.0));
                decoder.reset();
                resampler.reset(src_rate, target_rate);
                dsp.lock().reset_filters();
                let mut r = ring.lock();
                if let Some(deck) = r.deck_mut(generation) {
                    deck.samples.clear();
                    deck.eof = false;
                    deck.position_frames = (actual_secs * target_rate as f64) as u64;
                    deck.frac_pos = 0.0;
                    reached_eof = false;
                } else {
                    return Ok(());
                }
                if r.active.generation == generation {
                    position_ms.store((actual_secs * 1000.0) as u64, Ordering::Relaxed);
                }
            }
        }

        // After EOF on active deck, stay alive until ring drains so seeks near track end still work
        if reached_eof {
            let drained = {
                let r = ring.lock();
                r.active.generation != generation || r.active.samples.len() < 2
            };
            if drained {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
            continue;
        }

        // Allow generous headroom (~14s) so up to 12s crossfades never starve
        let max_ring_samples = (target_rate as usize) * 2 * 14;
        loop {
            if cancel.load(Ordering::Relaxed)
                || seek_slot.lock().is_some()
                || rate_gen.load(Ordering::Relaxed) != seen_rate_gen
            {
                break;
            }
            let Some(len) = ring.lock().deck_len(generation) else {
                return Ok(());
            };
            if len <= max_ring_samples {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }

        if cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        if seek_slot.lock().is_some() || rate_gen.load(Ordering::Relaxed) != seen_rate_gen {
            continue;
        }

        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymphoniaError::IoError(ref e))
                if e.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                if cancel.load(Ordering::Relaxed) {
                    return Ok(());
                }
                let is_active = {
                    let mut r = ring.lock();
                    if let Some(deck) = r.deck_mut(generation) {
                        deck.eof = true;
                        r.active.generation == generation
                    } else {
                        return Ok(());
                    }
                };
                if is_active {
                    reached_eof = true;
                    continue;
                }
                return Ok(());
            }
            Err(SymphoniaError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(e) => {
                if cancel.load(Ordering::Relaxed) {
                    return Ok(());
                }
                return Err(e.into());
            }
        };

        if packet.track_id() != track_id {
            continue;
        }

        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(e) => return Err(e.into()),
        };

        let spec = *decoded.spec();
        let ch = spec.channels.count().max(1);
        let frames = decoded.frames();
        let mut sample_buf = SampleBuffer::<f32>::new(frames as u64, spec);
        sample_buf.copy_interleaved_ref(decoded);
        let interleaved = sample_buf.samples();

        // Downmix/upmix to stereo
        let mut stereo = Vec::with_capacity(frames * 2);
        for f in 0..frames {
            if ch == 1 {
                let s = interleaved[f];
                stereo.push(s);
                stereo.push(s);
            } else {
                stereo.push(interleaved[f * ch]);
                stereo.push(interleaved[f * ch + 1]);
            }
        }

        let output_stereo = resampler.process(&stereo, spec.rate, target_rate);

        {
            let mut r = ring.lock();
            let Some(deck) = r.deck_mut(generation) else {
                return Ok(());
            };
            deck.samples.extend(output_stereo);
        }

        if !started_notified {
            started_notified = true;
            buffering.store(false, Ordering::Relaxed);
            if let Some(tb) = time_base {
                let ts = tb.calc_time(packet.ts());
                let ms = ts.seconds * 1000 + (ts.frac * 1000.0) as u64;
                if ms > 0 {
                    let mut r = ring.lock();
                    if r.active.generation == generation {
                        r.active.position_frames = (ms * target_rate as u64) / 1000;
                        position_ms.store(ms, Ordering::Relaxed);
                    }
                }
            }
            let _ = event_tx.send(AudioEvent::Started {
                generation,
                duration_secs: computed_dur,
            });
        }
    }
}

/// Convert YouTube `loudnessDb` into a safe linear multiplier targeting `target_lufs`.
pub fn compute_loudness_gain(loudness_db: Option<f32>, enabled: bool, target_lufs: f32) -> f32 {
    if !enabled {
        return 1.0;
    }
    let Some(yt_db) = loudness_db else {
        return 1.0;
    };
    // YouTube's loudnessDb is relative to -14 LUFS (positive = louder than -14 LUFS)
    let delta_db = (target_lufs + 14.0) - yt_db;
    let clamped_db = delta_db.clamp(-12.0, 6.0);
    10f32.powf(clamped_db / 20.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stateful_cubic_resampler_maintains_high_snr_across_packets() {
        let src_rate = 44100u32;
        let dst_rate = 48000u32;
        let freq = 1000.0f64;
        let mut resampler = StereoResampler::new(src_rate, dst_rate);

        let mut all_out = Vec::new();
        let total_frames = 1024 * 12;
        for chunk_start in (0..total_frames).step_by(1024) {
            let mut stereo = Vec::with_capacity(1024 * 2);
            for i in 0..1024 {
                let n = (chunk_start + i) as f64;
                let s = (2.0 * std::f64::consts::PI * freq * n / src_rate as f64).sin() as f32;
                stereo.push(s);
                stereo.push(s);
            }
            all_out.extend(resampler.process(&stereo, src_rate, dst_rate));
        }

        let out_frames = all_out.len() / 2;
        assert!(out_frames > 10_000);
        // Measure SNR in steady-state middle region (skipping initial/final edge frames)
        let mut sig_pow = 0.0f64;
        let mut err_pow = 0.0f64;
        for i in 500..(out_frames - 500) {
            let expected =
                (2.0 * std::f64::consts::PI * freq * i as f64 / dst_rate as f64).sin();
            let actual = all_out[i * 2] as f64;
            sig_pow += expected * expected;
            err_pow += (actual - expected).powi(2);
        }
        let snr_db = 10.0 * (sig_pow / err_pow.max(1e-12)).log10();
        assert!(snr_db > 55.0, "expected SNR > 55 dB, got {snr_db:.1} dB");
    }

    #[test]
    fn soft_limiter_stays_linear_below_knee_and_bounded() {
        assert!((soft_limit(0.5) - 0.5).abs() < 1e-6);
        assert!(soft_limit(2.5) <= 1.0 && soft_limit(2.5) > 0.92);
        assert!(soft_limit(-2.5) >= -1.0 && soft_limit(-2.5) < -0.92);
        assert_eq!(soft_limit(f32::NAN), 0.0);
    }

    #[test]
    fn loudness_gain_attenuates_loud_tracks_and_respects_disabled() {
        assert_eq!(compute_loudness_gain(Some(4.0), false, -14.0), 1.0);
        assert!(compute_loudness_gain(Some(4.0), true, -14.0) < 0.7);
        assert!(compute_loudness_gain(Some(-4.0), true, -14.0) > 1.5);
    }
}
