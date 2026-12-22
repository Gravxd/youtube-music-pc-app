import React, { useEffect, useMemo, useRef, useState } from "react";
import {
  X,
  Trash2,
  ListMusic,
  Mic2,
  Sparkles,
  Play,
  ArrowUp,
  ArrowDown,
  Loader2,
} from "lucide-react";
import { api } from "../api";
import type { HomeShelf, LyricsResult, PlayerSnapshot, Route, Track } from "../types";
import { formatArtists, formatDuration } from "../types";
import { Artwork } from "./HomeView";

interface RightDrawerProps {
  tab: "queue" | "lyrics" | "related";
  snapshot: PlayerSnapshot;
  onChangeTab: (tab: "queue" | "lyrics" | "related") => void;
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

export function RightDrawer({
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
  const [lyrics, setLyrics] = useState<LyricsResult | null>(null);
  const [lyricsLoading, setLyricsLoading] = useState(false);
  const [related, setRelated] = useState<HomeShelf[]>([]);
  const [relatedLoading, setRelatedLoading] = useState(false);
  const [livePosSecs, setLivePosSecs] = useState(snapshot.position_secs);
  const activeLineRef = useRef<HTMLButtonElement | null>(null);

  const track = snapshot.current_track;
  const vid = track?.video_id ?? null;

  // Smooth local clock interpolation between daemon 250ms ticks so synced lyrics hit right on the beat
  useEffect(() => {
    setLivePosSecs(snapshot.position_secs);
    if (!snapshot.is_playing || tab !== "lyrics") return;
    const basePos = snapshot.position_secs;
    const baseAt = performance.now();
    const id = window.setInterval(() => {
      const elapsed = (performance.now() - baseAt) / 1000;
      setLivePosSecs(basePos + elapsed);
    }, 80);
    return () => window.clearInterval(id);
  }, [snapshot.position_secs, snapshot.is_playing, snapshot.revision, tab]);

  useEffect(() => {
    if (tab !== "lyrics" || !vid || !track) return;
    let active = true;
    setLyricsLoading(true);
    api
      .getLyrics(vid, {
        title: track.title,
        artist: formatArtists(track),
        album: track.album?.name ?? null,
        durationSecs: Math.round(snapshot.duration_secs || track.duration_secs || 0) || null,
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

  const posMs = livePosSecs * 1000;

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
    if (tab !== "lyrics" || activeLineIdx < 0) return;
    activeLineRef.current?.scrollIntoView({
      behavior: "smooth",
      block: "center",
    });
  }, [activeLineIdx, tab]);

  return (
    <aside className="w-80 xl:w-96 shrink-0 bg-surface-0 border-l border-white/[0.06] flex flex-col overflow-hidden">
      {/* Header tabs */}
      <div className="h-11 px-3 border-b border-white/[0.06] flex items-center justify-between gap-2 shrink-0">
        <div className="flex items-center gap-1">
          {(
            [
              ["queue", "Up Next", ListMusic],
              ["lyrics", "Lyrics", Mic2],
              ["related", "Related", Sparkles],
            ] as const
          ).map(([id, label, Icon]) => (
            <button
              key={id}
              onClick={() => onChangeTab(id)}
              className={`flex items-center gap-1.5 px-2.5 py-1.5 rounded-md text-xs font-medium transition-colors ${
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
        >
          <X className="w-4 h-4" />
        </button>
      </div>

      {/* Body */}
      <div className="flex-1 overflow-y-auto p-3">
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
              <div className="text-center py-12 text-xs text-zinc-500">
                Queue is empty. Play a song or playlist to get started.
              </div>
            ) : (
              <div className="space-y-1">
                {snapshot.queue.map((t, idx) => {
                  const isCurrent = snapshot.queue_index === idx;
                  return (
                    <div
                      key={`${t.video_id}-${idx}`}
                      className={`group flex items-center gap-2.5 p-1.5 rounded-lg transition-colors ${
                        isCurrent
                          ? "bg-accent/15 border border-accent/30"
                          : "hover:bg-white/[0.04] border border-transparent"
                      }`}
                    >
                      <button
                        onClick={() => onPlayQueueIndex(idx)}
                        className="relative w-9 h-9 rounded overflow-hidden shrink-0 bg-surface-2"
                      >
                        <Artwork
                          src={t.thumbnail_url}
                          className="w-full h-full"
                        />
                        <span className="absolute inset-0 bg-black/50 opacity-0 group-hover:opacity-100 flex items-center justify-center transition-opacity">
                          <Play className="w-3.5 h-3.5 text-white" fill="currentColor" />
                        </span>
                      </button>

                      <button
                        onClick={() => onPlayQueueIndex(idx)}
                        className="min-w-0 flex-1 text-left"
                      >
                        <div
                          className={`text-[0.8rem] font-medium truncate ${
                            isCurrent ? "text-accent" : "text-zinc-100"
                          }`}
                        >
                          {t.title}
                        </div>
                        <div className="text-[0.72rem] text-zinc-400 truncate">
                          {formatArtists(t)}
                        </div>
                      </button>

                      <div className="hidden group-hover:flex items-center gap-0.5 shrink-0">
                        {idx > 0 && (
                          <button
                            onClick={() => onMoveQueueItem(idx, idx - 1)}
                            className="p-1 rounded text-zinc-400 hover:text-white hover:bg-white/[0.08]"
                            title="Move up"
                          >
                            <ArrowUp className="w-3 h-3" />
                          </button>
                        )}
                        {idx + 1 < snapshot.queue.length && (
                          <button
                            onClick={() => onMoveQueueItem(idx, idx + 1)}
                            className="p-1 rounded text-zinc-400 hover:text-white hover:bg-white/[0.08]"
                            title="Move down"
                          >
                            <ArrowDown className="w-3 h-3" />
                          </button>
                        )}
                        <button
                          onClick={() => onRemoveQueueItem(idx)}
                          className="p-1 rounded text-zinc-400 hover:text-rose-400 hover:bg-white/[0.08]"
                          title="Remove from queue"
                        >
                          <Trash2 className="w-3 h-3" />
                        </button>
                      </div>
                      <span className="group-hover:hidden text-[0.72rem] tabular-nums text-zinc-400 pr-1">
                        {t.duration_text ?? formatDuration(t.duration_secs)}
                      </span>
                    </div>
                  );
                })}
              </div>
            )}
          </div>
        )}

        {tab === "lyrics" && (
          <div className="h-full">
            {!vid ? (
              <div className="text-center py-12 text-xs text-zinc-500">
                Play a track to view lyrics.
              </div>
            ) : lyricsLoading ? (
              <div className="flex items-center justify-center py-12 text-zinc-400 gap-2 text-xs">
                <Loader2 className="w-4 h-4 animate-spin" />
                <span>Loading lyrics...</span>
              </div>
            ) : lyrics?.has_timestamps && lyrics.lines.length > 0 ? (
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
                      onClick={() => onSeek(line.start_ms / 1000)}
                      className={`w-full text-left px-2 py-1.5 rounded-lg transition-all duration-200 ${
                        active
                          ? "text-white text-[15px] font-bold bg-white/[0.06] scale-[1.01] origin-left"
                          : past
                            ? "text-zinc-500 hover:text-zinc-300 hover:bg-white/[0.03] text-sm"
                            : "text-zinc-400 hover:text-zinc-100 hover:bg-white/[0.03] text-sm"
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
                  <p className="pt-4 px-2 text-xs text-zinc-500">{lyrics.source}</p>
                )}
              </div>
            ) : lyrics?.lyrics ? (
              <div className="space-y-4 py-1">
                <pre className="whitespace-pre-wrap font-sans text-sm leading-7 text-zinc-200">
                  {lyrics.lyrics}
                </pre>
                {lyrics.source && (
                  <p className="text-xs text-zinc-400">{lyrics.source}</p>
                )}
              </div>
            ) : (
              <div className="text-center py-12 text-xs text-zinc-500">
                No lyrics available for this track.
              </div>
            )}
          </div>
        )}

        {tab === "related" && (
          <div className="space-y-4">
            {!vid ? (
              <div className="text-center py-12 text-xs text-zinc-500">
                Play a track to see related music.
              </div>
            ) : relatedLoading ? (
              <div className="flex items-center justify-center py-12 text-zinc-400 gap-2 text-xs">
                <Loader2 className="w-4 h-4 animate-spin" />
                <span>Loading related...</span>
              </div>
            ) : related.length === 0 ? (
              <div className="text-center py-12 text-xs text-zinc-500">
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
                          } else if (item.kind === "artist" && item.browse_id) {
                            onNavigate({ name: "artist", browseId: item.browse_id });
                          } else if (item.browse_id) {
                            onNavigate({ name: "playlist", browseId: item.browse_id });
                          }
                        }}
                        className="w-full flex items-center gap-2.5 p-1.5 rounded-lg hover:bg-white/[0.05] text-left transition-colors"
                      >
                        <Artwork
                          src={item.thumbnail_url}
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
}
