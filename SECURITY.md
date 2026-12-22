# Security Policy

## Architecture & Safeguards

- **Windows DPAPI Credential Vault:** Google session cookies captured during sign-in are encrypted using Windows `CryptProtectData` (bound to the current Windows user profile) and stored in `%APPDATA%\grav\YTMDesktop\data\google_auth.dpapi`. Plaintext cookies are never written to JSON or SQLite and are never passed to the React UI.
- **Isolated Auth WebView:** Google sign-in and background cookie rotation run in a dedicated WebView2 profile separate from the main application UI. The main UI enforces a strict Content Security Policy (`withGlobalTauri: false`, `script-src 'self'`, `object-src 'none'`, `frame-ancestors 'none'`, `assetProtocol` disabled).
- **Hardened Localhost IPC:** The background audio daemon binds exclusively to `127.0.0.1:47831`, verifies a 256-bit random token (`X-YTMV2-Token`) using constant-time comparison, validates the `Host` header against loopback, and rejects any request carrying a browser `Origin` header (mitigating CSRF and DNS rebinding).
- **Ephemeral Cookie Cleanup:** Any temporary cookie file created for fallback authentication is overwritten with zeroes and unlinked immediately after use, and orphaned temp files are swept on daemon startup.

## Reporting a Vulnerability

If you discover a security issue, please open a private security advisory on GitHub rather than a public issue so it can be patched responsibly.
