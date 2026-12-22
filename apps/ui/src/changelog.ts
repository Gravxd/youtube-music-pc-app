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
