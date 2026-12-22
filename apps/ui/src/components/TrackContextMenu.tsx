import React, { useEffect, useState } from "react";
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
import type { PlaylistSummary, Route, Track } from "../types";

interface TrackContextMenuProps {
  x: number;
  y: number;
  track: Track;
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
  const [showPlaylists, setShowPlaylists] = useState(false);

  useEffect(() => {
    const close = () => onClose();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("click", close);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("click", close);
      window.removeEventListener("keydown", onKey);
    };
  }, [onClose]);

  const left = Math.min(x, window.innerWidth - 240);
  const top = Math.min(y, window.innerHeight - 360);
  const editablePlaylists = playlists.filter((p) => p.is_editable);

  const itemCls =
    "w-full flex items-center gap-2.5 px-3 py-1.5 text-xs text-zinc-200 hover:bg-white/[0.08] rounded-md transition-colors text-left";

  return (
    <div
      style={{ left, top }}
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
        onClick={() => {
          onToggleLike(track);
          onClose();
        }}
        className={itemCls}
      >
        <Heart
          className={`w-3.5 h-3.5 ${
            track.like_status === "liked" ? "text-rose-400" : "text-zinc-400"
          }`}
          fill={track.like_status === "liked" ? "currentColor" : "none"}
        />
        <span>
          {track.like_status === "liked" ? "Remove from Liked" : "Like song"}
        </span>
      </button>

      {editablePlaylists.length > 0 && (
        <div
          className="relative"
          onMouseEnter={() => setShowPlaylists(true)}
          onMouseLeave={() => setShowPlaylists(false)}
        >
          <button
            onClick={() => setShowPlaylists((v) => !v)}
            className={`${itemCls} justify-between`}
          >
            <span className="flex items-center gap-2.5">
              <FolderPlus className="w-3.5 h-3.5 text-zinc-400" />
              <span>Add to playlist</span>
            </span>
            <ChevronRight className="w-3.5 h-3.5 text-zinc-500" />
          </button>

          {showPlaylists && (
            <div className="absolute left-full top-0 ml-1 w-52 max-h-64 overflow-y-auto p-1.5 rounded-xl bg-surface-2 border border-white/[0.1] shadow-2xl space-y-0.5">
              {editablePlaylists.map((pl) => (
                <button
                  key={pl.id}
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
          )}
        </div>
      )}

      {playlistId && track.set_video_id && onRemoveFromPlaylist && (
        <button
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
