import React, { useState } from "react";
import { ArrowLeft, Compass } from "lucide-react";
import { api } from "../api";
import type { MoodPill, Route, Track } from "../types";
import {
  EmptyState,
  ErrorState,
  RefreshButton,
  Shelf,
  ShelfSkeleton,
  btnSecondary,
  useLoader,
} from "./HomeView";

const MOODS_BROWSE_ID = "FEmusic_moods_and_genres";
const MOOD_CATEGORY_ID = "FEmusic_moods_and_genres_category";

function MoodGrid({ moods, onSelect }: { moods: MoodPill[]; onSelect: (mood: MoodPill) => void }) {
  return (
    <div className="grid grid-cols-[repeat(auto-fill,minmax(9.5rem,1fr))] gap-2">
      {moods.map((mood, i) => (
        <button
          key={`${mood.browse_id}-${mood.params ?? i}`}
          onClick={() => onSelect(mood)}
          style={{ borderLeftColor: mood.color ?? "var(--ytm-accent)" }}
          className="px-3 py-2.5 rounded-lg bg-surface-2 border border-white/[0.06] border-l-[3px] text-left text-xs font-medium text-zinc-200 truncate hover:bg-surface-3 hover:text-white transition-colors"
        >
          {mood.title}
        </button>
      ))}
    </div>
  );
}

export function ExploreView({
  currentVideoId,
  isPlaying,
  onNavigate,
  onPlayTrack,
  onOpenContextMenu,
}: {
  currentVideoId: string | null;
  isPlaying: boolean;
  onNavigate: (r: Route) => void;
  onPlayTrack: (track: Track, context?: Track[], startIndex?: number) => void;
  onOpenContextMenu: (e: React.MouseEvent, track: Track) => void;
}) {
  const [stack, setStack] = useState<MoodPill[]>([]);
  const current = stack.at(-1);
  const parent = stack.at(-2);

  const explore = useLoader(async (force) => {
    // The Explore feed only links to the genre index, so load the full genre list alongside it
    const [feed, index] = await Promise.all([
      api.getExplore(force),
      api.getMoodPage(MOODS_BROWSE_ID).catch(() => null),
    ]);
    const genres = index?.moods.length
      ? index.moods
      : feed.moods.filter((m) => m.browse_id === MOOD_CATEGORY_ID);
    const links = feed.moods.filter(
      (m) => m.browse_id !== MOOD_CATEGORY_ID && (m.browse_id !== MOODS_BROWSE_ID || genres.length === 0)
    );
    return { shelves: feed.shelves, genres, links };
  }, []);

  const mood = useLoader(
    async () => (current ? api.getMoodPage(current.browse_id, current.params ?? undefined) : null),
    [current?.browse_id, current?.params]
  );

  const openMood = (next: MoodPill) => setStack((prev) => [...prev, next]);
  const openBrowse = (browseId: string, title: string) =>
    openMood({ title, browse_id: browseId, params: null, color: null });

  const playback = { currentVideoId, isPlaying, onNavigate, onPlayTrack, onOpenContextMenu };

  if (current) {
    return (
      <div className="p-6 space-y-6">
        <div className="space-y-4">
          <button onClick={() => setStack((prev) => prev.slice(0, -1))} className={btnSecondary}>
            <ArrowLeft className="w-3.5 h-3.5" />
            Back to {parent?.title ?? "Explore"}
          </button>
          <h1 className="text-xl font-semibold text-white">{current.title}</h1>
        </div>
        {mood.data ? (
          <div className="space-y-8">
            {mood.data.moods.length > 0 && <MoodGrid moods={mood.data.moods} onSelect={openMood} />}
            {mood.data.shelves.map((shelf, i) => (
              <Shelf key={`${shelf.title}-${i}`} shelf={shelf} onOpenBrowse={openBrowse} {...playback} />
            ))}
            {mood.data.moods.length === 0 && mood.data.shelves.length === 0 && (
              <EmptyState icon={Compass} title="Nothing to show for this category" />
            )}
          </div>
        ) : mood.error ? (
          <ErrorState message={mood.error} onRetry={mood.reload} />
        ) : (
          <ShelfSkeleton />
        )}
      </div>
    );
  }

  const { data } = explore;

  return (
    <div className="p-6 space-y-6">
      <div className="flex items-center justify-between gap-3">
        <h1 className="text-xl font-semibold text-white">Explore</h1>
        <RefreshButton loading={explore.loading} onClick={explore.reload} />
      </div>

      {data ? (
        <div className="space-y-8">
          {explore.error && <p className="text-xs text-rose-400">Couldn&apos;t refresh: {explore.error}</p>}
          {data.links.length > 0 && <MoodGrid moods={data.links} onSelect={openMood} />}
          {data.genres.length > 0 && (
            <section className="space-y-3">
              <h2 className="text-base font-semibold text-white">Moods &amp; genres</h2>
              <MoodGrid moods={data.genres} onSelect={openMood} />
            </section>
          )}
          {data.shelves.map((shelf, i) => (
            <Shelf key={`${shelf.title}-${i}`} shelf={shelf} onOpenBrowse={openBrowse} {...playback} />
          ))}
          {data.links.length === 0 && data.genres.length === 0 && data.shelves.length === 0 && (
            <EmptyState icon={Compass} title="Nothing to explore right now" />
          )}
        </div>
      ) : explore.error ? (
        <ErrorState message={explore.error} onRetry={explore.reload} />
      ) : (
        <ShelfSkeleton />
      )}
    </div>
  );
}
