import React, { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  Loader2,
  Maximize2,
  Music,
  Pause,
  Play,
  SkipBack,
  SkipForward,
  ThumbsUp,
  Volume1,
  Volume2,
  VolumeX,
  X,
} from "lucide-react";
import { api } from "../api";
import type { PlayerSnapshot } from "../types";
import { formatArtists } from "../types";
import { Artwork, thumb } from "./HomeView";
import { usePlaybackPosition } from "../utils/usePlaybackPosition";

const EMPTY: PlayerSnapshot = {
  daemon_running: false,
  is_playing: false,
  is_buffering: false,
  current_track: null,
  position_secs: 0,
  duration_secs: 0,
  volume: 0.75,
  muted: false,
  shuffle: false,
  repeat: "off",
  autoplay: true,
  queue: [],
  queue_index: null,
  codec_label: null,
  bitrate_kbps: null,
  resolver_label: null,
  loudness_db: null,
  output_device: null,
  last_error: null,
  queue_notice: null,
  playback_speed: 1.0,
  sleep_timer_ends_at: null,
  sleep_timer_end_of_track: false,
  crossfade_secs: 0,
  revision: 0,
};

export function MiniPlayer() {
  const [snap, setSnap] = useState<PlayerSnapshot>(EMPTY);
  const [showVol, setShowVol] = useState(false);

  useEffect(() => {
    // Keep crisp native sizing regardless of main window's font scale
    document.documentElement.style.fontSize = "16px";
    api.getPlayerSnapshot().then(setSnap).catch(() => {});
    const unlisten = listen<PlayerSnapshot>("daemon-snapshot", (ev) => {
      setSnap(ev.payload);
    });
    return () => {
      unlisten.then((u) => u()).catch(() => {});
    };
  }, []);

  const track = snap.current_track;
  const { position, duration } = usePlaybackPosition(snap, 250);
  const pct = duration > 0 ? Math.min(100, (position / duration) * 100) : 0;
  const liked = track?.like_status === "liked";

  const send = (cmd: Parameters<typeof api.sendCommand>[0]) => {
    api.sendCommand(cmd).then(setSnap).catch(() => {});
  };

  const VolIcon =
    snap.muted || snap.volume === 0
      ? VolumeX
      : snap.volume < 0.5
        ? Volume1
        : Volume2;

  return (
    <div className="h-screen w-screen bg-[#0c0c0e] text-zinc-100 flex flex-col overflow-hidden relative select-none border border-white/[0.12] rounded-xl">
      {/* Subtle blurred album-art backdrop */}
      {track?.thumbnail_url && (
        <img
          src={thumb(track.thumbnail_url, 128) ?? track.thumbnail_url}
          alt=""
          className="pointer-events-none absolute inset-0 w-full h-full object-cover opacity-20 blur-2xl scale-125"
        />
      )}
      <div className="pointer-events-none absolute inset-0 bg-gradient-to-r from-[#0c0c0e]/90 via-[#0c0c0e]/75 to-[#0c0c0e]/90" />

      {/* Top drag strip with window actions */}
      <div
        data-tauri-drag-region
        className="relative z-10 h-6 px-2.5 flex items-center justify-between shrink-0"
      >
        <div data-tauri-drag-region className="flex items-center gap-1.5">
          <span className="w-2.5 h-2.5 rounded-full bg-[#ff0033]" />
          <span className="text-[10px] font-semibold tracking-wide text-zinc-400">
            YTM Mini
          </span>
        </div>

        <div className="flex items-center gap-0.5">
          <button
            type="button"
            onClick={() => api.restoreMainFromMini().catch(() => {})}
            title="Restore main window"
            className="p-1 rounded text-zinc-400 hover:text-white hover:bg-white/[0.1] transition-colors"
          >
            <Maximize2 className="w-3 h-3" />
          </button>
          <button
            type="button"
            onClick={() => api.closeMiniPlayer().catch(() => {})}
            title="Close Mini-Player"
            className="p-1 rounded text-zinc-400 hover:text-white hover:bg-rose-500/80 transition-colors"
          >
            <X className="w-3 h-3" />
          </button>
        </div>
      </div>

      {/* Main row: Artwork + info + controls */}
      <div
        data-tauri-drag-region
        className="relative z-10 flex-1 px-3 pb-2 flex items-center gap-3 min-h-0"
      >
        <Artwork
          src={thumb(track?.thumbnail_url ?? null, 128)}
          icon={Music}
          className="w-16 h-16 rounded-lg shrink-0 border border-white/[0.12] shadow-lg"
        />

        <div className="min-w-0 flex-1 flex flex-col justify-between h-16">
          <div data-tauri-drag-region className="min-w-0">
            <div className="text-[13px] font-semibold text-white truncate leading-tight">
              {track ? track.title : "Nothing playing"}
            </div>
            <div className="text-[11px] text-zinc-400 truncate mt-0.5">
              {track ? formatArtists(track) : "Play a track in YTM Desktop"}
            </div>
          </div>

          <div className="flex items-center justify-between gap-1">
            <div className="flex items-center gap-1">
              <button
                type="button"
                disabled={!track}
                onClick={() => send({ type: "previous" })}
                className="p-1.5 rounded-md text-zinc-300 hover:text-white hover:bg-white/[0.08] disabled:opacity-30 transition-colors"
                title="Previous"
              >
                <SkipBack className="w-3.5 h-3.5" fill="currentColor" />
              </button>
              <button
                type="button"
                disabled={!track}
                onClick={() => send({ type: "toggle_play" })}
                className="w-7 h-7 rounded-full bg-white text-black hover:scale-105 active:scale-95 disabled:opacity-35 flex items-center justify-center transition-transform"
                title={snap.is_playing ? "Pause" : "Play"}
              >
                {snap.is_buffering ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                ) : snap.is_playing ? (
                  <Pause className="w-3.5 h-3.5" fill="currentColor" />
                ) : (
                  <Play className="w-3.5 h-3.5 ml-0.5" fill="currentColor" />
                )}
              </button>
              <button
                type="button"
                disabled={!track}
                onClick={() => send({ type: "next" })}
                className="p-1.5 rounded-md text-zinc-300 hover:text-white hover:bg-white/[0.08] disabled:opacity-30 transition-colors"
                title="Next"
              >
                <SkipForward className="w-3.5 h-3.5" fill="currentColor" />
              </button>
            </div>

            <div className="flex items-center gap-1">
              <button
                type="button"
                disabled={!track}
                onClick={() => send({ type: "toggle_like" })}
                className={`p-1.5 rounded-md transition-colors disabled:opacity-30 ${
                  liked
                    ? "text-white bg-white/[0.14]"
                    : "text-zinc-400 hover:text-white hover:bg-white/[0.08]"
                }`}
                title={liked ? "Remove like" : "Like"}
              >
                <ThumbsUp className="w-3.5 h-3.5" fill={liked ? "currentColor" : "none"} />
              </button>

              <div className="flex items-center gap-1">
                <button
                  type="button"
                  onClick={() => setShowVol((v) => !v)}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    send({ type: "toggle_mute" });
                  }}
                  className="p-1.5 rounded-md text-zinc-400 hover:text-white hover:bg-white/[0.08] transition-colors"
                  title="Volume (right-click to mute)"
                >
                  <VolIcon className="w-3.5 h-3.5" />
                </button>
                {showVol && (
                  <input
                    type="range"
                    min={0}
                    max={1}
                    step={0.02}
                    value={snap.muted ? 0 : snap.volume}
                    onChange={(e) => send({ type: "set_volume", volume: Number(e.target.value) })}
                    className="ytm-slider w-16"
                    aria-label="Volume"
                  />
                )}
              </div>
            </div>
          </div>
        </div>
      </div>

      {/* Bottom progress bar */}
      <div className="relative z-10 h-1 w-full bg-white/[0.1] shrink-0">
        <div
          className="h-full bg-[#ff0033] transition-[width] duration-200"
          style={{ width: `${pct}%` }}
        />
      </div>
    </div>
  );
}
