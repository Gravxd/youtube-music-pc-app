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
} from "lucide-react";
import type { LikeStatus, PlayerSnapshot, Route } from "../types";
import { formatArtists, formatDuration } from "../types";
import { usePlaybackPosition } from "../positionStore";
import { Artwork } from "./HomeView";

interface PlayerBarProps {
  snapshot: PlayerSnapshot;
  likeOverride?: LikeStatus;
  drawerTab: "queue" | "lyrics" | "related" | null;
  eqEnabled: boolean;
  onToggleDrawer: (tab: "queue" | "lyrics") => void;
  onOpenEq: () => void;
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
  onNavigate: (r: Route) => void;
}

export const PlayerBar = memo(function PlayerBar({
  snapshot,
  likeOverride,
  drawerTab,
  eqEnabled,
  onToggleDrawer,
  onOpenEq,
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
  onNavigate,
}: PlayerBarProps) {
  const pos = usePlaybackPosition();
  const [scrubPos, setScrubPos] = useState<number | null>(null);
  const [dragVolume, setDragVolume] = useState<number | null>(null);
  const volInFlight = useRef(false);
  const pendingVol = useRef<number | null>(null);

  const track = snapshot.current_track;
  const videoId = track?.video_id ?? null;

  // Clear any in-progress scrub whenever the active track changes
  useEffect(() => {
    setScrubPos(null);
  }, [videoId]);

  const commitScrub = useCallback(() => {
    setScrubPos((current) => {
      if (current !== null) {
        onSeek(current);
      }
      return null;
    });
  }, [onSeek]);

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

  const duration = Math.max(pos.durationSecs || snapshot.duration_secs || track?.duration_secs || 0, 0);
  const position = scrubPos ?? pos.positionSecs;
  const progressPct = duration > 0 ? Math.min(100, (position / duration) * 100) : 0;
  const isBuffering = pos.isBuffering || snapshot.is_buffering;

  const effectiveLike = likeOverride ?? track?.like_status ?? "indifferent";
  const isLiked = effectiveLike === "liked";
  const isDisliked = effectiveLike === "disliked";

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
    <footer className="h-[88px] shrink-0 bg-[#121212] border-t border-white/[0.08] px-4 flex flex-col justify-center relative">
      {/* YouTube Music signature red scrub bar along top edge */}
      <div className="absolute top-0 left-0 right-0 h-2 group cursor-pointer">
        <div className="h-[2px] group-hover:h-[4px] transition-all bg-white/15 w-full relative">
          <div
            className="h-full bg-accent transition-[width] duration-150 relative"
            style={{ width: `${progressPct}%` }}
          >
            <span className="w-3 h-3 rounded-full bg-accent absolute right-0 top-1/2 -translate-y-1/2 translate-x-1/2 opacity-0 group-hover:opacity-100 transition-opacity shadow" />
          </div>
        </div>
        <input
          type="range"
          min={0}
          max={duration || 1}
          step={0.5}
          value={position}
          disabled={!track}
          onChange={(e) => setScrubPos(Number(e.target.value))}
          onPointerUp={commitScrub}
          onKeyUp={commitScrub}
          onBlur={commitScrub}
          aria-label="Seek timeline"
          aria-valuetext={`${formatDuration(position)} of ${formatDuration(duration)}`}
          className="absolute inset-0 w-full h-3 -top-1 opacity-0 cursor-pointer disabled:pointer-events-none"
        />
      </div>

      <div className="flex items-center justify-between gap-4">
        {/* Left: Track Info + Like/Dislike */}
        <div className="flex items-center gap-3 w-[30%] min-w-[200px]">
          <Artwork
            src={track?.thumbnail_url ?? null}
            icon={Music}
            className="w-12 h-12 rounded-lg shrink-0 border border-white/[0.08]"
          />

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

        {/* Right: Lyrics, Queue, EQ, Volume */}
        <div className="flex items-center justify-end gap-1.5 w-[30%] min-w-[200px]">
          <button
            onClick={() => onToggleDrawer("lyrics")}
            className={`p-2 rounded-md transition-colors ${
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
            className={`p-2 rounded-md transition-colors ${
              drawerTab === "queue"
                ? "text-accent bg-accent/15"
                : "text-zinc-400 hover:text-white hover:bg-white/[0.06]"
            }`}
            title="Up Next Queue"
            aria-label="Up Next Queue"
            aria-pressed={drawerTab === "queue"}
          >
            <ListMusic className="w-4 h-4" />
          </button>
          <button
            onClick={onOpenEq}
            className={`p-2 rounded-md transition-colors ${
              eqEnabled
                ? "text-accent bg-accent/15"
                : "text-zinc-400 hover:text-white hover:bg-white/[0.06]"
            }`}
            title="Equalizer & Audio Output"
            aria-label="Equalizer & Audio Output"
          >
            <Sliders className="w-4 h-4" />
          </button>

          <div className="flex items-center gap-1.5 pl-1.5 ml-1 border-l border-white/[0.06]">
            <button
              onMouseDown={keepSpaceFree}
              onClick={onToggleMute}
              className="p-1.5 rounded-md text-zinc-400 hover:text-white hover:bg-white/[0.06] transition-colors"
              title={snapshot.muted ? "Unmute" : "Mute"}
              aria-label={snapshot.muted ? "Unmute" : "Mute"}
            >
              <VolIcon className="w-4 h-4" />
            </button>
            <input
              type="range"
              min={0}
              max={1}
              step={0.01}
              value={displayedVolume}
              onChange={(e) => handleVolumeChange(Number(e.target.value))}
              className="ytm-slider w-24"
              aria-label="Volume"
              aria-valuetext={`${Math.round(displayedVolume * 100)}%`}
            />
            <span className="text-xs tabular-nums text-zinc-400 w-9 text-right">
              {Math.round(displayedVolume * 100)}%
            </span>
          </div>
        </div>
      </div>
    </footer>
  );
});
