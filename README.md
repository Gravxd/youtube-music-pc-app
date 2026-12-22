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
  <img src="docs/screenshots/home.png" alt="YTM Desktop home view with multi-tab browsing, Quick Picks, dynamic album-art tinting, Up Next queue, and native playback controls" width="100%" />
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
2. **Walk through the 4-step Setup Wizard.** Sign in with Google, personalize your local name & avatar, pick your audio output device, tune crossfade/normalization, and optionally install the Elgato Stream Deck plugin. The playback engine (`yt-dlp`) sets itself up automatically in the background on first launch using a pinned, SHA-256-verified release.
3. **Hit play.** Instant cold starts, ~200 ms track launches, accurate scrubbing, and automatic session memory — closing the app stops playback cleanly, and reopening brings back your last-played track, timestamp, and queue ready to resume.

> [!TIP]
> Press **Ctrl + K** for the Command Palette, **Ctrl + T** / middle-click to open playlists or artists in a new tab, and **F** to enter Full-Screen Ambient Synced Lyrics.

---

## Why this exists

If you pay for YouTube Music Premium, you've probably felt the same frustration on PC: the web app and browser PWA feel sluggish, burn hundreds of megabytes of RAM, lack proper desktop audio controls, and fall well behind Spotify's desktop experience.

YTM Desktop was built to fix that — not to work around subscriptions, but to give paying listeners a genuinely fast, responsive, native Windows 11 app that respects your hardware and fits right into a modern desktop setup (including Stream Deck, global hotkeys, Windows media controls, selectable WASAPI audio outputs, crossfade, multi-tab browsing, and a floating Mini-Player).

---

## What you can do

### Instant playback, without the browser bloat

Instead of wrapping an entire Chrome instance, playback runs in a dedicated pure-Rust background audio engine.

- **Lightweight & remembers where you left off.** Closing the window shuts everything down cleanly, and reopening brings back your last-played song, timestamp, and queue (paused, never auto-playing).
- **Tracks start in ~200 ms.** Pure-Rust HTTP/2 audio streaming and smart local caching make clicking play, skipping, and scrubbing feel immediate.
- **True gapless & smooth crossfade.** Configurable equal-power PCM crossfade (`0–12s`), live playback speed (`0.5x–2.0x`), sleep timer (`15m–60m` or End of Track), loudness normalization, and a 10-band parametric EQ.
- **Resume where you left off.** Restores your queue, current track, playback position (paused so it never blasts audio unexpectedly), and window size/position across restarts.

### Full-screen ambient synced lyrics & dynamic tinting

Press **F** or click the album cover in the player bar for a full-screen listening mode powered by millisecond-synced lyrics via LRCLIB, with subtle dynamic album-art tinting throughout the app.

<p align="center">
  <img src="docs/screenshots/lyrics.png" alt="YTM Desktop full-screen Now Playing mode with blurred artwork backdrop and centered millisecond-synced lyrics" width="100%" />
</p>

### Multi-tab browsing, playlist tools & Apple Music / Spotify import

A clean, dark desktop interface built for real PC workflows — not a stretched mobile web view.

- **Import & sync from Apple Music and Spotify.** Paste a shared `music.apple.com` or `open.spotify.com` playlist link, or drop an exported `.xml`, `.txt`, `.csv`, or `.m3u` file. YTM Desktop matches official studio audio (avoiding karaoke, covers, and remixes), lets you review matches with 1-click alternates, and supports optional **one-way background auto-sync** that adds new songs without ever touching songs you added in YouTube Music.
- **Playlist sorting & duplicate cleaner.** Sort any playlist by playlist order, title, artist, album, or duration (saved per playlist), and scan full multi-page playlists to clean up duplicate tracks in one click.
- **Multi-tab browsing & drag-and-drop.** Keep multiple playlists, artists, and searches open side-by-side (`Ctrl + T`, `Ctrl + W`, `Ctrl + Tab`, middle-click any link or playlist to open in a new tab), drag tracks onto sidebar playlists, or drag-to-reorder your editable playlists.
- **Local display name & avatar presets.** Choose what the app calls you (defaulting cleanly to your first name) and pick your Google photo, initials, or 8 built-in gradient icon presets.

### Always-on-top Mini-Player & Elgato Stream Deck

Pop out a compact, borderless, draggable **Mini-Player** that stays neatly on top while you work or game — synced live with the background daemon.

<p align="center">
  <img src="docs/screenshots/mini-player.png" alt="YTM Desktop always-on-top floating Mini-Player with artwork, transport controls, like, and volume" width="380" />
</p>

Prefer hardware keys? Open the **Stream Deck & Plugins** tab and click **Install** (no manual downloads or Node setup):

- **Play / Pause** key with live album artwork
- **Next, Previous, Like, and Mute** keys
- **Stream Deck+ Volume Dial** with live percentage feedback and push-to-mute
- **Play Playlist** keys — bind any YouTube Music playlist URL or ID to a physical button

### Local listening stats, recap & scrobbling

Track your listening habits privately on your own PC — plus optional **Last.fm** and **ListenBrainz** scrobbling with DPAPI-encrypted tokens.

<p align="center">
  <img src="docs/screenshots/stats.png" alt="YTM Desktop local Listening Recap and Stats view showing tracks played, listening time, daily activity chart, top tracks, and top artists" width="100%" />
</p>

### Built with security first

- **Windows DPAPI encryption.** Your Google session and Last.fm / ListenBrainz scrobbler tokens are encrypted using Windows `CryptProtectData` tied to your Windows user profile — never saved in plaintext JSON or SQLite, and never exposed to the UI layer.
- **Isolated sign-in profile.** Google login runs in its own isolated WebView2 profile with a strict Content Security Policy (`withGlobalTauri: false`, no remote scripts or fonts) on the main app window.
- **Supply-chain & local API hardening.** First-run `yt-dlp` bootstrap is pinned to an audited release with a hardcoded `SHA-256` digest, all GitHub downloads enforce HTTPS-only GitHub redirect pinning and `SHA-256` verification, managed binaries are integrity-checked before execution inside a minimal subprocess environment, and the Stream Deck localhost bridge (`127.0.0.1:47831`) requires a random 256-bit token while blocking browser `Origin` headers. See [SECURITY.md](SECURITY.md) for the full breakdown.

---

## Questions

**Do I need a YouTube Music Premium account?**
This app is built primarily for YouTube Music Premium users who want a better PC experience for the service they already pay for. You sign in with your own Google account, and your account's normal permissions and library apply.

**Is my Google login safe?**
Yes. You sign in directly on Google's real login page inside an isolated WebView2 window — the app never sees or stores your password. Session cookies are encrypted immediately using Windows DPAPI (the same OS-level vault Chrome and Edge use) and never leave your PC except when talking directly to YouTube Music.

**Does it remember what I was listening to when I reopen it?**
Yes. Closing the app stops playback cleanly and saves your current song, playback position, and queue locally. When you reopen YTM Desktop, it restores your last track and timestamp paused so you can pick right back up whenever you press play.

**How do updates work?**
The app checks GitHub Releases automatically, verifies every update archive against its SHA-256 checksum, and installs cleanly on restart. You can also check manually anytime in **Settings → General → Setup & Updates**.

---

## Every feature

<details>
<summary><strong>Playback & Audio Engine</strong></summary>
<br/>

- Pure-Rust audio decoder (`symphonia`) and native Windows WASAPI output (`cpal`)
- ~200 ms cold-start playback with LRU local cache for instant skips and scrubbing
- Selectable Windows WASAPI output devices
- True gapless playback and equal-power PCM crossfade (`0–12s`)
- Smooth playback speed control (`0.5x–2.0x`) and Sleep Timer (`15m`, `30m`, `45m`, `60m`, or End of Track)
- 10-band parametric equalizer with presets and loudness normalization
- Resume last session (queue, track, paused position, and window bounds restored across restarts)
- Queue management, shuffle, repeat (off / all / one), and automatic Up Next radio continuation
- Windows 11 System Media Transport Controls (SMTC) — lock screen, volume flyout, and media keys
- Customizable global keyboard shortcuts

</details>

<details>
<summary><strong>Library, Discovery & Navigation</strong></summary>
<br/>

- Guided 4-step First-Run Setup Wizard (re-runnable anytime from Settings)
- Home feed with Quick Picks, time-of-day header, and personalized shelves
- Explore, Moods & Genres, and Charts
- Instant search with autocomplete suggestions and filters (Songs, Albums, Artists, Playlists, Videos)
- Full Library sync: Playlists, Liked Music, History, Create/Delete playlists, Add/Remove tracks, Instant optimistic Like/Dislike
- Apple Music & Spotify playlist import (shared links + `.xml`, `.txt`, `.csv`, `.m3u` exports) with official-audio matching and optional one-way background auto-sync
- Per-playlist sorting controls and full-playlist batched Duplicate Remover
- Local profile personalization (custom display name + Google photo, initials, or 8 gradient icon presets)
- Drag-and-drop tracks onto sidebar playlists to add, and drag-to-reorder inside user-owned editable playlists
- Multi-tab browsing (`Ctrl + T`, `Ctrl + W`, `Ctrl + Tab`, middle-click to open/close) with independent history and scroll per tab
- Recently Played tab in the right drawer & local Listening Stats / Recap view powered by SQLite
- Command Palette (`Ctrl + K`), mouse back/forward buttons, and collapsible sidebar (`Ctrl + B`)

</details>

<details>
<summary><strong>Lyrics, Visuals & Integrations</strong></summary>
<br/>

- Full-Screen Now Playing / Ambient Synced Lyrics mode (`F`) with blurred cover backdrop and click-to-seek LRCLIB lyrics
- Dynamic album-art color tinting for subtle ambient player and hero glows
- Always-on-top borderless floating Mini-Player synced live over SSE
- Embedded 1-click Elgato Stream Deck plugin (`com.grav.ytmusicv2.sdPlugin`)
- Last.fm & ListenBrainz scrobbling with Windows DPAPI encrypted credentials
- Optional Discord Rich Presence and optional silent Now-Playing Windows 11 toast notifications (off by default)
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

- **Non-affiliation:** YTM Desktop is an unofficial, independent third-party desktop client created by **Grav**. It is not affiliated with, endorsed by, sponsored by, or officially connected to **Google LLC**, **YouTube**, **Elgato**, **Discord**, **Last.fm**, **ListenBrainz**, or **Microsoft**.
- **Trademarks:** All product names, logos, album artwork, and brands (including *YouTube*, *YouTube Music*, *Stream Deck*, *Discord*, and *Windows*) are the property of their respective owners and are used strictly for identification purposes. They are not covered by this project's license.
- **Respect for services & creators:** This client is intended for personal listening with your own YouTube Music account and is not designed for media export or redistribution. Users remain solely responsible for complying with [YouTube's Terms of Service](https://www.youtube.com/t/terms).
- **No warranty:** This software is provided *"as is"*, without warranty of any kind, express or implied, as detailed in the GPL-3.0 license.

## License

YTM Desktop is made by **Grav** and shared under the **[GPL-3.0 license](LICENSE)**. You're free to use it, study it, and modify it. If you distribute your own version, keep it open source under the same license and give credit.
