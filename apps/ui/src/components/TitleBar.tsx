import React, { memo, useState, useEffect } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  ChevronLeft,
  ChevronRight,
  Search,
  Minus,
  Square,
  Copy,
  X,
  LogIn,
  Crown,
  PanelLeftClose,
  PanelLeftOpen,
} from "lucide-react";
import type { AccountInfo, Route } from "../types";

interface TitleBarProps {
  canGoBack: boolean;
  canGoForward: boolean;
  sidebarCollapsed: boolean;
  searchQuery?: string;
  onToggleSidebar: () => void;
  onBack: () => void;
  onForward: () => void;
  onNavigate: (r: Route) => void;
  onOpenPalette: () => void;
  account: AccountInfo;
  onSignIn: () => void;
  daemonRunning: boolean;
}

export const TitleBar = memo(function TitleBar({
  canGoBack,
  canGoForward,
  sidebarCollapsed,
  searchQuery,
  onToggleSidebar,
  onBack,
  onForward,
  onNavigate,
  onOpenPalette,
  account,
  onSignIn,
  daemonRunning,
}: TitleBarProps) {
  const [searchInput, setSearchInput] = useState(searchQuery ?? "");
  const [isMaximized, setIsMaximized] = useState(false);
  const [avatarFailed, setAvatarFailed] = useState<string | null>(null);

  useEffect(() => {
    if (searchQuery !== undefined) {
      setSearchInput(searchQuery);
    }
  }, [searchQuery]);

  useEffect(() => {
    const win = getCurrentWindow();
    win.isMaximized().then(setIsMaximized).catch(() => {});
    const unlistenPromise = win.onResized(() => {
      win.isMaximized().then(setIsMaximized).catch(() => {});
    });
    return () => {
      unlistenPromise.then((u) => u()).catch(() => {});
    };
  }, []);

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    const q = searchInput.trim();
    if (q) {
      onNavigate({ name: "search", query: q });
    } else {
      onNavigate({ name: "search" });
    }
  };

  return (
    <header
      data-tauri-drag-region
      className="h-12 shrink-0 bg-surface-0 border-b border-white/[0.06] flex items-center justify-between px-3 gap-3 select-none"
    >
      {/* Left: Sidebar Toggle + Brand + History Nav */}
      <div className="flex items-center gap-2 min-w-[220px]" data-tauri-drag-region>
        <button
          onClick={onToggleSidebar}
          className="p-1.5 rounded-md text-zinc-400 hover:text-white hover:bg-white/[0.07] transition-colors"
          title={sidebarCollapsed ? "Expand sidebar (Ctrl+B)" : "Collapse sidebar (Ctrl+B)"}
          aria-label={sidebarCollapsed ? "Expand sidebar" : "Collapse sidebar"}
        >
          {sidebarCollapsed ? (
            <PanelLeftOpen className="w-4 h-4" />
          ) : (
            <PanelLeftClose className="w-4 h-4" />
          )}
        </button>

        <button
          onClick={() => onNavigate({ name: "home" })}
          className="flex items-center gap-2 px-1.5 py-1 rounded-md hover:bg-white/[0.06] transition-colors"
          title="YTM Desktop Home"
        >
          <span className="w-6 h-6 rounded-full bg-[#ff0033] flex items-center justify-center shrink-0 relative">
            <span className="w-4 h-4 rounded-full border border-white/80 flex items-center justify-center">
              <span className="w-0 h-0 ml-[1.5px] border-t-[3.5px] border-t-transparent border-b-[3.5px] border-b-transparent border-l-[6px] border-l-white" />
            </span>
          </span>
          <span className="font-brand font-bold tracking-tight text-sm text-white flex items-center gap-1.5">
            <span>YTM</span>
            <span className="text-[0.68rem] font-semibold px-1.5 py-0.5 rounded bg-white/[0.1] text-zinc-200 leading-none">
              Desktop
            </span>
          </span>
        </button>

        <div className="flex items-center gap-0.5 ml-1">
          <button
            onClick={onBack}
            disabled={!canGoBack}
            className="p-1.5 rounded-md text-zinc-400 hover:text-white hover:bg-white/[0.06] disabled:opacity-30 disabled:pointer-events-none transition-colors"
            title="Back (Alt+Left)"
          >
            <ChevronLeft className="w-4 h-4" />
          </button>
          <button
            onClick={onForward}
            disabled={!canGoForward}
            className="p-1.5 rounded-md text-zinc-400 hover:text-white hover:bg-white/[0.06] disabled:opacity-30 disabled:pointer-events-none transition-colors"
            title="Forward (Alt+Right)"
          >
            <ChevronRight className="w-4 h-4" />
          </button>
        </div>
      </div>

      {/* Center: Quick Search */}
      <form
        onSubmit={handleSubmit}
        className="flex-1 max-w-md flex items-center relative"
      >
        <Search className="w-3.5 h-3.5 text-zinc-400 absolute left-3 pointer-events-none" />
        <input
          type="text"
          value={searchInput}
          onChange={(e) => setSearchInput(e.target.value)}
          placeholder="Search songs, albums, artists, podcasts..."
          className="w-full h-8 pl-9 pr-14 rounded-full bg-surface-2 border border-white/[0.1] text-xs text-zinc-100 placeholder:text-zinc-500 focus:border-white/30 focus:bg-surface-3/60 focus:outline-none transition-colors"
        />
        <button
          type="button"
          onClick={onOpenPalette}
          className="absolute right-2 px-1.5 py-0.5 rounded text-[0.68rem] font-medium text-zinc-400 bg-surface-3 border border-white/[0.07] hover:text-zinc-200"
          title="Command Palette (Ctrl+K)"
        >
          Ctrl+K
        </button>
      </form>

      {/* Right: Daemon Pill + Account + Window Controls */}
      <div className="flex items-center gap-2">
        <div
          className="hidden sm:flex items-center gap-1.5 px-2 py-1 rounded-md bg-surface-2 border border-white/[0.05] text-xs text-zinc-400"
          title={
            daemonRunning
              ? "YTM Desktop Background Audio Engine is active"
              : "Connecting to YTM Desktop Background daemon..."
          }
        >
          <span
            className={`w-1.5 h-1.5 rounded-full ${
              daemonRunning ? "bg-emerald-400" : "bg-amber-400 animate-pulse"
            }`}
          />
          <span>{daemonRunning ? "Engine" : "Starting"}</span>
        </div>

        {account.signed_in ? (
          <button
            onClick={() => onNavigate({ name: "settings", tab: "account" })}
            className="flex items-center gap-2 pl-1 pr-2 py-1 rounded-full bg-surface-2 border border-white/[0.08] hover:bg-surface-3 hover:border-white/[0.14] transition-colors"
            title={account.name ?? "Google Account"}
          >
            {account.avatar_url && avatarFailed !== account.avatar_url ? (
              <img
                src={account.avatar_url}
                alt=""
                onError={() => setAvatarFailed(account.avatar_url)}
                className="w-5 h-5 rounded-full object-cover"
              />
            ) : (
              <span className="w-5 h-5 rounded-full bg-accent text-[0.68rem] font-bold flex items-center justify-center text-white">
                {(account.name ?? "U")[0].toUpperCase()}
              </span>
            )}
            <span className="text-xs font-semibold text-zinc-100 max-w-[110px] truncate">
              {account.name ?? "Signed In"}
            </span>
            {account.is_premium && (
              <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-full bg-gradient-to-r from-amber-500/25 via-yellow-400/20 to-amber-500/25 border border-amber-400/45 text-amber-200 text-[9px] font-bold uppercase tracking-wider shrink-0">
                <Crown className="w-2.5 h-2.5 text-amber-300" fill="currentColor" />
                Premium
              </span>
            )}
          </button>
        ) : (
          <button
            onClick={onSignIn}
            className="flex items-center gap-1.5 px-2.5 py-1 rounded-md bg-accent hover:opacity-90 text-xs font-medium text-white transition-opacity"
          >
            <LogIn className="w-3.5 h-3.5" />
            <span>Sign in</span>
          </button>
        )}

        <div className="flex items-center ml-1 border-l border-white/[0.06] pl-1">
          <button
            onClick={() => getCurrentWindow().minimize()}
            className="w-8 h-8 flex items-center justify-center rounded-md text-zinc-400 hover:text-white hover:bg-white/[0.07] transition-colors"
            title="Minimize"
          >
            <Minus className="w-3.5 h-3.5" />
          </button>
          <button
            onClick={() => getCurrentWindow().toggleMaximize()}
            className="w-8 h-8 flex items-center justify-center rounded-md text-zinc-400 hover:text-white hover:bg-white/[0.07] transition-colors"
            title={isMaximized ? "Restore" : "Maximize"}
          >
            {isMaximized ? (
              <Copy className="w-3 h-3" />
            ) : (
              <Square className="w-3 h-3" />
            )}
          </button>
          <button
            onClick={() => getCurrentWindow().close()}
            className="w-8 h-8 flex items-center justify-center rounded-md text-zinc-400 hover:text-white hover:bg-rose-500/80 transition-colors"
            title="Close"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        </div>
      </div>
    </header>
  );
});
