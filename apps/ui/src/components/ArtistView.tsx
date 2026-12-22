import React, { useEffect, useState } from "react";
import { Check, Loader2, Music, Radio, Shuffle, User, UserPlus } from "lucide-react";
import { api } from "../api";
import type { AccountInfo, Route, Track } from "../types";
import {
  Artwork,
  EmptyState,
  ErrorState,
  Shelf,
  ShelfSkeleton,
  TrackRow,
  btnPrimary,
  btnSecondary,
  thumb,
  useLoader,
} from "./HomeView";

const TOP_SONGS_PREVIEW = 5;

/** Artist headers are wide photos; requests that crop instead of the square thumbnail. */
function bannerUrl(url: string | null): string | null {
  return url?.replace(/=w\d+-h\d+.*$/, "=w1440-h600-p-l90-rj") ?? null;
}

export function ArtistView({
  browseId,
  account,
  currentVideoId,
  isPlaying,
  onNavigate,
  onPlayTrack,
  onStartRadio,
  onOpenContextMenu,
  onNotify,
  onTitleResolved,
}: {
  browseId: string;
  account: AccountInfo;
  currentVideoId: string | null;
  isPlaying: boolean;
  onNavigate: (r: Route) => void;
  onPlayTrack: (track: Track, context?: Track[], startIndex?: number) => void;
  onStartRadio: (track: Track) => void;
  onOpenContextMenu: (e: React.MouseEvent, track: Track) => void;
  onNotify: (msg: string) => void;
  onTitleResolved?: (title: string) => void;
}) {
  const { data: artist, error, reload, setData } = useLoader(() => api.getArtist(browseId), [browseId]);
  const [showBio, setShowBio] = useState(false);
  const [showAllSongs, setShowAllSongs] = useState(false);
  const [subscribing, setSubscribing] = useState(false);

  useEffect(() => {
    setShowBio(false);
    setShowAllSongs(false);
  }, [browseId]);

  useEffect(() => {
    if (artist?.name) {
      onTitleResolved?.(artist.name);
    }
  }, [artist?.name, onTitleResolved]);

  if (!artist) {
    return (
      <div className="p-6">
        {error ? (
          <ErrorState message={error} onRetry={reload} />
        ) : (
          <div className="space-y-8">
            <div className="h-56 rounded-2xl bg-surface-2 animate-pulse" />
            <ShelfSkeleton shelves={2} />
          </div>
        )}
      </div>
    );
  }

  const { top_songs: topSongs, channel_id: channelId, subscribed } = artist;
  const playback = { currentVideoId, isPlaying, onNavigate, onPlayTrack, onOpenContextMenu };

  // Artist mixes can't be browsed as playlists, so seed Up Next via explicit StartRadio
  const playMix = (playlistId: string | null, seed: Track) =>
    onStartRadio({ ...seed, playlist_id: playlistId });
  const randomSong = () => topSongs[Math.floor(Math.random() * topSongs.length)];

  const toggleSubscription = async () => {
    if (!account.signed_in) {
      onNotify("Sign in with your Google account to subscribe to artists");
      return;
    }
    if (!channelId) return;
    const next = !subscribed;
    setSubscribing(true);
    try {
      await api.setArtistSubscription(channelId, next);
      setData((prev) => (prev.channel_id === channelId ? { ...prev, subscribed: next } : prev));
      onNotify(next ? `Subscribed to ${artist.name}` : `Unsubscribed from ${artist.name}`);
    } catch (err) {
      onNotify(String(err));
    } finally {
      setSubscribing(false);
    }
  };

  return (
    <div className="p-6 space-y-8">
      <header className="space-y-4">
        <div className="relative h-60 rounded-2xl overflow-hidden bg-surface-2">
          <Artwork
            key={browseId}
            src={bannerUrl(artist.thumbnail_url)}
            icon={User}
            className="absolute inset-0 w-full h-full object-[center_25%]"
          />
          <div className="absolute inset-0 bg-black/50" />
          <div className="absolute inset-x-0 bottom-0 p-5 flex items-end gap-4">
            <Artwork
              src={thumb(artist.thumbnail_url, 256)}
              icon={User}
              className="w-20 h-20 rounded-full shrink-0 border border-white/[0.15]"
            />
            <div className="min-w-0">
              <h1 className="text-3xl font-semibold text-white truncate">{artist.name}</h1>
              {artist.subscribers && (
                <p className="mt-1 text-xs text-zinc-200">
                  {artist.subscribers}
                  {!/subscriber/i.test(artist.subscribers) && " subscribers"}
                </p>
              )}
            </div>
          </div>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <button
            onClick={() => playMix(artist.shuffle_playlist_id, randomSong())}
            disabled={topSongs.length === 0}
            className={btnPrimary}
          >
            <Shuffle className="w-3.5 h-3.5" />
            Shuffle
          </button>
          <button
            onClick={() => playMix(artist.radio_playlist_id, topSongs[0])}
            disabled={topSongs.length === 0}
            className={btnSecondary}
          >
            <Radio className="w-3.5 h-3.5" />
            Radio
          </button>
          <button
            onClick={toggleSubscription}
            disabled={subscribing || !channelId}
            aria-pressed={subscribed}
            className={btnSecondary}
          >
            {subscribing ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
            ) : subscribed ? (
              <Check className="w-3.5 h-3.5 text-accent" />
            ) : (
              <UserPlus className="w-3.5 h-3.5" />
            )}
            {subscribed ? "Subscribed" : "Subscribe"}
          </button>
        </div>

        {artist.description && (
          <div className="max-w-3xl">
            <p
              className={`text-xs text-zinc-400 leading-relaxed whitespace-pre-line ${
                showBio ? "" : "line-clamp-2"
              }`}
            >
              {artist.description}
            </p>
            {artist.description.length > 160 && (
              <button
                onClick={() => setShowBio((v) => !v)}
                aria-expanded={showBio}
                className="mt-1 text-xs font-medium text-zinc-200 hover:text-white hover:underline"
              >
                {showBio ? "Show less" : "Read more"}
              </button>
            )}
          </div>
        )}
      </header>

      {topSongs.length > 0 && (
        <section className="space-y-3">
          <div className="flex items-center justify-between">
            <h2 className="text-base font-semibold text-white">Top songs</h2>
            {topSongs.length > TOP_SONGS_PREVIEW && (
              <button
                onClick={() => setShowAllSongs((v) => !v)}
                aria-expanded={showAllSongs}
                className="px-2 py-1 rounded-md text-xs font-medium text-zinc-400 hover:text-white hover:bg-white/[0.06]"
              >
                {showAllSongs ? "Show less" : "Show more"}
              </button>
            )}
          </div>
          <div className="space-y-0.5">
            {(showAllSongs ? topSongs : topSongs.slice(0, TOP_SONGS_PREVIEW)).map((track, i) => (
              <TrackRow
                key={`${track.video_id}-${i}`}
                track={track}
                showDuration
                isCurrent={track.video_id === currentVideoId}
                isPlaying={isPlaying}
                onPlay={() => onPlayTrack(track, topSongs, i)}
                onNavigate={onNavigate}
                onOpenContextMenu={onOpenContextMenu}
              />
            ))}
          </div>
        </section>
      )}

      {artist.shelves.map((shelf, i) => (
        <Shelf key={`${shelf.title}-${i}`} shelf={shelf} {...playback} />
      ))}

      {topSongs.length === 0 && artist.shelves.length === 0 && (
        <EmptyState icon={Music} title="No music from this artist yet" />
      )}
    </div>
  );
}
