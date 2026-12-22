<h1 align="center">
  <img src="docs/logo.png" alt="" width="72" height="72" /><br/>
  YTM Desktop
</h1>

<p align="center">
  <strong>YouTube Music on PC, finally done properly.</strong><br/>
  Built for YouTube Music Premium listeners who love the catalogue, but want the speed, polish, and desktop controls that Spotify users have had for years.
</p>

<p align="center">
  <a href="https://github.com/Gravxd/youtube-music-pc-app/releases/latest/download/YTMDesktop-Setup.exe">
    <img alt="Download YTM Desktop for Windows 11" src="docs/download-button.svg" width="356" />
  </a>
  <br/>
  <sub>Free &nbsp;·&nbsp; Open source &nbsp;·&nbsp; Built for Windows 11 &nbsp;·&nbsp; Sign in with your Google account</sub>
</p>

<p align="center">
  <a href="#get-started"><strong>Get started</strong></a> &nbsp;·&nbsp;
  <a href="#why-this-exists"><strong>Why this exists</strong></a> &nbsp;·&nbsp;
  <a href="#what-you-can-do"><strong>What you can do</strong></a> &nbsp;·&nbsp;
  <a href="#questions"><strong>Questions</strong></a> &nbsp;·&nbsp;
  <a href="#every-feature"><strong>Every feature</strong></a> &nbsp;·&nbsp;
  <a href="#disclaimer--legal"><strong>Legal</strong></a> &nbsp;·&nbsp;
  <a href="https://github.com/Gravxd/youtube-music-pc-app/releases"><strong>What's new</strong></a>
</p>

---

> [!IMPORTANT]
> **Unofficial & Independent Client:** YTM Desktop is an independent, community open-source project and is **not affiliated with, endorsed by, sponsored by, or connected to Google LLC or YouTube**. "YouTube", "YouTube Music", and related names and marks are registered trademarks of Google LLC.
>
> This app is designed as a desktop player for people using their own **YouTube Music / YouTube Premium** account. It maintains a bounded local LRU playback cache for fast skips and seeking, and is **not** intended for exporting, redistributing, or ripping media files. Using any third-party YouTube client carries inherent account and Terms of Service risks — use it at your own discretion.

---

## Get started

1. **[Download YTM Desktop](https://github.com/Gravxd/youtube-music-pc-app/releases/latest/download/YTMDesktop-Setup.exe)** and run the installer. No admin prompt needed — it installs cleanly for your user account in seconds.
2. **Sign in with your Google account.** All of your playlists, Liked Music, listening history, and recommendations sync straight away.
3. **Hit play.** Fast cold starts, instant scrubbing, and automatic session memory — reopening the app brings back your last-played track, timestamp, and queue ready to resume.

> [!TIP]
> Press **Ctrl + K** anywhere in the app to jump straight to any song, artist, playlist, or setting without touching your mouse.

---

## Why this exists

If you pay for YouTube Music Premium, you've probably felt the same frustration on PC: the web app and browser PWA feel sluggish, burn hundreds of megabytes of RAM, lack proper desktop audio controls, and fall well behind Spotify's desktop experience.

YTM Desktop was built to fix that — not to work around subscriptions, but to give paying listeners a genuinely fast, responsive, native Windows 11 app that respects your hardware and fits right into a modern desktop setup (including Stream Deck, global hotkeys, Windows media controls, and selectable WASAPI audio outputs).

---

## What you can do

### Instant playback, without the browser bloat

Instead of wrapping an entire Chrome instance, playback runs in a dedicated pure-Rust background audio engine.

- **Lightweight & remembers where you left off.** Closing the window shuts everything down cleanly, and reopening brings back your last-played song, timestamp, and queue (paused, never auto-playing).
- **Tracks start in ~200 ms.** Pure-Rust HTTP/2 audio streaming and smart local caching make clicking play, skipping, and scrubbing feel immediate.
- **Native Windows audio.** Pick your exact WASAPI output device (headset, speakers, GoXLR, Voicemeeter, etc.) directly inside the app.

### Designed for desktop, not a stretched phone screen

A clean, dark interface tailored for PC monitors with crisp typography and native navigation.

- **Full library sync.** Home, Quick Picks, Explore, Moods & Genres, Search with live suggestions, Library, Liked Music, History, Artist pages, and playlist editing.
- **Dynamic Up Next radio.** Automatic queue continuation notifies you when upcoming music is refreshed, just like the official app.
- **Mouse back/forward buttons** (`Mouse 4 / Mouse 5`), `Alt + Left/Right`, and a collapsible sidebar rail (`Ctrl + B`).

### Real-time synced lyrics & built-in audio tuning

- **Millisecond-synced lyrics** via LRCLIB that smoothly highlight and scroll with the song — click any line to jump straight to that moment.
- **10-band parametric EQ** with presets and real-time adjustments, plus loudness normalization so tracks stay consistent.

### Control it from your Elgato Stream Deck

The Stream Deck plugin is bundled directly inside the app — open the **Stream Deck** tab and click **Install** (no manual downloads or Node setup).

- **Play / Pause** key with live album artwork
- **Next, Previous, Like, and Mute** keys
- **Stream Deck+ Volume Dial** with live percentage feedback and push-to-mute
- **Play Playlist** keys — bind any YouTube Music playlist URL or ID to a physical button

### Built with security first

- **Windows DPAPI encryption.** Your Google session is encrypted using Windows `CryptProtectData` tied to your Windows user profile — never saved in plaintext JSON or SQLite, and never exposed to the UI layer.
- **Isolated sign-in profile.** Google login runs in its own isolated WebView2 profile with a strict Content Security Policy on the main app window.
- **Hardened local API.** The Stream Deck localhost bridge (`127.0.0.1:47831`) requires a random 256-bit token and blocks all browser `Origin` headers to prevent CSRF or DNS rebinding. See [SECURITY.md](SECURITY.md) for the full breakdown.

---

## Questions

**Do I need a YouTube Music Premium account?**
This app is built primarily for YouTube Music Premium users who want a better PC experience for the service they already pay for. You sign in with your own Google account, and your account's normal permissions and library apply.

**Is my Google login safe?**
Yes. You sign in directly on Google's real login page inside an isolated WebView2 window — the app never sees or stores your password. Session cookies are encrypted immediately using Windows DPAPI (the same OS-level vault Chrome and Edge use) and never leave your PC except when talking directly to YouTube Music.

**Does it remember what I was listening to when I reopen it?**
Yes. Closing the app stops playback cleanly and saves your current song, playback position, and queue locally. When you reopen YTM Desktop, it restores your last track and timestamp paused so you can pick right back up whenever you press play.

**How do updates work?**
The app checks GitHub Releases automatically, verifies every update archive against its SHA-256 checksum, and installs cleanly on restart. You can also check manually anytime in **Settings → Updates & About**.

---

## Every feature

<details>
<summary><strong>Playback & Audio Engine</strong></summary>
<br/>

- Pure-Rust audio decoder (`symphonia`) and native Windows WASAPI output (`cpal`)
- ~200 ms cold-start playback with LRU local cache for instant skips and scrubbing
- Selectable Windows audio output devices
- 10-band parametric equalizer with presets
- Loudness normalization
- Queue management, shuffle, repeat (off / all / one), and automatic Up Next radio continuation
- Windows 11 System Media Transport Controls (SMTC) — lock screen, volume flyout, and media keys
- Customizable global keyboard shortcuts

</details>

<details>
<summary><strong>Library, Discovery & Navigation</strong></summary>
<br/>

- Home feed with Quick Picks, time-of-day header, and personalized shelves
- Explore, Moods & Genres, and Charts
- Instant search with autocomplete suggestions and filters (Songs, Albums, Artists, Playlists, Videos)
- Full Library sync: Playlists, Liked Music, History, Create/Delete playlists, Add/Remove tracks, Like/Dislike
- Artist pages with top songs, albums, singles, and shuffle/radio
- Command Palette (`Ctrl + K`)
- Mouse side-button (`Back` / `Forward`) and `Alt + Left/Right` navigation with scroll-position restore
- Collapsible sidebar (`Ctrl + B`)

</details>

<details>
<summary><strong>Lyrics, Integrations & Polish</strong></summary>
<br/>

- Real-time millisecond-synced lyrics (LRCLIB) with auto-scroll, click-to-seek, and plain-lyrics fallback
- Embedded 1-click Elgato Stream Deck plugin (`com.grav.ytmusicv2.sdPlugin`)
- Optional Discord Rich Presence (bring your own App ID)
- Built-in SHA-256 verified auto-updater via GitHub Releases
- Per-user Windows 11 installer (no UAC admin prompt required) with proper taskbar pinning and clean uninstall

</details>

---

## Building from source

Requires **Windows 11 (x64)**, [Rust](https://rustup.rs/) (stable MSVC toolchain), and [Bun](https://bun.sh/).

```powershell
# Run in dev mode with hot reload
.\scripts\dev.ps1

# Build optimized release binaries and silently install for the current user
.\scripts\install-local.ps1 -Rebuild -LaunchUi
```

---

## Help and ideas

- **Something not working?** [Report a problem](https://github.com/Gravxd/youtube-music-pc-app/issues/new?template=bug_report.yml)
- **Got an idea?** [Suggest a feature](https://github.com/Gravxd/youtube-music-pc-app/issues/new?template=suggestion.yml), or drop a 👍 on [ideas you like](https://github.com/Gravxd/youtube-music-pc-app/issues?q=is%3Aissue+is%3Aopen+label%3Aenhancement+sort%3Areactions-%2B1-desc).
- **Found a security issue?** Please see [SECURITY.md](SECURITY.md) for responsible disclosure.

---

## Disclaimer & Legal

- **Non-affiliation:** YTM Desktop is an unofficial, independent third-party desktop client created by **Grav**. It is not affiliated with, endorsed by, sponsored by, or officially connected to **Google LLC**, **YouTube**, **Elgato**, **Discord**, or **Microsoft**.
- **Trademarks:** All product names, logos, album artwork, and brands (including *YouTube*, *YouTube Music*, *Stream Deck*, *Discord*, and *Windows*) are the property of their respective owners and are used strictly for identification purposes. They are not covered by this project's license.
- **Respect for services & creators:** This client is intended for personal listening with your own YouTube Music account and is not designed for media export or redistribution. Users remain solely responsible for complying with [YouTube's Terms of Service](https://www.youtube.com/t/terms).
- **No warranty:** This software is provided *"as is"*, without warranty of any kind, express or implied, as detailed in the GPL-3.0 license.

## License

YTM Desktop is made by **Grav** and shared under the **[GPL-3.0 license](LICENSE)**. You're free to use it, study it, and modify it. If you distribute your own version, keep it open source under the same license and give credit.
