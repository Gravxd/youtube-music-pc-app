import React, { memo, useCallback, useEffect, useMemo, useState } from "react";
import {
  Clock,
  GripVertical,
  Heart,
  ListMusic,
  Loader2,
  Pause,
  Play,
  Search,
  SearchX,
  Shuffle,
  Trash2,
} from "lucide-react";
import { api } from "../api";
import type { LikeStatus, Route, Track } from "../types";
import { formatArtists, formatDuration } from "../types";
import {
  ArtistLinks,
  Artwork,
  EmptyState,
  ErrorState,
  ExplicitBadge,
  ListSkeleton,
  Modal,
  PlayingBars,
  RefreshButton,
  btnPrimary,
  btnSecondary,
  inputClass,
  thumb,
  togglePlay,
  useLoader,
} from "./HomeView";
import { beginTrackDrag, endTrackDrag, getActiveDraggedTrack } from "../utils/dragTrack";

const ROW_GRID =
  "grid items-center gap-3 px-3 grid-cols-[1.75rem_minmax(0,1fr)_1.75rem_3rem] xl:grid-cols-[1.75rem_minmax(0,3fr)_minmax(0,2fr)_1.75rem_3rem]";

interface TableRowProps {
  track: Track;
  index: number;
  playlistId?: string;
  reorderable: boolean;
  dropEdge: "top" | "bottom" | null;
  likeStatus: LikeStatus;
  isCurrent: boolean;
  isPlaying: boolean;
  onPlay: (index: number) => void;
  onToggleLike: (track: Track, status: LikeStatus) => void;
  onNavigate: (r: Route) => void;
  onContextMenu: (e: React.MouseEvent, track: Track) => void;
  onDragOverRow: (e: React.DragEvent, index: number) => void;
  onDragLeaveRow: (index: number) => void;
  onDropRow: (e: React.DragEvent, index: number) => void;
}

const TableRow = memo(function TableRow({
  track,
  index,
  playlistId,
  reorderable,
  dropEdge,
  likeStatus,
  isCurrent,
  isPlaying,
  onPlay,
  onToggleLike,
  onNavigate,
  onContextMenu,
  onDragOverRow,
  onDragLeaveRow,
  onDropRow,
}: TableRowProps) {
  const liked = likeStatus === "liked";
  const albumId = track.album?.browse_id;
  const activate = () => (isCurrent ? togglePlay() : onPlay(index));

  return (
    <div
      draggable
      onDragStart={(e) =>
        beginTrackDrag(e, {
          track,
          sourcePlaylistId: playlistId,
          sourceIndex: index,
        })
      }
      onDragEnd={endTrackDrag}
      onDragOver={(e) => reorderable && onDragOverRow(e, index)}
      onDragLeave={() => reorderable && onDragLeaveRow(index)}
      onDrop={(e) => reorderable && onDropRow(e, index)}
      onClick={activate}
      onContextMenu={(e) => onContextMenu(e, track)}
      style={{ contentVisibility: "auto", containIntrinsicSize: "auto 3.25rem" }}
      className={`group h-[3.25rem] rounded-lg cursor-pointer transition-colors relative ${ROW_GRID} ${
        isCurrent ? "bg-white/[0.06]" : "hover:bg-white/[0.04]"
      } ${
        dropEdge === "top"
          ? "border-t-2 border-accent"
          : dropEdge === "bottom"
            ? "border-b-2 border-accent"
            : "border-t-2 border-b-2 border-transparent"
      }`}
    >
      <button
        onClick={(e) => {
          e.stopPropagation();
          activate();
        }}
        aria-label={`${isPlaying ? "Pause" : "Play"} ${track.title}`}
        className="h-7 flex items-center justify-center rounded text-xs tabular-nums text-zinc-400"
      >
        <span className="group-hover:hidden group-focus-within:hidden">
          {isCurrent ? <PlayingBars paused={!isPlaying} /> : index + 1}
        </span>
        <span className="hidden group-hover:flex group-focus-within:flex items-center justify-center text-white">
          {isPlaying ? (
            <Pause className="w-3.5 h-3.5" fill="currentColor" />
          ) : (
            <Play className="w-3.5 h-3.5" fill="currentColor" />
          )}
        </span>
      </button>

      <div className="flex items-center gap-3 min-w-0">
        {reorderable && (
          <GripVertical
            className="w-3.5 h-3.5 text-zinc-600 group-hover:text-zinc-400 shrink-0 cursor-grab -ml-1 hidden sm:block"
            aria-hidden
          />
        )}
        <Artwork src={thumb(track.thumbnail_url, 96)} className="w-9 h-9 rounded shrink-0" />
        <div className="min-w-0">
          <div className="flex items-center gap-1.5">
            <span className={`text-[0.82rem] font-medium truncate ${isCurrent ? "text-accent" : "text-zinc-100"}`}>
              {track.title}
            </span>
            {track.is_explicit && <ExplicitBadge />}
          </div>
          <div className="mt-0.5 text-[0.74rem] text-zinc-400 truncate">
            <ArtistLinks artists={track.artists} onNavigate={onNavigate} />
          </div>
        </div>
      </div>

      <div className="hidden xl:block min-w-0 text-[0.74rem] text-zinc-400 truncate">
        {albumId ? (
          <button
            onClick={(e) => {
              e.stopPropagation();
              onNavigate({ name: "playlist", browseId: albumId });
            }}
            className="max-w-full truncate hover:text-white hover:underline"
          >
            {track.album?.name}
          </button>
        ) : (
          track.album?.name
        )}
      </div>

      <button
        onClick={(e) => {
          e.stopPropagation();
          onToggleLike(track, liked ? "indifferent" : "liked");
        }}
        aria-pressed={liked}
        aria-label={`${liked ? "Unlike" : "Like"} ${track.title}`}
        className={`h-7 flex items-center justify-center rounded transition ${
          liked
            ? "text-rose-400"
            : "text-zinc-400 hover:text-white opacity-0 group-hover:opacity-100 focus-visible:opacity-100"
        }`}
      >
        <Heart className="w-3.5 h-3.5" fill={liked ? "currentColor" : "none"} />
      </button>

      <span className="text-right text-[0.74rem] tabular-nums text-zinc-400">
        {track.duration_text ?? (track.duration_secs ? formatDuration(track.duration_secs) : "")}
      </span>
    </div>
  );
});

export function TrackTable({
  tracks,
  filter = "",
  playlistId,
  reorderable = false,
  onReorder,
  currentVideoId,
  isPlaying,
  onNavigate,
  onPlayTrack,
  onOpenContextMenu,
  onNotify,
}: {
  tracks: Track[];
  filter?: string;
  playlistId?: string;
  reorderable?: boolean;
  onReorder?: (fromIndex: number, toIndex: number) => void;
  currentVideoId: string | null;
  isPlaying: boolean;
  onNavigate: (r: Route) => void;
  onPlayTrack: (track: Track, context?: Track[], startIndex?: number) => void;
  onOpenContextMenu: (e: React.MouseEvent, track: Track, playlistId?: string) => void;
  onNotify: (msg: string) => void;
}) {
  const [likes, setLikes] = useState<Record<string, LikeStatus>>({});
  const [dropIndicator, setDropIndicator] = useState<{ index: number; edge: "top" | "bottom" } | null>(null);

  const canReorder = reorderable && !filter.trim() && Boolean(onReorder) && Boolean(playlistId);

  const rows = useMemo(() => {
    const needle = filter.trim().toLowerCase();
    return tracks
      .map((track, index) => ({ track, index }))
      .filter(
        ({ track }) =>
          !needle ||
          `${track.title} ${formatArtists(track)} ${track.album?.name ?? ""}`.toLowerCase().includes(needle)
      );
  }, [tracks, filter]);

  const play = useCallback(
    (index: number) => onPlayTrack(tracks[index], tracks, index),
    [tracks, onPlayTrack]
  );

  // Instant optimistic Like/Unlike with rollback on failure
  const toggleLike = useCallback(
    (track: Track, status: LikeStatus) => {
      const id = track.video_id;
      const previous: LikeStatus = likes[id] ?? track.like_status;
      setLikes((prev) => ({ ...prev, [id]: status }));
      api.setLikeStatus(id, status).catch((err: unknown) => {
        setLikes((prev) => (prev[id] === status ? { ...prev, [id]: previous } : prev));
        onNotify(String(err));
      });
    },
    [likes, onNotify]
  );

  const openContextMenu = useCallback(
    (e: React.MouseEvent, track: Track) => onOpenContextMenu(e, track, playlistId),
    [onOpenContextMenu, playlistId]
  );

  const handleDragOverRow = useCallback(
    (e: React.DragEvent, idx: number) => {
      const dragged = getActiveDraggedTrack();
      if (!canReorder || !dragged || dragged.sourcePlaylistId !== playlistId) return;
      e.preventDefault();
      e.dataTransfer.dropEffect = "move";
      const rect = e.currentTarget.getBoundingClientRect();
      const edge = e.clientY - rect.top < rect.height / 2 ? "top" : "bottom";
      setDropIndicator((prev) =>
        prev?.index === idx && prev.edge === edge ? prev : { index: idx, edge }
      );
    },
    [canReorder, playlistId]
  );

  const handleDragLeaveRow = useCallback((idx: number) => {
    setDropIndicator((prev) => (prev?.index === idx ? null : prev));
  }, []);

  const handleDropRow = useCallback(
    (e: React.DragEvent, idx: number) => {
      e.preventDefault();
      const dragged = getActiveDraggedTrack();
      const rect = e.currentTarget.getBoundingClientRect();
      const edge = e.clientY - rect.top < rect.height / 2 ? "top" : "bottom";
      setDropIndicator(null);
      endTrackDrag();

      if (
        !canReorder ||
        !onReorder ||
        !dragged ||
        dragged.sourcePlaylistId !== playlistId ||
        dragged.sourceIndex === undefined
      ) {
        return;
      }

      const from = dragged.sourceIndex;
      let to = edge === "top" ? idx : idx + 1;
      if (from < to) to -= 1;
      to = Math.max(0, Math.min(tracks.length - 1, to));
      if (from !== to) {
        onReorder(from, to);
      }
    },
    [canReorder, onReorder, playlistId, tracks.length]
  );

  if (rows.length === 0) {
    return (
      <EmptyState
        icon={SearchX}
        title="No matching tracks"
        description={`Nothing in the loaded tracks matches "${filter.trim()}".`}
      />
    );
  }

  return (
    <div>
      <div
        className={`h-8 mb-1 border-b border-white/[0.06] text-xs font-medium text-zinc-400 ${ROW_GRID}`}
      >
        <span className="text-center">#</span>
        <span>Title</span>
        <span className="hidden xl:block">Album</span>
        <span />
        <span className="flex justify-end" title="Duration">
          <Clock className="w-3.5 h-3.5" />
        </span>
      </div>
      {rows.map(({ track, index }) => {
        const isCurrent = track.video_id === currentVideoId;
        return (
          <TableRow
            key={`${track.set_video_id ?? track.video_id}-${index}`}
            track={track}
            index={index}
            playlistId={playlistId}
            reorderable={canReorder}
            dropEdge={dropIndicator?.index === index ? dropIndicator.edge : null}
            likeStatus={likes[track.video_id] ?? track.like_status}
            isCurrent={isCurrent}
            isPlaying={isCurrent && isPlaying}
            onPlay={play}
            onToggleLike={toggleLike}
            onNavigate={onNavigate}
            onContextMenu={openContextMenu}
            onDragOverRow={handleDragOverRow}
            onDragLeaveRow={handleDragLeaveRow}
            onDropRow={handleDropRow}
          />
        );
      })}
    </div>
  );
}

export function PlaylistView({
  browseId,
  currentVideoId,
  isPlaying,
  onNavigate,
  onPlayTrack,
  onOpenContextMenu,
  onNotify,
  onPlaylistsChanged,
  onTitleResolved,
}: {
  browseId: string;
  currentVideoId: string | null;
  isPlaying: boolean;
  onNavigate: (r: Route) => void;
  onPlayTrack: (track: Track, context?: Track[], startIndex?: number) => void;
  onOpenContextMenu: (e: React.MouseEvent, track: Track, playlistId?: string) => void;
  onNotify: (msg: string) => void;
  onPlaylistsChanged: () => void;
  onTitleResolved?: (title: string) => void;
}) {
  const { data: detail, error, loading, reload, setData } = useLoader(
    (force) => api.getPlaylist(browseId, force),
    [browseId]
  );
  const [filter, setFilter] = useState("");
  const [loadingMore, setLoadingMore] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [deleting, setDeleting] = useState(false);

  useEffect(() => {
    setFilter("");
    setConfirmDelete(false);
  }, [browseId]);

  useEffect(() => {
    if (detail?.title) {
      onTitleResolved?.(detail.title);
    }
  }, [detail?.title, onTitleResolved]);

  const handleReorder = useCallback(
    async (fromIdx: number, toIdx: number) => {
      if (!detail || !detail.is_editable) return;
      const prevTracks = detail.tracks;
      const moved = prevTracks[fromIdx];
      if (!moved?.set_video_id) {
        onNotify("This track can't be reordered right now — try refreshing the playlist.");
        return;
      }

      const nextTracks = [...prevTracks];
      nextTracks.splice(fromIdx, 1);
      nextTracks.splice(toIdx, 0, moved);

      // Successor is the track immediately after the moved item's new position (or null if moved to end)
      const successor = nextTracks[toIdx + 1]?.set_video_id ?? null;

      // Optimistic reorder
      setData((prev) => ({ ...prev, tracks: nextTracks }));

      try {
        await api.movePlaylistItem(detail.id, moved.set_video_id, successor);
      } catch (err) {
        // Roll back on failure
        setData((prev) => ({ ...prev, tracks: prevTracks }));
        onNotify(`Couldn't reorder playlist: ${String(err)}`);
      }
    },
    [detail, setData, onNotify]
  );

  if (!detail) {
    return (
      <div className="p-6">
        {error ? (
          <ErrorState message={error} onRetry={reload} />
        ) : (
          <div className="space-y-6">
            <div className="flex gap-6 animate-pulse">
              <div className="w-44 h-44 rounded-xl bg-surface-2 shrink-0" />
              <div className="flex-1 self-end space-y-3">
                <div className="h-3 w-16 rounded bg-surface-2" />
                <div className="h-7 w-2/3 rounded bg-surface-2" />
                <div className="h-3 w-1/3 rounded bg-surface-2" />
              </div>
            </div>
            <ListSkeleton />
          </div>
        )}
      </div>
    );
  }

  const { tracks, continuation } = detail;
  const meta = [detail.year, detail.track_count_text, detail.duration_text].filter(Boolean).join(" • ");

  const shuffle = () => {
    api
      .sendCommand({ type: "play_playlist", playlist_id: detail.browse_id, shuffle: true })
      .catch((err: unknown) => onNotify(String(err)));
  };

  const loadMore = async () => {
    if (!continuation) return;
    setLoadingMore(true);
    try {
      const [more, next] = await api.getPlaylistContinuation(continuation, detail.id);
      setData((prev) =>
        prev.continuation === continuation
          ? { ...prev, tracks: [...prev.tracks, ...more], continuation: next }
          : prev
      );
    } catch (err) {
      onNotify(`Couldn't load more tracks: ${String(err)}`);
    } finally {
      setLoadingMore(false);
    }
  };

  const deletePlaylist = async () => {
    setDeleting(true);
    try {
      await api.deletePlaylist(detail.id);
      onNotify(`Deleted "${detail.title}"`);
      onPlaylistsChanged();
      onNavigate({ name: "library", tab: "playlists" });
    } catch (err) {
      onNotify(`Couldn't delete playlist: ${String(err)}`);
      setDeleting(false);
    }
  };

  return (
    <div className="p-6 space-y-6">
      <header
        className="flex items-end gap-6 p-5 -m-1 rounded-2xl border border-white/[0.06]"
        style={{
          background:
            "linear-gradient(135deg, rgba(var(--ytm-ambient-rgb, 255 0 51), 0.14) 0%, rgba(17,17,20,0.6) 60%, transparent 100%)",
        }}
      >
        <Artwork
          src={thumb(detail.thumbnail_url, 544)}
          icon={ListMusic}
          className="w-44 h-44 rounded-xl shrink-0 shadow-xl"
        />
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-2">
            <span className="inline-block px-2 py-0.5 rounded-md bg-surface-3 text-xs font-medium text-zinc-300">
              {detail.is_album ? "Album" : "Playlist"}
            </span>
            {detail.is_editable && (
              <span className="text-[0.7rem] text-zinc-400">Drag tracks to reorder</span>
            )}
          </div>
          <h1 className="mt-2 text-2xl font-semibold text-white leading-tight line-clamp-2 break-words">
            {detail.title}
          </h1>
          {detail.author && <p className="mt-1.5 text-xs font-medium text-zinc-200">{detail.author}</p>}
          {meta && <p className="mt-1 text-xs text-zinc-400">{meta}</p>}
          {detail.description && (
            <p title={detail.description} className="mt-2 max-w-2xl text-xs text-zinc-500 leading-relaxed line-clamp-2">
              {detail.description}
            </p>
          )}
          <div className="mt-4 flex flex-wrap items-center gap-2">
            <button
              onClick={() => onPlayTrack(tracks[0], tracks, 0)}
              disabled={tracks.length === 0}
              className={btnPrimary}
            >
              <Play className="w-3.5 h-3.5" fill="currentColor" />
              Play all
            </button>
            <button onClick={shuffle} disabled={tracks.length === 0} className={btnSecondary}>
              <Shuffle className="w-3.5 h-3.5" />
              Shuffle
            </button>
            <RefreshButton loading={loading} onClick={reload} />
            {detail.is_editable && (
              <button
                onClick={() => setConfirmDelete(true)}
                className={`${btnSecondary} hover:!text-rose-400`}
              >
                <Trash2 className="w-3.5 h-3.5" />
                Delete playlist
              </button>
            )}
          </div>
        </div>
      </header>

      {error && <p className="text-xs text-rose-400">Couldn&apos;t refresh: {error}</p>}

      {tracks.length === 0 ? (
        <EmptyState icon={ListMusic} title="No tracks here" description="Songs you add will show up in this list." />
      ) : (
        <div className="space-y-3">
          <div className="relative max-w-xs">
            <Search className="absolute left-3 top-1/2 -translate-y-1/2 w-3.5 h-3.5 text-zinc-500 pointer-events-none" />
            <input
              value={filter}
              onChange={(e) => setFilter(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Escape") setFilter("");
              }}
              aria-label="Search within playlist"
              placeholder="Search within playlist..."
              className={`${inputClass} pl-8`}
            />
          </div>

          <TrackTable
            key={browseId}
            tracks={tracks}
            filter={filter}
            playlistId={detail.is_editable ? detail.id : undefined}
            reorderable={detail.is_editable}
            onReorder={handleReorder}
            currentVideoId={currentVideoId}
            isPlaying={isPlaying}
            onNavigate={onNavigate}
            onPlayTrack={onPlayTrack}
            onOpenContextMenu={onOpenContextMenu}
            onNotify={onNotify}
          />

          {continuation && (
            <div className="flex justify-center pt-2">
              <button onClick={loadMore} disabled={loadingMore} className={btnSecondary}>
                {loadingMore && <Loader2 className="w-3.5 h-3.5 animate-spin" />}
                {loadingMore ? "Loading..." : "Load more tracks"}
              </button>
            </div>
          )}
        </div>
      )}

      {confirmDelete && (
        <Modal title="Delete playlist?" className="max-w-sm" onClose={() => setConfirmDelete(false)}>
          <p className="text-xs text-zinc-300 leading-relaxed">
            &ldquo;{detail.title}&rdquo; will be removed from your YouTube Music account. This can&apos;t be undone.
          </p>
          <div className="mt-5 flex justify-end gap-2">
            <button onClick={() => setConfirmDelete(false)} className={btnSecondary}>
              Cancel
            </button>
            <button onClick={deletePlaylist} disabled={deleting} className={`${btnPrimary} !bg-rose-600`}>
              {deleting && <Loader2 className="w-3.5 h-3.5 animate-spin" />}
              Delete
            </button>
          </div>
        </Modal>
      )}
    </div>
  );
}
