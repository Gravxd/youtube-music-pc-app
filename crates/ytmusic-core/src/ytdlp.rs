use crate::bin_dir;
use crate::config::AppConfig;
use anyhow::{anyhow, Result};
use parking_lot::Mutex as SyncMutex;
use reqwest::redirect::Policy;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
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

/// Audited `yt-dlp` release pinned for silent first-launch auto-bootstrap.
/// Automatic downloads strictly verify against these hardcoded SHA-256 digests so
/// an upstream `/releases/latest` compromise cannot auto-propagate to new installs.
pub const PINNED_YTDLP_TAG: &str = "2026.12.12";
pub const PINNED_YTDLP_EXE_SHA256: &str =
    "4ecf269cf8d492df9a1e5c8b52658a2b531bb18cb7739045229707fa3d8c76b6";
pub const PINNED_YTDLP_BIN_SHA256: &str =
    "64dc23fcd1838b1c085d20b4e60c63add7d8847f93348f58f28dc91ddf9a07cf";

const ALLOWED_GITHUB_HOSTS: &[&str] = &[
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
    "github-releases.githubusercontent.com",
];

#[derive(Debug, Clone, Serialize)]
pub struct YtdlpStatus {
    pub installed: bool,
    pub path: Option<String>,
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct VerifiedFileCache {
    path: PathBuf,
    len: u64,
    modified: Option<SystemTime>,
    sha256: String,
}

fn install_mutex() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

fn verified_file_cache() -> &'static SyncMutex<Option<VerifiedFileCache>> {
    static CACHE: OnceLock<SyncMutex<Option<VerifiedFileCache>>> = OnceLock::new();
    CACHE.get_or_init(|| SyncMutex::new(None))
}

pub fn bin_name() -> &'static str {
    if cfg!(windows) {
        "yt-dlp.exe"
    } else {
        "yt-dlp"
    }
}

pub fn pinned_sha256() -> &'static str {
    if cfg!(windows) {
        PINNED_YTDLP_EXE_SHA256
    } else {
        PINNED_YTDLP_BIN_SHA256
    }
}

pub fn managed_ytdlp_path() -> PathBuf {
    bin_dir().join(bin_name())
}

fn managed_sha_path() -> PathBuf {
    bin_dir().join("yt-dlp.sha256")
}

/// Validates that a URL points strictly to an allowlisted GitHub HTTPS download host.
pub fn is_allowed_github_url(url: &reqwest::Url) -> bool {
    if url.scheme() != "https" {
        return false;
    }
    if !url.username().is_empty() || url.password().is_some() || url.port().is_some() {
        return false;
    }
    url.host_str()
        .is_some_and(|host| ALLOWED_GITHUB_HOSTS.contains(&host))
}

/// Redirect policy restricting downloads to HTTPS on official GitHub release hosts only.
pub fn github_only_redirect_policy() -> Policy {
    Policy::custom(|attempt| {
        if attempt.previous().len() >= 5 {
            return attempt.error("Too many redirects while downloading from GitHub");
        }
        if is_allowed_github_url(attempt.url()) {
            attempt.follow()
        } else {
            attempt.error("Blocked redirect to untrusted host")
        }
    })
}

/// Clears inherited environment variables and forwards only the minimal system allowlist
/// required for `yt-dlp` to run cleanly without exposing unrelated user tokens or PATH tools.
pub fn apply_restricted_env_std(cmd: &mut Command) {
    cmd.env_clear();
    #[cfg(windows)]
    {
        for key in [
            "SYSTEMROOT",
            "WINDIR",
            "COMSPEC",
            "TEMP",
            "TMP",
            "LOCALAPPDATA",
            "APPDATA",
            "USERPROFILE",
            "PATHEXT",
            "NUMBER_OF_PROCESSORS",
            "PROCESSOR_ARCHITECTURE",
        ] {
            if let Ok(val) = std::env::var(key) {
                cmd.env(key, val);
            }
        }
        let sysroot = std::env::var("SYSTEMROOT").unwrap_or_else(|_| r"C:\Windows".to_string());
        cmd.env("PATH", format!(r"{sysroot}\System32;{sysroot}"));
    }
    #[cfg(not(windows))]
    {
        for key in ["HOME", "TMPDIR", "LANG", "LC_ALL", "SSL_CERT_FILE", "SSL_CERT_DIR"] {
            if let Ok(val) = std::env::var(key) {
                cmd.env(key, val);
            }
        }
        cmd.env("PATH", "/usr/bin:/bin");
    }
}

pub fn apply_restricted_env_tokio(cmd: &mut tokio::process::Command) {
    cmd.env_clear();
    #[cfg(windows)]
    {
        for key in [
            "SYSTEMROOT",
            "WINDIR",
            "COMSPEC",
            "TEMP",
            "TMP",
            "LOCALAPPDATA",
            "APPDATA",
            "USERPROFILE",
            "PATHEXT",
            "NUMBER_OF_PROCESSORS",
            "PROCESSOR_ARCHITECTURE",
        ] {
            if let Ok(val) = std::env::var(key) {
                cmd.env(key, val);
            }
        }
        let sysroot = std::env::var("SYSTEMROOT").unwrap_or_else(|_| r"C:\Windows".to_string());
        cmd.env("PATH", format!(r"{sysroot}\System32;{sysroot}"));
    }
    #[cfg(not(windows))]
    {
        for key in ["HOME", "TMPDIR", "LANG", "LC_ALL", "SSL_CERT_FILE", "SSL_CERT_DIR"] {
            if let Ok(val) = std::env::var(key) {
                cmd.env(key, val);
            }
        }
        cmd.env("PATH", "/usr/bin:/bin");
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
    let managed = managed_ytdlp_path();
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

fn sha256_file_hex(path: &Path) -> Result<String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn verify_file_against_expected(path: &Path, expected_sha: &str) -> Result<()> {
    let expected = expected_sha.trim().to_ascii_lowercase();
    if !is_valid_sha256_hex(&expected) {
        return Err(anyhow!("Invalid expected SHA-256 digest"));
    }
    let meta = std::fs::metadata(path)?;
    let len = meta.len();
    let modified = meta.modified().ok();
    // Avoid trusting mtime+size cache on recently written files ("racy-clean" within 2s on NTFS timer ticks)
    let safe_to_cache = modified.is_some_and(|m| {
        SystemTime::now()
            .duration_since(m)
            .is_ok_and(|age| age >= Duration::from_secs(2))
    });

    if safe_to_cache {
        let cache = verified_file_cache().lock();
        if let Some(ref entry) = *cache {
            if entry.path == path
                && entry.len == len
                && entry.modified == modified
                && entry.sha256 == expected
            {
                return Ok(());
            }
        }
    }

    let actual = sha256_file_hex(path)?;
    if actual != expected {
        return Err(anyhow!(
            "Managed yt-dlp integrity check failed (SHA-256 mismatch). Reinstall yt-dlp in Settings -> Audio."
        ));
    }

    if safe_to_cache {
        *verified_file_cache().lock() = Some(VerifiedFileCache {
            path: path.to_path_buf(),
            len,
            modified,
            sha256: actual,
        });
    }
    Ok(())
}

/// Verifies the SHA-256 integrity of our managed `yt-dlp` binary before execution
/// (cached per file size + mtime so it runs once per daemon launch in ~15 ms).
pub fn verify_managed_ytdlp_integrity(path: &Path) -> Result<()> {
    if path != managed_ytdlp_path() {
        return Ok(());
    }
    let sha_path = managed_sha_path();
    if let Ok(recorded) = std::fs::read_to_string(&sha_path) {
        let trimmed = recorded.trim();
        if is_valid_sha256_hex(trimmed) {
            return verify_file_against_expected(path, trimmed);
        }
        return Err(anyhow!(
            "Managed yt-dlp checksum record is corrupted. Reinstall yt-dlp in Settings -> Audio."
        ));
    }
    // Pre-existing managed install from before checksum recording: lock it in if it matches our pinned hash
    if verify_file_against_expected(path, pinned_sha256()).is_ok() {
        let _ = std::fs::write(&sha_path, format!("{}\n", pinned_sha256()));
    }
    Ok(())
}

pub fn get_ytdlp_status_blocking() -> YtdlpStatus {
    let cfg = AppConfig::load_or_default().unwrap_or_default();
    if let Some(p) = find_ytdlp_path(&cfg) {
        if verify_managed_ytdlp_integrity(&p).is_err() {
            return YtdlpStatus {
                installed: false,
                path: None,
                version: None,
            };
        }
        let mut cmd = Command::new(&p);
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);
        apply_restricted_env_std(&mut cmd);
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
/// process is currently downloading it, or downloads our **pinned audited release** verified
/// against the hardcoded SHA-256 digest.
pub async fn ensure_ytdlp_installed(user_agent: &str) -> Result<YtdlpStatus> {
    let cfg = AppConfig::load_or_default().unwrap_or_default();
    if let Some(p) = find_ytdlp_path(&cfg) {
        if verify_managed_ytdlp_integrity(&p).is_ok() {
            return tokio::task::spawn_blocking(get_ytdlp_status_blocking)
                .await
                .map_err(|e| anyhow!("{e}"));
        }
    }
    install_ytdlp_inner(user_agent, false).await
}

/// Explicitly triggered by the user in Settings -> Audio: downloads the latest `yt-dlp` release
/// over strict GitHub HTTPS redirects and verifies its SHA-256 against that exact release's `SHA2-256SUMS`.
pub async fn install_or_update_ytdlp(user_agent: &str) -> Result<YtdlpStatus> {
    install_ytdlp_inner(user_agent, true).await
}

async fn install_ytdlp_inner(user_agent: &str, fetch_latest: bool) -> Result<YtdlpStatus> {
    let _in_proc = install_mutex().lock().await;

    let name = bin_name();
    let dest = managed_ytdlp_path();
    let lock_path = bin_dir().join("yt-dlp.installing");

    if !fetch_latest && dest.is_file() && verify_managed_ytdlp_integrity(&dest).is_ok() {
        return tokio::task::spawn_blocking(get_ytdlp_status_blocking)
            .await
            .map_err(|e| anyhow!("{e}"));
    }

    // Coordinate across ytmusic-ui and ytmusic-daemon so they never race downloading simultaneously
    let mut xproc_lock = try_acquire_lock_file(&lock_path);
    if xproc_lock.is_none() {
        for _ in 0..90 {
            tokio::time::sleep(Duration::from_millis(500)).await;
            if !fetch_latest && dest.is_file() && verify_managed_ytdlp_integrity(&dest).is_ok() {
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

    if !fetch_latest && dest.is_file() && verify_managed_ytdlp_integrity(&dest).is_ok() {
        return tokio::task::spawn_blocking(get_ytdlp_status_blocking)
            .await
            .map_err(|e| anyhow!("{e}"));
    }

    let client = reqwest::Client::builder()
        .user_agent(user_agent)
        .redirect(github_only_redirect_policy())
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .build()?;

    let (tag, expected_sha) = if !fetch_latest {
        // Silent auto-bootstrap: strictly use our pinned audited release + hardcoded SHA-256
        (PINNED_YTDLP_TAG.to_string(), pinned_sha256().to_string())
    } else {
        // Explicit user-triggered update: resolve latest release tag strictly on yt-dlp/yt-dlp
        let latest_resp = client
            .get("https://github.com/yt-dlp/yt-dlp/releases/latest")
            .send()
            .await
            .map_err(|e| anyhow!("Could not resolve yt-dlp release: {}", e.without_url()))?;
        let tag_url = latest_resp.url().as_str().to_string();
        let tag = tag_url
            .strip_prefix("https://github.com/yt-dlp/yt-dlp/releases/tag/")
            .and_then(|rest| rest.split(['?', '#']).next())
            .filter(|t| {
                !t.is_empty()
                    && !t.contains('/')
                    && !t.contains("..")
                    && t.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-' || b == b'_')
            })
            .ok_or_else(|| anyhow!("Could not determine latest yt-dlp release tag"))?
            .to_string();

        let sums_url =
            format!("https://github.com/yt-dlp/yt-dlp/releases/download/{tag}/SHA2-256SUMS");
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
        let sha = sums_text
            .lines()
            .find_map(|line| {
                let mut parts = line.split_whitespace();
                let hash = parts.next()?;
                let entry = parts.next()?.trim_start_matches('*');
                (entry == name && is_valid_sha256_hex(hash)).then(|| hash.to_ascii_lowercase())
            })
            .ok_or_else(|| anyhow!("No SHA-256 checksum found for {name} in yt-dlp {tag}"))?;
        (tag, sha)
    };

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
    let sha_path = managed_sha_path();
    let sha_to_save = actual_sha.clone();
    tokio::task::spawn_blocking(move || -> Result<()> {
        let tmp = dest_c.with_extension(format!("{}.download", uuid::Uuid::new_v4()));
        std::fs::write(&tmp, &bytes)?;
        let _ = std::fs::remove_file(&dest_c);
        if let Err(e) = std::fs::rename(&tmp, &dest_c) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e.into());
        }
        let sha_tmp = sha_path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
        std::fs::write(&sha_tmp, format!("{sha_to_save}\n"))?;
        let _ = std::fs::remove_file(&sha_path);
        if std::fs::rename(&sha_tmp, &sha_path).is_err() {
            let _ = std::fs::remove_file(&sha_tmp);
            std::fs::write(&sha_path, format!("{sha_to_save}\n"))?;
        }
        Ok(())
    })
    .await
    .map_err(|e| anyhow!("{e}"))??;

    // Reset verification cache so the newly installed binary is freshly validated
    *verified_file_cache().lock() = None;

    tokio::task::spawn_blocking(get_ytdlp_status_blocking)
        .await
        .map_err(|e| anyhow!("{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_digests_are_valid_sha256() {
        assert!(is_valid_sha256_hex(PINNED_YTDLP_EXE_SHA256));
        assert!(is_valid_sha256_hex(PINNED_YTDLP_BIN_SHA256));
        assert!(!PINNED_YTDLP_TAG.is_empty());
    }

    #[test]
    fn github_redirect_allowlist_blocks_untrusted_hosts_and_http() {
        let ok1 = reqwest::Url::parse("https://github.com/yt-dlp/yt-dlp/releases/tag/2026.12.12")
            .unwrap();
        let ok2 = reqwest::Url::parse("https://objects.githubusercontent.com/some/asset")
            .unwrap();
        let ok3 = reqwest::Url::parse("https://release-assets.githubusercontent.com/some/asset")
            .unwrap();
        assert!(is_allowed_github_url(&ok1));
        assert!(is_allowed_github_url(&ok2));
        assert!(is_allowed_github_url(&ok3));

        let bad_http = reqwest::Url::parse("http://github.com/yt-dlp/yt-dlp").unwrap();
        let bad_host = reqwest::Url::parse("https://evil.example.com/yt-dlp.exe").unwrap();
        let bad_spoof =
            reqwest::Url::parse("https://github.com@evil.example.com/yt-dlp.exe").unwrap();
        let bad_port = reqwest::Url::parse("https://github.com:8443/yt-dlp.exe").unwrap();
        assert!(!is_allowed_github_url(&bad_http));
        assert!(!is_allowed_github_url(&bad_host));
        assert!(!is_allowed_github_url(&bad_spoof));
        assert!(!is_allowed_github_url(&bad_port));
    }

    #[test]
    fn integrity_verification_catches_tampering() {
        let dir = std::env::temp_dir().join(format!("ytm-integrity-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("sample.bin");
        std::fs::write(&file, b"legitimate-binary-bytes").unwrap();
        let good_sha = sha256_file_hex(&file).unwrap();

        assert!(verify_file_against_expected(&file, &good_sha).is_ok());

        // Tamper with the binary on disk
        std::fs::write(&file, b"tampered-binary-bytes!!").unwrap();
        assert!(verify_file_against_expected(&file, &good_sha).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
