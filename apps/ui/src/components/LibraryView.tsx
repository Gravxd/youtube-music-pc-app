import React, { useState } from "react";
import { Clock, Disc, Download, Heart, ListMusic, Loader2, LogIn, Play, Plus, Shuffle, User, type LucideIcon } from "lucide-react";
import { api } from "../api";
import type { AccountInfo, LikeStatus, PlaylistSummary, Route, ShelfItem, Track } from "../types";
import {
  EmptyState,
  ErrorState,
  GridSkeleton,
  ListSkeleton,
  MediaGrid,
  Modal,
  RefreshButton,
  btnPrimary,
  btnSecondary,
  inputClass,
  useLoader,
  type PlaybackProps,
} from "./HomeView";
import { TrackTable } from "./PlaylistView";

type LibraryTab = "playlists" | "liked" | "albums" | "artists" | "history";
type TabProps = PlaybackProps & {
  likeOverrides?: Record<string, LikeStatus>;
  onLikeChanged?: (videoId: string, status: LikeStatus) => void;
  onNotify: (msg: string) => void;
};

const TABS: { id: LibraryTab; label: string; icon: LucideIcon }[] = [
  { id: "playlists", label: "Playlists", icon: ListMusic },
  { id: "liked", label: "Liked Songs", icon: Heart },
  { id: "albums", label: "Albums", icon: Disc },
  { id: "artists", label: "Artists", icon: User },
  { id: "history", label: "History", icon: Clock },
];

const PRIVACY_OPTIONS = [
  { value: "PRIVATE", label: "Private" },
  { value: "UNLISTED", label: "Unlisted" },
  { value: "PUBLIC", label: "Public" },
];

export function CreatePlaylistModal({
  onClose,
  onCreated,
}: {
  onClose: () => void;
  onCreated: (title: string) => void;
}) {
  const [title, setTitle] = useState("");
  const [description, setDescription] = useState("");
  const [privacy, setPrivacy] = useState("PRIVATE");
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    const name = title.trim();
    if (!name || saving) return;
    setSaving(true);
    setError(null);
    try {
      await api.createPlaylist(name, description.trim(), privacy);
      onCreated(name);
    } catch (err) {
      setError(String(err));
      setSaving(false);
    }
  };

  return (
    <Modal title="New playlist" onClose={onClose}>
      <form onSubmit={submit} className="space-y-4">
        <label className="block space-y-1.5">
          <span className="text-xs font-medium text-zinc-300">Title</span>
          <input
            data-autofocus
            value={title}
            maxLength={150}
            onChange={(e) => setTitle(e.target.value)}
            className={inputClass}
          />
        </label>
        <label className="block space-y-1.5">
          <span className="text-xs font-medium text-zinc-300">Description (optional)</span>
          <textarea
            value={description}
            rows={3}
            onChange={(e) => setDescription(e.target.value)}
            className={`${inputClass} resize-none`}
          />
        </label>
        <label className="block space-y-1.5">
          <span className="text-xs font-medium text-zinc-300">Privacy</span>
          <select value={privacy} onChange={(e) => setPrivacy(e.target.value)} className={inputClass}>
            {PRIVACY_OPTIONS.map((option) => (
              <option key={option.value} value={option.value} className="bg-surface-2">
                {option.label}
              </option>
            ))}
          </select>
        </label>
        {error && (
          <p role="alert" className="text-xs text-rose-400">
            {error}
          </p>
        )}
        <div className="flex justify-end gap-2 pt-1">
          <button type="button" onClick={onClose} className={btnSecondary}>
            Cancel
          </button>
          <button type="submit" disabled={!title.trim() || saving} className={btnPrimary}>
            {saving && <Loader2 className="w-3.5 h-3.5 animate-spin" />}
            Create playlist
          </button>
        </div>
      </form>
    </Modal>
  );
}

function LikedTab(props: TabProps) {
  const { onPlayTrack, onNavigate, onNotify } = props;
  const { data, error, loading, reload } = useLoader((force) => api.getPlaylist("VLLM", force), []);

  if (!data) return error ? <ErrorState message={error} onRetry={reload} /> : <ListSkeleton />;
  if (data.tracks.length === 0) {
    return (
      <EmptyState icon={Heart} title="No liked songs yet" description="Like a song and it will appear here.">
        <RefreshButton loading={loading} onClick={reload} />
      </EmptyState>
    );
  }

  const { tracks } = data;
  const shuffle = () => {
    api
      .sendCommand({ type: "play_playlist", playlist_id: "VLLM", shuffle: true })
      .catch((err: unknown) => onNotify(String(err)));
  };

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center gap-2">
        <button onClick={() => onPlayTrack(tracks[0], tracks, 0, false)} className={btnPrimary}>
          <Play className="w-3.5 h-3.5" fill="currentColor" />
          Play all
        </button>
        <button onClick={shuffle} className={btnSecondary}>
          <Shuffle className="w-3.5 h-3.5" />
          Shuffle
        </button>
        <RefreshButton loading={loading} onClick={reload} />
        {data.track_count_text && <span className="ml-1 text-xs text-zinc-400">{data.track_count_text}</span>}
      </div>
      <TrackTable tracks={tracks} {...props} />
      {data.continuation && (
        <div className="flex justify-center">
          <button onClick={() => onNavigate({ name: "playlist", browseId: "VLLM" })} className={btnSecondary}>
            View all liked songs
          </button>
        </div>
      )}
    </div>
  );
}

function CollectionTab({
  load,
  icon,
  emptyTitle,
  emptyDescription,
  ...playback
}: PlaybackProps & {
  load: () => Promise<ShelfItem[]>;
  icon: LucideIcon;
  emptyTitle: string;
  emptyDescription: string;
}) {
  const { data, error, reload } = useLoader(load, []);

  if (!data) return error ? <ErrorState message={error} onRetry={reload} /> : <GridSkeleton />;
  if (data.length === 0) return <EmptyState icon={icon} title={emptyTitle} description={emptyDescription} />;
  return <MediaGrid items={data} {...playback} />;
}

function HistoryTab(props: TabProps) {
  const { data, error, reload } = useLoader(() => api.getHistory(), []);

  if (!data) return error ? <ErrorState message={error} onRetry={reload} /> : <ListSkeleton />;
  if (data.length === 0) {
    return <EmptyState icon={Clock} title="No history yet" description="Songs you play in YTM Desktop will be listed here." />;
  }
  return <TrackTable tracks={data} {...props} />;
}

export function LibraryView({
  initialTab,
  account,
  accountLoaded,
  playlists,
  playlistsLoaded,
  currentVideoId,
  isPlaying,
  likeOverrides,
  onLikeChanged,
  onRefreshPlaylists,
  onOpenImport,
  onNavigate,
  onPlayTrack,
  onOpenContextMenu,
  onSignIn,
  onNotify,
}: {
  initialTab?: "playlists" | "liked" | "albums" | "artists" | "history";
  account: AccountInfo;
  accountLoaded: boolean;
  playlists: PlaylistSummary[];
  playlistsLoaded: boolean;
  currentVideoId: string | null;
  isPlaying: boolean;
  likeOverrides?: Record<string, LikeStatus>;
  onLikeChanged?: (videoId: string, status: LikeStatus) => void;
  onRefreshPlaylists: () => void;
  onOpenImport?: () => void;
  onNavigate: (r: Route) => void;
  onPlayTrack: (track: Track, context?: Track[], startIndex?: number, shuffle?: boolean) => void;
  onOpenContextMenu: (e: React.MouseEvent, track: Track) => void;
  onSignIn: () => void;
  onNotify: (msg: string) => void;
}) {
  const [creating, setCreating] = useState(false);
  // The route owns the tab, so back/forward and the sidebar highlight stay in step
  const tab = initialTab ?? "playlists";
  const playback = { currentVideoId, isPlaying, onNavigate, onPlayTrack, onOpenContextMenu };

  const playlistItems = playlists.map(
    (pl): ShelfItem => ({
      id: pl.id,
      kind: "playlist",
      title: pl.title,
      subtitle: pl.track_count ?? pl.subtitle,
      thumbnail_url: pl.thumbnail_url,
      video_id: null,
      browse_id: pl.browse_id,
      playlist_id: pl.id,
      track: null,
    })
  );

  const renderTab = () => {
    if (!accountLoaded && tab !== "history") {
      return <GridSkeleton />;
    }
    if (!account.signed_in && tab !== "history") {
      return (
        <EmptyState
          icon={LogIn}
          title="Sign in to see your library"
          description="Connect your Google account to sync playlists, liked songs, albums and artists from YouTube Music."
        >
          <button onClick={onSignIn} className={btnPrimary}>
            <LogIn className="w-3.5 h-3.5" />
            Sign in with Google
          </button>
        </EmptyState>
      );
    }
    switch (tab) {
      case "playlists":
        return !playlistsLoaded && playlists.length === 0 ? (
          <GridSkeleton />
        ) : playlists.length === 0 ? (
          <EmptyState icon={ListMusic} title="No playlists yet" description="Create one to start collecting songs." />
        ) : (
          <MediaGrid items={playlistItems} {...playback} />
        );
      case "liked":
        return (
          <LikedTab
            {...playback}
            likeOverrides={likeOverrides}
            onLikeChanged={onLikeChanged}
            onNotify={onNotify}
          />
        );
      case "albums":
        return (
          <CollectionTab
            key="albums"
            load={api.getLibraryAlbums}
            icon={Disc}
            emptyTitle="No saved albums"
            emptyDescription="Albums you save on YouTube Music will appear here."
            {...playback}
          />
        );
      case "artists":
        return (
          <CollectionTab
            key="artists"
            load={api.getLibraryArtists}
            icon={User}
            emptyTitle="No artists yet"
            emptyDescription="Artists from your library will appear here."
            {...playback}
          />
        );
      case "history":
        return (
          <HistoryTab
            key={String(account.signed_in)}
            {...playback}
            likeOverrides={likeOverrides}
            onLikeChanged={onLikeChanged}
            onNotify={onNotify}
          />
        );
    }
  };

  return (
    <div className="p-6 space-y-6">
      <div className="flex items-center justify-between gap-3">
        <h1 className="text-xl font-semibold text-white">Library</h1>
        {tab === "playlists" && account.signed_in && (
          <div className="flex items-center gap-2">
            <RefreshButton loading={false} onClick={onRefreshPlaylists} />
            {onOpenImport && (
              <button onClick={onOpenImport} className={btnSecondary}>
                <Download className="w-3.5 h-3.5" />
                Import playlist
              </button>
            )}
            <button onClick={() => setCreating(true)} className={btnPrimary}>
              <Plus className="w-3.5 h-3.5" />
              New playlist
            </button>
          </div>
        )}
      </div>

      <div role="tablist" aria-label="Library" className="flex gap-1 border-b border-white/[0.06] overflow-x-auto">
        {TABS.map(({ id, label, icon: Icon }) => (
          <button
            key={id}
            role="tab"
            aria-selected={tab === id}
            onClick={() => tab !== id && onNavigate({ name: "library", tab: id })}
            className={`shrink-0 flex items-center gap-1.5 px-3 py-2.5 -outline-offset-2 text-xs font-medium border-b-2 transition-colors ${
              tab === id
                ? "border-accent text-white"
                : "border-transparent text-zinc-400 hover:text-zinc-100"
            }`}
          >
            <Icon className="w-3.5 h-3.5" />
            {label}
          </button>
        ))}
      </div>

      {renderTab()}

      {creating && (
        <CreatePlaylistModal
          onClose={() => setCreating(false)}
          onCreated={(title) => {
            setCreating(false);
            onNotify(`Created "${title}"`);
            onRefreshPlaylists();
          }}
        />
      )}
    </div>
  );
}
