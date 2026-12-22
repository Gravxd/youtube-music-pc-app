import React, { useEffect, useRef, useState } from "react";
import { Clock, Play, Search, SearchX, X } from "lucide-react";
import { api } from "../api";
import type { Route, SearchResults, SearchSection, ShelfItem, Track } from "../types";
import {
  Artwork,
  EmptyState,
  ErrorState,
  ListSkeleton,
  MediaGrid,
  Pill,
  TrackRow,
  btnPrimary,
  btnSecondary,
  routeForItem,
  thumb,
  togglePlay,
  useLoader,
  type PlaybackProps,
} from "./HomeView";

const FILTERS = [
  { id: "songs", label: "Songs" },
  { id: "videos", label: "Videos" },
  { id: "albums", label: "Albums" },
  { id: "artists", label: "Artists" },
  { id: "playlists", label: "Playlists" },
] as const;

type Filter = (typeof FILTERS)[number]["id"];

const PREVIEW_COUNT = 6;

async function runSearch(query: string, filter: Filter | null): Promise<SearchResults> {
  const results = await api.searchMusic(query, filter ?? undefined);
  if (filter || results.sections.length > 0) return results;

  // Unfiltered responses can arrive without sections, so build them from the filtered searches
  const settled = await Promise.allSettled(FILTERS.map((f) => api.searchMusic(query, f.id)));
  const sections = settled.flatMap((res, i): SearchSection[] => {
    if (res.status === "rejected") return [];
    const items = res.value.sections.flatMap((s) => s.items);
    return items.length > 0 ? [{ title: FILTERS[i].label, items }] : [];
  });
  return { ...results, sections };
}

function TopResult({ item, ...playback }: PlaybackProps & { item: ShelfItem }) {
  const { track } = item;
  const route = track ? null : routeForItem(item);
  const isCurrent = !!item.video_id && item.video_id === playback.currentVideoId;

  const activate = () => {
    if (isCurrent) togglePlay();
    else if (track) playback.onPlayTrack(track);
    else if (route) playback.onNavigate(route);
  };

  return (
    <section className="space-y-3">
      <h2 className="text-base font-semibold text-white">Top result</h2>
      <div
        onClick={activate}
        onContextMenu={track ? (e) => playback.onOpenContextMenu(e, track) : undefined}
        className="ytm-surface flex items-center gap-5 p-4 rounded-xl cursor-pointer hover:bg-surface-3 transition-colors"
      >
        <Artwork
          src={thumb(item.thumbnail_url, 256)}
          className={`w-24 h-24 shrink-0 ${route?.name === "artist" ? "rounded-full" : "rounded-lg"}`}
        />
        <div className="min-w-0 flex-1">
          <h3 className={`text-lg font-semibold truncate ${isCurrent ? "text-accent" : "text-white"}`}>
            {item.title}
          </h3>
          <p className="mt-0.5 text-xs text-zinc-400 truncate">{item.subtitle}</p>
          <button
            onClick={(e) => {
              e.stopPropagation();
              activate();
            }}
            className={`mt-3 ${track ? btnPrimary : btnSecondary}`}
          >
            {track && <Play className="w-3.5 h-3.5" fill="currentColor" />}
            {!track ? "Open" : isCurrent && playback.isPlaying ? "Pause" : "Play"}
          </button>
        </div>
      </div>
    </section>
  );
}

function ResultSection({
  section,
  limit,
  onShowAll,
  ...playback
}: PlaybackProps & { section: SearchSection; limit?: number; onShowAll?: () => void }) {
  const items = section.items.slice(0, limit);
  const tracks = items.flatMap((item) => (item.track ? [item.track] : []));
  const others = items.filter((item) => !item.track);

  return (
    <section className="space-y-3">
      <div className="flex items-center justify-between">
        <h2 className="text-base font-semibold text-white">{section.title}</h2>
        {onShowAll && (
          <button
            onClick={onShowAll}
            className="px-2 py-1 rounded-md text-xs font-medium text-zinc-400 hover:text-white hover:bg-white/[0.06]"
          >
            Show all
          </button>
        )}
      </div>
      {tracks.length > 0 && (
        <div className="space-y-0.5">
          {tracks.map((track, i) => (
            <TrackRow
              key={`${track.video_id}-${i}`}
              track={track}
              showDuration
              isCurrent={track.video_id === playback.currentVideoId}
              isPlaying={playback.isPlaying}
              onPlay={() => playback.onPlayTrack(track)}
              onNavigate={playback.onNavigate}
              onOpenContextMenu={playback.onOpenContextMenu}
            />
          ))}
        </div>
      )}
      {others.length > 0 && <MediaGrid items={others} {...playback} />}
    </section>
  );
}

export function SearchView({
  initialQuery,
  currentVideoId,
  isPlaying,
  onNavigate,
  onPlayTrack,
  onOpenContextMenu,
}: {
  initialQuery?: string;
  currentVideoId: string | null;
  isPlaying: boolean;
  onNavigate: (r: Route) => void;
  onPlayTrack: (track: Track, context?: Track[], startIndex?: number) => void;
  onOpenContextMenu: (e: React.MouseEvent, track: Track) => void;
}) {
  const query = initialQuery?.trim() ?? "";
  const [input, setInput] = useState(query);
  const [filterState, setFilterState] = useState<{ query: string; filter: Filter | null }>({ query, filter: null });
  const [focused, setFocused] = useState(false);
  const [suggestions, setSuggestions] = useState<string[]>([]);
  const [highlight, setHighlight] = useState(-1);
  const [history, setHistory] = useState<string[]>([]);
  const inputRef = useRef<HTMLInputElement>(null);

  // Filters apply to the query they were picked for, so a new search starts at "All"
  const filter = filterState.query === query ? filterState.filter : null;
  const setFilter = (next: Filter | null) => setFilterState({ query, filter: next });

  const { data: results, error, reload } = useLoader(
    async () => (query ? runSearch(query, filter) : null),
    [query, filter]
  );

  useEffect(() => {
    setInput(query);
    if (!query) inputRef.current?.focus();
  }, [query]);

  useEffect(() => {
    api.getSearchHistory().then(setHistory).catch(() => {});
  }, [results]);

  useEffect(() => {
    setHighlight(-1);
    const text = input.trim();
    if (!text || text === query) {
      setSuggestions([]);
      return;
    }
    let active = true;
    const timer = setTimeout(() => {
      api
        .searchSuggestions(text)
        .then((list) => {
          if (active) setSuggestions(list.slice(0, 8));
        })
        .catch(() => {
          if (active) setSuggestions([]);
        });
    }, 140);
    return () => {
      active = false;
      clearTimeout(timer);
    };
  }, [input, query]);

  const submit = (value: string) => {
    const next = value.trim();
    if (!next) return;
    setInput(next);
    setSuggestions([]);
    setFocused(false);
    if (next === query) reload();
    else onNavigate({ name: "search", query: next });
  };

  const removeHistory = (entry: string) => {
    setHistory((prev) => prev.filter((h) => h !== entry));
    api.removeSearchHistory(entry).catch(() => setHistory((prev) => [entry, ...prev]));
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === "Enter") {
      submit(suggestions[highlight] ?? input);
    } else if (e.key === "Escape") {
      setFocused(false);
    } else if ((e.key === "ArrowDown" || e.key === "ArrowUp") && suggestions.length > 0) {
      e.preventDefault();
      const count = suggestions.length + 1;
      const step = e.key === "ArrowDown" ? 1 : -1;
      setFocused(true);
      setHighlight((h) => ((h + 1 + step + count) % count) - 1);
    }
  };

  const playback = { currentVideoId, isPlaying, onNavigate, onPlayTrack, onOpenContextMenu };
  const open = focused && suggestions.length > 0;
  const isEmpty = !!results && !results.top_result && results.sections.length === 0;

  return (
    <div className="p-6 space-y-6">
      <div className="relative max-w-2xl">
        <Search className="absolute left-3.5 top-1/2 -translate-y-1/2 w-4 h-4 text-zinc-500 pointer-events-none" />
        <input
          ref={inputRef}
          value={input}
          onChange={(e) => {
            setInput(e.target.value);
            setFocused(true);
          }}
          onFocus={() => setFocused(true)}
          onBlur={() => setFocused(false)}
          onKeyDown={onKeyDown}
          role="combobox"
          aria-expanded={open}
          aria-controls="search-suggestions"
          aria-activedescendant={highlight >= 0 ? `search-suggestion-${highlight}` : undefined}
          aria-label="Search YouTube Music"
          placeholder="Search songs, albums, artists, playlists..."
          spellCheck={false}
          className="w-full pl-10 pr-10 py-2.5 rounded-xl bg-surface-2 border border-white/[0.08] text-sm text-white placeholder:text-zinc-500 focus:outline-none focus:border-accent transition-colors"
        />
        {input && (
          <button
            onClick={() => {
              setInput("");
              inputRef.current?.focus();
            }}
            aria-label="Clear search"
            className="absolute right-2.5 top-1/2 -translate-y-1/2 p-1 rounded-md text-zinc-400 hover:text-white hover:bg-white/[0.08]"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        )}
        {open && (
          <ul
            id="search-suggestions"
            role="listbox"
            className="absolute z-20 inset-x-0 top-full mt-1.5 p-1.5 rounded-xl bg-surface-2 border border-white/[0.1] shadow-2xl"
          >
            {suggestions.map((text, i) => (
              <li
                key={text}
                id={`search-suggestion-${i}`}
                role="option"
                aria-selected={i === highlight}
                // Keep focus in the input so blur doesn't close the list before the click lands
                onMouseDown={(e) => e.preventDefault()}
                onMouseEnter={() => setHighlight(i)}
                onClick={() => submit(text)}
                className={`flex items-center gap-2.5 px-3 py-2 rounded-lg text-xs cursor-pointer ${
                  i === highlight ? "bg-white/[0.08] text-white" : "text-zinc-300"
                }`}
              >
                <Search className="w-3.5 h-3.5 text-zinc-500 shrink-0" />
                <span className="truncate">{text}</span>
              </li>
            ))}
          </ul>
        )}
      </div>

      {!query ? (
        history.length > 0 ? (
          <section className="space-y-3">
            <h2 className="text-xs font-semibold text-zinc-400">Recent searches</h2>
            <div className="flex flex-wrap gap-2">
              {history.map((entry) => (
                <span
                  key={entry}
                  className="flex items-center rounded-lg bg-surface-2 border border-white/[0.06] text-xs text-zinc-300 hover:bg-surface-3 transition-colors"
                >
                  <button
                    onClick={() => submit(entry)}
                    className="flex items-center gap-1.5 pl-3 pr-1.5 py-1.5 rounded-lg hover:text-white"
                  >
                    <Clock className="w-3 h-3 text-zinc-500" />
                    <span className="max-w-56 truncate">{entry}</span>
                  </button>
                  <button
                    onClick={() => removeHistory(entry)}
                    aria-label={`Remove ${entry} from history`}
                    className="p-1 mr-1 rounded text-zinc-500 hover:text-white hover:bg-white/[0.08]"
                  >
                    <X className="w-3 h-3" />
                  </button>
                </span>
              ))}
            </div>
          </section>
        ) : (
          <EmptyState
            icon={Search}
            title="Find something to play"
            description="Search the whole YouTube Music catalogue by song, artist, album or playlist."
          />
        )
      ) : (
        <>
          <div className="flex flex-wrap gap-2">
            <Pill active={!filter} onClick={() => setFilter(null)}>
              All
            </Pill>
            {FILTERS.map((f) => (
              <Pill key={f.id} active={filter === f.id} onClick={() => setFilter(f.id)}>
                {f.label}
              </Pill>
            ))}
          </div>

          {error ? (
            <ErrorState message={error} onRetry={reload} />
          ) : !results ? (
            <ListSkeleton />
          ) : isEmpty ? (
            <EmptyState
              icon={SearchX}
              title={`No results for "${query}"`}
              description="Check the spelling or try a different filter."
            />
          ) : (
            <div className="space-y-8">
              {!filter && results.top_result && <TopResult item={results.top_result} {...playback} />}
              {results.sections.map((section, i) => {
                const target = FILTERS.find((f) => f.label === section.title)?.id;
                return (
                  <ResultSection
                    key={`${section.title}-${i}`}
                    section={section}
                    limit={filter ? undefined : PREVIEW_COUNT}
                    onShowAll={!filter && target ? () => setFilter(target) : undefined}
                    {...playback}
                  />
                );
              })}
            </div>
          )}
        </>
      )}
    </div>
  );
}
