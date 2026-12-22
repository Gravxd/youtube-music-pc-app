use crate::data_dir;
use anyhow::{anyhow, Context, Result};
use base64::Engine;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// Cross-process lock guard using a Windows named mutex (falls back to process-local mutex on non-Windows).
pub struct CrossProcessLock {
    #[cfg(windows)]
    handle: windows::Win32::Foundation::HANDLE,
    #[cfg(not(windows))]
    _guard: parking_lot::MutexGuard<'static, ()>,
}

impl CrossProcessLock {
    #[cfg(windows)]
    pub fn acquire(name: &str) -> Self {
        use windows::core::HSTRING;
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};

        let wide = HSTRING::from(name);
        let handle = unsafe {
            CreateMutexW(None, false, &wide).unwrap_or(HANDLE(std::ptr::null_mut()))
        };
        if !handle.is_invalid() {
            unsafe {
                let _ = WaitForSingleObject(handle, 5_000);
            }
        }
        Self { handle }
    }

    #[cfg(not(windows))]
    pub fn acquire(_name: &str) -> Self {
        static FALLBACK: std::sync::OnceLock<parking_lot::Mutex<()>> = std::sync::OnceLock::new();
        let m = FALLBACK.get_or_init(|| parking_lot::Mutex::new(()));
        Self { _guard: m.lock() }
    }
}

impl Drop for CrossProcessLock {
    fn drop(&mut self) {
        #[cfg(windows)]
        if !self.handle.is_invalid() {
            use windows::Win32::Foundation::CloseHandle;
            use windows::Win32::System::Threading::ReleaseMutex;
            unsafe {
                let _ = ReleaseMutex(self.handle);
                let _ = CloseHandle(self.handle);
            }
        }
    }
}

const VAULT_MUTEX_NAME: &str = "Local\\GravYTMDesktopVaultLock";

/// Essential Google / YouTube Music auth cookies captured from the isolated sign-in WebView.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct GoogleAuthSession {
    pub cookies: BTreeMap<String, String>,
    pub updated_at: String,
    pub account_name: Option<String>,
    pub account_handle: Option<String>,
    pub avatar_url: Option<String>,
    pub is_premium: bool,
}

fn sanitize_cookie_field(s: &str) -> String {
    s.chars()
        .filter(|&c| !matches!(c, '\r' | '\n' | '\t' | '\0'))
        .collect()
}

impl GoogleAuthSession {
    pub fn cookie_header(&self) -> String {
        self.cookies
            .iter()
            .map(|(k, v)| format!("{}={}", sanitize_cookie_field(k), sanitize_cookie_field(v)))
            .collect::<Vec<_>>()
            .join("; ")
    }

    pub fn sapisid(&self) -> Option<&str> {
        self.cookies
            .get("__Secure-3PAPISID")
            .or_else(|| self.cookies.get("SAPISID"))
            .or_else(|| self.cookies.get("__Secure-1PAPISID"))
            .map(|s| s.as_str())
    }

    pub fn is_valid(&self) -> bool {
        self.sapisid().is_some()
            && (self.cookies.contains_key("SID")
                || self.cookies.contains_key("__Secure-3PSID")
                || self.cookies.contains_key("__Secure-1PSID"))
    }

    /// Exports cookies in Netscape format for ephemeral yt-dlp fallback use.
    pub fn to_netscape_cookie_jar(&self) -> String {
        let mut out = String::from("# Netscape HTTP Cookie File\n");
        let expiry = chrono::Utc::now().timestamp() + 86400 * 365;
        for (name, value) in &self.cookies {
            let clean_name = sanitize_cookie_field(name);
            let clean_value = sanitize_cookie_field(value);
            if clean_name.is_empty() {
                continue;
            }
            let secure = if clean_name.starts_with("__Secure-") || clean_name.starts_with("__Host-")
            {
                "TRUE"
            } else {
                "FALSE"
            };
            out.push_str(&format!(
                ".youtube.com\tTRUE\t/\t{secure}\t{expiry}\t{clean_name}\t{clean_value}\n"
            ));
        }
        out
    }
}

pub fn vault_path() -> PathBuf {
    data_dir().join("google_auth.dpapi")
}

pub fn auth_epoch_path() -> PathBuf {
    data_dir().join("auth.epoch")
}

pub fn ipc_token_path() -> PathBuf {
    data_dir().join("ipc.token")
}

/// Overwrites a file's existing bytes in place (without truncating first) and removes it.
pub fn secure_remove_file(path: &Path) -> Result<()> {
    if !path.exists() {
        return Ok(());
    }
    if let Ok(mut file) = std::fs::OpenOptions::new().write(true).open(path) {
        if let Ok(len) = file.metadata().map(|m| m.len()) {
            let _ = file.seek(SeekFrom::Start(0));
            let zeros = [0u8; 4096];
            let mut remaining = len as usize;
            while remaining > 0 {
                let chunk = remaining.min(zeros.len());
                if file.write_all(&zeros[..chunk]).is_err() {
                    break;
                }
                remaining -= chunk;
            }
            let _ = file.sync_data();
        }
    }
    std::fs::remove_file(path)?;
    Ok(())
}

fn atomic_write(path: &Path, contents: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_file_name(format!(
        ".{}.{}.tmp",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("file"),
        uuid::Uuid::new_v4()
    ));
    std::fs::write(&tmp, contents)?;
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}

fn read_auth_epoch_unlocked() -> u64 {
    std::fs::read_to_string(auth_epoch_path())
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0)
}

fn write_auth_epoch_unlocked(epoch: u64) -> Result<()> {
    atomic_write(&auth_epoch_path(), epoch.to_string().as_bytes())
}

pub fn current_auth_epoch() -> u64 {
    let _lock = CrossProcessLock::acquire(VAULT_MUTEX_NAME);
    read_auth_epoch_unlocked()
}

pub fn bump_auth_epoch() -> Result<u64> {
    let _lock = CrossProcessLock::acquire(VAULT_MUTEX_NAME);
    let next = read_auth_epoch_unlocked().saturating_add(1);
    write_auth_epoch_unlocked(next)?;
    Ok(next)
}

/// Creates a fresh 256-bit random IPC token on daemon startup so tokens do not persist indefinitely.
pub fn create_fresh_ipc_token() -> Result<String> {
    let mut bytes = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut bytes);
    let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    atomic_write(&ipc_token_path(), token.as_bytes())?;
    Ok(token)
}

/// Ensures a 256-bit random IPC token exists on disk and returns it.
pub fn load_or_create_ipc_token() -> Result<String> {
    if let Some(existing) = read_ipc_token() {
        return Ok(existing);
    }
    create_fresh_ipc_token()
}

pub fn read_ipc_token() -> Option<String> {
    std::fs::read_to_string(ipc_token_path())
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| s.len() >= 48)
}

/// Constant-time token comparison to avoid timing side-channels on local IPC auth.
pub fn constant_time_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.as_bytes().iter().zip(b.as_bytes().iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(windows)]
fn dpapi_protect(plaintext: &[u8]) -> Result<Vec<u8>> {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let input = CRYPT_INTEGER_BLOB {
        cbData: plaintext.len() as u32,
        pbData: plaintext.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptProtectData(
            &input,
            windows::core::PCWSTR::null(),
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
        .context("Windows DPAPI CryptProtectData failed")?;
        let slice = std::slice::from_raw_parts(output.pbData, output.cbData as usize);
        let result = slice.to_vec();
        let _ = LocalFree(HLOCAL(output.pbData as *mut core::ffi::c_void));
        Ok(result)
    }
}

#[cfg(windows)]
fn dpapi_unprotect(ciphertext: &[u8]) -> Result<Vec<u8>> {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let input = CRYPT_INTEGER_BLOB {
        cbData: ciphertext.len() as u32,
        pbData: ciphertext.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptUnprotectData(
            &input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
        .context("Windows DPAPI CryptUnprotectData failed")?;
        let slice = std::slice::from_raw_parts(output.pbData, output.cbData as usize);
        let result = slice.to_vec();
        let _ = LocalFree(HLOCAL(output.pbData as *mut core::ffi::c_void));
        Ok(result)
    }
}

#[cfg(not(windows))]
fn dpapi_protect(plaintext: &[u8]) -> Result<Vec<u8>> {
    Ok(plaintext.to_vec())
}

#[cfg(not(windows))]
fn dpapi_unprotect(ciphertext: &[u8]) -> Result<Vec<u8>> {
    Ok(ciphertext.to_vec())
}

fn write_vault_unlocked(session: &GoogleAuthSession) -> Result<()> {
    let json = serde_json::to_vec(session)?;
    let encrypted = dpapi_protect(&json)?;
    let encoded = base64::engine::general_purpose::STANDARD.encode(encrypted);
    atomic_write(&vault_path(), encoded.as_bytes())
}

fn read_vault_unlocked() -> Result<Option<GoogleAuthSession>> {
    let path = vault_path();
    if !path.exists() {
        return Ok(None);
    }
    let encoded = std::fs::read_to_string(&path)?;
    let encrypted = base64::engine::general_purpose::STANDARD
        .decode(encoded.trim())
        .map_err(|e| anyhow!("Invalid DPAPI vault encoding: {e}"))?;
    let decrypted = dpapi_unprotect(&encrypted)?;
    let session: GoogleAuthSession = serde_json::from_slice(&decrypted)?;
    if !session.is_valid() {
        return Ok(None);
    }
    Ok(Some(session))
}

/// Encrypts and saves a fresh Google auth session using Windows DPAPI, bumping the epoch
/// so earlier in-flight requests cannot overwrite it.
pub fn save_auth_session(session: &GoogleAuthSession) -> Result<()> {
    let _lock = CrossProcessLock::acquire(VAULT_MUTEX_NAME);
    let next = read_auth_epoch_unlocked().saturating_add(1);
    write_auth_epoch_unlocked(next)?;
    write_vault_unlocked(session)
}

/// Saves a refreshed session only if the auth epoch has not changed since refresh started
/// (prevents a silent background refresh from undoing a concurrent sign-out).
pub fn save_auth_session_if_epoch(session: &GoogleAuthSession, expected_epoch: u64) -> Result<bool> {
    let _lock = CrossProcessLock::acquire(VAULT_MUTEX_NAME);
    if read_auth_epoch_unlocked() != expected_epoch {
        return Ok(false);
    }
    write_vault_unlocked(session)?;
    Ok(true)
}

/// Encrypted Last.fm and ListenBrainz scrobbler credentials (stored exclusively via Windows DPAPI).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ScrobblerCredentials {
    pub lastfm_api_key: Option<String>,
    pub lastfm_api_secret: Option<String>,
    pub lastfm_session_key: Option<String>,
    pub lastfm_username: Option<String>,
    pub listenbrainz_token: Option<String>,
    pub listenbrainz_username: Option<String>,
}

impl ScrobblerCredentials {
    pub fn has_lastfm(&self) -> bool {
        self.lastfm_api_key
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
            && self
                .lastfm_api_secret
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
            && self
                .lastfm_session_key
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
    }

    pub fn has_listenbrainz(&self) -> bool {
        self.listenbrainz_token
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
    }

    pub fn is_empty(&self) -> bool {
        self.lastfm_api_key.is_none()
            && self.lastfm_api_secret.is_none()
            && self.lastfm_session_key.is_none()
            && self.listenbrainz_token.is_none()
    }

    pub fn status(&self) -> crate::models::ScrobblerStatus {
        crate::models::ScrobblerStatus {
            lastfm_connected: self.has_lastfm(),
            lastfm_username: self.lastfm_username.clone(),
            lastfm_has_keys: self
                .lastfm_api_key
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
                && self
                    .lastfm_api_secret
                    .as_deref()
                    .is_some_and(|s| !s.trim().is_empty()),
            listenbrainz_connected: self.has_listenbrainz(),
            listenbrainz_username: self.listenbrainz_username.clone(),
            dpapi_encrypted: cfg!(windows),
        }
    }
}

pub fn scrobbler_vault_path() -> PathBuf {
    data_dir().join("scrobblers.dpapi")
}

pub fn save_scrobbler_credentials(creds: &ScrobblerCredentials) -> Result<()> {
    let _lock = CrossProcessLock::acquire(VAULT_MUTEX_NAME);
    let path = scrobbler_vault_path();
    if creds.is_empty() {
        return secure_remove_file(&path);
    }
    let json = serde_json::to_vec(creds)?;
    let encrypted = dpapi_protect(&json)?;
    let encoded = base64::engine::general_purpose::STANDARD.encode(encrypted);
    atomic_write(&path, encoded.as_bytes())
}

pub fn load_scrobbler_credentials() -> Result<ScrobblerCredentials> {
    let _lock = CrossProcessLock::acquire(VAULT_MUTEX_NAME);
    let path = scrobbler_vault_path();
    if !path.exists() {
        return Ok(ScrobblerCredentials::default());
    }
    let encoded = std::fs::read_to_string(&path)?;
    let encrypted = base64::engine::general_purpose::STANDARD
        .decode(encoded.trim())
        .map_err(|e| anyhow!("Invalid scrobbler DPAPI vault encoding: {e}"))?;
    let decrypted = dpapi_unprotect(&encrypted)?;
    let creds: ScrobblerCredentials = serde_json::from_slice(&decrypted)?;
    Ok(creds)
}

/// Merges rotated `Set-Cookie` values into the latest vault on disk under a cross-process lock,
/// refusing to write if sign-out bumped the epoch.
pub fn merge_rotated_cookies(
    expected_epoch: u64,
    updates: &[(String, String)],
) -> Result<Option<GoogleAuthSession>> {
    if updates.is_empty() {
        return Ok(None);
    }
    let _lock = CrossProcessLock::acquire(VAULT_MUTEX_NAME);
    if read_auth_epoch_unlocked() != expected_epoch {
        return Ok(None);
    }
    let Some(mut latest) = read_vault_unlocked()? else {
        return Ok(None);
    };
    let mut changed = false;
    for (name, val) in updates {
        if !val.is_empty()
            && latest.cookies.contains_key(name)
            && latest.cookies.get(name).map(|s| s.as_str()) != Some(val.as_str())
        {
            latest.cookies.insert(name.clone(), val.clone());
            changed = true;
        }
    }
    if changed {
        latest.updated_at = chrono::Utc::now().to_rfc3339();
        write_vault_unlocked(&latest)?;
        Ok(Some(latest))
    } else {
        Ok(None)
    }
}

/// Loads and decrypts the Google auth session alongside its current epoch.
pub fn load_auth_session_with_epoch() -> Result<(u64, Option<GoogleAuthSession>)> {
    let _lock = CrossProcessLock::acquire(VAULT_MUTEX_NAME);
    let epoch = read_auth_epoch_unlocked();
    let session = read_vault_unlocked()?;
    Ok((epoch, session))
}

/// Loads and decrypts the Google auth session from Windows DPAPI vault.
pub fn load_auth_session() -> Result<Option<GoogleAuthSession>> {
    let (_, session) = load_auth_session_with_epoch()?;
    Ok(session)
}

pub fn clear_auth_session() -> Result<()> {
    let _lock = CrossProcessLock::acquire(VAULT_MUTEX_NAME);
    let next = read_auth_epoch_unlocked().saturating_add(1);
    let _ = write_auth_epoch_unlocked(next);
    secure_remove_file(&vault_path())?;
    Ok(())
}
