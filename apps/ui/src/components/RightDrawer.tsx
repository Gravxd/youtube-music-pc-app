import React, { memo, useEffect, useMemo, useRef, useState } from "react";
import {
  X,
  Trash2,
  ListMusic,
  Mic2,
  Sparkles,
  History,
  Play,
  ArrowUp,
  ArrowDown,
  Loader2,
} from "lucide-react";
import { api } from "../api";
import type { HistoryEntry, HomeShelf, LyricsResult, PlayerSnapshot, Route, Track } from "../types";
import { formatArtists, formatDuration } from "../types";
import { positionStore, usePlaybackPosition } from "../positionStore";
import { Artwork, routeForItem, thumb } from "./HomeView";

export type DrawerTab = "queue" | "recent" | "lyrics" | "related";

// Anticipate lyric highlights slightly (like Spotify) to offset WASAPI buffer + visual transition latency
const LYRICS_LOOKAHEAD_MS = 150;

function formatRelativeTime(unixSecs: number): string {
  const diff = Math.max(0, Math.floor(Date.now() / 1000) - unixSecs);
  if (diff < 60) return "Just now";
  if (diff < 3600) return `${Math.floor(diff / 60)}m ago`;
  if (diff < 86400) return `${Math.floor(diff / 3600)}h ago`;
  return `${Math.floor(diff / 86400)}d ago`;
}

interface RightDrawerProps {
  tab: DrawerTab;
  snapshot: PlayerSnapshot;
  onChangeTab: (tab: DrawerTab) => void;
  onClose: () => void;
  onPlayQueueIndex: (index: number) => void;
  onRemoveQueueItem: (index: number) => void;
  onMoveQueueItem: (from: number, to: number) => void;
  onClearQueue: () => void;
  onToggleAutoplay: (enabled: boolean) => void;
  onPlayTrack: (track: Track) => void;
  onSeek: (secs: number) => void;
  onNavigate: (r: Route) => void;
}

const QueueRow = memo(function QueueRow({
  track,
  idx,
  isCurrent,
  isLast,
  onPlay,
  onMoveUp,
  onMoveDown,
  onRemove,
}: {
  track: Track;
  idx: number;
  isCurrent: boolean;
  isLast: boolean;
  onPlay: (index: number) => void;
  onMoveUp: (index: number) => void;
  onMoveDown: (index: number) => void;
  onRemove: (index: number) => void;
}) {
  return (
    <div
      style={{ contentVisibility: "auto", containIntrinsicSize: "auto 3rem" }}
      className={`group flex items-center gap-2.5 p-1.5 rounded-lg transition-colors ${
        isCurrent
          ? "bg-accent/15 border border-accent/30"
          : "hover:bg-white/[0.04] border border-transparent"
      }`}
    >
      <button
        onClick={() => onPlay(idx)}
        aria-label={`Play ${track.title}`}
        className="relative w-9 h-9 rounded overflow-hidden shrink-0 bg-surface-2"
      >
        <Artwork src={thumb(track.thumbnail_url, 96)} className="w-full h-full" />
        <span className="absolute inset-0 bg-black/50 opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 flex items-center justify-center transition-opacity">
          <Play className="w-3.5 h-3.5 text-white" fill="currentColor" />
        </span>
      </button>

      <button onClick={() => onPlay(idx)} className="min-w-0 flex-1 text-left">
        <div
          className={`text-[0.8rem] font-medium truncate ${
            isCurrent ? "text-accent" : "text-zinc-100"
          }`}
        >
          {track.title}
        </div>
        <div className="text-[0.72rem] text-zinc-400 truncate">
          {formatArtists(track)}
        </div>
      </button>

      <div className="relative flex items-center justify-end shrink-0">
        <div className="flex items-center gap-0.5 opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 transition-opacity">
          {idx > 0 && (
            <button
              onClick={() => onMoveUp(idx)}
              className="p-1 rounded text-zinc-400 hover:text-white hover:bg-white/[0.08]"
              title="Move up"
              aria-label={`Move ${track.title} up`}
            >
              <ArrowUp className="w-3 h-3" />
            </button>
          )}
          {!isLast && (
            <button
              onClick={() => onMoveDown(idx)}
              className="p-1 rounded text-zinc-400 hover:text-white hover:bg-white/[0.08]"
              title="Move down"
              aria-label={`Move ${track.title} down`}
            >
              <ArrowDown className="w-3 h-3" />
            </button>
          )}
          <button
            onClick={() => onRemove(idx)}
            className="p-1 rounded text-zinc-400 hover:text-rose-400 hover:bg-white/[0.08]"
            title="Remove from queue"
            aria-label={`Remove ${track.title} from queue`}
          >
            <Trash2 className="w-3 h-3" />
          </button>
        </div>
        <span className="pointer-events-none absolute right-0 group-hover:opacity-0 group-focus-within:opacity-0 text-[0.72rem] tabular-nums text-zinc-400 pr-1 transition-opacity">
          {track.duration_text ?? formatDuration(track.duration_secs)}
        </span>
      </div>
    </div>
  );
});

/** Subscribes to high-frequency playback position only while the Lyrics tab is active. */
function LyricsPanel({
  track,
  durationSecs,
  scrollContainerRef,
  onSeek,
}: {
  track: Track | null;
  durationSecs: number;
  scrollContainerRef: React.RefObject<HTMLDivElement>;
  onSeek: (secs: number) => void;
}) {
  const pos = usePlaybackPosition();
  const [lyrics, setLyrics] = useState<LyricsResult | null>(null);
  const [loading, setLoading] = useState(false);
  const [livePosSecs, setLivePosSecs] = useState(pos.positionSecs);
  const activeLineRef = useRef<HTMLButtonElement | null>(null);
  const userScrolledUntilRef = useRef(0);
  const vid = track?.video_id ?? null;

  // Pause auto-scroll briefly when the user manually scrolls lyrics
  useEffect(() => {
    const el = scrollContainerRef.current;
    if (!el) return;
    const onWheelOrTouch = () => {
      userScrolledUntilRef.current = performance.now() + 4000;
    };
    el.addEventListener("wheel", onWheelOrTouch, { passive: true });
    el.addEventListener("touchmove", onWheelOrTouch, { passive: true });
    return () => {
      el.removeEventListener("wheel", onWheelOrTouch);
      el.removeEventListener("touchmove", onWheelOrTouch);
    };
  }, [scrollContainerRef]);

  // 60fps requestAnimationFrame clock while playing for Spotify-tight lyric sync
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

  // Immediately snap displayed position on seek while paused
  useEffect(() => {
    if (!pos.isPlaying) {
      setLivePosSecs(pos.positionSecs);
    }
  }, [pos.positionSecs, pos.isPlaying]);

  useEffect(() => {
    if (!vid || !track) {
      setLyrics(null);
      setLoading(false);
      return;
    }
    let active = true;
    setLoading(true);
    api
      .getLyrics(vid, {
        title: track.title,
        artist: formatArtists(track),
        album: track.album?.name ?? null,
        durationSecs: Math.round(track.duration_secs || durationSecs || 0) || null,
      })
      .then((res) => {
        if (active) setLyrics(res);
      })
      .catch(() => {
        if (active) setLyrics(null);
      })
      .finally(() => {
        if (active) setLoading(false);
      });
    return () => {
      active = false;
    };
  }, [vid]);

  const posMs = livePosSecs * 1000 + LYRICS_LOOKAHEAD_MS;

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
    if (performance.now() < userScrolledUntilRef.current) return;
    const reduced = document.documentElement.classList.contains("reduced-motion");
    activeLineRef.current?.scrollIntoView({
      behavior: reduced ? "auto" : "smooth",
      block: "center",
    });
  }, [activeLineIdx]);

  if (!vid) {
    return (
      <div className="text-center py-12 text-xs text-zinc-400">
        Play a track to view lyrics.
      </div>
    );
  }
  if (loading) {
    return (
      <div className="flex items-center justify-center py-12 text-zinc-400 gap-2 text-xs">
        <Loader2 className="w-4 h-4 animate-spin" />
        <span>Loading lyrics...</span>
      </div>
    );
  }
  if (lyrics?.has_timestamps && lyrics.lines.length > 0) {
    return (
      <div className="space-y-1.5 py-2 px-1">
        <div className="flex items-center justify-between pb-2 mb-1 border-b border-white/[0.06]">
          <span className="inline-flex items-center gap-1.5 px-2 py-0.5 rounded-full bg-accent/15 text-accent text-[0.68rem] font-semibold uppercase tracking-wider">
            <span className="w-1.5 h-1.5 rounded-full bg-accent animate-pulse" />
            Synced Lyrics
          </span>
          <span className="text-[0.7rem] text-zinc-400">Click any line to seek</span>
        </div>
        {lyrics.lines.map((line, i) => {
          const active = i === activeLineIdx;
          const past = activeLineIdx >= 0 && i < activeLineIdx;
          const isBlank = !line.text.trim();
          return (
            <button
              key={`${line.start_ms}-${i}`}
              ref={active ? activeLineRef : null}
              type="button"
              onClick={() => {
                userScrolledUntilRef.current = 0;
                const secs = line.start_ms / 1000;
                setLivePosSecs(secs);
                onSeek(secs);
              }}
              className={`w-full text-left px-2 py-1.5 rounded-lg transition-all duration-150 ${
                active
                  ? "text-white text-[0.95rem] font-bold bg-white/[0.06] scale-[1.01] origin-left"
                  : past
                    ? "text-zinc-400 opacity-75 hover:opacity-100 hover:text-zinc-200 hover:bg-white/[0.03] text-sm"
                    : "text-zinc-300 hover:text-white hover:bg-white/[0.03] text-sm"
              }`}
            >
              {isBlank ? (
                <span className="inline-flex items-center gap-1 opacity-50">
                  <span className="w-1.5 h-1.5 rounded-full bg-current" />
                  <span className="w-1.5 h-1.5 rounded-full bg-current" />
                  <span className="w-1.5 h-1.5 rounded-full bg-current" />
                </span>
              ) : (
                line.text
              )}
            </button>
          );
        })}
        {lyrics.source && (
          <p className="pt-4 px-2 text-xs text-zinc-400">{lyrics.source}</p>
        )}
      </div>
    );
  }
  if (lyrics?.lyrics) {
    return (
      <div className="space-y-4 py-1">
        <pre className="whitespace-pre-wrap font-sans text-sm leading-7 text-zinc-200">
          {lyrics.lyrics}
        </pre>
        {lyrics.source && <p className="text-xs text-zinc-400">{lyrics.source}</p>}
      </div>
    );
  }
  return (
    <div className="text-center py-12 text-xs text-zinc-400">
      No lyrics available for this track.
    </div>
  );
}

export const RightDrawer = memo(function RightDrawer({
  tab,
  snapshot,
  onChangeTab,
  onClose,
  onPlayQueueIndex,
  onRemoveQueueItem,
  onMoveQueueItem,
  onClearQueue,
  onToggleAutoplay,
  onPlayTrack,
  onSeek,
  onNavigate,
}: RightDrawerProps) {
  const [related, setRelated] = useState<HomeShelf[]>([]);
  const [relatedLoading, setRelatedLoading] = useState(false);
  const [recent, setRecent] = useState<HistoryEntry[]>([]);
  const [recentLoading, setRecentLoading] = useState(false);
  const bodyRef = useRef<HTMLDivElement>(null);

  const track = snapshot.current_track;
  const vid = track?.video_id ?? null;

  useEffect(() => {
    if (tab !== "recent") return;
    let active = true;
    setRecentLoading(true);
    api
      .getLocalHistory(60)
      .then((res) => {
        if (active) setRecent(res);
      })
      .catch(() => {
        if (active) setRecent([]);
      })
      .finally(() => {
        if (active) setRecentLoading(false);
      });
    return () => {
      active = false;
    };
  }, [tab, vid]);
  useEffect(() => {
    if (tab !== "related" || !vid) return;
    let active = true;
    setRelatedLoading(true);
    api
      .getRelated(vid)
      .then((res) => {
        if (active) setRelated(res);
      })
      .catch(() => {
        if (active) setRelated([]);
      })
      .finally(() => {
        if (active) setRelatedLoading(false);
      });
    return () => {
      active = false;
    };
  }, [tab, vid]);

  const handleMoveUp = useMemo(
    () => (idx: number) => onMoveQueueItem(idx, idx - 1),
    [onMoveQueueItem]
  );
  const handleMoveDown = useMemo(
    () => (idx: number) => onMoveQueueItem(idx, idx + 1),
    [onMoveQueueItem]
  );

  return (
    <aside className="w-80 xl:w-96 shrink-0 bg-surface-0 border-l border-white/[0.06] flex flex-col overflow-hidden">
      {/* Header tabs */}
      <div className="h-11 px-3 border-b border-white/[0.06] flex items-center justify-between gap-2 shrink-0">
        <div role="tablist" aria-label="Player panel" className="flex items-center gap-0.5 overflow-x-auto">
          {(
            [
              ["queue", "Up Next", ListMusic],
              ["recent", "Recent", History],
              ["lyrics", "Lyrics", Mic2],
              ["related", "Related", Sparkles],
            ] as const
          ).map(([id, label, Icon]) => (
            <button
              key={id}
              role="tab"
              aria-selected={tab === id}
              onClick={() => onChangeTab(id)}
              className={`flex items-center gap-1 px-2 py-1.5 rounded-md text-xs font-medium transition-colors shrink-0 ${
                tab === id
                  ? "bg-surface-3 text-white"
                  : "text-zinc-400 hover:text-zinc-200 hover:bg-white/[0.04]"
              }`}
            >
              <Icon className="w-3.5 h-3.5" />
              <span>{label}</span>
            </button>
          ))}
        </div>
        <button
          onClick={onClose}
          className="p-1.5 rounded-md text-zinc-400 hover:text-white hover:bg-white/[0.06]"
          title="Close Panel"
          aria-label="Close Panel"
        >
          <X className="w-4 h-4" />
        </button>
      </div>

      {/* Body */}
      <div ref={bodyRef} className="flex-1 overflow-y-auto p-3">
        {tab === "queue" && (
          <div className="space-y-3">
            <div className="flex items-center justify-between px-1">
              <label className="flex items-center gap-2 text-xs text-zinc-300 cursor-pointer">
                <input
                  type="checkbox"
                  checked={snapshot.autoplay}
                  onChange={(e) => onToggleAutoplay(e.target.checked)}
                  className="accent-[var(--ytm-accent)] rounded"
                />
                <span>Autoplay Radio</span>
              </label>
              {snapshot.queue.length > 1 && (
                <button
                  onClick={onClearQueue}
                  className="text-xs text-zinc-400 hover:text-rose-400 transition-colors"
                >
                  Clear queue
                </button>
              )}
            </div>

            {snapshot.queue.length === 0 ? (
              <div className="text-center py-12 text-xs text-zinc-400">
                Queue is empty. Play a song or playlist to get started.
              </div>
            ) : (
              <div className="space-y-1">
                {snapshot.queue.map((t, idx) => (
                  <QueueRow
                    key={`${t.video_id}-${idx}`}
                    track={t}
                    idx={idx}
                    isCurrent={snapshot.queue_index === idx}
                    isLast={idx + 1 >= snapshot.queue.length}
                    onPlay={onPlayQueueIndex}
                    onMoveUp={handleMoveUp}
                    onMoveDown={handleMoveDown}
                    onRemove={onRemoveQueueItem}
                  />
                ))}
              </div>
            )}
          </div>
        )}

        {tab === "recent" && (
          <div className="space-y-2">
            {recentLoading && recent.length === 0 ? (
              <div className="flex items-center justify-center py-12 text-zinc-400 gap-2 text-xs">
                <Loader2 className="w-4 h-4 animate-spin" />
                <span>Loading history...</span>
              </div>
            ) : recent.length === 0 ? (
              <div className="text-center py-12 text-xs text-zinc-500">
                Songs you play will appear here.
              </div>
            ) : (
              <div className="space-y-1">
                {recent.map((entry, idx) => {
                  const isCurrent = entry.track.video_id === vid;
                  return (
                    <button
                      key={`${entry.track.video_id}-${entry.played_at}-${idx}`}
                      type="button"
                      onClick={() => onPlayTrack(entry.track)}
                      className={`group w-full flex items-center gap-2.5 p-1.5 rounded-lg text-left transition-colors ${
                        isCurrent
                          ? "bg-accent/15 border border-accent/30"
                          : "hover:bg-white/[0.04] border border-transparent"
                      }`}
                    >
                      <div className="relative w-9 h-9 rounded overflow-hidden shrink-0 bg-surface-2">
                        <Artwork src={thumb(entry.track.thumbnail_url, 96)} className="w-full h-full" />
                        <span className="absolute inset-0 bg-black/50 opacity-0 group-hover:opacity-100 flex items-center justify-center transition-opacity">
                          <Play className="w-3.5 h-3.5 text-white" fill="currentColor" />
                        </span>
                      </div>
                      <div className="min-w-0 flex-1">
                        <div
                          className={`text-[0.8rem] font-medium truncate ${
                            isCurrent ? "text-accent" : "text-zinc-100"
                          }`}
                        >
                          {entry.track.title}
                        </div>
                        <div className="text-[0.72rem] text-zinc-400 truncate">
                          {formatArtists(entry.track)}
                        </div>
                      </div>
                      <span className="text-[0.68rem] tabular-nums text-zinc-500 shrink-0 pr-1">
                        {formatRelativeTime(entry.played_at)}
                      </span>
                    </button>
                  );
                })}
              </div>
            )}
          </div>
        )}

        {tab === "lyrics" && (
          <div className="h-full">
            <LyricsPanel
              track={track}
              durationSecs={snapshot.duration_secs}
              scrollContainerRef={bodyRef}
              onSeek={onSeek}
            />
          </div>
        )}

        {tab === "related" && (
          <div className="space-y-4">
            {!vid ? (
              <div className="text-center py-12 text-xs text-zinc-400">
                Play a track to see related music.
              </div>
            ) : relatedLoading ? (
              <div className="flex items-center justify-center py-12 text-zinc-400 gap-2 text-xs">
                <Loader2 className="w-4 h-4 animate-spin" />
                <span>Loading related...</span>
              </div>
            ) : related.length === 0 ? (
              <div className="text-center py-12 text-xs text-zinc-400">
                No related shelves available.
              </div>
            ) : (
              related.map((shelf, si) => (
                <div key={si} className="space-y-2">
                  <h4 className="text-xs font-semibold uppercase tracking-wider text-zinc-400">
                    {shelf.title}
                  </h4>
                  <div className="space-y-1">
                    {shelf.items.slice(0, 8).map((item, ii) => (
                      <button
                        key={`${item.id}-${ii}`}
                        onClick={() => {
                          if (item.track) {
                            onPlayTrack(item.track);
                          } else {
                            const r = routeForItem(item);
                            if (r) onNavigate(r);
                          }
                        }}
                        className="w-full flex items-center gap-2.5 p-1.5 rounded-lg hover:bg-white/[0.05] text-left transition-colors"
                      >
                        <Artwork
                          src={thumb(item.thumbnail_url, 96)}
                          className={`w-9 h-9 shrink-0 ${
                            item.kind === "artist" ? "rounded-full" : "rounded"
                          }`}
                        />
                        <div className="min-w-0 flex-1">
                          <div className="text-[0.8rem] font-medium text-zinc-100 truncate">
                            {item.title}
                          </div>
                          <div className="text-[0.72rem] text-zinc-400 truncate">
                            {item.subtitle}
                          </div>
                        </div>
                      </button>
                    ))}
                  </div>
                </div>
              ))
            )}
          </div>
        )}
      </div>
    </aside>
  );
});
