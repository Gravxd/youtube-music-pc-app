use crate::audio::{new_full_file_ready, FullFileReady, HybridReady};
use anyhow::{anyhow, Result};
use chrono::Utc;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::{watch, Semaphore};
use tracing::{debug, info, warn};
use ytmusic_core::config::AppConfig;
use ytmusic_core::db::AppDb;
use ytmusic_core::innertube::InnerTubeClient;
use ytmusic_core::models::{is_valid_video_id, AudioQuality, StreamInfo};
use ytmusic_core::secrets::secure_remove_file;
use ytmusic_core::ytdlp::{
    apply_restricted_env_tokio, ensure_ytdlp_installed, find_ytdlp_path,
    verify_managed_ytdlp_integrity,
};
use ytmusic_core::audio_cache_dir;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const YTDLP_TIMEOUT: Duration = Duration::from_secs(45);
const NEGATIVE_CACHE_TTL: Duration = Duration::from_secs(30);

type InFlightResult = Result<StreamInfo, String>;
type InFlightMap = HashMap<String, (u64, watch::Receiver<Option<InFlightResult>>)>;

static NEXT_FLIGHT_ID: AtomicU64 = AtomicU64::new(1);
static RATE_LIMIT_UNTIL_EPOCH: AtomicU64 = AtomicU64::new(0);
static YTDLP_AUTOINSTALL_BACKOFF_EPOCH: AtomicU64 = AtomicU64::new(0);

fn in_flight_map() -> &'static Mutex<InFlightMap> {
    static MAP: OnceLock<Mutex<InFlightMap>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

fn negative_cache() -> &'static Mutex<HashMap<String, (Instant, String)>> {
    static MAP: OnceLock<Mutex<HashMap<String, (Instant, String)>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

fn prefetch_semaphore() -> &'static Semaphore {
    static SEM: OnceLock<Semaphore> = OnceLock::new();
    SEM.get_or_init(|| Semaphore::new(2))
}

fn foreground_semaphore() -> &'static Semaphore {
    static SEM: OnceLock<Semaphore> = OnceLock::new();
    SEM.get_or_init(|| Semaphore::new(3))
}

/// Ensures an in-flight entry is always removed (by identity) and waiters are always notified,
/// even if the resolving task is cancelled or panics.
struct InFlightGuard {
    video_id: String,
    flight_id: u64,
    tx: watch::Sender<Option<InFlightResult>>,
    completed: bool,
}

impl InFlightGuard {
    fn finish(mut self, res: InFlightResult) {
        self.completed = true;
        let _ = self.tx.send(Some(res));
        let mut map = in_flight_map().lock();
        if map.get(&self.video_id).is_some_and(|(id, _)| *id == self.flight_id) {
            map.remove(&self.video_id);
        }
    }
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        if !self.completed {
            let _ = self.tx.send(Some(Err("Resolution cancelled".to_string())));
            let mut map = in_flight_map().lock();
            if map.get(&self.video_id).is_some_and(|(id, _)| *id == self.flight_id) {
                map.remove(&self.video_id);
            }
        }
    }
}

/// RAII guard that zeroes in-place and deletes an ephemeral cookie jar even on timeout or cancellation.
struct EphemeralCookieGuard(PathBuf);

impl Drop for EphemeralCookieGuard {
    fn drop(&mut self) {
        let _ = secure_remove_file(&self.0);
    }
}

/// Assigns child processes to a kill-on-close Windows Job Object so yt-dlp cannot survive daemon death.
#[cfg(windows)]
fn attach_kill_on_close_job(pid: u32) -> Option<JobHandle> {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_SET_QUOTA, PROCESS_TERMINATE};

    unsafe {
        let job = CreateJobObjectW(None, None).ok()?;
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const core::ffi::c_void,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
        .is_err()
        {
            let _ = CloseHandle(job);
            return None;
        }
        let proc: HANDLE = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, false, pid).ok()?;
        let assigned = AssignProcessToJobObject(job, proc).is_ok();
        let _ = CloseHandle(proc);
        if assigned {
            Some(JobHandle(job))
        } else {
            let _ = CloseHandle(job);
            None
        }
    }
}

#[cfg(windows)]
struct JobHandle(windows::Win32::Foundation::HANDLE);

#[cfg(windows)]
unsafe impl Send for JobHandle {}

#[cfg(windows)]
impl Drop for JobHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

fn is_auth_required_error(stderr: &str) -> bool {
    let lower = stderr.to_lowercase();
    lower.contains("sign in")
        || lower.contains("confirm your age")
        || lower.contains("login required")
        || lower.contains("members-only")
        || lower.contains("private video")
        || lower.contains("use --cookies")
}

fn is_rate_limit_error(err: &str) -> bool {
    let lower = err.to_lowercase();
    lower.contains("http error 429")
        || lower.contains("too many requests")
        || lower.contains("http 429")
}

fn record_rate_limit_backoff() {
    let until = Utc::now().timestamp().saturating_add(45) as u64;
    RATE_LIMIT_UNTIL_EPOCH.store(until, Ordering::Relaxed);
}

fn check_rate_limit_cooldown() -> Result<()> {
    let until = RATE_LIMIT_UNTIL_EPOCH.load(Ordering::Relaxed);
    let now = Utc::now().timestamp().max(0) as u64;
    if until > now {
        return Err(anyhow!(
            "YouTube rate limit active — retrying in {}s",
            until - now
        ));
    }
    Ok(())
}

pub enum ResolvedAudio {
    Direct(StreamInfo),
    Hybrid {
        head_bytes: Vec<u8>,
        total_len: u64,
        ready: FullFileReady,
        info: StreamInfo,
    },
}

/// Resolves playable M4A/AAC audio with fast cold starts:
/// 1. Local disk cache hit -> <1 ms.
/// 2. Pure-Rust IOS 1 MB head + parallel bit-identical `yt-dlp --fixup never -f <itag>`
///    background completion (with HTTP range fallback if yt-dlp fails).
/// 3. Fallback to full `yt-dlp` (attaching account cookies only on explicit auth errors) or native InnerTube.
pub struct StreamResolver;

impl StreamResolver {
    pub fn ytdlp_path(config: &AppConfig) -> Option<PathBuf> {
        find_ytdlp_path(config)
    }

    async fn ensure_ytdlp_for_playback(config: &AppConfig) -> Option<PathBuf> {
        if let Some(p) = Self::ytdlp_path(config) {
            return Some(p);
        }
        if !config.prefer_ytdlp_fallback {
            return None;
        }
        let now = Utc::now().timestamp().max(0) as u64;
        if YTDLP_AUTOINSTALL_BACKOFF_EPOCH.load(Ordering::Relaxed) > now {
            return None;
        }
        info!("yt-dlp not found; auto-installing verified release for first-run playback");
        let ua = format!("YTMDesktop/{}", env!("CARGO_PKG_VERSION"));
        match ensure_ytdlp_installed(&ua).await {
            Ok(_) => Self::ytdlp_path(config),
            Err(e) => {
                warn!("Automatic yt-dlp setup failed: {e}");
                YTDLP_AUTOINSTALL_BACKOFF_EPOCH.store(now.saturating_add(300), Ordering::Relaxed);
                None
            }
        }
    }

    pub fn is_cached(video_id: &str) -> bool {
        if !is_valid_video_id(video_id) {
            return false;
        }
        let p = audio_cache_dir().join(format!("{video_id}.m4a"));
        std::fs::metadata(&p)
            .map(|m| m.len() > 16_384)
            .unwrap_or(false)
    }

    /// Background low-concurrency pre-cache (skips if already cached, in-flight, or rate-limited;
    /// never uses account cookies).
    pub async fn prewarm(video_id: String, client: InnerTubeClient, config: AppConfig) {
        if !is_valid_video_id(&video_id) || Self::is_cached(&video_id) {
            return;
        }
        if check_rate_limit_cooldown().is_err() {
            return;
        }
        if in_flight_map().lock().contains_key(&video_id) {
            return;
        }
        let Ok(_permit) = prefetch_semaphore().acquire().await else {
            return;
        };
        if Self::is_cached(&video_id) {
            return;
        }
        let _ = Self::resolve_inner(&video_id, &client, &config, false, false, None, None).await;
    }

    /// Ultra-fast foreground resolver used when the user clicks Play or Next.
    pub async fn resolve_instant(
        video_id: &str,
        client: &InnerTubeClient,
        config: &AppConfig,
    ) -> Result<ResolvedAudio> {
        if !is_valid_video_id(video_id) {
            return Err(anyhow!("Invalid video ID"));
        }

        let cached_file = audio_cache_dir().join(format!("{video_id}.m4a"));

        // 0. Instant local disk cache hit (<1ms!)
        if let Some(hit) = load_local_cached_stream(video_id, &cached_file) {
            debug!("Instant cache hit for {video_id}");
            return Ok(ResolvedAudio::Direct(hit));
        }

        // 1. Two-stage bit-exact instant start (~200-350ms to first audio frame!)
        if config.prefer_ytdlp_fallback && Self::ensure_ytdlp_for_playback(config).await.is_some() {
            match client
                .fetch_ios_instant_head(video_id, &config.audio_quality)
                .await
            {
                Ok((head_bytes, total_len, matched_itag, mut info)) => {
                    // Short tracks (<1 MB) finish immediately: write atomically and cache
                    if head_bytes.len() as u64 >= total_len {
                        let tmp = audio_cache_dir().join(format!(
                            "{video_id}.{}.tmp.m4a",
                            uuid::Uuid::new_v4()
                        ));
                        if std::fs::write(&tmp, &head_bytes).is_ok() {
                            let _ = std::fs::remove_file(&cached_file);
                            if std::fs::rename(&tmp, &cached_file).is_ok() {
                                info.url = format!("file://{}", cached_file.to_string_lossy());
                                if let Ok(db) = AppDb::open() {
                                    let _ = db.set_cached_stream(&info);
                                }
                                debug!(
                                    "Instant full-track hit for {video_id} ({} bytes)",
                                    head_bytes.len()
                                );
                                return Ok(ResolvedAudio::Direct(info));
                            } else {
                                let _ = std::fs::remove_file(&tmp);
                            }
                        }
                    }

                    // Download the exact same itag in background so bytes >= 1 MB are bit-identical.
                    let ready = new_full_file_ready();
                    let ready_bg = ready.clone();
                    let vid_bg = video_id.to_string();
                    let client_bg = client.clone();
                    let cfg_bg = config.clone();
                    let loudness_bg = info.loudness_db;
                    let expected_len = total_len;
                    tokio::spawn(async move {
                        let outcome = match Self::resolve_inner(
                            &vid_bg,
                            &client_bg,
                            &cfg_bg,
                            false,
                            true,
                            Some(matched_itag),
                            loudness_bg,
                        )
                        .await
                        {
                            Ok(stream) => {
                                if let Some(local) = stream.url.strip_prefix("file://") {
                                    let p = PathBuf::from(local);
                                    let file_len = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
                                    if file_len == expected_len {
                                        HybridReady::LocalFile(p)
                                    } else {
                                        // Length mismatch: never splice mismatched bitstreams; fall back to HTTP range
                                        warn!(
                                            "Hybrid file size mismatch (expected {expected_len}, got {file_len}); falling back to direct stream"
                                        );
                                        match client_bg
                                            .resolve_direct_audio_stream(&vid_bg, &cfg_bg.audio_quality)
                                            .await
                                        {
                                            Ok(direct) => HybridReady::HttpFallback {
                                                url: direct.url,
                                                user_agent: direct.user_agent,
                                            },
                                            Err(e) => HybridReady::Failed(e.to_string()),
                                        }
                                    }
                                } else {
                                    HybridReady::HttpFallback {
                                        url: stream.url,
                                        user_agent: stream.user_agent,
                                    }
                                }
                            }
                            Err(e) => HybridReady::Failed(e.to_string()),
                        };
                        let (lock, cvar) = &*ready_bg;
                        *lock.lock() = Some(outcome);
                        cvar.notify_all();
                    });

                    debug!(
                        "Instant hybrid playback ready for {video_id} (itag={matched_itag}, head={}KB / total={}KB)",
                        head_bytes.len() / 1024,
                        total_len / 1024
                    );
                    return Ok(ResolvedAudio::Hybrid {
                        head_bytes,
                        total_len,
                        ready,
                        info,
                    });
                }
                Err(e) => {
                    debug!("IOS instant head unavailable ({e}); falling back to standard resolver");
                }
            }
        }

        // 2. Standard full resolution fallback
        let stream = Self::resolve_inner(video_id, client, config, false, true, None, None).await?;
        Ok(ResolvedAudio::Direct(stream))
    }

    async fn resolve_inner(
        video_id: &str,
        client: &InnerTubeClient,
        config: &AppConfig,
        bypass_cache: bool,
        allow_cookies: bool,
        exact_itag: Option<u64>,
        loudness_hint: Option<f32>,
    ) -> Result<StreamInfo> {
        if !is_valid_video_id(video_id) {
            return Err(anyhow!("Invalid video ID"));
        }

        let cached_file = audio_cache_dir().join(format!("{video_id}.m4a"));

        if !bypass_cache {
            if let Some(hit) = load_local_cached_stream(video_id, &cached_file) {
                return Ok(hit);
            }
        }

        // Check short negative cache to avoid retry storms on broken/rate-limited videos
        {
            let mut neg = negative_cache().lock();
            neg.retain(|_, (at, _)| at.elapsed() < NEGATIVE_CACHE_TTL);
            if let Some((_, reason)) = neg.get(video_id) {
                return Err(anyhow!("{reason}"));
            }
        }

        enum FlightSlot {
            Leader(InFlightGuard),
            Waiter(watch::Receiver<Option<InFlightResult>>),
        }

        // Deduplicate concurrent requests for the same video_id via watch channel
        let slot = {
            let mut map = in_flight_map().lock();
            if let Some((_, rx)) = map.get(video_id) {
                FlightSlot::Waiter(rx.clone())
            } else {
                let (tx, rx) = watch::channel(None);
                let flight_id = NEXT_FLIGHT_ID.fetch_add(1, Ordering::Relaxed);
                map.insert(video_id.to_string(), (flight_id, rx));
                FlightSlot::Leader(InFlightGuard {
                    video_id: video_id.to_string(),
                    flight_id,
                    tx,
                    completed: false,
                })
            }
        };

        match slot {
            FlightSlot::Leader(guard) => {
                let res = Self::resolve_uncached(
                    video_id,
                    client,
                    config,
                    allow_cookies,
                    exact_itag,
                    loudness_hint,
                )
                .await;
                if let Err(ref e) = res {
                    let msg = e.to_string();
                    if is_rate_limit_error(&msg) {
                        record_rate_limit_backoff();
                    }
                    negative_cache()
                        .lock()
                        .insert(video_id.to_string(), (Instant::now(), msg.clone()));
                    guard.finish(Err(msg));
                } else if let Ok(ref s) = res {
                    guard.finish(Ok(s.clone()));
                }
                res
            }
            FlightSlot::Waiter(mut rx) => {
                let waited = tokio::time::timeout(YTDLP_TIMEOUT + Duration::from_secs(5), async {
                    loop {
                        if let Some(val) = rx.borrow().clone() {
                            return val;
                        }
                        if rx.changed().await.is_err() {
                            return Err("In-flight resolution dropped".to_string());
                        }
                    }
                })
                .await;

                match waited {
                    Ok(Ok(stream)) => Ok(stream),
                    Ok(Err(msg)) => Err(anyhow!("{msg}")),
                    Err(_) => Err(anyhow!("Timed out waiting for stream resolution")),
                }
            }
        }
    }

    async fn resolve_uncached(
        video_id: &str,
        client: &InnerTubeClient,
        config: &AppConfig,
        allow_cookies: bool,
        exact_itag: Option<u64>,
        loudness_hint: Option<f32>,
    ) -> Result<StreamInfo> {
        check_rate_limit_cooldown()?;

        if config.prefer_ytdlp_fallback {
            if let Some(ytdlp) = Self::ensure_ytdlp_for_playback(config).await {
                let _permit = foreground_semaphore()
                    .acquire()
                    .await
                    .map_err(|_| anyhow!("Resolver semaphore closed"))?;
                let cache_limit_mb = config.cache_limit_mb.max(64);

                let first = download_via_ytdlp(
                    &ytdlp,
                    video_id,
                    &config.audio_quality,
                    exact_itag,
                    None,
                    loudness_hint,
                )
                .await;

                let res = match first {
                    Ok(s) => {
                        tokio::task::spawn_blocking(move || {
                            enforce_audio_cache_limit(cache_limit_mb)
                        });
                        Ok(s)
                    }
                    Err(unauth_err) => {
                        let err_str = unauth_err.to_string();
                        if is_rate_limit_error(&err_str) {
                            record_rate_limit_backoff();
                            Err(unauth_err)
                        } else if allow_cookies && is_auth_required_error(&err_str) {
                            if let Some(jar) = client
                                .auth_session()
                                .filter(|a| a.is_valid())
                                .map(|a| a.to_netscape_cookie_jar())
                            {
                                debug!("Track requires authentication; retrying yt-dlp with ephemeral cookies");
                                let s = download_via_ytdlp(
                                    &ytdlp,
                                    video_id,
                                    &config.audio_quality,
                                    exact_itag,
                                    Some(jar),
                                    loudness_hint,
                                )
                                .await?;
                                tokio::task::spawn_blocking(move || {
                                    enforce_audio_cache_limit(cache_limit_mb)
                                });
                                Ok(s)
                            } else {
                                Err(unauth_err)
                            }
                        } else {
                            Err(unauth_err)
                        }
                    }
                };

                match res {
                    Ok(stream) => {
                        debug!(
                            "Cached track via yt-dlp ({} kbps {})",
                            stream.bitrate / 1000,
                            stream.codec
                        );
                        if let Ok(db) = AppDb::open() {
                            let _ = db.set_cached_stream(&stream);
                        }
                        return Ok(stream);
                    }
                    Err(e) => {
                        warn!("yt-dlp resolution failed: {e}");
                    }
                }
            }
        }

        match client
            .resolve_direct_audio_stream(video_id, &config.audio_quality)
            .await
        {
            Ok(stream) => {
                info!(
                    "Resolved stream via native InnerTube ({} kbps {})",
                    stream.bitrate / 1000,
                    stream.codec
                );
                if let Ok(db) = AppDb::open() {
                    let _ = db.set_cached_stream(&stream);
                }
                Ok(stream)
            }
            Err(e) => {
                if Self::ytdlp_path(config).is_none() {
                    Err(anyhow!(
                        "Could not resolve stream ({e}). Click 'Install yt-dlp' in Settings -> Audio for reliable playback."
                    ))
                } else {
                    Err(e)
                }
            }
        }
    }
}

fn touch_lru_mtime(path: &PathBuf) {
    if let Ok(file) = std::fs::OpenOptions::new().write(true).open(path) {
        let _ = file.set_modified(SystemTime::now());
    }
}

fn load_local_cached_stream(video_id: &str, cached_file: &PathBuf) -> Option<StreamInfo> {
    let meta = std::fs::metadata(cached_file).ok()?;
    if meta.len() <= 16_384 {
        return None;
    }
    touch_lru_mtime(cached_file);
    if let Ok(db) = AppDb::open() {
        if let Some(mut info) = db.get_cached_stream(video_id) {
            if info.url.starts_with("file://") {
                info.expires_at = Utc::now().timestamp() + 86400;
                return Some(info);
            }
        }
    }
    Some(StreamInfo {
        video_id: video_id.to_string(),
        url: format!("file://{}", cached_file.to_string_lossy()),
        mime_type: "audio/mp4".to_string(),
        bitrate: 128_000,
        sample_rate: 44100,
        loudness_db: None,
        duration_secs: None,
        codec: "AAC".to_string(),
        resolver: "cache".to_string(),
        expires_at: Utc::now().timestamp() + 86400,
        user_agent: None,
    })
}

async fn download_via_ytdlp(
    ytdlp: &PathBuf,
    video_id: &str,
    quality: &AudioQuality,
    exact_itag: Option<u64>,
    netscape_cookies: Option<String>,
    loudness_hint: Option<f32>,
) -> Result<StreamInfo> {
    let format_selector = match exact_itag {
        Some(itag) => itag.to_string(),
        None => match quality {
            AudioQuality::Low => "139/140/bestaudio[ext=m4a]".to_string(),
            AudioQuality::Normal => "140/bestaudio[ext=m4a]".to_string(),
            AudioQuality::High => "141/140/bestaudio[ext=m4a]".to_string(),
        },
    };

    let final_path = audio_cache_dir().join(format!("{video_id}.m4a"));
    let temp_path =
        audio_cache_dir().join(format!("{video_id}.{}.part.m4a", uuid::Uuid::new_v4()));

    let _cookie_guard = if let Some(jar) = netscape_cookies {
        let p = ytmusic_core::data_dir().join(format!(".yt_ck_{}.tmp", uuid::Uuid::new_v4()));
        std::fs::write(&p, jar)?;
        Some(EphemeralCookieGuard(p))
    } else {
        None
    };

    verify_managed_ytdlp_integrity(ytdlp)?;

    let mut cmd = tokio::process::Command::new(ytdlp);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    apply_restricted_env_tokio(&mut cmd);
    cmd.current_dir(audio_cache_dir());
    cmd.kill_on_drop(true);
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());

    cmd.args([
        "--ignore-config",
        "--no-plugin-dirs",
        "--no-playlist",
        "--no-warnings",
        "--no-part",
        "--no-mtime",
        "--no-write-subs",
        "--fixup",
        "never",
        "--concurrent-fragments",
        "4",
        "-f",
        &format_selector,
        "-o",
    ]);
    cmd.arg(&temp_path);

    if let Some(ref guard) = _cookie_guard {
        cmd.args([
            "--extractor-args",
            "youtube:player_client=tv,web_safari,mweb",
            "--cookies",
        ]);
        cmd.arg(&guard.0);
    }
    cmd.arg(format!("https://www.youtube.com/watch?v={video_id}"));

    let child = cmd.spawn()?;
    #[cfg(windows)]
    let _job = child.id().and_then(attach_kill_on_close_job);

    let output = match tokio::time::timeout(YTDLP_TIMEOUT, child.wait_with_output()).await {
        Ok(res) => res?,
        Err(_) => {
            let _ = std::fs::remove_file(&temp_path);
            return Err(anyhow!("yt-dlp timed out after {}s", YTDLP_TIMEOUT.as_secs()));
        }
    };

    if !output.status.success() || !temp_path.exists() {
        let _ = std::fs::remove_file(&temp_path);
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(anyhow!(
            "yt-dlp failed: {}",
            stderr.lines().last().unwrap_or("unknown error")
        ));
    }

    let _ = std::fs::remove_file(&final_path);
    if std::fs::rename(&temp_path, &final_path).is_err() {
        std::fs::copy(&temp_path, &final_path)?;
        let _ = std::fs::remove_file(&temp_path);
    }

    let bitrate = match exact_itag {
        Some(141) => 256_000,
        Some(139) => 48_000,
        Some(140) => 128_000,
        _ => match quality {
            AudioQuality::Low => 48_000,
            AudioQuality::Normal => 128_000,
            AudioQuality::High => 256_000,
        },
    };

    Ok(StreamInfo {
        video_id: video_id.to_string(),
        url: format!("file://{}", final_path.to_string_lossy()),
        mime_type: "audio/mp4".to_string(),
        bitrate,
        sample_rate: 44100,
        loudness_db: loudness_hint,
        duration_secs: None,
        codec: "AAC".to_string(),
        resolver: "yt-dlp".to_string(),
        expires_at: Utc::now().timestamp() + 86400,
        user_agent: None,
    })
}

fn enforce_audio_cache_limit(limit_mb: u64) {
    let limit_bytes = limit_mb.saturating_mul(1024 * 1024);
    let dir = audio_cache_dir();
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    let mut files: Vec<(PathBuf, u64, SystemTime)> = entries
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if p.extension().and_then(|s| s.to_str()) != Some("m4a") {
                return None;
            }
            let meta = e.metadata().ok()?;
            let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            Some((p, meta.len(), mtime))
        })
        .collect();

    let mut total: u64 = files.iter().map(|(_, len, _)| *len).sum();
    if total <= limit_bytes {
        return;
    }
    files.sort_by_key(|(_, _, mtime)| *mtime);
    for (path, len, _) in files {
        if total <= limit_bytes {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}
