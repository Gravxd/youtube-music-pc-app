import React, { createContext, memo, useContext, useEffect, useRef, useState } from "react";
import { beginTrackDrag, endTrackDrag } from "../utils/dragTrack";
import {
  AlertCircle,
  ChevronLeft,
  ChevronRight,
  Compass,
  Crown,
  Disc,
  Heart,
  Home,
  ListMusic,
  LogIn,
  Music,
  Pause,
  Play,
  RefreshCw,
  ShieldCheck,
  Shuffle,
  Sliders,
  User,
  X,
  Zap,
  type LucideIcon,
} from "lucide-react";
import { api } from "../api";
import type { AccountInfo, ArtistRef, HomeShelf, MoodPill, Route, ShelfItem, Track } from "../types";
import { formatDuration } from "../types";

export const NewTabContext = createContext<((route: Route, title?: string) => void) | null>(null);

export const btnPrimary =
  "inline-flex items-center justify-center gap-1.5 px-3.5 py-2 rounded-lg bg-accent text-white text-xs font-semibold hover:brightness-110 transition disabled:opacity-50 disabled:pointer-events-none";
export const btnSecondary =
  "inline-flex items-center justify-center gap-1.5 px-3 py-2 rounded-lg bg-surface-2 border border-white/[0.06] text-zinc-200 text-xs font-medium hover:bg-surface-3 hover:text-white transition-colors disabled:opacity-50 disabled:pointer-events-none";
export const inputClass =
  "w-full px-3 py-2 rounded-lg bg-surface-0 border border-white/[0.08] text-xs text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:border-accent transition-colors";

export interface PlaybackProps {
  currentVideoId: string | null;
  isPlaying: boolean;
  onNavigate: (r: Route) => void;
  onPlayTrack: (track: Track, context?: Track[], startIndex?: number) => void;
  onOpenContextMenu: (e: React.MouseEvent, track: Track) => void;
}

interface LoaderState<T> {
  data: T | null;
  error: string | null;
  loading: boolean;
}

/** Loads on `deps` change, ignoring stale responses. `reload` keeps current data on screen. */
export function useLoader<T>(
  load: (force: boolean) => Promise<T>,
  deps: React.DependencyList
) {
  const [state, setState] = useState<LoaderState<T>>({ data: null, error: null, loading: true });
  const request = useRef(0);

  const run = (force: boolean) => {
    const id = ++request.current;
    setState((prev) => ({ data: force ? prev.data : null, error: null, loading: true }));
    load(force).then(
      (data) => {
        if (id === request.current) setState({ data, error: null, loading: false });
      },
      (err: unknown) => {
        if (id === request.current) {
          setState((prev) => ({ data: prev.data, error: String(err), loading: false }));
        }
      }
    );
  };

  useEffect(() => {
    run(false);
    return () => {
      request.current++;
    };
  }, deps);

  const setData = (update: (prev: T) => T) =>
    setState((prev) => (prev.data === null ? prev : { ...prev, data: update(prev.data) }));

  return { ...state, setData, reload: () => run(true) };
}

/** Requests a smaller Google-hosted thumbnail so dense lists stay light. */
export function thumb(url: string | null, size: number): string | null {
  return url?.replace(/=w\d+-h\d+.*$/, `=w${size}-h${size}-l90-rj`) ?? null;
}

export function togglePlay() {
  api.sendCommand({ type: "toggle_play" }).catch(() => {});
}

export function routeForItem(item: ShelfItem): Route | null {
  const id = item.browse_id ?? item.playlist_id;
  if (!id) return null;
  // Library artists are prefixed with MPLA, which the artist page doesn't accept
  if (item.kind === "artist" || id.startsWith("UC")) {
    return { name: "artist", browseId: id.replace(/^MPLA/, "") };
  }
  return { name: "playlist", browseId: id };
}

async function playItem(item: ShelfItem, onPlayTrack: PlaybackProps["onPlayTrack"], onNavigate: PlaybackProps["onNavigate"]) {
  if (item.track) {
    onPlayTrack(item.track);
    return;
  }
  const route = routeForItem(item);
  if (!route) return;
  try {
    if (route.name === "artist") {
      const { top_songs } = await api.getArtist(route.browseId);
      if (top_songs.length > 0) onPlayTrack(top_songs[0], top_songs, 0);
      else onNavigate(route);
    } else if (route.name === "playlist") {
      await api.sendCommand({ type: "play_playlist", playlist_id: route.browseId });
    }
  } catch {
    onNavigate(route);
  }
}

export function Artwork({
  src,
  className = "",
  icon: Icon = Music,
}: {
  src: string | null;
  className?: string;
  icon?: LucideIcon;
}) {
  const [failed, setFailed] = useState<string | null>(null);

  if (!src || failed === src) {
    return (
      <span className={`flex items-center justify-center bg-surface-3 text-zinc-500 ${className}`}>
        <Icon className="w-1/3 h-1/3 max-w-10 max-h-10" />
      </span>
    );
  }
  return (
    <img
      src={src}
      alt=""
      loading="lazy"
      decoding="async"
      draggable={false}
      onError={() => setFailed(src)}
      className={`object-cover bg-surface-2 ${className}`}
    />
  );
}

export function PlayingBars({ paused = false }: { paused?: boolean }) {
  return (
    <span className="flex items-end gap-[2px] h-3" aria-hidden>
      {[0, 0.25, 0.5].map((delay) => (
        <span
          key={delay}
          className="eq-playing-bar w-[3px] h-full rounded-sm bg-accent"
          style={{ animationDelay: `${delay}s`, animationPlayState: paused ? "paused" : "running" }}
        />
      ))}
    </span>
  );
}

export function ExplicitBadge() {
  return (
    <span
      title="Explicit"
      className="shrink-0 px-1 rounded-sm bg-white/[0.12] text-[9px] leading-[14px] font-semibold text-zinc-300"
    >
      E
    </span>
  );
}

export function ArtistLinks({
  artists,
  onNavigate,
}: {
  artists: ArtistRef[];
  onNavigate: (r: Route) => void;
}) {
  const openInNewTab = useContext(NewTabContext);
  if (artists.length === 0) return <>Unknown Artist</>;
  return (
    <>
      {artists.map((artist, i) => {
        const browseId = artist.browse_id;
        return (
          <React.Fragment key={`${artist.name}-${i}`}>
            {i > 0 && ", "}
            {browseId ? (
              <button
                onClick={(e) => {
                  e.stopPropagation();
                  onNavigate({ name: "artist", browseId });
                }}
                onMouseDown={(e) => {
                  if (e.button === 1 && openInNewTab) {
                    e.preventDefault();
                    e.stopPropagation();
                    openInNewTab({ name: "artist", browseId }, artist.name);
                  }
                }}
                className="hover:text-white hover:underline"
              >
                {artist.name}
              </button>
            ) : (
              artist.name
            )}
          </React.Fragment>
        );
      })}
    </>
  );
}

export function TrackRow({
  track,
  isCurrent,
  isPlaying,
  showDuration = false,
  onPlay,
  onNavigate,
  onOpenContextMenu,
}: {
  track: Track;
  isCurrent: boolean;
  isPlaying: boolean;
  showDuration?: boolean;
  onPlay: () => void;
  onNavigate: (r: Route) => void;
  onOpenContextMenu: (e: React.MouseEvent, track: Track) => void;
}) {
  const playing = isCurrent && isPlaying;
  const activate = isCurrent ? togglePlay : onPlay;

  return (
    <div
      draggable
      onDragStart={(e) => beginTrackDrag(e, { track })}
      onDragEnd={endTrackDrag}
      onClick={activate}
      onContextMenu={(e) => onOpenContextMenu(e, track)}
      className={`group flex items-center gap-3 p-1.5 pr-3 rounded-lg cursor-pointer transition-colors ${
        isCurrent ? "bg-white/[0.06]" : "hover:bg-white/[0.04]"
      }`}
    >
      <button
        aria-label={`${playing ? "Pause" : "Play"} ${track.title}`}
        onClick={(e) => {
          e.stopPropagation();
          activate();
        }}
        className="relative w-11 h-11 rounded-md overflow-hidden shrink-0"
      >
        <Artwork src={thumb(track.thumbnail_url, 96)} className="w-full h-full" />
        <span
          className={`absolute inset-0 flex items-center justify-center bg-black/55 transition-opacity ${
            isCurrent ? "opacity-100" : "opacity-0 group-hover:opacity-100 group-focus-within:opacity-100"
          }`}
        >
          {isCurrent && (
            <span className="group-hover:hidden">
              <PlayingBars paused={!isPlaying} />
            </span>
          )}
          <span className={isCurrent ? "hidden group-hover:block" : ""}>
            {playing ? (
              <Pause className="w-4 h-4 text-white" fill="currentColor" />
            ) : (
              <Play className="w-4 h-4 text-white" fill="currentColor" />
            )}
          </span>
        </span>
      </button>

      <div className="min-w-0 flex-1">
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

      {showDuration && (track.duration_text || track.duration_secs) && (
        <span className="text-[0.74rem] tabular-nums text-zinc-400">
          {track.duration_text ?? formatDuration(track.duration_secs)}
        </span>
      )}
    </div>
  );
}

const ITEM_ICONS: Record<string, LucideIcon> = {
  artist: User,
  album: Disc,
  playlist: ListMusic,
};

export function MediaCard({
  item,
  className = "",
  currentVideoId,
  isPlaying,
  onNavigate,
  onPlayTrack,
  onOpenContextMenu,
}: PlaybackProps & { item: ShelfItem; className?: string }) {
  const openInNewTab = useContext(NewTabContext);
  const { track } = item;
  const route = track ? null : routeForItem(item);
  const isArtist = route?.name === "artist";
  const isCurrent = !!item.video_id && item.video_id === currentVideoId;
  const playing = isCurrent && isPlaying;

  const play = () => {
    if (isCurrent) togglePlay();
    else void playItem(item, onPlayTrack, onNavigate);
  };
  const open = () => {
    if (route) onNavigate(route);
    else play();
  };

  return (
    <div
      draggable={Boolean(track)}
      onDragStart={track ? (e) => beginTrackDrag(e, { track }) : undefined}
      onDragEnd={track ? endTrackDrag : undefined}
      onMouseDown={(e) => {
        if (e.button === 1 && route && openInNewTab) {
          e.preventDefault();
          openInNewTab(route, item.title);
        }
      }}
      className={`group min-w-0 ${className}`}
      onContextMenu={track ? (e) => onOpenContextMenu(e, track) : undefined}
    >
      <div className="relative aspect-square">
        <button
          onClick={open}
          aria-label={track ? `${playing ? "Pause" : "Play"} ${item.title}` : `Open ${item.title}`}
          className={`block w-full h-full overflow-hidden ${isArtist ? "rounded-full" : "rounded-lg"}`}
        >
          <Artwork
            src={thumb(item.thumbnail_url, 320)}
            icon={ITEM_ICONS[item.kind]}
            className="w-full h-full group-hover:brightness-75 transition"
          />
        </button>
        <button
          onClick={play}
          tabIndex={track ? -1 : 0}
          aria-label={`${playing ? "Pause" : "Play"} ${item.title}`}
          className={`absolute bottom-2 right-2 w-9 h-9 rounded-full bg-accent text-white shadow-lg flex items-center justify-center transition-opacity hover:brightness-110 ${
            isCurrent ? "opacity-100" : "opacity-0 group-hover:opacity-100 focus-visible:opacity-100"
          }`}
        >
          {playing ? (
            <Pause className="w-4 h-4" fill="currentColor" />
          ) : (
            <Play className="w-4 h-4 translate-x-px" fill="currentColor" />
          )}
        </button>
      </div>
      <button
        onClick={open}
        tabIndex={-1}
        title={item.title}
        className={`block w-full mt-2 ${isArtist ? "text-center" : "text-left"}`}
      >
        <span className={`block text-[0.84rem] font-semibold leading-snug truncate ${isCurrent ? "text-accent" : "text-zinc-100"}`}>
          {item.title}
        </span>
        {item.subtitle && (
          <span className="block mt-0.5 text-[0.74rem] leading-snug text-zinc-400 truncate">{item.subtitle}</span>
        )}
      </button>
    </div>
  );
}

export function MediaGrid({ items, ...playback }: PlaybackProps & { items: ShelfItem[] }) {
  return (
    <div className="grid grid-cols-[repeat(auto-fill,minmax(8.5rem,1fr))] gap-x-4 gap-y-5">
      {items.map((item, i) => (
        <MediaCard key={`${item.id}-${i}`} item={item} {...playback} />
      ))}
    </div>
  );
}

const QUICK_PICK_LIMIT = 12;

export const Shelf = memo(function Shelf({
  shelf,
  onOpenBrowse,
  ...playback
}: PlaybackProps & {
  shelf: HomeShelf;
  onOpenBrowse?: (browseId: string, title: string) => void;
}) {
  const [expanded, setExpanded] = useState(false);
  const row = useRef<HTMLDivElement>(null);

  const { browse_id: browseId } = shelf;
  const tracks = shelf.items.flatMap((item) => (item.track ? [item.track] : []));
  const isQuickPicks = shelf.layout === "quick_picks" && tracks.length === shelf.items.length;

  if (shelf.items.length === 0) return null;

  const scroll = (direction: 1 | -1) => {
    const reduced = document.documentElement.classList.contains("reduced-motion");
    row.current?.scrollBy({
      left: direction * row.current.clientWidth * 0.8,
      behavior: reduced ? "auto" : "smooth",
    });
  };

  let showAll: (() => void) | null = null;
  if (browseId?.startsWith("VL")) {
    showAll = () => playback.onNavigate({ name: "playlist", browseId });
  } else if (browseId?.startsWith("FEmusic") && onOpenBrowse) {
    showAll = () => onOpenBrowse(browseId, shelf.title);
  }

  const arrowClass =
    "p-1.5 rounded-md text-zinc-400 hover:text-white hover:bg-white/[0.06] transition-colors";

  return (
    <section className="space-y-3">
      <div className="flex items-end justify-between gap-3">
        <div className="min-w-0">
          {shelf.subtitle && <p className="text-xs text-zinc-400 truncate">{shelf.subtitle}</p>}
          <h2 className="text-base font-semibold text-white truncate">{shelf.title}</h2>
        </div>
        <div className="flex items-center gap-1 shrink-0">
          {showAll && (
            <button
              onClick={showAll}
              className="px-2 py-1 rounded-md text-xs font-medium text-zinc-400 hover:text-white hover:bg-white/[0.06]"
            >
              Show all
            </button>
          )}
          {isQuickPicks && tracks.length > QUICK_PICK_LIMIT && (
            <button
              onClick={() => setExpanded((v) => !v)}
              aria-expanded={expanded}
              className="px-2 py-1 rounded-md text-xs font-medium text-zinc-400 hover:text-white hover:bg-white/[0.06]"
            >
              {expanded ? "Show less" : "Show more"}
            </button>
          )}
          {!isQuickPicks && (
            <>
              <button onClick={() => scroll(-1)} aria-label={`Scroll ${shelf.title} left`} className={arrowClass}>
                <ChevronLeft className="w-4 h-4" />
              </button>
              <button onClick={() => scroll(1)} aria-label={`Scroll ${shelf.title} right`} className={arrowClass}>
                <ChevronRight className="w-4 h-4" />
              </button>
            </>
          )}
        </div>
      </div>

      {isQuickPicks ? (
        // Up to three columns, collapsing when the main pane is narrow
        <div className="grid gap-x-3 gap-y-0.5 grid-cols-[repeat(auto-fill,minmax(max(13rem,calc((100%-1.5rem)/3)),1fr))]">
          {(expanded ? tracks : tracks.slice(0, QUICK_PICK_LIMIT)).map((track, i) => (
            <TrackRow
              key={`${track.video_id}-${i}`}
              track={track}
              isCurrent={track.video_id === playback.currentVideoId}
              isPlaying={playback.isPlaying}
              onPlay={() => playback.onPlayTrack(track, tracks, i)}
              onNavigate={playback.onNavigate}
              onOpenContextMenu={playback.onOpenContextMenu}
            />
          ))}
        </div>
      ) : (
        <div ref={row} className="flex gap-4 overflow-x-auto p-1 -m-1 pb-3">
          {shelf.items.map((item, i) => (
            <MediaCard key={`${item.id}-${i}`} item={item} className="w-36 shrink-0" {...playback} />
          ))}
        </div>
      )}
    </section>
  );
});

export function Pill({
  active = false,
  onClick,
  children,
}: {
  active?: boolean;
  onClick: () => void;
  children: React.ReactNode;
}) {
  return (
    <button
      onClick={onClick}
      aria-pressed={active}
      className={`shrink-0 px-3 py-1.5 rounded-lg text-xs font-medium border transition-colors ${
        active
          ? "bg-accent border-accent text-white"
          : "bg-surface-2 border-white/[0.06] text-zinc-300 hover:bg-surface-3 hover:text-white"
      }`}
    >
      {children}
    </button>
  );
}

export function RefreshButton({ loading, onClick }: { loading: boolean; onClick: () => void }) {
  return (
    <button onClick={onClick} disabled={loading} className={`${btnSecondary} shrink-0`}>
      <RefreshCw className={`w-3.5 h-3.5 ${loading ? "animate-spin" : ""}`} />
      Refresh
    </button>
  );
}

export function EmptyState({
  icon: Icon,
  title,
  description,
  children,
}: {
  icon: LucideIcon;
  title: string;
  description?: string;
  children?: React.ReactNode;
}) {
  return (
    <div className="flex flex-col items-center justify-center py-16 text-center">
      <span className="w-11 h-11 rounded-xl bg-surface-2 border border-white/[0.06] flex items-center justify-center text-zinc-400">
        <Icon className="w-5 h-5" />
      </span>
      <h3 className="mt-3 text-sm font-semibold text-zinc-100">{title}</h3>
      {description && (
        <p className="mt-1 max-w-sm text-xs text-zinc-400 leading-relaxed break-words">{description}</p>
      )}
      {children && <div className="mt-4 flex items-center gap-2">{children}</div>}
    </div>
  );
}

export function ErrorState({ message, onRetry }: { message: string; onRetry: () => void }) {
  return (
    <EmptyState icon={AlertCircle} title="Couldn't load this" description={message}>
      <button onClick={onRetry} className={btnSecondary}>
        <RefreshCw className="w-3.5 h-3.5" />
        Try again
      </button>
    </EmptyState>
  );
}

export function ListSkeleton({ rows = 8 }: { rows?: number }) {
  return (
    <div className="space-y-2 animate-pulse" aria-label="Loading">
      {Array.from({ length: rows }, (_, i) => (
        <div key={i} className="flex items-center gap-3 p-1.5">
          <div className="w-11 h-11 rounded-md bg-surface-2 shrink-0" />
          <div className="flex-1 space-y-2">
            <div className="h-3 w-2/5 rounded bg-surface-2" />
            <div className="h-2.5 w-1/4 rounded bg-surface-2" />
          </div>
        </div>
      ))}
    </div>
  );
}

export function GridSkeleton({ items = 12 }: { items?: number }) {
  return (
    <div
      className="grid grid-cols-[repeat(auto-fill,minmax(8.5rem,1fr))] gap-x-4 gap-y-5 animate-pulse"
      aria-label="Loading"
    >
      {Array.from({ length: items }, (_, i) => (
        <div key={i} className="space-y-2">
          <div className="aspect-square rounded-lg bg-surface-2" />
          <div className="h-3 w-3/4 rounded bg-surface-2" />
          <div className="h-2.5 w-1/2 rounded bg-surface-2" />
        </div>
      ))}
    </div>
  );
}

export function ShelfSkeleton({ shelves = 3 }: { shelves?: number }) {
  return (
    <div className="space-y-8 animate-pulse" aria-label="Loading">
      {Array.from({ length: shelves }, (_, s) => (
        <div key={s} className="space-y-3">
          <div className="h-4 w-40 rounded bg-surface-2" />
          <div className="flex gap-4 overflow-hidden">
            {Array.from({ length: 8 }, (_, i) => (
              <div key={i} className="w-36 shrink-0 space-y-2">
                <div className="aspect-square rounded-lg bg-surface-2" />
                <div className="h-3 w-3/4 rounded bg-surface-2" />
                <div className="h-2.5 w-1/2 rounded bg-surface-2" />
              </div>
            ))}
          </div>
        </div>
      ))}
    </div>
  );
}

/** Native modal dialog: focus trapping, Escape and focus restore come from the browser. */
export function Modal({
  title,
  className = "max-w-md",
  onClose,
  children,
}: {
  title: string;
  className?: string;
  onClose: () => void;
  children: React.ReactNode;
}) {
  const ref = useRef<HTMLDialogElement>(null);

  useEffect(() => {
    const dialog = ref.current;
    if (!dialog || dialog.open) return;
    dialog.showModal();
    dialog.querySelector<HTMLElement>("[data-autofocus]")?.focus();
  }, []);

  return (
    <dialog
      ref={ref}
      aria-label={title}
      onClose={onClose}
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
      className={`!m-auto w-[calc(100%-2rem)] max-h-[calc(100%-2rem)] p-0 rounded-2xl bg-surface-1 border border-white/[0.1] text-zinc-100 shadow-2xl outline-none backdrop:bg-black/60 ${className}`}
    >
      <div className="flex items-center justify-between px-5 py-3.5 border-b border-white/[0.06]">
        <h2 className="text-sm font-semibold text-white">{title}</h2>
        <button
          onClick={onClose}
          aria-label="Close"
          className="p-1.5 -mr-1.5 rounded-md text-zinc-400 hover:text-white hover:bg-white/[0.06]"
        >
          <X className="w-4 h-4" />
        </button>
      </div>
      <div className="p-5">{children}</div>
    </dialog>
  );
}

export function HomeView({
  route,
  account,
  accountLoaded,
  currentVideoId,
  isPlaying,
  onNavigate,
  onPlayTrack,
  onOpenContextMenu,
  onSignIn,
}: {
  route: Extract<Route, { name: "home" }>;
  account: AccountInfo;
  accountLoaded: boolean;
  currentVideoId: string | null;
  isPlaying: boolean;
  onNavigate: (r: Route) => void;
  onPlayTrack: (track: Track, context?: Track[], startIndex?: number) => void;
  onOpenContextMenu: (e: React.MouseEvent, track: Track) => void;
  onSignIn: () => void;
}) {
  const { moodParams, moodTitle } = route;
  const { data: feed, error, loading, reload } = useLoader(
    (force) => api.getHome(moodParams, force),
    [moodParams]
  );
  const [moods, setMoods] = useState<MoodPill[]>([]);

  useEffect(() => {
    if (feed && feed.moods.length > 0) setMoods(feed.moods);
  }, [feed]);

  // Reload only on a real sign-in/sign-out after initial account hydration completes
  const prevSignedIn = useRef<boolean | null>(null);
  useEffect(() => {
    if (!accountLoaded) return;
    if (prevSignedIn.current === null) {
      prevSignedIn.current = account.signed_in;
      return;
    }
    if (prevSignedIn.current === account.signed_in) return;
    prevSignedIn.current = account.signed_in;
    reload();
  }, [accountLoaded, account.signed_in]);

  const greeting = (() => {
    const h = new Date().getHours();
    if (h < 12) return "Good morning";
    if (h < 18) return "Good afternoon";
    return "Good evening";
  })();

  const firstName = account.name?.split(" ")[0];

  return (
    <div className="p-6 space-y-6">
      {!accountLoaded ? (
        <section className="rounded-2xl border border-white/[0.08] bg-[#111114] px-6 py-5 animate-pulse">
          <div className="flex items-center gap-4">
            <div className="w-12 h-12 rounded-full bg-surface-2 shrink-0" />
            <div className="space-y-2 flex-1">
              <div className="h-5 w-48 rounded bg-surface-2" />
              <div className="h-3 w-72 rounded bg-surface-2" />
            </div>
          </div>
        </section>
      ) : account.signed_in ? (
        <section className="relative overflow-hidden rounded-2xl border border-white/[0.08] bg-[#111114] px-6 py-5">
          <div
            className="pointer-events-none absolute -top-24 -right-24 w-72 h-72 rounded-full opacity-25 blur-3xl transition-colors duration-700"
            style={{ background: "radial-gradient(circle, rgb(var(--ytm-ambient-rgb, 255 0 51)) 0%, transparent 70%)" }}
          />
          <div className="relative flex flex-wrap items-center justify-between gap-4">
            <div className="flex items-center gap-4 min-w-0">
              {account.avatar_url ? (
                <Artwork src={account.avatar_url} icon={User} className="w-12 h-12 rounded-full shrink-0 border border-white/[0.12]" />
              ) : (
                <span className="w-12 h-12 rounded-full bg-accent flex items-center justify-center text-white text-lg font-bold shrink-0">
                  {(firstName ?? "U")[0].toUpperCase()}
                </span>
              )}
              <div className="min-w-0">
                <div className="flex items-center gap-2.5 flex-wrap">
                  <h1 className="font-brand text-2xl font-extrabold tracking-tight text-white truncate">
                    {firstName ? `${greeting}, ${firstName}` : greeting}
                  </h1>
                  {account.is_premium && (
                    <span className="inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full bg-gradient-to-r from-amber-500/25 via-yellow-400/20 to-amber-500/25 border border-amber-400/45 text-amber-200 text-[0.68rem] font-bold uppercase tracking-wider shadow-[0_0_14px_rgba(251,191,36,0.18)] shrink-0">
                      <Crown className="w-3.5 h-3.5 text-amber-300" fill="currentColor" />
                      Premium
                    </span>
                  )}
                </div>
                <p className="mt-1 text-[13px] font-normal text-zinc-300">
                  Jump back into your library, playlists, and personalized mixes.
                </p>
              </div>
            </div>

            <div className="flex flex-wrap items-center gap-2 shrink-0">
              <button
                type="button"
                onClick={() => api.sendCommand({ type: "play_playlist", playlist_id: "VLLM", shuffle: false }).catch(() => {})}
                className={btnPrimary}
              >
                <Heart className="w-3.5 h-3.5" fill="currentColor" />
                Play Liked Music
              </button>
              <button
                type="button"
                onClick={() => api.sendCommand({ type: "play_playlist", playlist_id: "VLLM", shuffle: true }).catch(() => {})}
                className={btnSecondary}
              >
                <Shuffle className="w-3.5 h-3.5" />
                Shuffle Liked
              </button>
              <button
                type="button"
                onClick={() => onNavigate({ name: "explore" })}
                className={btnSecondary}
              >
                <Compass className="w-3.5 h-3.5" />
                Explore
              </button>
            </div>
          </div>
        </section>
      ) : (
        <section className="relative overflow-hidden rounded-2xl border border-white/[0.08] bg-[#111114] p-6">
          <div
            className="pointer-events-none absolute -top-24 -right-24 w-80 h-80 rounded-full opacity-25 blur-3xl transition-colors duration-700"
            style={{ background: "radial-gradient(circle, rgb(var(--ytm-ambient-rgb, 255 0 51)) 0%, transparent 70%)" }}
          />
          <div className="relative flex flex-wrap items-center justify-between gap-6">
            <div className="space-y-3 max-w-xl">
              <div className="inline-flex items-center gap-2">
                <span className="w-7 h-7 rounded-full bg-[#ff0033] flex items-center justify-center shrink-0">
                  <span className="w-4 h-4 rounded-full border border-white/80 flex items-center justify-center">
                    <span className="w-0 h-0 ml-[1.5px] border-t-[3.5px] border-t-transparent border-b-[3.5px] border-b-transparent border-l-[6px] border-l-white" />
                  </span>
                </span>
                <span className="text-xs font-semibold uppercase tracking-wider text-zinc-400">
                  YTM Desktop
                </span>
              </div>
              <h1 className="text-2xl font-bold tracking-tight text-white">
                YouTube Music, rebuilt for speed.
              </h1>
              <p className="text-xs text-zinc-400 leading-relaxed">
                Sign in with your Google account to sync your playlists, liked songs, and mixes — or browse public music right away.
              </p>
              <div className="flex flex-wrap items-center gap-2 pt-1 text-xs text-zinc-300">
                <span className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full bg-white/[0.06] border border-white/[0.06]">
                  <Zap className="w-3 h-3 text-accent" />
                  Instant Playback
                </span>
                <span className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full bg-white/[0.06] border border-white/[0.06]">
                  <Sliders className="w-3 h-3 text-accent" />
                  WASAPI + 10-Band EQ
                </span>
                <span className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full bg-white/[0.06] border border-white/[0.06]">
                  <ShieldCheck className="w-3 h-3 text-emerald-400" />
                  DPAPI Encrypted Session
                </span>
              </div>
            </div>
            <button onClick={onSignIn} className={`${btnPrimary} px-5 py-2.5 text-sm shrink-0`}>
              <LogIn className="w-4 h-4" />
              Sign in with Google
            </button>
          </div>
        </section>
      )}

      <div className="flex items-start justify-between gap-3">
        <div className="flex items-center gap-2 overflow-x-auto p-1 -m-1 pb-2">
          <Pill active={!moodParams} onClick={() => moodParams && onNavigate({ name: "home" })}>
            All
          </Pill>
          {moods.map((mood) => {
            const active = !!moodParams && mood.title === moodTitle;
            return (
              <Pill
                key={mood.title}
                active={active}
                onClick={() =>
                  onNavigate(
                    active || !mood.params
                      ? { name: "home" }
                      : { name: "home", moodParams: mood.params, moodTitle: mood.title }
                  )
                }
              >
                {mood.title}
              </Pill>
            );
          })}
        </div>
        <RefreshButton loading={loading} onClick={reload} />
      </div>

      {feed ? (
        <div className="space-y-8">
          {error && <p className="text-xs text-rose-400">Couldn&apos;t refresh: {error}</p>}
          {feed.shelves.length === 0 && (
            <EmptyState icon={Home} title="Nothing here yet" description="Try another mood or refresh." />
          )}
          {feed.shelves.map((shelf, i) => (
            <Shelf
              key={`${shelf.title}-${i}`}
              shelf={shelf}
              currentVideoId={currentVideoId}
              isPlaying={isPlaying}
              onNavigate={onNavigate}
              onPlayTrack={onPlayTrack}
              onOpenContextMenu={onOpenContextMenu}
            />
          ))}
        </div>
      ) : error ? (
        <ErrorState message={error} onRetry={reload} />
      ) : (
        <ShelfSkeleton />
      )}
    </div>
  );
}
