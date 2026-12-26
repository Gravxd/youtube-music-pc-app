import React, { memo, useState } from "react";
import {
  Home,
  Compass,
  Library,
  Heart,
  Clock,
  BarChart3,
  ListMusic,
  Plus,
  LayoutGrid,
  Settings,
  Search,
  Star,
  ArrowDownCircle,
  Loader2,
} from "lucide-react";
import type { AccountInfo, PlaylistSummary, Route, Track, UpdateState } from "../types";
import { Artwork, thumb } from "./HomeView";
import { endTrackDrag, getActiveDraggedTrack, readDroppedTrack } from "../utils/dragTrack";

interface SidebarProps {
  route: Route;
  playlists: PlaylistSummary[];
  playlistsLoaded: boolean;
  account: AccountInfo;
  accountLoaded: boolean;
  appVersion: string;
  updateState: UpdateState;
  collapsed: boolean;
  onNavigate: (r: Route) => void;
  onOpenInNewTab: (r: Route, title?: string) => void;
  onDropTrackToPlaylist: (playlistId: string, playlistTitle: string, track: Track) => void;
  onCreatePlaylist: () => void;
  onInstallUpdate: () => void;
  onStarGitHub: () => void;
}

export const Sidebar = memo(function Sidebar({
  route,
  playlists,
  playlistsLoaded,
  account,
  accountLoaded,
  appVersion,
  updateState,
  collapsed,
  onNavigate,
  onOpenInNewTab,
  onDropTrackToPlaylist,
  onCreatePlaylist,
  onInstallUpdate,
  onStarGitHub,
}: SidebarProps) {
  const [dragOverPlaylistId, setDragOverPlaylistId] = useState<string | null>(null);

  const navBtn = (
    active: boolean,
    label: string,
    icon: React.ReactNode,
    targetRoute: Route
  ) => (
    <button
      onClick={() => onNavigate(targetRoute)}
      onMouseDown={(e) => {
        if (e.button === 1) {
          e.preventDefault();
          onOpenInNewTab(targetRoute, label);
        }
      }}
      title={collapsed ? label : undefined}
      className={`w-full flex items-center ${
        collapsed ? "justify-center px-0" : "gap-3 px-3"
      } py-2 rounded-lg text-[13px] font-medium transition-colors ${
        active
          ? "bg-white/[0.11] text-white"
          : "text-zinc-400 hover:text-white hover:bg-white/[0.06]"
      }`}
    >
      <span className={active ? "text-accent" : "text-zinc-400"}>{icon}</span>
      {!collapsed && <span className="truncate">{label}</span>}
    </button>
  );

  return (
    <aside
      className={`${
        collapsed ? "w-[68px]" : "w-60"
      } shrink-0 h-full min-h-0 bg-surface-0 border-r border-white/[0.08] flex flex-col overflow-hidden transition-[width] duration-150`}
    >
      {/* Primary navigation — YouTube Music style */}
      <nav className="p-2.5 space-y-0.5 shrink-0">
        {navBtn(route.name === "home", "Home", <Home className="w-4 h-4" />, { name: "home" })}
        {navBtn(route.name === "explore", "Explore", <Compass className="w-4 h-4" />, { name: "explore" })}
        {navBtn(route.name === "search", "Search", <Search className="w-4 h-4" />, { name: "search" })}
        {navBtn(
          route.name === "library" && (!route.tab || route.tab === "playlists"),
          "Library",
          <Library className="w-4 h-4" />,
          { name: "library", tab: "playlists" }
        )}
        {navBtn(
          route.name === "playlist" && route.browseId === "VLLM",
          "Liked Music",
          <Heart className="w-4 h-4" />,
          { name: "playlist", browseId: "VLLM" }
        )}
        {navBtn(
          route.name === "library" && route.tab === "history",
          "History",
          <Clock className="w-4 h-4" />,
          { name: "library", tab: "history" }
        )}
        {navBtn(
          route.name === "stats",
          "Recap & Stats",
          <BarChart3 className="w-4 h-4" />,
          { name: "stats" }
        )}
      </nav>

      {/* Stream Deck & Settings always clearly reachable */}
      <div className="px-2.5 py-2 border-t border-white/[0.08] space-y-0.5 shrink-0">
        {navBtn(
          route.name === "plugins",
          "Stream Deck & Plugins",
          <LayoutGrid className="w-4 h-4" />,
          { name: "plugins" }
        )}
        {navBtn(
          route.name === "settings",
          "Settings",
          <Settings className="w-4 h-4" />,
          { name: "settings" }
        )}
      </div>

      {/* Playlists section */}
      {!collapsed && (
        <div className="px-3.5 pt-3 pb-1.5 flex items-center justify-between border-t border-white/[0.08] shrink-0">
          <span className="text-[0.7rem] font-semibold uppercase tracking-wider text-zinc-400">
            Playlists
          </span>
          {account.signed_in && (
            <button
              onClick={onCreatePlaylist}
              className="flex items-center gap-1 px-2 py-0.5 rounded-full bg-white/[0.08] hover:bg-white/[0.14] text-xs font-medium text-zinc-200 transition-colors"
              title="New Playlist"
            >
              <Plus className="w-3 h-3" />
              <span>New</span>
            </button>
          )}
        </div>
      )}

      <div
        className={`flex-1 min-h-0 overflow-y-auto px-2 pb-3 space-y-0.5 ${
          collapsed ? "pt-2 border-t border-white/[0.08]" : ""
        }`}
      >
        {!accountLoaded || (account.signed_in && !playlistsLoaded && playlists.length === 0) ? (
          <div className="space-y-1 animate-pulse" aria-label="Loading playlists">
            {Array.from({ length: 5 }, (_, i) => (
              <div
                key={i}
                className={`flex items-center ${
                  collapsed ? "justify-center px-0 py-1.5" : "gap-2.5 px-2 py-1.5"
                }`}
              >
                <div className="w-8 h-8 rounded bg-surface-2 shrink-0" />
                {!collapsed && (
                  <div className="min-w-0 flex-1 space-y-1.5">
                    <div className="h-3 w-3/4 rounded bg-surface-2" />
                    <div className="h-2.5 w-1/2 rounded bg-surface-2" />
                  </div>
                )}
              </div>
            ))}
          </div>
        ) : !account.signed_in ? (
          !collapsed && (
            <p className="px-2.5 py-2 text-xs text-zinc-400 leading-relaxed">
              Sign in with your Google account to sync playlists and liked music.
            </p>
          )
        ) : playlists.length === 0 ? (
          !collapsed && (
            <p className="px-2.5 py-2 text-xs text-zinc-400">No playlists yet.</p>
          )
        ) : (
          playlists.map((pl) => {
            const active =
              route.name === "playlist" && route.browseId === pl.browse_id;
            const canDrop = pl.id !== "LM" && pl.browse_id !== "VLLM";
            const isDropTarget = dragOverPlaylistId === pl.browse_id;

            return (
              <button
                key={pl.browse_id}
                title={collapsed ? pl.title : undefined}
                onClick={() =>
                  onNavigate({ name: "playlist", browseId: pl.browse_id })
                }
                onMouseDown={(e) => {
                  if (e.button === 1) {
                    e.preventDefault();
                    onOpenInNewTab({ name: "playlist", browseId: pl.browse_id }, pl.title);
                  }
                }}
                onDragOver={(e) => {
                  if (!canDrop || !getActiveDraggedTrack()) return;
                  e.preventDefault();
                  e.dataTransfer.dropEffect = "copy";
                  if (dragOverPlaylistId !== pl.browse_id) {
                    setDragOverPlaylistId(pl.browse_id);
                  }
                }}
                onDragLeave={() => {
                  if (dragOverPlaylistId === pl.browse_id) {
                    setDragOverPlaylistId(null);
                  }
                }}
                onDrop={(e) => {
                  e.preventDefault();
                  setDragOverPlaylistId(null);
                  if (!canDrop) return;
                  const payload = readDroppedTrack(e);
                  endTrackDrag();
                  if (payload?.track) {
                    onDropTrackToPlaylist(pl.id, pl.title, payload.track);
                  }
                }}
                className={`w-full flex items-center ${
                  collapsed ? "justify-center px-0 py-1.5" : "gap-2.5 px-2 py-1.5"
                } rounded-lg text-left transition-all ${
                  isDropTarget
                    ? "bg-accent/20 text-white ring-1 ring-accent"
                    : active
                      ? "bg-white/[0.11] text-white"
                      : "text-zinc-400 hover:text-white hover:bg-white/[0.05]"
                }`}
              >
                {pl.id === "LM" ? (
                  <span className="w-8 h-8 rounded bg-gradient-to-br from-[#ff0033] to-[#7c1d3d] flex items-center justify-center shrink-0 text-white">
                    <Heart className="w-4 h-4" fill="currentColor" />
                  </span>
                ) : (
                  <Artwork
                    src={thumb(pl.thumbnail_url, 96)}
                    icon={ListMusic}
                    className="w-8 h-8 rounded shrink-0"
                  />
                )}
                {!collapsed && (
                  <div className="min-w-0 flex-1">
                    <div className="text-[0.8rem] font-medium leading-snug truncate">
                      {pl.title}
                    </div>
                    {pl.track_count && (
                      <div className="text-[0.72rem] leading-snug text-zinc-400 truncate">
                        {isDropTarget ? "Drop to add track" : pl.track_count}
                      </div>
                    )}
                  </div>
                )}
              </button>
            );
          })
        )}
      </div>

      {/* Bottom footer: live auto-updater status + Star on GitHub */}
      <div className="p-2.5 border-t border-white/[0.08] space-y-2 shrink-0">
        {!collapsed && updateState.state === "downloading" && (
          <div className="rounded-lg bg-surface-2 border border-white/[0.08] px-3 py-2 space-y-1.5">
            <div className="flex items-center justify-between text-xs font-semibold text-zinc-100">
              <span className="flex items-center gap-1.5">
                <Loader2 className="w-3 h-3 text-accent animate-spin" />
                Updating to v{updateState.version}
              </span>
              <span className="tabular-nums text-zinc-400">
                {updateState.percent}%
              </span>
            </div>
            <div className="h-1 rounded-full bg-surface-0 overflow-hidden">
              <div
                className="h-full bg-accent transition-all duration-200"
                style={{ width: `${updateState.percent}%` }}
              />
            </div>
          </div>
        )}

        {updateState.state === "ready" && (
          <button
            type="button"
            title={collapsed ? `Restart & Update to v${updateState.version}` : undefined}
            onClick={onInstallUpdate}
            className={`w-full rounded-lg bg-emerald-500/15 hover:bg-emerald-500/20 border border-emerald-500/35 ${
              collapsed ? "py-2 flex justify-center" : "px-2.5 py-2 text-left"
            } transition-colors`}
          >
            <div className="flex items-center gap-2 text-xs font-semibold text-emerald-300">
              <ArrowDownCircle className="w-4 h-4 shrink-0" />
              {!collapsed && <span>Update to v{updateState.version}</span>}
            </div>
            {!collapsed && (
              <div className="text-xs text-emerald-400/80 mt-0.5 pl-6">
                Restart to install cleanly
              </div>
            )}
          </button>
        )}

        <div className={`flex items-center ${collapsed ? "justify-center" : "justify-between gap-2"}`}>
          <button
            type="button"
            onClick={onStarGitHub}
            className={`${
              collapsed ? "p-2" : "flex-1 px-2.5 py-1.5 gap-1.5"
            } flex items-center justify-center rounded-lg bg-surface-2 hover:bg-surface-3 border border-white/[0.08] text-xs font-medium text-zinc-200 hover:text-white transition-colors`}
            title="Star YTM Desktop on GitHub"
          >
            <Star className="w-3.5 h-3.5 text-amber-400 shrink-0" />
            {!collapsed && <span>Star on GitHub</span>}
          </button>
          {!collapsed && (
            <button
              type="button"
              onClick={() => onNavigate({ name: "settings", tab: "general" })}
              className="px-2 py-1.5 rounded-lg text-xs font-mono text-zinc-400 hover:text-zinc-200 hover:bg-white/[0.05] transition-colors shrink-0"
              title="Version & Updates"
            >
              v{appVersion}
            </button>
          )}
        </div>
      </div>
    </aside>
  );
});
