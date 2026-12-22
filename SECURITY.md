# Security Policy

## Architecture & Safeguards

- **Windows DPAPI Credential Vault:** Google session cookies captured during sign-in are encrypted using Windows `CryptProtectData` (bound to the current Windows user profile) and stored in `%APPDATA%\grav\YTMDesktop\data\google_auth.dpapi`. Plaintext cookies are never written to JSON or SQLite and are never passed to the React UI.
- **Isolated Auth WebView:** Google sign-in and background cookie rotation run in a dedicated WebView2 profile restricted to Google/YouTube HTTPS origins, separate from the main application UI. The main UI enforces a strict Content Security Policy (`withGlobalTauri: false`, `script-src 'self'`, `object-src 'none'`, `frame-ancestors 'none'`, `assetProtocol` disabled). Signing out or uninstalling removes the DPAPI vault, IPC token, and isolated auth profile.
- **Hardened Localhost IPC:** The background audio daemon binds exclusively to `127.0.0.1:47831`, rotates a fresh 256-bit random token (`X-YTMV2-Token`) on each daemon start, verifies it in middleware before parsing request bodies using constant-time comparison, validates the `Host` header against loopback, and rejects any request carrying a browser `Origin` header (mitigating CSRF and DNS rebinding).
- **Ephemeral Cookie Cleanup:** Any temporary cookie file created for authenticated `yt-dlp` fallback is overwritten in place and unlinked via an RAII guard immediately after use, `yt-dlp` runs inside a Windows kill-on-close Job Object with a strict timeout, `--ignore-config --no-plugin-dirs`, a minimal allowlisted subprocess environment, and orphaned temp files are swept on daemon startup and uninstall.
- **Supply-Chain Hardening for Downloads:** First-launch `yt-dlp` auto-bootstrap is pinned to an audited release tag with a hardcoded `SHA-256` digest so an upstream `/releases/latest` compromise cannot auto-propagate to new installs. All GitHub downloads (both `yt-dlp` and app updates) enforce an HTTPS-only GitHub redirect host allowlist, strict `SHA-256` verification, size limits, and atomic temp-file replacement, and the daemon verifies the managed `yt-dlp` binary's `SHA-256` before execution.

## Reporting a Vulnerability

If you discover a security issue, please open a private security advisory on GitHub rather than a public issue so it can be patched responsibly.
