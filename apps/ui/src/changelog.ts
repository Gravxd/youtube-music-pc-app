export type ChangeKind = "added" | "improved" | "fixed";

export interface ChangeEntry {
  kind: ChangeKind;
  text: string;
}

export interface ReleaseNotes {
  version: string;
  date: string;
  headline: string;
  changes: ChangeEntry[];
}

export const CHANGELOG: ReleaseNotes[] = [
  {
    version: "0.3.2",
    date: "Stability & Playback Update",
    headline: "Zero-Lag Scrubbing, Instant Cold-Boot Playlists & Playback Reliability Fixes",
    changes: [
      {
        kind: "improved",
        text: "Zero-lag pointer-captured scrub bar with immediate seek on new tracks, click-to-jump volume slider, and shared optimistic seek sync in Full-Screen Now Playing.",
      },
      {
        kind: "fixed",
        text: "Cold opens now keep cached playlists and Home feed intact across silent Google cookie refreshes and show loading skeletons instead of flashing \"No playlists yet.\"",
      },
      {
        kind: "fixed",
        text: "Fixed playback getting stuck loading after multiple gapless transitions followed by manual track switches, and eliminated stale Now Playing states when switching back to the app.",
      },
      {
        kind: "fixed",
        text: "Removed duplicate music-video counterparts from Up Next queues, ensured \"Play all\" queues full multi-page playlists in order, and hardened Mini-Player sync, toast notifications, and offline startup.",
      },
    ],
  },
  {
    version: "0.3.1",
    date: "Bug Fix Update",
    headline: "Instant Imported Playlists & Clean Playlist Pagination",
    changes: [
      {
        kind: "fixed",
        text: "Newly imported Apple Music & Spotify playlists now open immediately with all tracks populated and appear on the sidebar right away instead of showing a transient empty page while YouTube finishes indexing.",
      },
      {
        kind: "fixed",
        text: "Fixed \"Load more tracks\" showing on short playlists and loading YouTube Music's recommended Suggestions shelf with duplicated songs; pagination is now strictly scoped to actual playlist tracks.",
      },
    ],
  },
  {
    version: "0.3.0",
    date: "Feature & Performance Update",
    headline: "Apple Music & Spotify Import/Sync, Playlist Tools, Local Profiles & Instant Cold Starts",
    changes: [
      {
        kind: "added",
        text: "Apple Music & Spotify Playlist Import and One-Way Sync: paste a shared playlist link or drop an exported .xml / .txt / .csv / .m3u file, review official-audio matches with alternate picks, and optionally enable non-destructive background auto-sync.",
      },
      {
        kind: "added",
        text: "Playlist Sorting (playlist order, title, artist, album, duration — remembered per playlist) and one-click Duplicate Remover that scans full multi-page playlists and removes selected duplicates in batches.",
      },
      {
        kind: "added",
        text: "Local Profile Personalization: set a custom display name (defaulting cleanly to your Google first name, including hyphenated names) and pick between your Google photo, initials, or 8 gradient icon presets.",
      },
      {
        kind: "improved",
        text: "Much faster cold starts: eliminated Windows' ~2s loopback startup wait, added instant Frame-1 session preview from SQLite, and stale-while-revalidate caching for your profile, playlists, and Home feed.",
      },
      {
        kind: "improved",
        text: "Automatic first-launch playback engine setup (yt-dlp) pinned to an audited SHA-256 release, strict GitHub-only HTTPS redirect pinning, pre-execution integrity checks, and isolated subprocess execution.",
      },
      {
        kind: "improved",
        text: "Real-time 60fps synced lyrics with tighter timing, instant optimistic click-to-seek, and broader security & concurrency hardening across the audio engine, IPC, and Stream Deck plugin.",
      },
      {
        kind: "fixed",
        text: "Fixed lyrics click-to-seek jumping ahead when a previous track's duration leaked into lyrics lookup or matched a remix version, and ensured closing the window stops playback cleanly while keeping paused session memory on reopen.",
      },
    ],
  },
  {
    version: "0.2.0",
    date: "Major Feature Update",
    headline: "Setup Wizard, Crossfade & Gapless, Mini-Player, Multi-Tab Browsing, Ambient Lyrics & Scrobbling",
    changes: [
      {
        kind: "added",
        text: "Friendly 4-step First-Run Setup Wizard for Google Sign-In, audio output, crossfade, and Stream Deck setup — plus a Re-run Setup Wizard option in Settings.",
      },
      {
        kind: "added",
        text: "Always-on-Top Floating Mini-Player synced live with the background daemon, featuring artwork, transport controls, likes, volume, and one-click return to the main window.",
      },
      {
        kind: "added",
        text: "True Gapless Playback & Equal-Power PCM Crossfade (0–12s), plus live Playback Speed (0.5x–2.0x) and Sleep Timer (15m / 30m / 45m / 60m / End of Track) right in the player bar.",
      },
      {
        kind: "added",
        text: "Resume Last Session: remembers your queue, current track, playback position (restored paused), and window size/position across restarts.",
      },
      {
        kind: "added",
        text: "Multi-Tab Browsing with independent history & scroll per tab (Ctrl+T, Ctrl+W, Ctrl+Tab, middle-click to open in a new tab) and Drag-and-Drop playlist management (drop tracks onto sidebar playlists or drag to reorder editable playlists).",
      },
      {
        kind: "added",
        text: "Full-Screen Now Playing & Ambient Synced Lyrics mode (press F or click album art), Dynamic Album-Art Tinting, Recently Played drawer tab, and Local Listening Stats & Recap view.",
      },
      {
        kind: "added",
        text: "Last.fm and ListenBrainz scrobbling with Windows DPAPI encrypted credentials, plus optional quiet Now-Playing Windows toast notifications (off by default).",
      },
      {
        kind: "improved",
        text: "Instant optimistic Like/Dislike updates across the UI and Stream Deck with automatic rollback on network errors, and a cleaner, better-organized Settings layout.",
      },
    ],
  },
  {
    version: "0.1.0",
    date: "Initial Release",
    headline: "Split-Process Audio Engine, Instant Playback, Synced Lyrics & Stream Deck Plugin",
    changes: [
      {
        kind: "added",
        text: "Dedicated pure-Rust audio engine with instant session memory: closing the app stops playback cleanly, and reopening restores your last-played song, timestamp, and queue (paused).",
      },
      {
        kind: "added",
        text: "Pure-Rust HTTP/2 audio head streaming (~200 ms cold starts) with an LRU local disk cache for instant skips and scrubbing, plus selectable Windows WASAPI output devices, loudness normalization, and a 10-band parametric EQ.",
      },
      {
        kind: "added",
        text: "Full YouTube Music account sync with Home, Quick Picks, Explore, Moods & Genres, Search with live suggestions, Library, Liked Music, History, Artist pages, Playlist management, and automatic Up Next radio continuation.",
      },
      {
        kind: "added",
        text: "Real-time millisecond-synced lyrics via LRCLIB with smooth auto-scroll, click-to-seek, and automatic plain-lyrics fallback.",
      },
      {
        kind: "added",
        text: "Embedded 1-click Elgato Stream Deck plugin with Play/Pause (live album art), Next, Previous, Like, Mute, Stream Deck+ Volume Dial, and Play Playlist actions.",
      },
      {
        kind: "added",
        text: "Native desktop controls: Windows 11 SMTC, global hotkeys, mouse back/forward navigation, Command Palette (Ctrl+K), collapsible sidebar (Ctrl+B), and SHA-256 verified auto-updates via GitHub Releases.",
      },
      {
        kind: "improved",
        text: "Security-first sign-in and local API: Windows DPAPI encrypted Google cookie vault, isolated auth WebView2 profile, strict CSP, and token-authenticated localhost IPC with Origin and Host blocking.",
      },
    ],
  },
];

export function compareVersions(a: string, b: string): number {
  const pa = a.replace(/^v/i, "").split(".").map((n) => parseInt(n, 10) || 0);
  const pb = b.replace(/^v/i, "").split(".").map((n) => parseInt(n, 10) || 0);
  for (let i = 0; i < Math.max(pa.length, pb.length); i++) {
    const diff = (pa[i] ?? 0) - (pb[i] ?? 0);
    if (diff !== 0) return diff;
  }
  return 0;
}
