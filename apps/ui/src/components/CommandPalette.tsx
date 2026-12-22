import React, { useEffect, useMemo, useRef, useState } from "react";
import {
  Search,
  Home,
  Compass,
  Library,
  Heart,
  BarChart3,
  Download,
  Settings,
  Plug,
  Sliders,
  ListMusic,
  Play,
  SkipForward,
  PictureInPicture2,
  Maximize2,
  Plus,
} from "lucide-react";
import type { PlaylistSummary, Route } from "../types";

interface CommandPaletteProps {
  playlists: PlaylistSummary[];
  onClose: () => void;
  onNavigate: (r: Route) => void;
  onOpenEq: () => void;
  onOpenMiniPlayer: () => void;
  onOpenNowPlaying: () => void;
  onOpenImport?: () => void;
  onNewTab: () => void;
  onTogglePlay: () => void;
  onNext: () => void;
}

interface PaletteItem {
  key: string;
  section: "search" | "playlists" | "actions";
  label: string;
  icon: React.ReactNode;
  accent?: boolean;
  run: () => void;
}

export function CommandPalette({
  playlists,
  onClose,
  onNavigate,
  onOpenEq,
  onOpenMiniPlayer,
  onOpenNowPlaying,
  onOpenImport,
  onNewTab,
  onTogglePlay,
  onNext,
}: CommandPaletteProps) {
  const [query, setQuery] = useState("");
  const [activeIndex, setActiveIndex] = useState(0);
  const dialogRef = useRef<HTMLDialogElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    const dialog = dialogRef.current;
    if (dialog && !dialog.open) {
      dialog.showModal();
    }
    inputRef.current?.focus();
  }, []);

  const trimmed = query.trim();
  const q = trimmed.toLowerCase();

  const items = useMemo<PaletteItem[]>(() => {
    const out: PaletteItem[] = [];

    const matchedPlaylists = playlists
      .filter((p) => !q || p.title.toLowerCase().includes(q))
      .slice(0, 6);

    for (const pl of matchedPlaylists) {
      out.push({
        key: `pl:${pl.browse_id}`,
        section: "playlists",
        label: pl.title,
        icon: <ListMusic className="w-4 h-4 text-zinc-400 shrink-0" />,
        run: () => onNavigate({ name: "playlist", browseId: pl.browse_id }),
      });
    }

    const actions: { label: string; icon: React.ReactNode; run: () => void }[] = [
      {
        label: "Go to Home",
        icon: <Home className="w-4 h-4 text-zinc-400" />,
        run: () => onNavigate({ name: "home" }),
      },
      {
        label: "Go to Explore & Charts",
        icon: <Compass className="w-4 h-4 text-zinc-400" />,
        run: () => onNavigate({ name: "explore" }),
      },
      {
        label: "Go to Library",
        icon: <Library className="w-4 h-4 text-zinc-400" />,
        run: () => onNavigate({ name: "library", tab: "playlists" }),
      },
      {
        label: "Go to Liked Songs",
        icon: <Heart className="w-4 h-4 text-zinc-400" />,
        run: () => onNavigate({ name: "playlist", browseId: "VLLM" }),
      },
      {
        label: "Go to Listening Recap & Stats",
        icon: <BarChart3 className="w-4 h-4 text-zinc-400" />,
        run: () => onNavigate({ name: "stats" }),
      },
      {
        label: "Open Full-Screen Now Playing & Lyrics",
        icon: <Maximize2 className="w-4 h-4 text-zinc-400" />,
        run: () => onOpenNowPlaying(),
      },
      {
        label: "Pop out Always-on-Top Mini-Player",
        icon: <PictureInPicture2 className="w-4 h-4 text-zinc-400" />,
        run: () => onOpenMiniPlayer(),
      },
      {
        label: "Open New Browser Tab (Ctrl+T)",
        icon: <Plus className="w-4 h-4 text-zinc-400" />,
        run: () => onNewTab(),
      },
      {
        label: "Open Equalizer & Audio Output",
        icon: <Sliders className="w-4 h-4 text-zinc-400" />,
        run: () => onOpenEq(),
      },
      ...(onOpenImport
        ? [
            {
              label: "Import / Sync Playlist (Apple Music & Spotify)",
              icon: <Download className="w-4 h-4 text-zinc-400" />,
              run: () => onOpenImport(),
            },
          ]
        : []),
      {
        label: "Stream Deck & Plugins",
        icon: <Plug className="w-4 h-4 text-zinc-400" />,
        run: () => onNavigate({ name: "plugins" }),
      },
      {
        label: "Open Settings",
        icon: <Settings className="w-4 h-4 text-zinc-400" />,
        run: () => onNavigate({ name: "settings" }),
      },
      {
        label: "Toggle Play / Pause",
        icon: <Play className="w-4 h-4 text-zinc-400" />,
        run: () => onTogglePlay(),
      },
      {
        label: "Skip to Next Track",
        icon: <SkipForward className="w-4 h-4 text-zinc-400" />,
        run: () => onNext(),
      },
    ].filter((a) => !q || a.label.toLowerCase().includes(q));

    for (const a of actions) {
      out.push({
        key: `act:${a.label}`,
        section: "actions",
        label: a.label,
        icon: a.icon,
        run: a.run,
      });
    }

    if (trimmed) {
      // Put YouTube search first only when no local playlist/action matched, otherwise keep it selectable at the bottom
      const searchItem: PaletteItem = {
        key: "search",
        section: "search",
        label: `Search YouTube Music for "${trimmed}"`,
        icon: <Search className="w-4 h-4 shrink-0" />,
        accent: true,
        run: () => onNavigate({ name: "search", query: trimmed }),
      };
      if (out.length === 0) {
        out.unshift(searchItem);
      } else {
        out.push(searchItem);
      }
    }

    return out;
  }, [
    playlists,
    q,
    trimmed,
    onNavigate,
    onOpenEq,
    onOpenMiniPlayer,
    onOpenNowPlaying,
    onOpenImport,
    onNewTab,
    onTogglePlay,
    onNext,
  ]);

  useEffect(() => {
    setActiveIndex(0);
  }, [query]);

  const execute = (item: PaletteItem | undefined) => {
    if (!item) return;
    item.run();
    onClose();
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === "ArrowDown") {
      e.preventDefault();
      if (items.length > 0) setActiveIndex((i) => (i + 1) % items.length);
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      if (items.length > 0) setActiveIndex((i) => (i - 1 + items.length) % items.length);
    } else if (e.key === "Enter") {
      e.preventDefault();
      execute(items[activeIndex] ?? items[0]);
    }
  };

  let lastSection: string | null = null;

  return (
    <dialog
      ref={dialogRef}
      aria-label="Command palette"
      onClose={onClose}
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
      className="!mt-20 !mx-auto w-[calc(100%-2rem)] max-w-lg p-0 rounded-2xl bg-surface-2 border border-white/[0.1] text-zinc-100 shadow-2xl outline-none overflow-hidden backdrop:bg-black/60"
    >
      <div className="flex items-center gap-2.5 px-4 py-3 border-b border-white/[0.06]">
        <Search className="w-4 h-4 text-zinc-400 shrink-0" />
        <input
          ref={inputRef}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={onKeyDown}
          role="combobox"
          aria-expanded={items.length > 0}
          aria-controls="command-palette-list"
          aria-activedescendant={items[activeIndex] ? `palette-item-${activeIndex}` : undefined}
          placeholder="Jump to playlist, action, or search YouTube Music..."
          className="flex-1 bg-transparent text-sm text-white placeholder:text-zinc-400 focus:outline-none"
        />
        <kbd className="text-[0.68rem] px-1.5 py-0.5 rounded bg-surface-3 text-zinc-300">
          ESC
        </kbd>
      </div>

      <div id="command-palette-list" role="listbox" className="max-h-80 overflow-y-auto p-2 space-y-1">
        {items.map((item, idx) => {
          const showHeader =
            item.section !== lastSection && item.section !== "search";
          lastSection = item.section;
          const isActive = idx === activeIndex;
          return (
            <React.Fragment key={item.key}>
              {showHeader && (
                <div className="px-3 pt-2 pb-1 text-[0.68rem] font-semibold uppercase tracking-wider text-zinc-400">
                  {item.section === "playlists" ? "Playlists" : "Actions"}
                </div>
              )}
              <button
                id={`palette-item-${idx}`}
                role="option"
                aria-selected={isActive}
                onMouseEnter={() => setActiveIndex(idx)}
                onClick={() => execute(item)}
                className={`w-full flex items-center gap-2.5 px-3 py-2 rounded-lg text-xs text-left transition-colors ${
                  item.accent
                    ? isActive
                      ? "text-accent bg-accent/20 font-medium"
                      : "text-accent bg-accent/10 hover:bg-accent/20 font-medium"
                    : isActive
                      ? "bg-white/[0.1] text-white"
                      : "text-zinc-200 hover:bg-white/[0.06]"
                }`}
              >
                {item.icon}
                <span className="truncate">{item.label}</span>
              </button>
            </React.Fragment>
          );
        })}
      </div>
    </dialog>
  );
}
