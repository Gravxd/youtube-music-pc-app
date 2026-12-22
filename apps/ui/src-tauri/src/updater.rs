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
use ytmusic_core::cache_dir;
use ytmusic_core::ipc::{DaemonCommand, DAEMON_IPC_ADDR, IPC_TOKEN_HEADER};
use ytmusic_core::secrets::read_ipc_token;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const GITHUB_REPO_URL: &str = "https://github.com/Gravxd/youtube-music-pc-app";
pub const UPDATE_MANIFEST_URL: &str =
    "https://github.com/Gravxd/youtube-music-pc-app/releases/latest/download/latest.json";
const ALLOWED_DOWNLOAD_PREFIX: &str =
    "https://github.com/Gravxd/youtube-music-pc-app/releases/download/";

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

pub struct UpdaterManager {
    state: Arc<Mutex<UpdateState>>,
    downloaded_zip: Arc<Mutex<Option<PathBuf>>>,
}

impl Default for UpdaterManager {
    fn default() -> Self {
        Self {
            state: Arc::new(Mutex::new(UpdateState::Idle)),
            downloaded_zip: Arc::new(Mutex::new(None)),
        }
    }
}

fn parse_semver(v: &str) -> (u64, u64, u64) {
    let clean = v.trim().trim_start_matches('v');
    let mut parts = clean.split('.').map(|s| {
        s.chars()
            .take_while(|c| c.is_ascii_digit())
            .collect::<String>()
            .parse::<u64>()
            .unwrap_or(0)
    });
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

fn is_newer(remote: &str, current: &str) -> bool {
    parse_semver(remote) > parse_semver(current)
}

impl UpdaterManager {
    pub fn current_state(&self) -> UpdateState {
        self.state.lock().clone()
    }

    fn set_state(&self, app: &AppHandle, next: UpdateState) {
        *self.state.lock() = next.clone();
        let _ = app.emit("update-state", next);
    }

    pub fn spawn_check(&self, app: AppHandle, auto_download: bool) {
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
            downloaded_zip: self.downloaded_zip.clone(),
        };

        tauri::async_runtime::spawn(async move {
            if already_ready_version.is_none() {
                mgr.set_state(&app, UpdateState::Checking);
            }

            let client = match reqwest::Client::builder()
                .user_agent(format!("YTMDesktop/{CURRENT_VERSION}"))
                .timeout(std::time::Duration::from_secs(12))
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

            let resp = match client
                .get(&manifest_url)
                .header("Cache-Control", "no-cache")
                .send()
                .await
            {
                Ok(r) if r.status().is_success() => r,
                _ => {
                    // Offline or repo not published yet — stay quiet and report up to date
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
            };

            let manifest: ReleaseManifest = match resp.json().await {
                Ok(m) => m,
                Err(_) => {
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

            // Strict security check: official GitHub Releases host + safe semver + SHA-256 required
            if !is_safe_version_string(&manifest.version)
                || !manifest.url.starts_with(ALLOWED_DOWNLOAD_PREFIX)
                || manifest.sha256.as_deref().unwrap_or("").trim().len() != 64
            {
                mgr.set_state(
                    &app,
                    UpdateState::Error {
                        message: "Update manifest failed security validation".to_string(),
                    },
                );
                return;
            }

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
            let dl_resp = match client.get(&manifest.url).send().await {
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
                            message: format!("Update download failed: {e}"),
                        },
                    );
                    return;
                }
            };

            let total = dl_resp.content_length().unwrap_or(0);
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
                if file.write_all(&chunk).is_err() {
                    let _ = fs::remove_file(&dl_path);
                    return;
                }
                hasher.update(&chunk);
                transferred += chunk.len() as u64;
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

            if let Some(expected) = manifest.sha256.as_ref().filter(|s| !s.is_empty()) {
                let digest = hasher.finalize();
                let actual: String = digest.iter().map(|b| format!("{b:02x}")).collect();
                if !actual.eq_ignore_ascii_case(expected.trim()) {
                    let _ = fs::remove_file(&dl_path);
                    mgr.set_state(
                        &app,
                        UpdateState::Error {
                            message: "Update checksum verification failed".to_string(),
                        },
                    );
                    return;
                }
            }

            let prev_zip = mgr.downloaded_zip.lock().replace(dl_path.clone());
            if let Some(old_path) = prev_zip {
                if old_path != dl_path {
                    let _ = fs::remove_file(old_path);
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
        let zip_path = self
            .downloaded_zip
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
        let script = format!(
            r#"
$ErrorActionPreference = 'Stop'
$zip = '{}'
$stage = '{}'
$dest = '{}'
$bgExe = '{}'
$uiExe = '{}'

for ($i = 0; $i -lt 35; $i++) {{
    $p = Get-Process -Name 'ytmusic-ui','ytmusic-background' -ErrorAction SilentlyContinue
    if (-not $p) {{ break }}
    if ($i -ge 8) {{ $p | Stop-Process -Force -ErrorAction SilentlyContinue }}
    Start-Sleep -Milliseconds 200
}}
Start-Sleep -Milliseconds 450

if (Test-Path $stage) {{ Remove-Item $stage -Recurse -Force -ErrorAction SilentlyContinue }}
New-Item -ItemType Directory -Force -Path $stage | Out-Null
Expand-Archive -Path $zip -DestinationPath $stage -Force

$allCopied = $true
Get-ChildItem -Path $stage -File | ForEach-Object {{
    $target = Join-Path $dest $_.Name
    $copied = $false
    for ($try = 0; $try -lt 15; $try++) {{
        try {{
            Copy-Item -Path $_.FullName -Destination $target -Force -ErrorAction Stop
            $copied = $true
            break
        }} catch {{
            if ($try -ge 4 -and (Test-Path $target)) {{
                try {{
                    $oldPath = "$target.old"
                    if (Test-Path $oldPath) {{ Remove-Item $oldPath -Force -ErrorAction SilentlyContinue }}
                    Move-Item -Path $target -Destination $oldPath -Force -ErrorAction Stop
                    Copy-Item -Path $_.FullName -Destination $target -Force -ErrorAction Stop
                    $copied = $true
                    break
                }} catch {{}}
            }}
            Start-Sleep -Milliseconds 250
        }}
    }}
    if (-not $copied) {{ $allCopied = $false }}
}}

Remove-Item $stage -Recurse -Force -ErrorAction SilentlyContinue
if ($allCopied) {{
    Remove-Item $zip -Force -ErrorAction SilentlyContinue
}}

$shell = New-Object -ComObject Shell.Application
$shell.ShellExecute($bgExe, "", $dest, "open", 0)
Start-Sleep -Milliseconds 450
$shell.ShellExecute($uiExe, "", $dest, "open", 1)
"#,
            zip_path.to_string_lossy().replace('\'', "''"),
            stage_dir.to_string_lossy().replace('\'', "''"),
            install_dir.to_string_lossy().replace('\'', "''"),
            install_dir
                .join("ytmusic-background.exe")
                .to_string_lossy()
                .replace('\'', "''"),
            install_dir
                .join("ytmusic-ui.exe")
                .to_string_lossy()
                .replace('\'', "''"),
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
                    &helper_ps1.to_string_lossy(),
                ])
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
    fn upgrades_staged_ready_update_when_newer_release_ships() {
        assert!(should_download_update("0.2.0", "0.1.0", None));
        assert!(should_download_update("0.3.0", "0.1.0", Some("0.2.0")));
        assert!(!should_download_update("0.2.0", "0.1.0", Some("0.2.0")));
        assert!(!should_download_update("0.1.0", "0.1.0", None));
    }
}
