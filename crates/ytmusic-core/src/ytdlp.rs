use crate::bin_dir;
use crate::config::AppConfig;
use anyhow::{anyhow, Result};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs::OpenOptions;
use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};
use tokio::sync::Mutex;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const MAX_YTDLP_BYTES: usize = 100 * 1024 * 1024;
const LOCK_STALE_SECS: u64 = 180;

#[derive(Debug, Clone, Serialize)]
pub struct YtdlpStatus {
    pub installed: bool,
    pub path: Option<String>,
    pub version: Option<String>,
}

fn install_mutex() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

pub fn bin_name() -> &'static str {
    if cfg!(windows) {
        "yt-dlp.exe"
    } else {
        "yt-dlp"
    }
}

/// Locates `yt-dlp` via custom path (non-UNC), managed app bin dir, or `PATH`.
pub fn find_ytdlp_path(config: &AppConfig) -> Option<PathBuf> {
    if let Some(custom) = &config.custom_ytdlp_path {
        let trimmed = custom.trim();
        if !trimmed.is_empty() && !trimmed.starts_with("\\\\") && !trimmed.starts_with("//") {
            let p = PathBuf::from(trimmed);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    let managed = bin_dir().join(bin_name());
    if managed.is_file() {
        return Some(managed);
    }
    if let Ok(paths) = std::env::var("PATH") {
        let probe = bin_name();
        for dir in std::env::split_paths(&paths) {
            let candidate = dir.join(probe);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

pub fn get_ytdlp_status_blocking() -> YtdlpStatus {
    let cfg = AppConfig::load_or_default().unwrap_or_default();
    if let Some(p) = find_ytdlp_path(&cfg) {
        let mut cmd = Command::new(&p);
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);
        let ver = cmd
            .arg("--version")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
        YtdlpStatus {
            installed: true,
            path: Some(p.to_string_lossy().to_string()),
            version: ver,
        }
    } else {
        YtdlpStatus {
            installed: false,
            path: None,
            version: None,
        }
    }
}

struct CrossProcessLock(PathBuf);

impl Drop for CrossProcessLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn try_acquire_lock_file(lock_path: &PathBuf) -> Option<CrossProcessLock> {
    if let Ok(meta) = std::fs::metadata(lock_path) {
        if let Ok(modified) = meta.modified() {
            if SystemTime::now()
                .duration_since(modified)
                .unwrap_or_default()
                > Duration::from_secs(LOCK_STALE_SECS)
            {
                let _ = std::fs::remove_file(lock_path);
            }
        }
    }
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(lock_path)
        .ok()
        .map(|_| CrossProcessLock(lock_path.clone()))
}

/// Ensures `yt-dlp` is available: returns immediately if already installed, waits if another
/// process is currently downloading it, or downloads and SHA-256 verifies the latest release.
pub async fn ensure_ytdlp_installed(user_agent: &str) -> Result<YtdlpStatus> {
    let cfg = AppConfig::load_or_default().unwrap_or_default();
    if find_ytdlp_path(&cfg).is_some() {
        return tokio::task::spawn_blocking(get_ytdlp_status_blocking)
            .await
            .map_err(|e| anyhow!("{e}"));
    }
    install_ytdlp_inner(user_agent, false).await
}

/// Downloads and SHA-256 verifies the latest `yt-dlp` release into the managed `bin` directory,
/// replacing any existing managed binary (used by the explicit "Install / Update yt-dlp" button).
pub async fn install_or_update_ytdlp(user_agent: &str) -> Result<YtdlpStatus> {
    install_ytdlp_inner(user_agent, true).await
}

async fn install_ytdlp_inner(user_agent: &str, force_update: bool) -> Result<YtdlpStatus> {
    let _in_proc = install_mutex().lock().await;

    let name = bin_name();
    let dest = bin_dir().join(name);
    let lock_path = bin_dir().join("yt-dlp.installing");

    if !force_update && dest.is_file() {
        return tokio::task::spawn_blocking(get_ytdlp_status_blocking)
            .await
            .map_err(|e| anyhow!("{e}"));
    }

    // Coordinate across ytmusic-ui and ytmusic-daemon so they never race downloading simultaneously
    let mut xproc_lock = try_acquire_lock_file(&lock_path);
    if xproc_lock.is_none() {
        for _ in 0..90 {
            tokio::time::sleep(Duration::from_millis(500)).await;
            if !force_update && dest.is_file() {
                return tokio::task::spawn_blocking(get_ytdlp_status_blocking)
                    .await
                    .map_err(|e| anyhow!("{e}"));
            }
            if let Some(l) = try_acquire_lock_file(&lock_path) {
                xproc_lock = Some(l);
                break;
            }
        }
    }
    let _xproc_guard = xproc_lock;

    if !force_update && dest.is_file() {
        return tokio::task::spawn_blocking(get_ytdlp_status_blocking)
            .await
            .map_err(|e| anyhow!("{e}"));
    }

    let client = reqwest::Client::builder()
        .user_agent(user_agent)
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .build()?;

    // Resolve the latest release tag first so both the binary and SHA2-256SUMS come from the exact same tag
    let latest_resp = client
        .get("https://github.com/yt-dlp/yt-dlp/releases/latest")
        .send()
        .await
        .map_err(|e| anyhow!("Could not resolve yt-dlp release: {}", e.without_url()))?;
    let tag_url = latest_resp.url().as_str().to_string();
    let tag = tag_url
        .rsplit("/tag/")
        .next()
        .filter(|t| !t.is_empty() && !t.contains('/') && !t.contains(".."))
        .ok_or_else(|| anyhow!("Could not determine latest yt-dlp release tag"))?
        .to_string();

    let sums_url = format!("https://github.com/yt-dlp/yt-dlp/releases/download/{tag}/SHA2-256SUMS");
    let sums_resp = client
        .get(&sums_url)
        .send()
        .await
        .map_err(|e| anyhow!("Failed downloading yt-dlp checksums: {}", e.without_url()))?;
    if !sums_resp.status().is_success() {
        return Err(anyhow!(
            "Failed downloading yt-dlp checksums (HTTP {})",
            sums_resp.status()
        ));
    }
    let sums_text = sums_resp.text().await?;
    let expected_sha = sums_text
        .lines()
        .find_map(|line| {
            let mut parts = line.split_whitespace();
            let hash = parts.next()?;
            let entry = parts.next()?.trim_start_matches('*');
            (entry == name && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
                .then(|| hash.to_ascii_lowercase())
        })
        .ok_or_else(|| anyhow!("No SHA-256 checksum found for {name} in yt-dlp {tag}"))?;

    let bin_url = format!("https://github.com/yt-dlp/yt-dlp/releases/download/{tag}/{name}");
    let mut resp = client
        .get(&bin_url)
        .send()
        .await
        .map_err(|e| anyhow!("Download failed: {}", e.without_url()))?;
    if !resp.status().is_success() {
        return Err(anyhow!("Download failed: HTTP {}", resp.status()));
    }
    if resp
        .content_length()
        .is_some_and(|len| len as usize > MAX_YTDLP_BYTES)
    {
        return Err(anyhow!("yt-dlp binary exceeds maximum allowed size"));
    }

    let mut bytes = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| anyhow!("Download interrupted: {e}"))?
    {
        if bytes.len().saturating_add(chunk.len()) > MAX_YTDLP_BYTES {
            return Err(anyhow!("yt-dlp binary exceeded maximum allowed size"));
        }
        bytes.extend_from_slice(&chunk);
    }

    let actual_sha: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if actual_sha != expected_sha {
        return Err(anyhow!("yt-dlp SHA-256 checksum verification failed"));
    }

    let dest_c = dest.clone();
    tokio::task::spawn_blocking(move || -> Result<()> {
        let tmp = dest_c.with_extension(format!("{}.download", uuid::Uuid::new_v4()));
        std::fs::write(&tmp, &bytes)?;
        let _ = std::fs::remove_file(&dest_c);
        if let Err(e) = std::fs::rename(&tmp, &dest_c) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e.into());
        }
        Ok(())
    })
    .await
    .map_err(|e| anyhow!("{e}"))??;

    tokio::task::spawn_blocking(get_ytdlp_status_blocking)
        .await
        .map_err(|e| anyhow!("{e}"))
}
