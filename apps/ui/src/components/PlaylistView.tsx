import React, { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowDown,
  ArrowUp,
  ArrowUpDown,
  CheckCircle2,
  Clock,
  CopyMinus,
  GripVertical,
  Heart,
  ListMusic,
  Loader2,
  Pause,
  Play,
  RefreshCw,
  Search,
  SearchX,
  Shuffle,
  Trash2,
} from "lucide-react";
import { api } from "../api";
import type { LikeStatus, PlaylistDetail, PlaylistSyncLink, Route, Track } from "../types";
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

type SortField = "default" | "title" | "artist" | "album" | "duration";
type SortDir = "asc" | "desc";
type SortKey = `${SortField}:${SortDir}`;

interface PlaylistSort {
  field: SortField;
  dir: SortDir;
}

const SORT_OPTIONS: { value: SortKey; label: string }[] = [
  { value: "default:asc", label: "Playlist order" },
  { value: "default:desc", label: "Reverse order" },
  { value: "title:asc", label: "Title (A–Z)" },
  { value: "title:desc", label: "Title (Z–A)" },
  { value: "artist:asc", label: "Artist (A–Z)" },
  { value: "artist:desc", label: "Artist (Z–A)" },
  { value: "album:asc", label: "Album (A–Z)" },
  { value: "album:desc", label: "Album (Z–A)" },
  { value: "duration:asc", label: "Shortest first" },
  { value: "duration:desc", label: "Longest first" },
];

const SORT_STORAGE_KEY = "ytmv2_playlist_sorts";
const DEFAULT_SORT: PlaylistSort = { field: "default", dir: "asc" };

function loadSavedSort(browseId: string): PlaylistSort {
  try {
    const raw = localStorage.getItem(SORT_STORAGE_KEY);
    if (!raw) return DEFAULT_SORT;
    const map = JSON.parse(raw) as Record<string, string>;
    const val = map[browseId];
    if (!val || !SORT_OPTIONS.some((o) => o.value === val)) return DEFAULT_SORT;
    const [field, dir] = val.split(":") as [SortField, SortDir];
    return { field, dir };
  } catch {
    return DEFAULT_SORT;
  }
}

function saveSort(browseId: string, sort: PlaylistSort) {
  try {
    const raw = localStorage.getItem(SORT_STORAGE_KEY);
    const map: Record<string, string> = raw ? (JSON.parse(raw) as Record<string, string>) : {};
    const key: SortKey = `${sort.field}:${sort.dir}`;
    if (key === "default:asc") {
      delete map[browseId];
    } else {
      map[browseId] = key;
    }
    localStorage.setItem(SORT_STORAGE_KEY, JSON.stringify(map));
  } catch {
    // ignore storage errors
  }
}

const collator = new Intl.Collator(undefined, { sensitivity: "base", numeric: true });

function sortTracks(tracks: Track[], sort: PlaylistSort): Track[] {
  if (sort.field === "default" && sort.dir === "asc") return tracks;
  if (sort.field === "default" && sort.dir === "desc") return [...tracks].reverse();

  const mult = sort.dir === "asc" ? 1 : -1;
  return tracks
    .map((track, idx) => ({ track, idx }))
    .sort((a, b) => {
      let cmp = 0;
      if (sort.field === "title") {
        cmp = collator.compare(a.track.title, b.track.title) * mult;
      } else if (sort.field === "artist") {
        const aa = formatArtists(a.track);
        const ba = formatArtists(b.track);
        cmp = collator.compare(aa, ba) * mult;
        if (cmp === 0) cmp = collator.compare(a.track.title, b.track.title);
      } else if (sort.field === "album") {
        const aa = a.track.album?.name ?? "";
        const ba = b.track.album?.name ?? "";
        if (!aa && ba) return 1;
        if (aa && !ba) return -1;
        cmp = collator.compare(aa, ba) * mult;
        if (cmp === 0) cmp = collator.compare(a.track.title, b.track.title);
      } else if (sort.field === "duration") {
        const ad = a.track.duration_secs;
        const bd = b.track.duration_secs;
        if (ad == null && bd != null) return 1;
        if (ad != null && bd == null) return -1;
        cmp = ((ad ?? 0) - (bd ?? 0)) * mult;
        if (cmp === 0) cmp = collator.compare(a.track.title, b.track.title);
      }
      return cmp !== 0 ? cmp : a.idx - b.idx;
    })
    .map((x) => x.track);
}

interface DuplicateCandidate {
  track: Track;
  position: number; // 1-based position in playlist
  keptPosition: number; // 1-based position of the copy being kept
  kind: "exact" | "similar";
}

function normalizeMatchKey(track: Track): string | null {
  const title = track.title.trim().toLowerCase().replace(/\s+/g, " ");
  const artist = (track.artists[0]?.name ?? "").trim().toLowerCase().replace(/\s+/g, " ");
  if (!title || !artist) return null;
  return `${title}::${artist}`;
}

function findDuplicates(tracks: Track[], keep: "first" | "last"): DuplicateCandidate[] {
  const indices = tracks.map((_, i) => i);
  if (keep === "last") indices.reverse();

  const seenVideoId = new Map<string, number>();
  const seenKey = new Map<string, number>();
  const found: DuplicateCandidate[] = [];

  for (const idx of indices) {
    const track = tracks[idx];
    const existingVid = seenVideoId.get(track.video_id);
    if (existingVid !== undefined) {
      if (track.set_video_id) {
        found.push({
          track,
          position: idx + 1,
          keptPosition: existingVid + 1,
          kind: "exact",
        });
      }
      continue;
    }
    seenVideoId.set(track.video_id, idx);

    const key = normalizeMatchKey(track);
    if (key) {
      const existingKey = seenKey.get(key);
      if (existingKey !== undefined) {
        if (track.set_video_id) {
          found.push({
            track,
            position: idx + 1,
            keptPosition: existingKey + 1,
            kind: "similar",
          });
        }
      } else {
        seenKey.set(key, idx);
      }
    }
  }

  found.sort((a, b) => a.position - b.position);
  return found;
}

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
  sort,
  onToggleColumnSort,
  reorderable = false,
  onReorder,
  currentVideoId,
  isPlaying,
  likeOverrides,
  onLikeChanged,
  onNavigate,
  onPlayTrack,
  onOpenContextMenu,
  onNotify,
}: {
  tracks: Track[];
  filter?: string;
  playlistId?: string;
  sort?: PlaylistSort;
  onToggleColumnSort?: (field: SortField) => void;
  reorderable?: boolean;
  onReorder?: (fromIndex: number, toIndex: number) => void;
  currentVideoId: string | null;
  isPlaying: boolean;
  likeOverrides?: Record<string, LikeStatus>;
  onLikeChanged?: (videoId: string, status: LikeStatus) => void;
  onNavigate: (r: Route) => void;
  onPlayTrack: (track: Track, context?: Track[], startIndex?: number, shuffle?: boolean) => void;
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
      const previous: LikeStatus = likeOverrides?.[id] ?? likes[id] ?? track.like_status;
      setLikes((prev) => ({ ...prev, [id]: status }));
      onLikeChanged?.(id, status);
      api.setLikeStatus(id, status).catch((err: unknown) => {
        setLikes((prev) => (prev[id] === status ? { ...prev, [id]: previous } : prev));
        onLikeChanged?.(id, previous);
        onNotify(String(err));
      });
    },
    [likeOverrides, likes, onLikeChanged, onNotify]
  );

  const openContextMenu = useCallback(
    (e: React.MouseEvent, track: Track) => onOpenContextMenu(e, track, playlistId),
    [onOpenContextMenu, playlistId]
  );

  const renderSortIcon = (field: SortField) => {
    if (!sort || sort.field !== field) return null;
    if (field === "default" && sort.dir === "asc") return null;
    return sort.dir === "asc" ? (
      <ArrowUp className="w-3 h-3 text-accent shrink-0" />
    ) : (
      <ArrowDown className="w-3 h-3 text-accent shrink-0" />
    );
  };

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
        {onToggleColumnSort ? (
          <button
            onClick={() => onToggleColumnSort("default")}
            title="Sort by playlist order"
            className="flex items-center justify-center gap-0.5 hover:text-white transition-colors"
          >
            <span>#</span>
            {renderSortIcon("default")}
          </button>
        ) : (
          <span className="text-center">#</span>
        )}
        {onToggleColumnSort ? (
          <button
            onClick={() => onToggleColumnSort("title")}
            className="flex items-center gap-1 text-left hover:text-white transition-colors"
          >
            <span>Title</span>
            {renderSortIcon("title")}
          </button>
        ) : (
          <span>Title</span>
        )}
        {onToggleColumnSort ? (
          <button
            onClick={() => onToggleColumnSort("album")}
            className="hidden xl:flex items-center gap-1 text-left hover:text-white transition-colors"
          >
            <span>Album</span>
            {renderSortIcon("album")}
          </button>
        ) : (
          <span className="hidden xl:block">Album</span>
        )}
        <span />
        {onToggleColumnSort ? (
          <button
            onClick={() => onToggleColumnSort("duration")}
            title="Sort by duration"
            aria-label="Sort by duration"
            className="flex items-center justify-end gap-1 hover:text-white transition-colors"
          >
            {renderSortIcon("duration")}
            <Clock className="w-3.5 h-3.5" />
          </button>
        ) : (
          <span className="flex justify-end" title="Duration">
            <Clock className="w-3.5 h-3.5" />
          </span>
        )}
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
            likeStatus={likeOverrides?.[track.video_id] ?? likes[track.video_id] ?? track.like_status}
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

function RemoveDuplicatesModal({
  detail,
  onLoadAllTracks,
  onRemoved,
  onNotify,
  onClose,
}: {
  detail: PlaylistDetail;
  onLoadAllTracks: () => Promise<Track[]>;
  onRemoved: (removedSetVideoIds: Set<string>) => void;
  onNotify: (msg: string) => void;
  onClose: () => void;
}) {
  const [scanning, setScanning] = useState(Boolean(detail.continuation));
  const [scanError, setScanError] = useState<string | null>(null);
  const [scannedTracks, setScannedTracks] = useState<Track[]>(detail.tracks);
  const [keep, setKeep] = useState<"first" | "last">("first");
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [removing, setRemoving] = useState(false);

  const loadAllRef = useRef(onLoadAllTracks);
  loadAllRef.current = onLoadAllTracks;

  // Automatically load all remaining playlist pages first so duplicates past track 100 aren't missed
  useEffect(() => {
    if (!detail.continuation) {
      setScannedTracks(detail.tracks);
      setScanning(false);
      return;
    }
    let cancelled = false;
    setScanning(true);
    setScanError(null);
    loadAllRef
      .current()
      .then((all) => {
        if (!cancelled) {
          setScannedTracks(all);
          setScanning(false);
        }
      })
      .catch((err: unknown) => {
        if (!cancelled) {
          setScanError(`Couldn't load the full playlist: ${String(err)}`);
          setScanning(false);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [detail.id]);

  const candidates = useMemo(() => findDuplicates(scannedTracks, keep), [scannedTracks, keep]);
  const exact = useMemo(() => candidates.filter((c) => c.kind === "exact"), [candidates]);
  const similar = useMemo(() => candidates.filter((c) => c.kind === "similar"), [candidates]);

  // Pre-select exact duplicates only; leave same-title/different-video matches unchecked for safety
  useEffect(() => {
    setSelected(new Set(exact.map((c) => c.track.set_video_id!).filter(Boolean)));
  }, [exact]);

  const toggleItem = (svid: string) => {
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(svid)) next.delete(svid);
      else next.add(svid);
      return next;
    });
  };

  const handleRemove = async () => {
    const items = candidates
      .filter((c) => c.track.set_video_id && selected.has(c.track.set_video_id))
      .map((c) => ({
        video_id: c.track.video_id,
        set_video_id: c.track.set_video_id!,
      }));
    if (items.length === 0) return;

    setRemoving(true);
    try {
      const removed = await api.removeManyFromPlaylist(detail.id, items);
      onRemoved(new Set(items.map((i) => i.set_video_id)));
      onNotify(`Removed ${removed} duplicate${removed === 1 ? "" : "s"} from "${detail.title}"`);
      onClose();
    } catch (err) {
      onNotify(`Couldn't remove duplicates: ${String(err)}`);
      setRemoving(false);
    }
  };

  const renderRow = (c: DuplicateCandidate) => {
    const svid = c.track.set_video_id!;
    const checked = selected.has(svid);
    return (
      <label
        key={svid}
        className="flex items-center gap-3 px-3 py-2 rounded-lg hover:bg-white/[0.04] cursor-pointer"
      >
        <input
          type="checkbox"
          checked={checked}
          onChange={() => toggleItem(svid)}
          className="accent-[var(--accent)] w-3.5 h-3.5 rounded shrink-0"
        />
        <Artwork src={thumb(c.track.thumbnail_url, 96)} className="w-8 h-8 rounded shrink-0" />
        <div className="min-w-0 flex-1">
          <div className="text-xs font-medium text-zinc-100 truncate">{c.track.title}</div>
          <div className="text-[0.72rem] text-zinc-400 truncate">
            {formatArtists(c.track)} · #{c.position} (keeping #{c.keptPosition})
          </div>
        </div>
      </label>
    );
  };

  return (
    <Modal title="Remove duplicates" className="max-w-lg" onClose={onClose}>
      {scanning ? (
        <div className="py-8 flex flex-col items-center gap-3 text-center">
          <Loader2 className="w-5 h-5 text-accent animate-spin" />
          <p className="text-xs text-zinc-300">
            Loading all tracks in &ldquo;{detail.title}&rdquo; so no duplicates are missed...
          </p>
        </div>
      ) : scanError ? (
        <div className="space-y-4">
          <p className="text-xs text-rose-400 leading-relaxed">{scanError}</p>
          <div className="flex justify-end">
            <button onClick={onClose} className={btnSecondary}>
              Close
            </button>
          </div>
        </div>
      ) : candidates.length === 0 ? (
        <div className="py-6 flex flex-col items-center gap-2.5 text-center">
          <CheckCircle2 className="w-6 h-6 text-emerald-400" />
          <p className="text-sm font-medium text-white">No duplicates found</p>
          <p className="text-xs text-zinc-400">
            Scanned all {scannedTracks.length} track{scannedTracks.length === 1 ? "" : "s"} in &ldquo;{detail.title}&rdquo;.
          </p>
          <div className="pt-3">
            <button onClick={onClose} className={btnPrimary}>
              Done
            </button>
          </div>
        </div>
      ) : (
        <div className="space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-zinc-400">
            <span>
              Scanned {scannedTracks.length} tracks · {exact.length} exact
              {similar.length > 0 ? `, ${similar.length} possible` : ""}
            </span>
            <div className="flex items-center gap-1.5">
              <span>Keep:</span>
              <select
                value={keep}
                onChange={(e) => setKeep(e.target.value as "first" | "last")}
                aria-label="Which copy to keep"
                className="h-7 px-2 rounded-md bg-surface-0 border border-white/[0.08] text-xs text-zinc-200 focus:outline-none focus:border-accent"
              >
                <option value="first" className="bg-surface-2">
                  First copy
                </option>
                <option value="last" className="bg-surface-2">
                  Last copy
                </option>
              </select>
            </div>
          </div>

          <div className="max-h-72 overflow-y-auto space-y-3 pr-1">
            {exact.length > 0 && (
              <div className="space-y-1">
                <div className="px-1 text-[0.72rem] font-medium text-zinc-400">
                  Exact duplicates ({exact.length})
                </div>
                <div className="rounded-lg bg-surface-0/60 border border-white/[0.06] divide-y divide-white/[0.04]">
                  {exact.map(renderRow)}
                </div>
              </div>
            )}

            {similar.length > 0 && (
              <div className="space-y-1">
                <div className="px-1 text-[0.72rem] font-medium text-zinc-400">
                  Same title &amp; artist, different version ({similar.length}) — unchecked by default
                </div>
                <div className="rounded-lg bg-surface-0/60 border border-white/[0.06] divide-y divide-white/[0.04]">
                  {similar.map(renderRow)}
                </div>
              </div>
            )}
          </div>

          <div className="flex items-center justify-between gap-2 pt-1">
            <div className="flex items-center gap-2">
              <button
                type="button"
                onClick={() =>
                  setSelected(new Set(candidates.map((c) => c.track.set_video_id!).filter(Boolean)))
                }
                className="text-xs text-zinc-400 hover:text-white transition-colors"
              >
                Select all
              </button>
              <span className="text-zinc-600">·</span>
              <button
                type="button"
                onClick={() => setSelected(new Set())}
                className="text-xs text-zinc-400 hover:text-white transition-colors"
              >
                Clear
              </button>
            </div>
            <div className="flex items-center gap-2">
              <button onClick={onClose} disabled={removing} className={btnSecondary}>
                Cancel
              </button>
              <button
                onClick={handleRemove}
                disabled={removing || selected.size === 0}
                className={`${btnPrimary} !bg-rose-600`}
              >
                {removing && <Loader2 className="w-3.5 h-3.5 animate-spin" />}
                Remove {selected.size} duplicate{selected.size === 1 ? "" : "s"}
              </button>
            </div>
          </div>
        </div>
      )}
    </Modal>
  );
}

export function PlaylistView({
  browseId,
  refreshSeq = 0,
  currentVideoId,
  isPlaying,
  likeOverrides,
  onLikeChanged,
  removedTrackEvent,
  onNavigate,
  onPlayTrack,
  onOpenContextMenu,
  onNotify,
  onPlaylistsChanged,
  onOpenSync,
  onTitleResolved,
}: {
  browseId: string;
  refreshSeq?: number;
  currentVideoId: string | null;
  isPlaying: boolean;
  likeOverrides?: Record<string, LikeStatus>;
  onLikeChanged?: (videoId: string, status: LikeStatus) => void;
  removedTrackEvent?: { playlistId: string; setVideoId: string; seq: number } | null;
  onNavigate: (r: Route) => void;
  onPlayTrack: (track: Track, context?: Track[], startIndex?: number, shuffle?: boolean) => void;
  onOpenContextMenu: (e: React.MouseEvent, track: Track, playlistId?: string) => void;
  onNotify: (msg: string) => void;
  onPlaylistsChanged: () => void;
  onOpenSync?: (playlistId: string, sourceUrl?: string | null, autoStart?: boolean) => void;
  onTitleResolved?: (title: string) => void;
}) {
  const { data: detail, error, loading, reload, setData } = useLoader(
    (force) => api.getPlaylist(browseId, force),
    [browseId, refreshSeq]
  );
  const [filter, setFilter] = useState("");
  const [sort, setSort] = useState<PlaylistSort>(() => loadSavedSort(browseId));
  const [loadingMore, setLoadingMore] = useState(false);
  const [loadingAll, setLoadingAll] = useState(false);
  const [showDedupe, setShowDedupe] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [syncLink, setSyncLink] = useState<PlaylistSyncLink | null>(null);

  useEffect(() => {
    setSyncLink(null);
    api
      .getPlaylistSyncLink(browseId)
      .then(setSyncLink)
      .catch(() => setSyncLink(null));
  }, [browseId, refreshSeq]);

  useEffect(() => {
    setFilter("");
    setSort(loadSavedSort(browseId));
    setShowDedupe(false);
    setConfirmDelete(false);
  }, [browseId]);

  const updateSort = useCallback(
    (next: PlaylistSort) => {
      setSort(next);
      saveSort(browseId, next);
    },
    [browseId]
  );

  const toggleColumnSort = useCallback(
    (field: SortField) => {
      setSort((prev) => {
        const next: PlaylistSort =
          prev.field === field
            ? { field, dir: prev.dir === "asc" ? "desc" : "asc" }
            : { field, dir: "asc" };
        saveSort(browseId, next);
        return next;
      });
    },
    [browseId]
  );

  const sortedTracks = useMemo(
    () => (detail ? sortTracks(detail.tracks, sort) : []),
    [detail, sort]
  );

  const loadedExactDupes = useMemo(() => {
    if (!detail?.is_editable) return 0;
    const seen = new Set<string>();
    let count = 0;
    for (const t of detail.tracks) {
      if (seen.has(t.video_id)) {
        if (t.set_video_id) count += 1;
      } else {
        seen.add(t.video_id);
      }
    }
    return count;
  }, [detail]);

  useEffect(() => {
    if (detail?.title) {
      onTitleResolved?.(detail.title);
    }
  }, [detail?.title, onTitleResolved]);

  useEffect(() => {
    if (!removedTrackEvent) return;
    setData((prev) =>
      prev.id === removedTrackEvent.playlistId
        ? {
            ...prev,
            tracks: prev.tracks.filter(
              (t) => t.set_video_id !== removedTrackEvent.setVideoId
            ),
          }
        : prev
    );
  }, [removedTrackEvent]);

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

  const loadAllTracks = async (): Promise<Track[]> => {
    let all = [...detail.tracks];
    let token = detail.continuation;
    let pages = 0;
    setLoadingAll(true);
    try {
      while (token && pages < 50) {
        pages += 1;
        const [more, next] = await api.getPlaylistContinuation(token, detail.id);
        all = [...all, ...more];
        token = next && next !== token ? next : null;
      }
      const finalTracks = all;
      const finalCont = token;
      setData((prev) =>
        prev.id === detail.id ? { ...prev, tracks: finalTracks, continuation: finalCont } : prev
      );
      return finalTracks;
    } finally {
      setLoadingAll(false);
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
              onClick={() => {
                if (
                  sort.field === "default" &&
                  sort.dir === "asc" &&
                  !filter.trim() &&
                  continuation
                ) {
                  api
                    .sendCommand({
                      type: "play_playlist",
                      playlist_id: detail.browse_id,
                      shuffle: false,
                    })
                    .catch((err: unknown) => onNotify(String(err)));
                } else {
                  onPlayTrack(sortedTracks[0], sortedTracks, 0, false);
                }
              }}
              disabled={sortedTracks.length === 0}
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
            {detail.is_editable && onOpenSync && (
              <button
                onClick={() =>
                  onOpenSync(detail.id, syncLink?.source_url ?? null, Boolean(syncLink))
                }
                title={
                  syncLink
                    ? `One-way sync from ${syncLink.source_url}`
                    : "Import or sync tracks from Apple Music or Spotify into this playlist"
                }
                className={btnSecondary}
              >
                <RefreshCw className="w-3.5 h-3.5" />
                {syncLink
                  ? `Sync from ${syncLink.source_kind === "apple_music" ? "Apple Music" : "Spotify"}`
                  : "Sync tracks"}
              </button>
            )}
            {detail.is_editable && syncLink && (
              <select
                aria-label="Playlist sync schedule"
                value={syncLink.auto_sync ? `auto:${syncLink.sync_interval_mins}` : "manual"}
                onChange={(e) => {
                  const val = e.target.value;
                  if (val === "unlink") {
                    api
                      .removePlaylistSyncLink(detail.id)
                      .then(() => {
                        setSyncLink(null);
                        onNotify("Sync source unlinked");
                      })
                      .catch((err) => onNotify(String(err)));
                    return;
                  }
                  const auto = val.startsWith("auto:");
                  const mins = auto ? Number(val.slice(5)) || 60 : syncLink.sync_interval_mins;
                  api
                    .updatePlaylistSyncSettings(detail.id, auto, mins)
                    .then((updated) => {
                      if (updated) setSyncLink(updated);
                      onNotify(
                        auto
                          ? `Auto-sync enabled (every ${mins >= 60 ? `${mins / 60}h` : `${mins}m`}, one-way)`
                          : "Switched to manual sync only"
                      );
                    })
                    .catch((err) => onNotify(String(err)));
                }}
                className={`${inputClass} !w-auto h-8 px-2.5 text-xs cursor-pointer ${
                  syncLink.auto_sync ? "!border-accent/50 !text-zinc-100" : "!text-zinc-300"
                }`}
              >
                <option value="manual" className="bg-surface-2">Manual sync only</option>
                <option value="auto:30" className="bg-surface-2">Auto-sync · 30m</option>
                <option value="auto:60" className="bg-surface-2">Auto-sync · 1h</option>
                <option value="auto:180" className="bg-surface-2">Auto-sync · 3h</option>
                <option value="auto:360" className="bg-surface-2">Auto-sync · 6h</option>
                <option value="unlink" className="bg-surface-2">Unlink source...</option>
              </select>
            )}
            {detail.is_editable && tracks.length > 1 && (
              <button onClick={() => setShowDedupe(true)} className={btnSecondary}>
                <CopyMinus className="w-3.5 h-3.5" />
                Remove duplicates
                {loadedExactDupes > 0 && (
                  <span className="ml-0.5 px-1.5 py-0.2 rounded-full bg-accent/20 text-accent text-[0.68rem] font-semibold tabular-nums">
                    {loadedExactDupes}
                  </span>
                )}
              </button>
            )}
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
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="relative w-full max-w-xs">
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

            <div className="flex flex-wrap items-center gap-2">
              {continuation && !(sort.field === "default" && sort.dir === "asc") && (
                <button
                  onClick={() => {
                    loadAllTracks().catch((err: unknown) =>
                      onNotify(`Couldn't load all tracks: ${String(err)}`)
                    );
                  }}
                  disabled={loadingAll}
                  className="text-xs text-zinc-400 hover:text-white transition-colors inline-flex items-center gap-1.5 px-2 py-1 rounded-md hover:bg-white/[0.06]"
                >
                  {loadingAll && <Loader2 className="w-3 h-3 animate-spin" />}
                  {loadingAll ? "Loading all tracks..." : `Sorting ${tracks.length} loaded · Load all`}
                </button>
              )}
              <div className="relative inline-flex items-center">
                <ArrowUpDown className="w-3.5 h-3.5 text-zinc-400 absolute left-2.5 pointer-events-none" />
                <select
                  value={`${sort.field}:${sort.dir}` as SortKey}
                  onChange={(e) => {
                    const [field, dir] = e.target.value.split(":") as [SortField, SortDir];
                    updateSort({ field, dir });
                  }}
                  aria-label="Sort playlist tracks"
                  className={`${inputClass} pl-8 pr-7 w-auto min-w-[10.5rem] cursor-pointer`}
                >
                  {SORT_OPTIONS.map((opt) => (
                    <option key={opt.value} value={opt.value} className="bg-surface-2">
                      {opt.label}
                    </option>
                  ))}
                </select>
              </div>
            </div>
          </div>

          <TrackTable
            key={browseId}
            tracks={sortedTracks}
            filter={filter}
            playlistId={detail.is_editable ? detail.id : undefined}
            sort={sort}
            onToggleColumnSort={toggleColumnSort}
            reorderable={detail.is_editable && sort.field === "default" && sort.dir === "asc"}
            onReorder={handleReorder}
            currentVideoId={currentVideoId}
            isPlaying={isPlaying}
            likeOverrides={likeOverrides}
            onLikeChanged={onLikeChanged}
            onNavigate={onNavigate}
            onPlayTrack={onPlayTrack}
            onOpenContextMenu={onOpenContextMenu}
            onNotify={onNotify}
          />

          {continuation && (
            <div className="flex justify-center gap-2 pt-2">
              <button onClick={loadMore} disabled={loadingMore || loadingAll} className={btnSecondary}>
                {loadingMore && <Loader2 className="w-3.5 h-3.5 animate-spin" />}
                {loadingMore ? "Loading..." : "Load more tracks"}
              </button>
              <button
                onClick={() => {
                  loadAllTracks().catch((err: unknown) =>
                    onNotify(`Couldn't load all tracks: ${String(err)}`)
                  );
                }}
                disabled={loadingMore || loadingAll}
                className={btnSecondary}
              >
                {loadingAll && <Loader2 className="w-3.5 h-3.5 animate-spin" />}
                {loadingAll ? "Loading all..." : "Load all"}
              </button>
            </div>
          )}
        </div>
      )}

      {showDedupe && (
        <RemoveDuplicatesModal
          detail={detail}
          onLoadAllTracks={loadAllTracks}
          onRemoved={(removedSetIds) => {
            setData((prev) => {
              if (prev.id !== detail.id) return prev;
              const remaining = prev.tracks.filter(
                (t) => !t.set_video_id || !removedSetIds.has(t.set_video_id)
              );
              return {
                ...prev,
                tracks: remaining,
                track_count_text: prev.continuation
                  ? prev.track_count_text
                  : `${remaining.length} song${remaining.length === 1 ? "" : "s"}`,
              };
            });
            onPlaylistsChanged();
          }}
          onNotify={onNotify}
          onClose={() => setShowDedupe(false)}
        />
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
