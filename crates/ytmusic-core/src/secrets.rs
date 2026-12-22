use crate::data_dir;
use anyhow::{anyhow, Context, Result};
use base64::Engine;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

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

impl GoogleAuthSession {
    pub fn cookie_header(&self) -> String {
        self.cookies
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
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
            let secure = if name.starts_with("__Secure-") || name.starts_with("__Host-") {
                "TRUE"
            } else {
                "FALSE"
            };
            out.push_str(&format!(
                ".youtube.com\tTRUE\t/\t{secure}\t{expiry}\t{name}\t{value}\n"
            ));
        }
        out
    }
}

pub fn vault_path() -> PathBuf {
    data_dir().join("google_auth.dpapi")
}

pub fn ipc_token_path() -> PathBuf {
    data_dir().join("ipc.token")
}

/// Ensures a 256-bit random IPC token exists on disk and returns it.
pub fn load_or_create_ipc_token() -> Result<String> {
    let path = ipc_token_path();
    if let Ok(existing) = std::fs::read_to_string(&path) {
        let trimmed = existing.trim();
        if trimmed.len() >= 48 {
            return Ok(trimmed.to_string());
        }
    }
    let mut bytes = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut bytes);
    let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("token.tmp");
    std::fs::write(&tmp, &token)?;
    std::fs::rename(&tmp, &path)?;
    Ok(token)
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
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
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
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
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

/// Encrypts and saves the Google auth session using Windows DPAPI.
pub fn save_auth_session(session: &GoogleAuthSession) -> Result<()> {
    let json = serde_json::to_vec(session)?;
    let encrypted = dpapi_protect(&json)?;
    let encoded = base64::engine::general_purpose::STANDARD.encode(encrypted);
    let path = vault_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("dpapi.tmp");
    std::fs::write(&tmp, encoded)?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

/// Loads and decrypts the Google auth session from Windows DPAPI vault.
pub fn load_auth_session() -> Result<Option<GoogleAuthSession>> {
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

pub fn clear_auth_session() -> Result<()> {
    clear_dpapi_file(&vault_path())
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
    let path = scrobbler_vault_path();
    if creds.is_empty() {
        return clear_dpapi_file(&path);
    }
    let json = serde_json::to_vec(creds)?;
    let encrypted = dpapi_protect(&json)?;
    let encoded = base64::engine::general_purpose::STANDARD.encode(encrypted);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("dpapi.tmp");
    std::fs::write(&tmp, encoded)?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

pub fn load_scrobbler_credentials() -> Result<ScrobblerCredentials> {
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

fn clear_dpapi_file(path: &PathBuf) -> Result<()> {
    if path.exists() {
        if let Ok(meta) = std::fs::metadata(path) {
            let zeros = vec![0u8; meta.len() as usize];
            let _ = std::fs::write(path, zeros);
        }
        std::fs::remove_file(path)?;
    }
    Ok(())
}
