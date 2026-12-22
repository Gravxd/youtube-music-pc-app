import React, { useEffect, useRef, useState } from "react";
import {
  Search,
  Home,
  Compass,
  Library,
  Heart,
  BarChart3,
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
  onNewTab: () => void;
  onTogglePlay: () => void;
  onNext: () => void;
}

export function CommandPalette({
  playlists,
  onClose,
  onNavigate,
  onOpenEq,
  onOpenMiniPlayer,
  onOpenNowPlaying,
  onNewTab,
  onTogglePlay,
  onNext,
}: CommandPaletteProps) {
  const [query, setQuery] = useState("");
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    inputRef.current?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  const q = query.trim().toLowerCase();

  const actions = [
    {
      label: "Go to Home",
      icon: <Home className="w-4 h-4" />,
      run: () => onNavigate({ name: "home" }),
    },
    {
      label: "Go to Explore & Charts",
      icon: <Compass className="w-4 h-4" />,
      run: () => onNavigate({ name: "explore" }),
    },
    {
      label: "Go to Library",
      icon: <Library className="w-4 h-4" />,
      run: () => onNavigate({ name: "library", tab: "playlists" }),
    },
    {
      label: "Go to Liked Songs",
      icon: <Heart className="w-4 h-4" />,
      run: () => onNavigate({ name: "playlist", browseId: "VLLM" }),
    },
    {
      label: "Go to Listening Recap & Stats",
      icon: <BarChart3 className="w-4 h-4" />,
      run: () => onNavigate({ name: "stats" }),
    },
    {
      label: "Open Full-Screen Now Playing & Lyrics",
      icon: <Maximize2 className="w-4 h-4" />,
      run: () => onOpenNowPlaying(),
    },
    {
      label: "Pop out Always-on-Top Mini-Player",
      icon: <PictureInPicture2 className="w-4 h-4" />,
      run: () => onOpenMiniPlayer(),
    },
    {
      label: "Open New Browser Tab (Ctrl+T)",
      icon: <Plus className="w-4 h-4" />,
      run: () => onNewTab(),
    },
    {
      label: "Open Equalizer & Audio Output",
      icon: <Sliders className="w-4 h-4" />,
      run: () => onOpenEq(),
    },
    {
      label: "Stream Deck & Plugins",
      icon: <Plug className="w-4 h-4" />,
      run: () => onNavigate({ name: "plugins" }),
    },
    {
      label: "Open Settings",
      icon: <Settings className="w-4 h-4" />,
      run: () => onNavigate({ name: "settings" }),
    },
    {
      label: "Toggle Play / Pause",
      icon: <Play className="w-4 h-4" />,
      run: () => onTogglePlay(),
    },
    {
      label: "Skip to Next Track",
      icon: <SkipForward className="w-4 h-4" />,
      run: () => onNext(),
    },
  ].filter((a) => !q || a.label.toLowerCase().includes(q));

  const matchedPlaylists = playlists
    .filter((p) => !q || p.title.toLowerCase().includes(q))
    .slice(0, 6);

  return (
    <div
      onClick={onClose}
      className="fixed inset-0 z-50 bg-black/60 flex items-start justify-center pt-20 px-4"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-lg rounded-2xl bg-surface-2 border border-white/[0.1] shadow-2xl overflow-hidden"
      >
        <div className="flex items-center gap-2.5 px-4 py-3 border-b border-white/[0.06]">
          <Search className="w-4 h-4 text-zinc-400 shrink-0" />
          <input
            ref={inputRef}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && query.trim()) {
                onNavigate({ name: "search", query: query.trim() });
                onClose();
              }
            }}
            placeholder="Jump to playlist, action, or press Enter to search YouTube Music..."
            className="flex-1 bg-transparent text-sm text-white placeholder:text-zinc-500 focus:outline-none"
          />
          <kbd className="text-[0.68rem] px-1.5 py-0.5 rounded bg-surface-3 text-zinc-400">
            ESC
          </kbd>
        </div>

        <div className="max-h-80 overflow-y-auto p-2 space-y-1">
          {query.trim() && (
            <button
              onClick={() => {
                onNavigate({ name: "search", query: query.trim() });
                onClose();
              }}
              className="w-full flex items-center gap-2.5 px-3 py-2 rounded-lg text-xs text-accent bg-accent/10 hover:bg-accent/20 text-left font-medium"
            >
              <Search className="w-4 h-4" />
              <span>Search YouTube Music for &ldquo;{query.trim()}&rdquo;</span>
            </button>
          )}

          {matchedPlaylists.length > 0 && (
            <>
              <div className="px-3 pt-2 pb-1 text-[0.68rem] font-semibold uppercase tracking-wider text-zinc-500">
                Playlists
              </div>
              {matchedPlaylists.map((pl) => (
                <button
                  key={pl.browse_id}
                  onClick={() => {
                    onNavigate({ name: "playlist", browseId: pl.browse_id });
                    onClose();
                  }}
                  className="w-full flex items-center gap-2.5 px-3 py-2 rounded-lg text-xs text-zinc-200 hover:bg-white/[0.06] text-left"
                >
                  <ListMusic className="w-4 h-4 text-zinc-400 shrink-0" />
                  <span className="truncate">{pl.title}</span>
                </button>
              ))}
            </>
          )}

          {actions.length > 0 && (
            <>
              <div className="px-3 pt-2 pb-1 text-[0.68rem] font-semibold uppercase tracking-wider text-zinc-500">
                Actions
              </div>
              {actions.map((a) => (
                <button
                  key={a.label}
                  onClick={() => {
                    a.run();
                    onClose();
                  }}
                  className="w-full flex items-center gap-2.5 px-3 py-2 rounded-lg text-xs text-zinc-200 hover:bg-white/[0.06] text-left"
                >
                  <span className="text-zinc-400">{a.icon}</span>
                  <span>{a.label}</span>
                </button>
              ))}
            </>
          )}
        </div>
      </div>
    </div>
  );
}
