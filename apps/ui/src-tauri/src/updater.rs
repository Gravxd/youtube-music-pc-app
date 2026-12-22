use futures_util::StreamExt;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use tauri::{AppHandle, Emitter};
use url::Url;
use ytmusic_core::cache_dir;
use ytmusic_core::ipc::{DaemonCommand, DAEMON_IPC_ADDR, IPC_TOKEN_HEADER};
use ytmusic_core::secrets::read_ipc_token;
use ytmusic_core::ytdlp::github_only_redirect_policy;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const GITHUB_REPO_URL: &str = "https://github.com/Gravxd/youtube-music-pc-app";
pub const UPDATE_MANIFEST_URL: &str =
    "https://github.com/Gravxd/youtube-music-pc-app/releases/latest/download/latest.json";
const ALLOWED_DOWNLOAD_HOST: &str = "github.com";
const ALLOWED_DOWNLOAD_PATH_PREFIX: &str = "/Gravxd/youtube-music-pc-app/releases/download/";
const MAX_UPDATE_ZIP_BYTES: u64 = 250 * 1024 * 1024;

#[derive(Debug, Clone, Deserialize)]
pub struct ReleaseManifest {
    pub version: String,
    #[serde(default)]
    pub notes: String,
    pub url: String,
    #[serde(default)]
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum UpdateState {
    Idle,
    Checking,
    UpToDate {
        current_version: String,
    },
    Available {
        version: String,
        notes: String,
    },
    Downloading {
        version: String,
        percent: u8,
        transferred: u64,
        total: u64,
    },
    Ready {
        version: String,
        notes: String,
    },
    Error {
        message: String,
    },
}

#[derive(Debug, Clone)]
struct DownloadedUpdate {
    zip_path: PathBuf,
    sha256: String,
}

pub struct UpdaterManager {
    state: Arc<Mutex<UpdateState>>,
    downloaded: Arc<Mutex<Option<DownloadedUpdate>>>,
}

impl Default for UpdaterManager {
    fn default() -> Self {
        Self {
            state: Arc::new(Mutex::new(UpdateState::Idle)),
            downloaded: Arc::new(Mutex::new(None)),
        }
    }
}

fn parse_semver(v: &str) -> (u64, u64, u64, bool) {
    let clean = v.trim().trim_start_matches('v');
    let (core, is_prerelease) = match clean.split_once('-') {
        Some((c, _)) => (c, true),
        None => (clean, false),
    };
    let mut parts = core.split('.').map(|s| {
        s.chars()
            .take_while(|c| c.is_ascii_digit())
            .collect::<String>()
            .parse::<u64>()
            .unwrap_or(0)
    });
    // Stable release (false -> 1) sorts newer than prerelease (true -> 0) of the same major.minor.patch
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        !is_prerelease,
    )
}

fn is_newer(remote: &str, current: &str) -> bool {
    parse_semver(remote) > parse_semver(current)
}

fn is_valid_sha256_hex(s: &str) -> bool {
    let t = s.trim();
    t.len() == 64 && t.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Parses and normalizes the manifest download URL, preventing `..` traversal or host spoofing.
fn is_safe_download_url(raw: &str) -> bool {
    if raw.contains("..") {
        return false;
    }
    let Ok(parsed) = Url::parse(raw) else {
        return false;
    };
    if parsed.scheme() != "https" {
        return false;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    if parsed.host_str() != Some(ALLOWED_DOWNLOAD_HOST) {
        return false;
    }
    if parsed.port().is_some() {
        return false;
    }
    parsed.path().starts_with(ALLOWED_DOWNLOAD_PATH_PREFIX)
        && parsed.path().ends_with(".zip")
}

impl UpdaterManager {
    pub fn current_state(&self) -> UpdateState {
        self.state.lock().clone()
    }

    fn set_state(&self, app: &AppHandle, next: UpdateState) {
        *self.state.lock() = next.clone();
        let _ = app.emit("update-state", next);
    }

    pub fn spawn_check(&self, app: AppHandle, auto_download: bool, manual: bool) {
        let already_ready_version: Option<String> = {
            let cur = self.state.lock();
            match &*cur {
                UpdateState::Checking | UpdateState::Downloading { .. } => return,
                UpdateState::Ready { version, .. } => Some(version.clone()),
                _ => None,
            }
        };

        cleanup_old_binaries();

        let mgr = UpdaterManager {
            state: self.state.clone(),
            downloaded: self.downloaded.clone(),
        };

        tauri::async_runtime::spawn(async move {
            if already_ready_version.is_none() {
                mgr.set_state(&app, UpdateState::Checking);
            }

            let manifest_client = match reqwest::Client::builder()
                .user_agent(format!("YTMDesktop/{CURRENT_VERSION}"))
                .redirect(github_only_redirect_policy())
                .connect_timeout(std::time::Duration::from_secs(10))
                .timeout(std::time::Duration::from_secs(15))
                .build()
            {
                Ok(c) => c,
                Err(e) => {
                    if already_ready_version.is_none() {
                        mgr.set_state(
                            &app,
                            UpdateState::Error {
                                message: e.to_string(),
                            },
                        );
                    }
                    return;
                }
            };

            let cache_bust = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let manifest_url = format!("{UPDATE_MANIFEST_URL}?t={cache_bust}");

            let resp = match manifest_client
                .get(&manifest_url)
                .header("Cache-Control", "no-cache")
                .send()
                .await
            {
                Ok(r) if r.status().is_success() => r,
                Ok(r) => {
                    if already_ready_version.is_none() {
                        if manual {
                            mgr.set_state(
                                &app,
                                UpdateState::Error {
                                    message: format!("Could not check for updates (HTTP {})", r.status()),
                                },
                            );
                        } else {
                            mgr.set_state(
                                &app,
                                UpdateState::UpToDate {
                                    current_version: CURRENT_VERSION.to_string(),
                                },
                            );
                        }
                    }
                    return;
                }
                Err(e) => {
                    if already_ready_version.is_none() {
                        if manual {
                            mgr.set_state(
                                &app,
                                UpdateState::Error {
                                    message: format!("Could not reach GitHub Releases: {}", e.without_url()),
                                },
                            );
                        } else {
                            mgr.set_state(
                                &app,
                                UpdateState::UpToDate {
                                    current_version: CURRENT_VERSION.to_string(),
                                },
                            );
                        }
                    }
                    return;
                }
            };

            let manifest: ReleaseManifest = match resp.json().await {
                Ok(m) => m,
                Err(_) => {
                    if already_ready_version.is_none() {
                        if manual {
                            mgr.set_state(
                                &app,
                                UpdateState::Error {
                                    message: "Received an invalid update manifest".to_string(),
                                },
                            );
                        } else {
                            mgr.set_state(
                                &app,
                                UpdateState::UpToDate {
                                    current_version: CURRENT_VERSION.to_string(),
                                },
                            );
                        }
                    }
                    return;
                }
            };

            if !should_download_update(
                &manifest.version,
                CURRENT_VERSION,
                already_ready_version.as_deref(),
            ) {
                if already_ready_version.is_none() {
                    mgr.set_state(
                        &app,
                        UpdateState::UpToDate {
                            current_version: CURRENT_VERSION.to_string(),
                        },
                    );
                }
                return;
            }

            mgr.set_state(
                &app,
                UpdateState::Available {
                    version: manifest.version.clone(),
                    notes: manifest.notes.clone(),
                },
            );

            if !auto_download {
                return;
            }

            // Strict security check: normalized GitHub Releases URL + safe semver + 64-hex SHA-256
            let expected_sha = manifest.sha256.as_deref().unwrap_or("").trim().to_ascii_lowercase();
            if !is_safe_version_string(&manifest.version)
                || !is_safe_download_url(&manifest.url)
                || !is_valid_sha256_hex(&expected_sha)
            {
                mgr.set_state(
                    &app,
                    UpdateState::Error {
                        message: "Update manifest failed security validation".to_string(),
                    },
                );
                return;
            }

            // Dedicated download client with connect + read timeouts and NO total timeout
            // so slower connections never abort large zip downloads.
            let download_client = match reqwest::Client::builder()
                .user_agent(format!("YTMDesktop/{CURRENT_VERSION}"))
                .redirect(github_only_redirect_policy())
                .connect_timeout(std::time::Duration::from_secs(15))
                .read_timeout(std::time::Duration::from_secs(30))
                .build()
            {
                Ok(c) => c,
                Err(e) => {
                    mgr.set_state(
                        &app,
                        UpdateState::Error {
                            message: e.to_string(),
                        },
                    );
                    return;
                }
            };

            let updates_dir = cache_dir().join("updates");
            if let Err(e) = fs::create_dir_all(&updates_dir) {
                mgr.set_state(
                    &app,
                    UpdateState::Error {
                        message: e.to_string(),
                    },
                );
                return;
            }

            let dl_path = updates_dir.join(format!("ytm-desktop-{}.zip", manifest.version));
            let dl_resp = match download_client.get(&manifest.url).send().await {
                Ok(r) if r.status().is_success() => r,
                Ok(r) => {
                    mgr.set_state(
                        &app,
                        UpdateState::Error {
                            message: format!("Update download failed (HTTP {})", r.status()),
                        },
                    );
                    return;
                }
                Err(e) => {
                    mgr.set_state(
                        &app,
                        UpdateState::Error {
                            message: format!("Update download failed: {}", e.without_url()),
                        },
                    );
                    return;
                }
            };

            let total = dl_resp.content_length().unwrap_or(0);
            if total > MAX_UPDATE_ZIP_BYTES {
                mgr.set_state(
                    &app,
                    UpdateState::Error {
                        message: "Update archive exceeds maximum allowed size".to_string(),
                    },
                );
                return;
            }

            let mut file = match File::create(&dl_path) {
                Ok(f) => f,
                Err(e) => {
                    mgr.set_state(
                        &app,
                        UpdateState::Error {
                            message: e.to_string(),
                        },
                    );
                    return;
                }
            };

            let mut hasher = Sha256::new();
            let mut transferred = 0u64;
            let mut last_pct = 255u8;
            let mut stream = dl_resp.bytes_stream();

            while let Some(chunk_res) = stream.next().await {
                let Ok(chunk) = chunk_res else {
                    let _ = fs::remove_file(&dl_path);
                    mgr.set_state(
                        &app,
                        UpdateState::Error {
                            message: "Connection interrupted while downloading update".to_string(),
                        },
                    );
                    return;
                };
                transferred = transferred.saturating_add(chunk.len() as u64);
                if transferred > MAX_UPDATE_ZIP_BYTES {
                    let _ = fs::remove_file(&dl_path);
                    mgr.set_state(
                        &app,
                        UpdateState::Error {
                            message: "Update archive exceeded maximum allowed size".to_string(),
                        },
                    );
                    return;
                }
                if let Err(e) = file.write_all(&chunk) {
                    let _ = fs::remove_file(&dl_path);
                    mgr.set_state(
                        &app,
                        UpdateState::Error {
                            message: format!("Failed writing update file: {e}"),
                        },
                    );
                    return;
                }
                hasher.update(&chunk);
                let pct = (transferred * 100)
                    .checked_div(total)
                    .unwrap_or(0)
                    .min(100) as u8;
                if pct != last_pct {
                    last_pct = pct;
                    mgr.set_state(
                        &app,
                        UpdateState::Downloading {
                            version: manifest.version.clone(),
                            percent: pct,
                            transferred,
                            total,
                        },
                    );
                }
            }
            let _ = file.flush();
            drop(file);

            let digest = hasher.finalize();
            let actual: String = digest.iter().map(|b| format!("{b:02x}")).collect();
            if !actual.eq_ignore_ascii_case(&expected_sha) {
                let _ = fs::remove_file(&dl_path);
                mgr.set_state(
                    &app,
                    UpdateState::Error {
                        message: "Update checksum verification failed".to_string(),
                    },
                );
                return;
            }

            let prev = mgr.downloaded.lock().replace(DownloadedUpdate {
                zip_path: dl_path.clone(),
                sha256: actual,
            });
            if let Some(old) = prev {
                if old.zip_path != dl_path {
                    let _ = fs::remove_file(old.zip_path);
                }
            }
            mgr.set_state(
                &app,
                UpdateState::Ready {
                    version: manifest.version,
                    notes: manifest.notes,
                },
            );
        });
    }

    pub async fn install_and_restart(&self, app: &AppHandle) -> Result<(), String> {
        let dl = self
            .downloaded
            .lock()
            .clone()
            .ok_or_else(|| "No downloaded update is ready".to_string())?;

        let current_exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let install_dir = current_exe
            .parent()
            .ok_or_else(|| "Could not determine install directory".to_string())?
            .to_path_buf();

        // Ask background audio daemon to shut down gracefully via authenticated IPC
        if let Some(token) = read_ipc_token() {
            if let Ok(client) = reqwest::Client::builder()
                .timeout(std::time::Duration::from_millis(800))
                .build()
            {
                let _ = client
                    .post(format!("http://{DAEMON_IPC_ADDR}/command"))
                    .header(IPC_TOKEN_HEADER, token)
                    .json(&DaemonCommand::Shutdown)
                    .send()
                    .await;
            }
        }

        let updates_dir = cache_dir().join("updates");
        let stage_dir = updates_dir.join("stage");
        let helper_ps1 = updates_dir.join("apply-update.ps1");

        // Write UTF-8 with BOM so Windows PowerShell 5.1 handles non-ASCII usernames safely,
        // pass all paths/hashes as parameters (never string-interpolated), re-verify SHA-256
        // before extracting, roll back on partial copy, and always relaunch inside `finally`.
        let script = concat!(
            "\u{FEFF}",
            r#"param(
    [Parameter(Mandatory = $true)][string]$Zip,
    [Parameter(Mandatory = $true)][string]$Stage,
    [Parameter(Mandatory = $true)][string]$Dest,
    [Parameter(Mandatory = $true)][string]$BgExe,
    [Parameter(Mandatory = $true)][string]$UiExe,
    [Parameter(Mandatory = $true)][string]$ExpectedSha256
)

$ErrorActionPreference = 'Stop'
$backups = @()

try {
    for ($i = 0; $i -lt 35; $i++) {
        $p = Get-Process -Name 'ytmusic-ui','ytmusic-background' -ErrorAction SilentlyContinue
        if (-not $p) { break }
        if ($i -ge 8) { $p | Stop-Process -Force -ErrorAction SilentlyContinue }
        Start-Sleep -Milliseconds 200
    }
    Start-Sleep -Milliseconds 450

    $actualHash = (Get-FileHash -LiteralPath $Zip -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($actualHash -ne $ExpectedSha256.ToLowerInvariant()) {
        throw "Update archive checksum mismatch before install"
    }

    if (Test-Path -LiteralPath $Stage) { Remove-Item -LiteralPath $Stage -Recurse -Force -ErrorAction SilentlyContinue }
    New-Item -ItemType Directory -Force -Path $Stage | Out-Null
    Expand-Archive -LiteralPath $Zip -DestinationPath $Stage -Force

    $allCopied = $true
    Get-ChildItem -LiteralPath $Stage -File | ForEach-Object {
        $target = Join-Path $Dest $_.Name
        $oldPath = "$target.old"
        $copied = $false
        for ($try = 0; $try -lt 15; $try++) {
            try {
                if (Test-Path -LiteralPath $target) {
                    if (Test-Path -LiteralPath $oldPath) { Remove-Item -LiteralPath $oldPath -Force -ErrorAction SilentlyContinue }
                    Move-Item -LiteralPath $target -Destination $oldPath -Force -ErrorAction Stop
                    $backups += @{ Target = $target; Old = $oldPath }
                }
                Copy-Item -LiteralPath $_.FullName -Destination $target -Force -ErrorAction Stop
                $copied = $true
                break
            } catch {
                Start-Sleep -Milliseconds 250
            }
        }
        if (-not $copied) { $allCopied = $false }
    }

    if (-not $allCopied) {
        foreach ($b in $backups) {
            if (Test-Path -LiteralPath $b.Old) {
                Move-Item -LiteralPath $b.Old -Destination $b.Target -Force -ErrorAction SilentlyContinue
            }
        }
    } else {
        Remove-Item -LiteralPath $Zip -Force -ErrorAction SilentlyContinue
    }
} catch {
    foreach ($b in $backups) {
        if (Test-Path -LiteralPath $b.Old) {
            Move-Item -LiteralPath $b.Old -Destination $b.Target -Force -ErrorAction SilentlyContinue
        }
    }
} finally {
    Remove-Item -LiteralPath $Stage -Recurse -Force -ErrorAction SilentlyContinue
    $shell = New-Object -ComObject Shell.Application
    if (Test-Path -LiteralPath $BgExe) {
        $shell.ShellExecute($BgExe, "", $Dest, "open", 0)
        Start-Sleep -Milliseconds 450
    }
    if (Test-Path -LiteralPath $UiExe) {
        $shell.ShellExecute($UiExe, "", $Dest, "open", 1)
    }
}
"#
        );

        fs::write(&helper_ps1, script).map_err(|e| e.to_string())?;

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            Command::new("powershell.exe")
                .args([
                    "-NoProfile",
                    "-ExecutionPolicy",
                    "Bypass",
                    "-WindowStyle",
                    "Hidden",
                    "-File",
                ])
                .arg(&helper_ps1)
                .arg("-Zip")
                .arg(&dl.zip_path)
                .arg("-Stage")
                .arg(&stage_dir)
                .arg("-Dest")
                .arg(&install_dir)
                .arg("-BgExe")
                .arg(install_dir.join("ytmusic-background.exe"))
                .arg("-UiExe")
                .arg(install_dir.join("ytmusic-ui.exe"))
                .arg("-ExpectedSha256")
                .arg(&dl.sha256)
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .map_err(|e| e.to_string())?;
        }

        app.exit(0);
        Ok(())
    }
}

fn should_download_update(
    remote_version: &str,
    current_version: &str,
    already_ready_version: Option<&str>,
) -> bool {
    let baseline = already_ready_version.unwrap_or(current_version);
    is_newer(remote_version, baseline)
}

fn cleanup_old_binaries() {
    let Ok(cur) = std::env::current_exe() else {
        return;
    };
    let Some(dir) = cur.parent() else {
        return;
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("old"))
        {
            let _ = fs::remove_file(p);
        }
    }
}

fn is_safe_version_string(v: &str) -> bool {
    let trimmed = v.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 32
        && !trimmed.contains("..")
        && trimmed.starts_with(|c: char| c.is_ascii_digit())
        && trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unsafe_manifest_versions() {
        assert!(is_safe_version_string("0.1.0"));
        assert!(is_safe_version_string("1.2.3-beta.1"));
        assert!(!is_safe_version_string("../evil"));
        assert!(!is_safe_version_string("0.1.0\\..\\bad"));
        assert!(!is_safe_version_string("0.1.0/bad"));
        assert!(!is_safe_version_string(""));
    }

    #[test]
    fn rejects_url_traversal_and_spoofed_download_urls() {
        assert!(is_safe_download_url(
            "https://github.com/Gravxd/youtube-music-pc-app/releases/download/v0.2.0/ytm-desktop-win64-v0.2.0.zip"
        ));
        assert!(!is_safe_download_url(
            "https://github.com/Gravxd/youtube-music-pc-app/releases/download/../../../../other/repo/releases/download/v9/evil.zip"
        ));
        assert!(!is_safe_download_url(
            "http://github.com/Gravxd/youtube-music-pc-app/releases/download/v0.2.0/a.zip"
        ));
        assert!(!is_safe_download_url(
            "https://evil.example/Gravxd/youtube-music-pc-app/releases/download/v0.2.0/a.zip"
        ));
    }

    #[test]
    fn upgrades_staged_ready_update_and_prereleases_correctly() {
        assert!(should_download_update("0.2.0", "0.1.0", None));
        assert!(should_download_update("0.3.0", "0.1.0", Some("0.2.0")));
        assert!(!should_download_update("0.2.0", "0.1.0", Some("0.2.0")));
        assert!(!should_download_update("0.1.0", "0.1.0", None));
        assert!(should_download_update("1.2.3", "1.2.3-beta.1", None));
    }
}
