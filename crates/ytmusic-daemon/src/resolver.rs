use crate::audio::{new_full_file_ready, FullFileReady};
use anyhow::{anyhow, Result};
use chrono::Utc;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, OnceLock};
use ytmusic_core::config::AppConfig;
use ytmusic_core::db::AppDb;
use ytmusic_core::innertube::InnerTubeClient;
use ytmusic_core::models::{AudioQuality, StreamInfo};
use ytmusic_core::{audio_cache_dir, bin_dir};
use tokio::sync::{Notify, Semaphore};
use tracing::{info, warn};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn in_flight_map() -> &'static Mutex<HashMap<String, Arc<Notify>>> {
    static MAP: OnceLock<Mutex<HashMap<String, Arc<Notify>>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

fn prefetch_semaphore() -> &'static Semaphore {
    static SEM: OnceLock<Semaphore> = OnceLock::new();
    SEM.get_or_init(|| Semaphore::new(2))
}

pub enum ResolvedAudio {
    Direct(StreamInfo),
    Hybrid {
        head_bytes: Vec<u8>,
        total_len: u64,
        full_path: PathBuf,
        ready: FullFileReady,
        info: StreamInfo,
    },
}

/// Resolves playable M4A/AAC audio with Spotify-speed cold start:
/// 1. Local disk cache hit -> <1 ms.
/// 2. Pure-Rust IOS itag 140 1 MB head (~64s of audio in ~200 ms) + parallel bit-identical
///    `yt-dlp --fixup never -f 140` background completion so playback begins immediately with zero 403s.
/// 3. Fallback to full `yt-dlp` (with account cookies if needed) for restricted tracks.
pub struct StreamResolver;

impl StreamResolver {
    pub fn ytdlp_path(config: &AppConfig) -> Option<PathBuf> {
        if let Some(custom) = &config.custom_ytdlp_path {
            let p = PathBuf::from(custom);
            if p.exists() {
                return Some(p);
            }
        }
        let managed = bin_dir().join(if cfg!(windows) { "yt-dlp.exe" } else { "yt-dlp" });
        if managed.exists() {
            return Some(managed);
        }
        let probe = if cfg!(windows) { "yt-dlp.exe" } else { "yt-dlp" };
        if let Ok(paths) = std::env::var("PATH") {
            for dir in std::env::split_paths(&paths) {
                let candidate = dir.join(probe);
                if candidate.exists() {
                    return Some(candidate);
                }
            }
        }
        None
    }

    pub fn is_cached(video_id: &str) -> bool {
        let p = audio_cache_dir().join(format!("{video_id}.m4a"));
        std::fs::metadata(&p)
            .map(|m| m.len() > 16_384)
            .unwrap_or(false)
    }

    /// Background low-concurrency pre-cache (skips if already cached or already downloading).
    pub async fn prewarm(video_id: String, client: InnerTubeClient, config: AppConfig) {
        if Self::is_cached(&video_id) {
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
        let _ = Self::resolve(&video_id, &client, &config, false).await;
    }

    /// Ultra-fast foreground resolver used when the user clicks Play or Next.
    pub async fn resolve_instant(
        video_id: &str,
        client: &InnerTubeClient,
        config: &AppConfig,
    ) -> Result<ResolvedAudio> {
        let cached_file = audio_cache_dir().join(format!("{video_id}.m4a"));

        // 0. Instant local disk cache hit (<1ms!)
        if let Some(hit) = load_local_cached_stream(video_id, &cached_file) {
            info!("Instant cache hit for {video_id}");
            return Ok(ResolvedAudio::Direct(hit));
        }

        // 1. Two-stage bit-exact instant start (~200-350ms to first audio frame!)
        if config.prefer_ytdlp_fallback && Self::ytdlp_path(config).is_some() {
            match client.fetch_ios_instant_head(video_id).await {
                Ok((head_bytes, total_len, mut info)) => {
                    // If the entire track fits in the 1 MB head (short tracks <64s), cache it immediately!
                    if head_bytes.len() as u64 >= total_len {
                        let _ = std::fs::write(&cached_file, &head_bytes);
                        info.url = format!("file://{}", cached_file.to_string_lossy());
                        if let Ok(db) = AppDb::open() {
                            let _ = db.set_cached_stream(&info);
                        }
                        info!("Instant full-track hit for {video_id} ({} bytes)", head_bytes.len());
                        return Ok(ResolvedAudio::Direct(info));
                    }

                    // Kick off bit-identical full download in background while first 64s play immediately
                    let ready = new_full_file_ready();
                    let ready_bg = ready.clone();
                    let vid_bg = video_id.to_string();
                    let client_bg = client.clone();
                    let cfg_bg = config.clone();
                    tokio::spawn(async move {
                        let res = Self::resolve(&vid_bg, &client_bg, &cfg_bg, false)
                            .await
                            .map(|_| ())
                            .map_err(|e| e.to_string());
                        let (lock, cvar) = &*ready_bg;
                        *lock.lock() = Some(res);
                        cvar.notify_all();
                    });

                    info!(
                        "Instant hybrid playback ready for {video_id} (head={}KB / total={}KB)",
                        head_bytes.len() / 1024,
                        total_len / 1024
                    );
                    return Ok(ResolvedAudio::Hybrid {
                        head_bytes,
                        total_len,
                        full_path: cached_file,
                        ready,
                        info,
                    });
                }
                Err(e) => {
                    warn!("IOS instant head unavailable for {video_id} ({e}); falling back to full yt-dlp");
                }
            }
        }

        // 2. Standard full resolution fallback
        let stream = Self::resolve(video_id, client, config, false).await?;
        Ok(ResolvedAudio::Direct(stream))
    }

    pub async fn resolve(
        video_id: &str,
        client: &InnerTubeClient,
        config: &AppConfig,
        bypass_cache: bool,
    ) -> Result<StreamInfo> {
        let cached_file = audio_cache_dir().join(format!("{video_id}.m4a"));

        if !bypass_cache {
            if let Some(hit) = load_local_cached_stream(video_id, &cached_file) {
                return Ok(hit);
            }
        }

        let maybe_waiter = {
            let mut map = in_flight_map().lock();
            if let Some(existing) = map.get(video_id) {
                Some(existing.clone())
            } else {
                map.insert(video_id.to_string(), Arc::new(Notify::new()));
                None
            }
        };

        if let Some(notify) = maybe_waiter {
            notify.notified().await;
            if let Some(hit) = load_local_cached_stream(video_id, &cached_file) {
                return Ok(hit);
            }
        }

        let res = Self::resolve_uncached(video_id, client, config).await;

        if let Some(notify) = in_flight_map().lock().remove(video_id) {
            notify.notify_waiters();
        }

        res
    }

    async fn resolve_uncached(
        video_id: &str,
        client: &InnerTubeClient,
        config: &AppConfig,
    ) -> Result<StreamInfo> {
        if config.prefer_ytdlp_fallback {
            if let Some(ytdlp) = Self::ytdlp_path(config) {
                let vid = video_id.to_string();
                let quality = config.audio_quality.clone();
                let cache_limit_mb = config.cache_limit_mb.max(64);
                let netscape_cookies = client
                    .auth_session()
                    .filter(|a| a.is_valid())
                    .map(|a| a.to_netscape_cookie_jar());

                let res = tokio::task::spawn_blocking(move || {
                    match download_via_ytdlp(&ytdlp, &vid, &quality, None) {
                        Ok(s) => {
                            enforce_audio_cache_limit(cache_limit_mb);
                            Ok(s)
                        }
                        Err(unauth_err) => {
                            if let Some(jar) = netscape_cookies {
                                warn!("Unauthenticated yt-dlp download failed for {vid} ({unauth_err}); retrying with account cookies");
                                let s = download_via_ytdlp(&ytdlp, &vid, &quality, Some(jar))?;
                                enforce_audio_cache_limit(cache_limit_mb);
                                Ok(s)
                            } else {
                                Err(unauth_err)
                            }
                        }
                    }
                })
                .await?;

                match res {
                    Ok(stream) => {
                        info!(
                            "Cached {video_id} via yt-dlp ({} kbps {})",
                            stream.bitrate / 1000,
                            stream.codec
                        );
                        if let Ok(db) = AppDb::open() {
                            let _ = db.set_cached_stream(&stream);
                        }
                        return Ok(stream);
                    }
                    Err(e) => {
                        warn!("yt-dlp resolution failed for {video_id}: {e}");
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
                    "Resolved {video_id} via native InnerTube ({} kbps {})",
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

fn load_local_cached_stream(video_id: &str, cached_file: &PathBuf) -> Option<StreamInfo> {
    let meta = std::fs::metadata(cached_file).ok()?;
    if meta.len() <= 16_384 {
        return None;
    }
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

fn download_via_ytdlp(
    ytdlp: &PathBuf,
    video_id: &str,
    quality: &AudioQuality,
    netscape_cookies: Option<String>,
) -> Result<StreamInfo> {
    // Keep itag 140 primary with `--fixup never` so full file is 100% bit-identical to IOS 1 MB instant head!
    let format_selector = match quality {
        AudioQuality::Low => "139/140/bestaudio[ext=m4a]",
        AudioQuality::Normal | AudioQuality::High => "140/141/bestaudio[ext=m4a]",
    };

    let final_path = audio_cache_dir().join(format!("{video_id}.m4a"));
    let temp_path =
        audio_cache_dir().join(format!("{video_id}.{}.part.m4a", uuid::Uuid::new_v4()));

    let cookie_temp = if let Some(jar) = netscape_cookies {
        let p = ytmusic_core::data_dir().join(format!(".yt_ck_{}.tmp", uuid::Uuid::new_v4()));
        std::fs::write(&p, jar)?;
        Some(p)
    } else {
        None
    };

    let mut cmd = Command::new(ytdlp);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    cmd.args([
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
        format_selector,
        "-o",
    ]);
    cmd.arg(&temp_path);

    if let Some(ref cp) = cookie_temp {
        cmd.args([
            "--extractor-args",
            "youtube:player_client=tv,web_safari,mweb",
            "--cookies",
        ]);
        cmd.arg(cp);
    }
    cmd.arg(format!("https://www.youtube.com/watch?v={video_id}"));

    let output = cmd.output();

    if let Some(cp) = cookie_temp {
        if let Ok(meta) = std::fs::metadata(&cp) {
            let _ = std::fs::write(&cp, vec![0u8; meta.len() as usize]);
        }
        let _ = std::fs::remove_file(&cp);
    }

    let output = output?;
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

    Ok(StreamInfo {
        video_id: video_id.to_string(),
        url: format!("file://{}", final_path.to_string_lossy()),
        mime_type: "audio/mp4".to_string(),
        bitrate: match quality {
            AudioQuality::Low => 48_000,
            AudioQuality::Normal | AudioQuality::High => 128_000,
        },
        sample_rate: 44100,
        loudness_db: None,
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
    let mut files: Vec<(PathBuf, u64, std::time::SystemTime)> = entries
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if p.extension().and_then(|s| s.to_str()) != Some("m4a") {
                return None;
            }
            let meta = e.metadata().ok()?;
            let mtime = meta
                .modified()
                .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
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
