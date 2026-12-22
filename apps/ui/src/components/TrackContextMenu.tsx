import { useEffect, useLayoutEffect, useRef, useState } from "react";
import {
  Play,
  ListStart,
  ListPlus,
  Radio,
  Heart,
  FolderPlus,
  Trash2,
  User,
  Disc,
  Copy,
  ChevronRight,
} from "lucide-react";
import type { LikeStatus, PlaylistSummary, Route, Track } from "../types";

interface TrackContextMenuProps {
  x: number;
  y: number;
  track: Track;
  likeStatus?: LikeStatus;
  playlistId?: string;
  playlists: PlaylistSummary[];
  onClose: () => void;
  onPlayNow: (track: Track) => void;
  onPlayNext: (track: Track) => void;
  onAddToQueue: (track: Track) => void;
  onStartRadio: (track: Track) => void;
  onToggleLike: (track: Track) => void;
  onAddToPlaylist: (playlistId: string, videoId: string) => void;
  onRemoveFromPlaylist?: (playlistId: string, videoId: string, setVideoId: string) => void;
  onNavigate: (r: Route) => void;
  onCopyLink: (videoId: string) => void;
}

export function TrackContextMenu({
  x,
  y,
  track,
  likeStatus,
  playlistId,
  playlists,
  onClose,
  onPlayNow,
  onPlayNext,
  onAddToQueue,
  onStartRadio,
  onToggleLike,
  onAddToPlaylist,
  onRemoveFromPlaylist,
  onNavigate,
  onCopyLink,
}: TrackContextMenuProps) {
  const menuRef = useRef<HTMLDivElement>(null);
  const [showPlaylists, setShowPlaylists] = useState(false);
  const [pos, setPos] = useState({ left: x, top: y, flipLeft: false });

  // Measure actual rendered menu dimensions so 18px root scaling never clips items or submenu
  useLayoutEffect(() => {
    const el = menuRef.current;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    const pad = 8;
    const maxLeft = Math.max(pad, window.innerWidth - rect.width - pad);
    const maxTop = Math.max(pad, window.innerHeight - rect.height - pad);
    const left = Math.min(Math.max(pad, x), maxLeft);
    const top = Math.min(Math.max(pad, y), maxTop);
    const submenuWidth = 240;
    const flipLeft = left + rect.width + submenuWidth > window.innerWidth - pad;
    setPos({ left, top, flipLeft });
  }, [x, y]);

  useEffect(() => {
    const firstBtn = menuRef.current?.querySelector<HTMLButtonElement>('[role="menuitem"]');
    firstBtn?.focus();

    const close = () => onClose();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        onClose();
      }
    };
    window.addEventListener("click", close);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("click", close);
      window.removeEventListener("keydown", onKey);
    };
  }, [onClose]);

  const editablePlaylists = playlists.filter((p) => p.is_editable);
  const effectiveLike = likeStatus ?? track.like_status;
  const isLiked = effectiveLike === "liked";

  const itemCls =
    "w-full flex items-center gap-2.5 px-3 py-1.5 text-xs text-zinc-200 hover:bg-white/[0.08] focus-visible:bg-white/[0.08] rounded-md transition-colors text-left";

  return (
    <div
      ref={menuRef}
      role="menu"
      aria-label={`Actions for ${track.title}`}
      style={{ left: pos.left, top: pos.top }}
      onClick={(e) => e.stopPropagation()}
      className="fixed z-50 w-56 p-1.5 rounded-xl bg-surface-2 border border-white/[0.1] shadow-2xl space-y-0.5"
    >
      <div className="px-2.5 py-1.5 border-b border-white/[0.06] mb-1">
        <div className="text-xs font-semibold text-white truncate">
          {track.title}
        </div>
        <div className="text-xs text-zinc-400 truncate">
          {track.artists.map((a) => a.name).join(", ") || "Track"}
        </div>
      </div>

      <button
        role="menuitem"
        onClick={() => {
          onPlayNow(track);
          onClose();
        }}
        className={itemCls}
      >
        <Play className="w-3.5 h-3.5 text-zinc-400" />
        <span>Play now</span>
      </button>
      <button
        role="menuitem"
        onClick={() => {
          onPlayNext(track);
          onClose();
        }}
        className={itemCls}
      >
        <ListStart className="w-3.5 h-3.5 text-zinc-400" />
        <span>Play next</span>
      </button>
      <button
        role="menuitem"
        onClick={() => {
          onAddToQueue(track);
          onClose();
        }}
        className={itemCls}
      >
        <ListPlus className="w-3.5 h-3.5 text-zinc-400" />
        <span>Add to queue</span>
      </button>
      <button
        role="menuitem"
        onClick={() => {
          onStartRadio(track);
          onClose();
        }}
        className={itemCls}
      >
        <Radio className="w-3.5 h-3.5 text-zinc-400" />
        <span>Start song radio</span>
      </button>

      <div className="my-1 border-t border-white/[0.06]" />

      <button
        role="menuitem"
        onClick={() => {
          onToggleLike(track);
          onClose();
        }}
        className={itemCls}
      >
        <Heart
          className={`w-3.5 h-3.5 ${isLiked ? "text-rose-400" : "text-zinc-400"}`}
          fill={isLiked ? "currentColor" : "none"}
        />
        <span>{isLiked ? "Remove from Liked" : "Like song"}</span>
      </button>

      {editablePlaylists.length > 0 && (
        <div
          className="relative"
          onMouseEnter={() => setShowPlaylists(true)}
          onMouseLeave={() => setShowPlaylists(false)}
        >
          <button
            role="menuitem"
            aria-haspopup="menu"
            aria-expanded={showPlaylists}
            onClick={() => setShowPlaylists(true)}
            className={`${itemCls} justify-between`}
          >
            <span className="flex items-center gap-2.5">
              <FolderPlus className="w-3.5 h-3.5 text-zinc-400" />
              <span>Add to playlist</span>
            </span>
            <ChevronRight className="w-3.5 h-3.5 text-zinc-400" />
          </button>

          {showPlaylists && (
            // Padding bridge keeps pointer inside the hover wrapper while moving into the submenu
            <div
              className={`absolute top-0 ${
                pos.flipLeft ? "right-full pr-1" : "left-full pl-1"
              }`}
            >
              <div
                role="menu"
                aria-label="Playlists"
                className="w-52 max-h-64 overflow-y-auto p-1.5 rounded-xl bg-surface-2 border border-white/[0.1] shadow-2xl space-y-0.5"
              >
                {editablePlaylists.map((pl) => (
                  <button
                    key={pl.id}
                    role="menuitem"
                    onClick={() => {
                      onAddToPlaylist(pl.id, track.video_id);
                      onClose();
                    }}
                    className={itemCls}
                  >
                    <span className="truncate">{pl.title}</span>
                  </button>
                ))}
              </div>
            </div>
          )}
        </div>
      )}

      {playlistId && track.set_video_id && onRemoveFromPlaylist && (
        <button
          role="menuitem"
          onClick={() => {
            onRemoveFromPlaylist(playlistId, track.video_id, track.set_video_id!);
            onClose();
          }}
          className={`${itemCls} text-rose-400 hover:bg-rose-500/15`}
        >
          <Trash2 className="w-3.5 h-3.5" />
          <span>Remove from playlist</span>
        </button>
      )}

      <div className="my-1 border-t border-white/[0.06]" />

      {track.artists[0]?.browse_id && (
        <button
          role="menuitem"
          onClick={() => {
            onNavigate({ name: "artist", browseId: track.artists[0].browse_id! });
            onClose();
          }}
          className={itemCls}
        >
          <User className="w-3.5 h-3.5 text-zinc-400" />
          <span>Go to artist</span>
        </button>
      )}
      {track.album?.browse_id && (
        <button
          role="menuitem"
          onClick={() => {
            onNavigate({ name: "playlist", browseId: track.album!.browse_id! });
            onClose();
          }}
          className={itemCls}
        >
          <Disc className="w-3.5 h-3.5 text-zinc-400" />
          <span>Go to album</span>
        </button>
      )}
      <button
        role="menuitem"
        onClick={() => {
          onCopyLink(track.video_id);
          onClose();
        }}
        className={itemCls}
      >
        <Copy className="w-3.5 h-3.5 text-zinc-400" />
        <span>Copy YouTube Music link</span>
      </button>
    </div>
  );
}
