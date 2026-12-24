import React, { memo, useCallback, useEffect, useRef, useState } from "react";
import {
  Play,
  Pause,
  SkipBack,
  SkipForward,
  Shuffle,
  Repeat,
  Repeat1,
  ThumbsUp,
  ThumbsDown,
  Volume2,
  Volume1,
  VolumeX,
  ListMusic,
  Mic2,
  Sliders,
  Loader2,
  Music,
  Moon,
  Gauge,
  PictureInPicture2,
  Maximize2,
} from "lucide-react";
import type { LikeStatus, PlayerSnapshot, Route } from "../types";
import { formatArtists, formatDuration } from "../types";
import { usePlaybackPosition } from "../positionStore";
import { Artwork, thumb } from "./HomeView";

interface PlayerBarProps {
  snapshot: PlayerSnapshot;
  likeOverride?: LikeStatus;
  drawerTab: "queue" | "lyrics" | "related" | "recent" | null;
  eqEnabled: boolean;
  onToggleDrawer: (tab: "queue" | "lyrics") => void;
  onOpenEq: () => void;
  onOpenMiniPlayer: () => void;
  onOpenNowPlaying: () => void;
  onTogglePlay: () => void;
  onNext: () => void;
  onPrev: () => void;
  onSeek: (secs: number) => void;
  onVolume: (v: number) => Promise<void> | void;
  onToggleMute: () => void;
  onToggleShuffle: () => void;
  onCycleRepeat: () => void;
  onToggleLike: () => void;
  onDislike: () => void;
  onSetSpeed: (speed: number) => void;
  onSetSleepTimer: (minutes: number | null, endOfTrack?: boolean) => void;
  onNavigate: (r: Route) => void;
}

const SPEED_PRESETS = [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0];
const SLEEP_PRESETS = [15, 30, 45, 60];

export function VolumeSlider({
  value,
  onChange,
  className = "w-20 xl:w-24",
}: {
  value: number;
  onChange: (vol: number) => void;
  className?: string;
}) {
  const trackRef = useRef<HTMLDivElement>(null);
  const draggingRef = useRef(false);
  const [dragging, setDragging] = useState(false);

  const calcVol = (clientX: number): number | null => {
    const el = trackRef.current;
    if (!el) return null;
    const rect = el.getBoundingClientRect();
    if (rect.width <= 0) return null;
    const ratio = Math.max(0, Math.min(1, (clientX - rect.left) / rect.width));
    return Math.round(ratio * 100) / 100;
  };

  const clamped = Math.max(0, Math.min(1, value));
  const pct = clamped * 100;

  return (
    <div
      ref={trackRef}
      role="slider"
      tabIndex={0}
      aria-label="Volume"
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={Math.round(pct)}
      aria-valuetext={`${Math.round(pct)}%`}
      onPointerDown={(e) => {
        if (e.button !== 0) return;
        e.preventDefault();
        e.currentTarget.setPointerCapture(e.pointerId);
        draggingRef.current = true;
        setDragging(true);
        const next = calcVol(e.clientX);
        if (next !== null) onChange(next);
      }}
      onPointerMove={(e) => {
        if (!draggingRef.current) return;
        const next = calcVol(e.clientX);
        if (next !== null) onChange(next);
      }}
      onPointerUp={() => {
        draggingRef.current = false;
        setDragging(false);
      }}
      onPointerCancel={() => {
        draggingRef.current = false;
        setDragging(false);
      }}
      onWheel={(e) => {
        e.preventDefault();
        const delta = e.deltaY < 0 ? 0.05 : -0.05;
        onChange(Math.round(Math.max(0, Math.min(1, clamped + delta)) * 100) / 100);
      }}
      onKeyDown={(e) => {
        if (e.key === "ArrowRight" || e.key === "ArrowUp") {
          e.preventDefault();
          onChange(Math.min(1, Math.round((clamped + 0.05) * 100) / 100));
        } else if (e.key === "ArrowLeft" || e.key === "ArrowDown") {
          e.preventDefault();
          onChange(Math.max(0, Math.round((clamped - 0.05) * 100) / 100));
        } else if (e.key === "Home") {
          e.preventDefault();
          onChange(0);
        } else if (e.key === "End") {
          e.preventDefault();
          onChange(1);
        }
      }}
      className={`py-2 group cursor-pointer touch-none select-none outline-none focus-visible:ring-1 focus-visible:ring-accent rounded ${className}`}
    >
      <div className="h-1 rounded-full bg-white/20 w-full relative">
        <div
          className={`h-full rounded-full relative transition-colors ${
            dragging ? "bg-accent" : "bg-zinc-200 group-hover:bg-accent"
          }`}
          style={{ width: `${pct}%` }}
        >
          <span
            className={`w-3 h-3 rounded-full bg-white shadow absolute right-0 top-1/2 -translate-y-1/2 translate-x-1/2 transition-opacity duration-100 ${
              dragging ? "opacity-100 scale-110" : "opacity-0 group-hover:opacity-100"
            }`}
          />
        </div>
      </div>
    </div>
  );
}

export const PlayerBar = memo(function PlayerBar({
  snapshot,
  likeOverride,
  drawerTab,
  eqEnabled,
  onToggleDrawer,
  onOpenEq,
  onOpenMiniPlayer,
  onOpenNowPlaying,
  onTogglePlay,
  onNext,
  onPrev,
  onSeek,
  onVolume,
  onToggleMute,
  onToggleShuffle,
  onCycleRepeat,
  onToggleLike,
  onDislike,
  onSetSpeed,
  onSetSleepTimer,
  onNavigate,
}: PlayerBarProps) {
  const pos = usePlaybackPosition();
  const [scrubPos, setScrubPos] = useState<number | null>(null);
  const [hoverInfo, setHoverInfo] = useState<{ pct: number; secs: number } | null>(null);
  const [dragVolume, setDragVolume] = useState<number | null>(null);
  const [openMenu, setOpenMenu] = useState<"speed" | "sleep" | null>(null);
  const [nowSec, setNowSec] = useState(() => Math.floor(Date.now() / 1000));
  const popoverRef = useRef<HTMLDivElement>(null);
  const scrubTrackRef = useRef<HTMLDivElement>(null);
  const scrubPosRef = useRef<number | null>(null);
  const draggingScrubRef = useRef(false);
  const volInFlight = useRef(false);
  const pendingVol = useRef<number | null>(null);

  const track = snapshot.current_track;
  const videoId = track?.video_id ?? null;

  // Clear any in-progress scrub whenever the active track changes
  useEffect(() => {
    draggingScrubRef.current = false;
    scrubPosRef.current = null;
    setScrubPos(null);
    setHoverInfo(null);
  }, [videoId]);

  useEffect(() => {
    if (!openMenu) return;
    const onDown = (e: MouseEvent) => {
      if (popoverRef.current && !popoverRef.current.contains(e.target as Node)) {
        setOpenMenu(null);
      }
    };
    window.addEventListener("mousedown", onDown);
    return () => window.removeEventListener("mousedown", onDown);
  }, [openMenu]);

  useEffect(() => {
    if (!snapshot.sleep_timer_ends_at) return;
    setNowSec(Math.floor(Date.now() / 1000));
    const id = window.setInterval(() => setNowSec(Math.floor(Date.now() / 1000)), 5000);
    return () => window.clearInterval(id);
  }, [snapshot.sleep_timer_ends_at]);

  const duration = Math.max(pos.durationSecs || snapshot.duration_secs || track?.duration_secs || 0, 0);

  const calcScrubFromClientX = useCallback(
    (clientX: number): { pct: number; secs: number } | null => {
      const el = scrubTrackRef.current;
      if (!el || duration <= 0) return null;
      const rect = el.getBoundingClientRect();
      if (rect.width <= 0) return null;
      const ratio = Math.max(0, Math.min(1, (clientX - rect.left) / rect.width));
      return { pct: ratio * 100, secs: ratio * duration };
    },
    [duration]
  );

  const handleScrubPointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!track || duration <= 0 || e.button !== 0) return;
    e.preventDefault();
    e.currentTarget.setPointerCapture(e.pointerId);
    draggingScrubRef.current = true;
    const hit = calcScrubFromClientX(e.clientX);
    if (hit) {
      scrubPosRef.current = hit.secs;
      setScrubPos(hit.secs);
      setHoverInfo(hit);
    }
  };

  const handleScrubPointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!track || duration <= 0) return;
    const hit = calcScrubFromClientX(e.clientX);
    if (!hit) return;
    setHoverInfo(hit);
    if (draggingScrubRef.current) {
      scrubPosRef.current = hit.secs;
      setScrubPos(hit.secs);
    }
  };

  const finishScrub = (commit: boolean) => {
    if (!draggingScrubRef.current) return;
    draggingScrubRef.current = false;
    const finalPos = scrubPosRef.current;
    scrubPosRef.current = null;
    setScrubPos(null);
    if (commit && finalPos !== null) {
      onSeek(finalPos);
    }
  };

  const handleScrubKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (!track || duration <= 0) return;
    const cur = scrubPosRef.current ?? pos.positionSecs;
    let next: number | null = null;
    if (e.key === "ArrowRight" || e.key === "ArrowUp") next = Math.min(duration, cur + 5);
    else if (e.key === "ArrowLeft" || e.key === "ArrowDown") next = Math.max(0, cur - 5);
    else if (e.key === "Home") next = 0;
    else if (e.key === "End") next = duration;
    if (next !== null) {
      e.preventDefault();
      onSeek(next);
    }
  };

  // Coalesce rapid volume drags so at most one IPC request is in flight (latest value wins)
  const flushVolume = useCallback(async () => {
    if (volInFlight.current) return;
    volInFlight.current = true;
    try {
      while (pendingVol.current !== null) {
        const next = pendingVol.current;
        pendingVol.current = null;
        await onVolume(next);
      }
    } finally {
      volInFlight.current = false;
      setDragVolume(null);
    }
  }, [onVolume]);

  const handleVolumeChange = (v: number) => {
    setDragVolume(v);
    pendingVol.current = v;
    void flushVolume();
  };

  const isScrubbing = scrubPos !== null;
  const position = scrubPos ?? pos.positionSecs;
  const progressPct = duration > 0 ? Math.min(100, Math.max(0, (position / duration) * 100)) : 0;
  const isBuffering = pos.isBuffering || snapshot.is_buffering;

  const effectiveLike = likeOverride ?? track?.like_status ?? "indifferent";
  const isLiked = effectiveLike === "liked";
  const isDisliked = effectiveLike === "disliked";
  const speed = snapshot.playback_speed || 1.0;
  const speedActive = Math.abs(speed - 1.0) > 0.01;

  const sleepRemainingMins = snapshot.sleep_timer_ends_at
    ? Math.max(1, Math.ceil((snapshot.sleep_timer_ends_at - nowSec) / 60))
    : null;
  const sleepActive = Boolean(snapshot.sleep_timer_end_of_track || sleepRemainingMins);

  const displayedVolume = dragVolume ?? (snapshot.muted ? 0 : snapshot.volume);
  const VolIcon =
    (dragVolume === null && snapshot.muted) || displayedVolume === 0
      ? VolumeX
      : displayedVolume < 0.5
        ? Volume1
        : Volume2;

  // Prevent pointer clicks on transport buttons from stealing focus so Spacebar always toggles play/pause
  const keepSpaceFree = (e: React.MouseEvent) => e.preventDefault();

  return (
    <footer
      className="min-h-[88px] py-2.5 pt-3 shrink-0 bg-[#121212] border-t border-white/[0.08] px-4 flex flex-col justify-center relative"
      style={{
        backgroundImage:
          "linear-gradient(90deg, rgba(var(--ytm-ambient-rgb, 255 0 51), 0.1) 0%, transparent 38%, transparent 100%)",
      }}
    >
      {/* YouTube Music signature red scrub bar along top edge (pointer-captured, zero-lag drag) */}
      <div
        ref={scrubTrackRef}
        role="slider"
        tabIndex={track ? 0 : -1}
        aria-label="Seek timeline"
        aria-valuemin={0}
        aria-valuemax={Math.round(duration)}
        aria-valuenow={Math.round(position)}
        aria-valuetext={`${formatDuration(position)} of ${formatDuration(duration)}`}
        aria-disabled={!track}
        onPointerDown={handleScrubPointerDown}
        onPointerMove={handleScrubPointerMove}
        onPointerUp={() => finishScrub(true)}
        onPointerCancel={() => finishScrub(false)}
        onPointerLeave={() => {
          if (!draggingScrubRef.current) setHoverInfo(null);
        }}
        onKeyDown={handleScrubKeyDown}
        className={`absolute -top-2.5 left-0 right-0 h-4 pt-2.5 z-20 group touch-none select-none outline-none focus-visible:ring-1 focus-visible:ring-accent ${
          track ? "cursor-pointer" : "pointer-events-none"
        }`}
      >
        {/* Hover / drag time preview badge */}
        {track && hoverInfo && (
          <div
            style={{ left: `clamp(1.75rem, ${hoverInfo.pct}%, calc(100% - 1.75rem))` }}
            className="pointer-events-none absolute -top-5 -translate-x-1/2 px-1.5 py-0.5 rounded bg-surface-3 border border-white/[0.12] text-[0.68rem] font-mono tabular-nums text-zinc-100 shadow-lg"
          >
            {formatDuration(isScrubbing ? position : hoverInfo.secs)}
          </div>
        )}
        <div
          className={`${
            isScrubbing ? "h-[4px]" : "h-[2px] group-hover:h-[4px]"
          } transition-[height] duration-100 bg-white/15 w-full relative`}
        >
          {track && hoverInfo && !isScrubbing && (
            <div
              className="pointer-events-none absolute inset-y-0 left-0 bg-white/20"
              style={{ width: `${hoverInfo.pct}%` }}
            />
          )}
          <div
            className="h-full bg-accent relative will-change-[width]"
            style={{ width: `${progressPct}%` }}
          >
            <span
              className={`w-3.5 h-3.5 rounded-full bg-accent absolute right-0 top-1/2 -translate-y-1/2 translate-x-1/2 shadow transition-opacity duration-100 ${
                isScrubbing ? "opacity-100 scale-110" : "opacity-0 group-hover:opacity-100"
              }`}
            />
          </div>
        </div>
      </div>

      <div className="flex items-center justify-between gap-4">
        {/* Left: Track Info + Like/Dislike */}
        <div className="flex items-center gap-3 w-[30%] min-w-[200px]">
          <button
            type="button"
            disabled={!track}
            onClick={onOpenNowPlaying}
            title={track ? "Open Full-Screen Now Playing" : undefined}
            className="relative group shrink-0 rounded-lg overflow-hidden disabled:pointer-events-none"
          >
            <Artwork
              src={thumb(track?.thumbnail_url ?? null, 128)}
              icon={Music}
              className="w-12 h-12 rounded-lg border border-white/[0.08]"
            />
            {track && (
              <span className="absolute inset-0 bg-black/55 opacity-0 group-hover:opacity-100 flex items-center justify-center transition-opacity">
                <Maximize2 className="w-4 h-4 text-white" />
              </span>
            )}
          </button>

          {track ? (
            <>
              <div className="min-w-0 flex-1">
                <div className="text-sm font-semibold text-white truncate">
                  {track.title}
                </div>
                <div className="text-xs text-zinc-400 truncate flex items-center gap-1">
                  {track.artists.length > 0 ? (
                    track.artists.map((a, idx) => (
                      <React.Fragment key={`${a.name}-${idx}`}>
                        {idx > 0 && <span>,</span>}
                        {a.browse_id ? (
                          <button
                            onClick={() =>
                              onNavigate({ name: "artist", browseId: a.browse_id! })
                            }
                            className="hover:text-white hover:underline truncate"
                          >
                            {a.name}
                          </button>
                        ) : (
                          <span className="truncate">{a.name}</span>
                        )}
                      </React.Fragment>
                    ))
                  ) : (
                    <span>{formatArtists(track)}</span>
                  )}
                </div>
              </div>

              <div className="flex items-center gap-1 shrink-0">
                <button
                  onMouseDown={keepSpaceFree}
                  onClick={onToggleLike}
                  className={`p-1.5 rounded-full transition-colors ${
                    isLiked
                      ? "text-white bg-white/[0.12]"
                      : "text-zinc-400 hover:text-white hover:bg-white/[0.08]"
                  }`}
                  title={isLiked ? "Remove like" : "Like"}
                  aria-label={isLiked ? "Remove like" : "Like"}
                  aria-pressed={isLiked}
                >
                  <ThumbsUp
                    className="w-4 h-4"
                    fill={isLiked ? "currentColor" : "none"}
                  />
                </button>
                <button
                  onMouseDown={keepSpaceFree}
                  onClick={onDislike}
                  className={`p-1.5 rounded-full transition-colors ${
                    isDisliked
                      ? "text-white bg-white/[0.12]"
                      : "text-zinc-400 hover:text-white hover:bg-white/[0.08]"
                  }`}
                  title={isDisliked ? "Remove dislike" : "Dislike"}
                  aria-label={isDisliked ? "Remove dislike" : "Dislike"}
                  aria-pressed={isDisliked}
                >
                  <ThumbsDown
                    className="w-4 h-4"
                    fill={isDisliked ? "currentColor" : "none"}
                  />
                </button>
              </div>
            </>
          ) : (
            <div className="text-xs text-zinc-400">Nothing playing</div>
          )}
        </div>

        {/* Center: Transport Controls + Time */}
        <div className="flex flex-col items-center gap-1">
          <div className="flex items-center gap-2">
            <button
              onMouseDown={keepSpaceFree}
              onClick={onToggleShuffle}
              className={`p-1.5 rounded-md transition-colors ${
                snapshot.shuffle
                  ? "text-accent bg-accent/15"
                  : "text-zinc-400 hover:text-white hover:bg-white/[0.06]"
              }`}
              title="Shuffle"
              aria-label="Shuffle"
              aria-pressed={snapshot.shuffle}
            >
              <Shuffle className="w-4 h-4" />
            </button>
            <button
              onMouseDown={keepSpaceFree}
              onClick={onPrev}
              disabled={!track}
              className="p-1.5 rounded-md text-zinc-200 hover:text-white hover:bg-white/[0.06] disabled:opacity-30 transition-colors"
              title="Previous"
              aria-label="Previous track"
            >
              <SkipBack className="w-4 h-4" fill="currentColor" />
            </button>
            <button
              onMouseDown={keepSpaceFree}
              onClick={onTogglePlay}
              disabled={!track}
              className="w-9 h-9 rounded-full bg-white text-black hover:scale-105 active:scale-95 disabled:opacity-35 flex items-center justify-center transition-transform"
              title={snapshot.is_playing ? "Pause (Space)" : "Play (Space)"}
              aria-label={snapshot.is_playing ? "Pause" : "Play"}
            >
              {isBuffering ? (
                <Loader2 className="w-4 h-4 animate-spin" />
              ) : snapshot.is_playing ? (
                <Pause className="w-4 h-4" fill="currentColor" />
              ) : (
                <Play className="w-4 h-4 ml-0.5" fill="currentColor" />
              )}
            </button>
            <button
              onMouseDown={keepSpaceFree}
              onClick={onNext}
              disabled={!track}
              className="p-1.5 rounded-md text-zinc-200 hover:text-white hover:bg-white/[0.06] disabled:opacity-30 transition-colors"
              title="Next"
              aria-label="Next track"
            >
              <SkipForward className="w-4 h-4" fill="currentColor" />
            </button>
            <button
              onMouseDown={keepSpaceFree}
              onClick={onCycleRepeat}
              className={`p-1.5 rounded-md transition-colors ${
                snapshot.repeat !== "off"
                  ? "text-accent bg-accent/15"
                  : "text-zinc-400 hover:text-white hover:bg-white/[0.06]"
              }`}
              title={`Repeat: ${snapshot.repeat}`}
              aria-label={`Repeat: ${snapshot.repeat}`}
            >
              {snapshot.repeat === "one" ? (
                <Repeat1 className="w-4 h-4" />
              ) : (
                <Repeat className="w-4 h-4" />
              )}
            </button>
          </div>

          <div className="flex items-center gap-2 text-xs tabular-nums text-zinc-400">
            <span>{formatDuration(position)}</span>
            <span>/</span>
            <span>{formatDuration(duration)}</span>
          </div>
        </div>

        {/* Right: Speed, Sleep Timer, Lyrics, Queue, EQ, Mini-Player, Full-Screen, Volume */}
        <div
          ref={popoverRef}
          className="flex items-center justify-end gap-1 w-[34%] min-w-[260px] relative"
        >
          {/* Speed Popover */}
          <div className="relative">
            <button
              type="button"
              onClick={() => setOpenMenu((m) => (m === "speed" ? null : "speed"))}
              className={`px-2 py-1.5 rounded-md text-xs font-medium tabular-nums flex items-center gap-1 transition-colors ${
                speedActive || openMenu === "speed"
                  ? "text-accent bg-accent/15"
                  : "text-zinc-400 hover:text-white hover:bg-white/[0.06]"
              }`}
              title="Playback speed (0.5x–2.0x)"
            >
              <Gauge className="w-3.5 h-3.5" />
              {speedActive && <span>{speed.toFixed(2).replace(/\.00$/, "")}x</span>}
            </button>
            {openMenu === "speed" && (
              <div className="absolute bottom-11 right-0 z-40 w-56 rounded-xl bg-surface-2 border border-white/[0.12] shadow-2xl p-3 space-y-2.5">
                <div className="flex items-center justify-between">
                  <span className="text-xs font-semibold text-white">Playback Speed</span>
                  <span className="text-xs font-semibold text-accent tabular-nums">
                    {speed.toFixed(2).replace(/\.00$/, "")}x
                  </span>
                </div>
                <input
                  type="range"
                  min={0.5}
                  max={2.0}
                  step={0.05}
                  value={speed}
                  onChange={(e) => onSetSpeed(Number(e.target.value))}
                  className="ytm-slider w-full"
                  aria-label="Playback speed"
                />
                <div className="grid grid-cols-4 gap-1">
                  {SPEED_PRESETS.map((s) => (
                    <button
                      key={s}
                      type="button"
                      onClick={() => onSetSpeed(s)}
                      className={`py-1 rounded-md text-[0.7rem] font-medium tabular-nums transition-colors ${
                        Math.abs(speed - s) < 0.01
                          ? "bg-accent text-white"
                          : "bg-surface-0 text-zinc-300 hover:bg-surface-3"
                      }`}
                    >
                      {s}x
                    </button>
                  ))}
                </div>
              </div>
            )}
          </div>

          {/* Sleep Timer Popover */}
          <div className="relative">
            <button
              type="button"
              onClick={() => setOpenMenu((m) => (m === "sleep" ? null : "sleep"))}
              className={`px-2 py-1.5 rounded-md text-xs font-medium tabular-nums flex items-center gap-1 transition-colors ${
                sleepActive || openMenu === "sleep"
                  ? "text-accent bg-accent/15"
                  : "text-zinc-400 hover:text-white hover:bg-white/[0.06]"
              }`}
              title="Sleep timer"
            >
              <Moon className="w-3.5 h-3.5" />
              {snapshot.sleep_timer_end_of_track ? (
                <span>End</span>
              ) : sleepRemainingMins ? (
                <span>{sleepRemainingMins}m</span>
              ) : null}
            </button>
            {openMenu === "sleep" && (
              <div className="absolute bottom-11 right-0 z-40 w-48 rounded-xl bg-surface-2 border border-white/[0.12] shadow-2xl p-2 space-y-0.5">
                <div className="px-2 py-1 text-[0.7rem] font-semibold uppercase tracking-wider text-zinc-400">
                  Sleep Timer
                </div>
                {SLEEP_PRESETS.map((mins) => (
                  <button
                    key={mins}
                    type="button"
                    onClick={() => {
                      onSetSleepTimer(mins, false);
                      setOpenMenu(null);
                    }}
                    className="w-full text-left px-2.5 py-1.5 rounded-lg text-xs text-zinc-200 hover:bg-white/[0.07] transition-colors"
                  >
                    {mins} minutes
                  </button>
                ))}
                <button
                  type="button"
                  onClick={() => {
                    onSetSleepTimer(null, true);
                    setOpenMenu(null);
                  }}
                  className={`w-full text-left px-2.5 py-1.5 rounded-lg text-xs transition-colors ${
                    snapshot.sleep_timer_end_of_track
                      ? "bg-accent/15 text-accent font-medium"
                      : "text-zinc-200 hover:bg-white/[0.07]"
                  }`}
                >
                  End of current track
                </button>
                {sleepActive && (
                  <button
                    type="button"
                    onClick={() => {
                      onSetSleepTimer(null, false);
                      setOpenMenu(null);
                    }}
                    className="w-full text-left px-2.5 py-1.5 rounded-lg text-xs text-rose-400 hover:bg-rose-500/10 border-t border-white/[0.06] mt-1 pt-2 transition-colors"
                  >
                    Turn off timer
                  </button>
                )}
              </div>
            )}
          </div>

          <button
            onClick={() => onToggleDrawer("lyrics")}
            className={`p-1.5 rounded-md transition-colors ${
              drawerTab === "lyrics"
                ? "text-accent bg-accent/15"
                : "text-zinc-400 hover:text-white hover:bg-white/[0.06]"
            }`}
            title="Lyrics"
            aria-label="Lyrics"
            aria-pressed={drawerTab === "lyrics"}
          >
            <Mic2 className="w-4 h-4" />
          </button>
          <button
            onClick={() => onToggleDrawer("queue")}
            className={`p-1.5 rounded-md transition-colors ${
              drawerTab === "queue" || drawerTab === "recent"
                ? "text-accent bg-accent/15"
                : "text-zinc-400 hover:text-white hover:bg-white/[0.06]"
            }`}
            title="Up Next & Recently Played"
            aria-label="Up Next & Recently Played"
            aria-pressed={drawerTab === "queue" || drawerTab === "recent"}
          >
            <ListMusic className="w-4 h-4" />
          </button>
          <button
            onClick={onOpenEq}
            className={`p-1.5 rounded-md transition-colors ${
              eqEnabled
                ? "text-accent bg-accent/15"
                : "text-zinc-400 hover:text-white hover:bg-white/[0.06]"
            }`}
            title="Equalizer & Audio Output"
            aria-label="Equalizer & Audio Output"
          >
            <Sliders className="w-4 h-4" />
          </button>
          <button
            type="button"
            onClick={onOpenMiniPlayer}
            className="p-1.5 rounded-md text-zinc-400 hover:text-white hover:bg-white/[0.06] transition-colors"
            title="Pop out Always-on-Top Mini-Player"
          >
            <PictureInPicture2 className="w-4 h-4" />
          </button>
          <button
            type="button"
            disabled={!track}
            onClick={onOpenNowPlaying}
            className="p-1.5 rounded-md text-zinc-400 hover:text-white hover:bg-white/[0.06] disabled:opacity-30 transition-colors"
            title="Full-Screen Now Playing & Lyrics"
          >
            <Maximize2 className="w-3.5 h-3.5" />
          </button>

          <div className="flex items-center gap-1.5 pl-1.5 ml-0.5 border-l border-white/[0.06]">
            <button
              onMouseDown={keepSpaceFree}
              onClick={onToggleMute}
              className="p-1.5 rounded-md text-zinc-400 hover:text-white hover:bg-white/[0.06] transition-colors"
              title={snapshot.muted ? "Unmute" : "Mute"}
              aria-label={snapshot.muted ? "Unmute" : "Mute"}
            >
              <VolIcon className="w-4 h-4" />
            </button>
            <VolumeSlider
              value={displayedVolume}
              onChange={handleVolumeChange}
              className="w-20 xl:w-24"
            />
            <span className="text-xs tabular-nums text-zinc-400 w-9 text-right hidden xl:inline">
              {Math.round(displayedVolume * 100)}%
            </span>
          </div>
        </div>
      </div>
    </footer>
  );
});
