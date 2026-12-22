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
