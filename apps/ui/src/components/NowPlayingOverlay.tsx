import React, { useEffect, useMemo, useRef, useState } from "react";
import {
  Loader2,
  Mic2,
  Minimize2,
  Music,
  Pause,
  Play,
  Repeat,
  Repeat1,
  Shuffle,
  SkipBack,
  SkipForward,
  ThumbsDown,
  ThumbsUp,
  Volume1,
  Volume2,
  VolumeX,
} from "lucide-react";
import { api } from "../api";
import type { LikeStatus, LyricsResult, PlayerSnapshot, Route } from "../types";
import { formatArtists, formatDuration } from "../types";
import { positionStore, usePlaybackPosition } from "../positionStore";
import { Artwork, thumb } from "./HomeView";
import { VolumeSlider } from "./PlayerBar";

interface NowPlayingOverlayProps {
  snapshot: PlayerSnapshot;
  likeOverride?: LikeStatus;
  onClose: () => void;
  onTogglePlay: () => void;
  onNext: () => void;
  onPrev: () => void;
  onSeek: (secs: number) => void;
  onVolume: (v: number) => void;
  onToggleMute: () => void;
  onToggleShuffle: () => void;
  onCycleRepeat: () => void;
  onToggleLike: () => void;
  onDislike: () => void;
  onNavigate: (r: Route) => void;
}

export function NowPlayingOverlay({
  snapshot,
  likeOverride,
  onClose,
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
}: NowPlayingOverlayProps) {
  const pos = usePlaybackPosition();
  const [lyrics, setLyrics] = useState<LyricsResult | null>(null);
  const [lyricsLoading, setLyricsLoading] = useState(false);
  const [scrubPos, setScrubPos] = useState<number | null>(null);
  const [livePosSecs, setLivePosSecs] = useState(() => positionStore.getInterpolatedSecs());
  const scrubTrackRef = useRef<HTMLDivElement>(null);
  const scrubPosRef = useRef<number | null>(null);
  const draggingScrubRef = useRef(false);
  const activeLineRef = useRef<HTMLButtonElement | null>(null);

  const track = snapshot.current_track;
  const vid = track?.video_id ?? null;
  const duration = Math.max(pos.durationSecs || snapshot.duration_secs || track?.duration_secs || 0, 0);
  const displayPos = scrubPos ?? livePosSecs;

  // Clear in-progress scrub on track switch
  useEffect(() => {
    draggingScrubRef.current = false;
    scrubPosRef.current = null;
    setScrubPos(null);
  }, [vid]);

  // 60fps clock while playing using shared positionStore (inherits optimistic seek & pre-seek rejection)
  useEffect(() => {
    setLivePosSecs(positionStore.getInterpolatedSecs());
    if (!pos.isPlaying) return;
    let rafId = 0;
    const step = () => {
      setLivePosSecs(positionStore.getInterpolatedSecs());
      rafId = requestAnimationFrame(step);
    };
    rafId = requestAnimationFrame(step);
    return () => cancelAnimationFrame(rafId);
  }, [pos.isPlaying, vid]);

  useEffect(() => {
    if (!pos.isPlaying) {
      setLivePosSecs(pos.positionSecs);
    }
  }, [pos.positionSecs, pos.isPlaying]);

  // Escape exits full-screen Now Playing
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        onClose();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  useEffect(() => {
    if (!vid || !track) {
      setLyrics(null);
      return;
    }
    let active = true;
    setLyricsLoading(true);
    api
      .getLyrics(vid, {
        title: track.title,
        artist: formatArtists(track),
        album: track.album?.name ?? null,
        durationSecs: Math.round(track.duration_secs || snapshot.duration_secs || 0) || null,
      })
      .then((res) => {
        if (active) setLyrics(res);
      })
      .catch(() => {
        if (active) setLyrics(null);
      })
      .finally(() => {
        if (active) setLyricsLoading(false);
      });
    return () => {
      active = false;
    };
  }, [vid]);

  // Anticipate lyric highlights slightly (like Spotify) to offset audio buffer + visual transition latency
  const posMs = livePosSecs * 1000 + 150;
  const activeLineIdx = useMemo(() => {
    if (!lyrics?.has_timestamps || lyrics.lines.length === 0) return -1;
    let idx = -1;
    for (let i = 0; i < lyrics.lines.length; i++) {
      if (posMs >= lyrics.lines[i].start_ms) {
        idx = i;
      } else {
        break;
      }
    }
    return idx;
  }, [lyrics, posMs]);

  useEffect(() => {
    if (activeLineIdx < 0) return;
    activeLineRef.current?.scrollIntoView({
      behavior: "smooth",
      block: "center",
    });
  }, [activeLineIdx]);

  const effectiveLike = likeOverride ?? track?.like_status ?? "indifferent";
  const isLiked = effectiveLike === "liked";
  const isDisliked = effectiveLike === "disliked";
  const VolIcon =
    snapshot.muted || snapshot.volume === 0
      ? VolumeX
      : snapshot.volume < 0.5
        ? Volume1
        : Volume2;

  const hasSynced = Boolean(lyrics?.has_timestamps && lyrics.lines.length > 0);
  const hasPlain = Boolean(lyrics?.lyrics);

  return (
    <div className="fixed inset-0 z-50 bg-[#060608] text-white flex flex-col overflow-hidden select-none">
      {/* Blurred album-art ambient backdrop */}
      {track?.thumbnail_url && (
        <img
          src={thumb(track.thumbnail_url, 128) ?? track.thumbnail_url}
          alt=""
          className="pointer-events-none absolute inset-0 w-full h-full object-cover opacity-30 blur-[72px] scale-125 transition-all duration-700"
        />
      )}
      <div
        className="pointer-events-none absolute inset-0 transition-colors duration-700"
        style={{
          background:
            "radial-gradient(circle at 30% 35%, rgba(var(--ytm-ambient-rgb, 255 0 51), 0.24), transparent 58%), linear-gradient(180deg, rgba(6,6,8,0.65) 0%, rgba(6,6,8,0.82) 55%, rgba(6,6,8,0.95) 100%)",
        }}
      />

      {/* Top header */}
      <header className="relative z-10 px-8 pt-6 pb-3 flex items-center justify-between gap-4 shrink-0">
        <div className="flex items-center gap-2.5">
          <span className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full bg-white/[0.08] border border-white/[0.1] text-xs font-medium text-zinc-200">
            <Mic2 className="w-3.5 h-3.5 text-accent" />
            Now Playing
          </span>
          {snapshot.codec_label && (
            <span className="px-2 py-0.5 rounded-md bg-white/[0.06] text-[0.7rem] font-mono text-zinc-300">
              {snapshot.codec_label}
              {snapshot.bitrate_kbps ? ` · ${snapshot.bitrate_kbps} kbps` : ""}
            </span>
          )}
          {Math.abs((snapshot.playback_speed || 1) - 1) > 0.01 && (
            <span className="px-2 py-0.5 rounded-md bg-accent/20 text-accent text-[0.7rem] font-semibold tabular-nums">
              {snapshot.playback_speed.toFixed(2).replace(/\.00$/, "")}x
            </span>
          )}
        </div>

        <button
          type="button"
          onClick={onClose}
          title="Exit Full-Screen Now Playing (Esc)"
          className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-white/[0.08] hover:bg-white/[0.14] border border-white/[0.1] text-xs font-medium text-zinc-200 transition-colors"
        >
          <Minimize2 className="w-3.5 h-3.5" />
          Exit
        </button>
      </header>

      {/* Main split body: Artwork & metadata on left, ambient synced lyrics on right */}
      <div className="relative z-10 flex-1 min-h-0 px-8 lg:px-14 py-4 grid grid-cols-1 lg:grid-cols-12 gap-8 items-center">
        <div
          className={`${
            hasSynced || hasPlain || lyricsLoading ? "lg:col-span-5" : "lg:col-span-12"
          } flex flex-col items-center text-center space-y-5`}
        >
          <div
            className="rounded-2xl overflow-hidden shadow-2xl border border-white/[0.12] transition-shadow duration-700"
            style={{
              boxShadow:
                "0 28px 80px -12px rgba(var(--ytm-ambient-rgb, 255 0 51), 0.35), 0 18px 40px rgba(0,0,0,0.65)",
            }}
          >
            <Artwork
              src={thumb(track?.thumbnail_url ?? null, 544)}
              icon={Music}
              className="w-64 h-64 sm:w-80 sm:h-80"
            />
          </div>

          {track ? (
            <div className="space-y-1.5 max-w-md">
              <h1 className="font-brand text-2xl font-bold tracking-tight text-white leading-snug line-clamp-2">
                {track.title}
              </h1>
              <div className="text-sm text-zinc-300 truncate">
                {track.artists.length > 0
                  ? track.artists.map((a, i) => (
                      <React.Fragment key={`${a.name}-${i}`}>
                        {i > 0 && ", "}
                        {a.browse_id ? (
                          <button
                            type="button"
                            onClick={() => {
                              onNavigate({ name: "artist", browseId: a.browse_id! });
                              onClose();
                            }}
                            className="hover:text-white hover:underline"
                          >
                            {a.name}
                          </button>
                        ) : (
                          a.name
                        )}
                      </React.Fragment>
                    ))
                  : formatArtists(track)}
              </div>
              {track.album?.name && (
                <div className="text-xs text-zinc-400 truncate">
                  {track.album.browse_id ? (
                    <button
                      type="button"
                      onClick={() => {
                        onNavigate({ name: "playlist", browseId: track.album!.browse_id! });
                        onClose();
                      }}
                      className="hover:text-zinc-200 hover:underline"
                    >
                      {track.album.name}
                    </button>
                  ) : (
                    track.album.name
                  )}
                </div>
              )}

              <div className="pt-2 flex items-center justify-center gap-2">
                <button
                  type="button"
                  onClick={onToggleLike}
                  className={`p-2 rounded-full transition-colors ${
                    isLiked
                      ? "text-white bg-white/[0.16]"
                      : "text-zinc-400 hover:text-white hover:bg-white/[0.08]"
                  }`}
                  title={isLiked ? "Remove like" : "Like"}
                >
                  <ThumbsUp className="w-4 h-4" fill={isLiked ? "currentColor" : "none"} />
                </button>
                <button
                  type="button"
                  onClick={onDislike}
                  className={`p-2 rounded-full transition-colors ${
                    isDisliked
                      ? "text-white bg-white/[0.16]"
                      : "text-zinc-400 hover:text-white hover:bg-white/[0.08]"
                  }`}
                  title={isDisliked ? "Remove dislike" : "Dislike"}
                >
                  <ThumbsDown className="w-4 h-4" fill={isDisliked ? "currentColor" : "none"} />
                </button>
              </div>
            </div>
          ) : (
            <p className="text-sm text-zinc-400">Play a song to enter ambient mode.</p>
          )}
        </div>

        {(hasSynced || hasPlain || lyricsLoading) && (
          <div className="lg:col-span-7 h-full max-h-[64vh] overflow-y-auto px-4 py-8 space-y-2.5 [mask-image:linear-gradient(to_bottom,transparent,black_10%,black_90%,transparent)]">
            {lyricsLoading ? (
              <div className="h-full flex items-center justify-center gap-2 text-sm text-zinc-300">
                <Loader2 className="w-5 h-5 animate-spin text-accent" />
                <span>Loading synced lyrics...</span>
              </div>
            ) : hasSynced && lyrics ? (
              <div className="space-y-3 py-12">
                {lyrics.lines.map((line, i) => {
                  const active = i === activeLineIdx;
                  const past = activeLineIdx >= 0 && i < activeLineIdx;
                  const isBlank = !line.text.trim();
                  return (
                    <button
                      key={`${line.start_ms}-${i}`}
                      ref={active ? activeLineRef : null}
                      type="button"
                      onClick={() => onSeek(line.start_ms / 1000)}
                      className={`block w-full text-left font-brand leading-snug px-3 py-1.5 rounded-xl transition-all duration-300 ${
                        active
                          ? "text-white text-2xl sm:text-3xl font-extrabold opacity-100 scale-[1.01] origin-left"
                          : past
                            ? "text-zinc-300/40 hover:text-zinc-200/80 text-xl sm:text-2xl font-semibold"
                            : "text-zinc-200/55 hover:text-white text-xl sm:text-2xl font-semibold"
                      }`}
                    >
                      {isBlank ? "···" : line.text}
                    </button>
                  );
                })}
                {lyrics.source && (
                  <p className="pt-6 px-3 text-xs text-zinc-400/80">{lyrics.source}</p>
                )}
              </div>
            ) : lyrics?.lyrics ? (
              <div className="py-6 space-y-4">
                <pre className="whitespace-pre-wrap font-brand text-lg sm:text-xl leading-9 text-zinc-100/90 font-medium">
                  {lyrics.lyrics}
                </pre>
                {lyrics.source && <p className="text-xs text-zinc-400">{lyrics.source}</p>}
              </div>
            ) : null}
          </div>
        )}
      </div>

      {/* Bottom transport controls */}
      <footer className="relative z-10 px-8 lg:px-14 pb-7 pt-3 shrink-0 space-y-3">
        <div className="flex items-center gap-3">
          <span className="text-xs tabular-nums text-zinc-300 w-10 text-right">
            {formatDuration(displayPos)}
          </span>
          <div
            ref={scrubTrackRef}
            role="slider"
            tabIndex={track ? 0 : -1}
            aria-label="Seek timeline"
            aria-valuemin={0}
            aria-valuemax={Math.round(duration)}
            aria-valuenow={Math.round(displayPos)}
            aria-valuetext={`${formatDuration(displayPos)} of ${formatDuration(duration)}`}
            aria-disabled={!track}
            onPointerDown={(e) => {
              if (!track || duration <= 0 || e.button !== 0) return;
              e.preventDefault();
              e.currentTarget.setPointerCapture(e.pointerId);
              draggingScrubRef.current = true;
              const rect = e.currentTarget.getBoundingClientRect();
              const ratio = rect.width > 0 ? Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width)) : 0;
              const next = ratio * duration;
              scrubPosRef.current = next;
              setScrubPos(next);
            }}
            onPointerMove={(e) => {
              if (!draggingScrubRef.current || duration <= 0) return;
              const rect = e.currentTarget.getBoundingClientRect();
              const ratio = rect.width > 0 ? Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width)) : 0;
              const next = ratio * duration;
              scrubPosRef.current = next;
              setScrubPos(next);
            }}
            onPointerUp={() => {
              if (!draggingScrubRef.current) return;
              draggingScrubRef.current = false;
              const finalPos = scrubPosRef.current;
              scrubPosRef.current = null;
              setScrubPos(null);
              if (finalPos !== null) onSeek(finalPos);
            }}
            onPointerCancel={() => {
              draggingScrubRef.current = false;
              scrubPosRef.current = null;
              setScrubPos(null);
            }}
            onKeyDown={(e) => {
              if (!track || duration <= 0) return;
              if (e.key === "ArrowRight") {
                e.preventDefault();
                onSeek(Math.min(duration, displayPos + 5));
              } else if (e.key === "ArrowLeft") {
                e.preventDefault();
                onSeek(Math.max(0, displayPos - 5));
              }
            }}
            className={`flex-1 py-2 group touch-none select-none outline-none ${
              track ? "cursor-pointer" : "pointer-events-none opacity-40"
            }`}
          >
            <div className="h-1.5 rounded-full bg-white/15 w-full relative">
              <div
                className="h-full rounded-full bg-accent relative"
                style={{
                  width: `${duration > 0 ? Math.min(100, Math.max(0, (displayPos / duration) * 100)) : 0}%`,
                }}
              >
                <span
                  className={`w-3.5 h-3.5 rounded-full bg-white shadow absolute right-0 top-1/2 -translate-y-1/2 translate-x-1/2 transition-transform duration-100 ${
                    scrubPos !== null ? "scale-110" : "scale-90 group-hover:scale-105"
                  }`}
                />
              </div>
            </div>
          </div>
          <span className="text-xs tabular-nums text-zinc-300 w-10">
            {formatDuration(duration)}
          </span>
        </div>

        <div className="flex items-center justify-between gap-4">
          <div className="w-40 hidden sm:block" />

          <div className="flex items-center gap-3 mx-auto">
            <button
              type="button"
              onClick={onToggleShuffle}
              className={`p-2 rounded-full transition-colors ${
                snapshot.shuffle
                  ? "text-accent bg-accent/20"
                  : "text-zinc-300 hover:text-white hover:bg-white/[0.08]"
              }`}
              title="Shuffle"
            >
              <Shuffle className="w-4 h-4" />
            </button>
            <button
              type="button"
              disabled={!track}
              onClick={onPrev}
              className="p-2 rounded-full text-zinc-100 hover:bg-white/[0.1] disabled:opacity-30 transition-colors"
              title="Previous"
            >
              <SkipBack className="w-5 h-5" fill="currentColor" />
            </button>
            <button
              type="button"
              disabled={!track}
              onClick={onTogglePlay}
              className="w-12 h-12 rounded-full bg-white text-black hover:scale-105 active:scale-95 disabled:opacity-35 flex items-center justify-center transition-transform shadow-xl"
              title={snapshot.is_playing ? "Pause" : "Play"}
            >
              {snapshot.is_buffering ? (
                <Loader2 className="w-5 h-5 animate-spin" />
              ) : snapshot.is_playing ? (
                <Pause className="w-5 h-5" fill="currentColor" />
              ) : (
                <Play className="w-5 h-5 ml-0.5" fill="currentColor" />
              )}
            </button>
            <button
              type="button"
              disabled={!track}
              onClick={onNext}
              className="p-2 rounded-full text-zinc-100 hover:bg-white/[0.1] disabled:opacity-30 transition-colors"
              title="Next"
            >
              <SkipForward className="w-5 h-5" fill="currentColor" />
            </button>
            <button
              type="button"
              onClick={onCycleRepeat}
              className={`p-2 rounded-full transition-colors ${
                snapshot.repeat !== "off"
                  ? "text-accent bg-accent/20"
                  : "text-zinc-300 hover:text-white hover:bg-white/[0.08]"
              }`}
              title={`Repeat: ${snapshot.repeat}`}
            >
              {snapshot.repeat === "one" ? (
                <Repeat1 className="w-4 h-4" />
              ) : (
                <Repeat className="w-4 h-4" />
              )}
            </button>
          </div>

          <div className="hidden sm:flex items-center justify-end gap-2 w-40">
            <button
              type="button"
              onClick={onToggleMute}
              className="p-1.5 rounded-md text-zinc-300 hover:text-white hover:bg-white/[0.08]"
              title={snapshot.muted ? "Unmute" : "Mute"}
            >
              <VolIcon className="w-4 h-4" />
            </button>
            <VolumeSlider
              value={snapshot.muted ? 0 : snapshot.volume}
              onChange={onVolume}
              className="w-24"
            />
          </div>
        </div>
      </footer>
    </div>
  );
}
