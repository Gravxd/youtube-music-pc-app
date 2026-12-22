import React from "react";
import {
  BarChart3,
  Compass,
  Heart,
  Home,
  LayoutGrid,
  Library,
  ListMusic,
  Plus,
  Search,
  Settings,
  User,
  X,
} from "lucide-react";
import type { Route } from "../types";

export interface BrowserTab {
  id: string;
  title: string;
  route: Route;
}

interface TabBarProps {
  tabs: BrowserTab[];
  activeTabId: string;
  onSelectTab: (id: string) => void;
  onCloseTab: (id: string) => void;
  onNewTab: () => void;
}

function TabIcon({ route }: { route: Route }) {
  const cls = "w-3.5 h-3.5 shrink-0";
  switch (route.name) {
    case "home":
      return <Home className={cls} />;
    case "explore":
      return <Compass className={cls} />;
    case "search":
      return <Search className={cls} />;
    case "library":
      return <Library className={cls} />;
    case "playlist":
      return route.browseId === "VLLM" ? <Heart className={cls} /> : <ListMusic className={cls} />;
    case "artist":
      return <User className={cls} />;
    case "stats":
      return <BarChart3 className={cls} />;
    case "plugins":
      return <LayoutGrid className={cls} />;
    case "settings":
      return <Settings className={cls} />;
  }
}

export function TabBar({
  tabs,
  activeTabId,
  onSelectTab,
  onCloseTab,
  onNewTab,
}: TabBarProps) {
  return (
    <div
      role="tablist"
      aria-label="Open tabs"
      className="h-9 shrink-0 bg-surface-0 border-b border-white/[0.06] px-2 flex items-center gap-1 overflow-x-auto select-none"
    >
      {tabs.map((tab) => {
        const active = tab.id === activeTabId;
        return (
          <div
            key={tab.id}
            role="tab"
            aria-selected={active}
            onClick={() => onSelectTab(tab.id)}
            onMouseDown={(e) => {
              if (e.button === 1) {
                e.preventDefault();
                onCloseTab(tab.id);
              }
            }}
            title={tab.title}
            className={`group flex items-center gap-1.5 h-7 max-w-[200px] min-w-[96px] pl-2.5 pr-1.5 rounded-md text-xs cursor-pointer transition-colors shrink-0 ${
              active
                ? "bg-surface-2 text-white border border-white/[0.09]"
                : "text-zinc-400 hover:text-zinc-200 hover:bg-white/[0.04] border border-transparent"
            }`}
          >
            <span className={active ? "text-accent" : "text-zinc-500 group-hover:text-zinc-300"}>
              <TabIcon route={tab.route} />
            </span>
            <span className="truncate flex-1 font-medium">{tab.title}</span>
            {tabs.length > 1 && (
              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation();
                  onCloseTab(tab.id);
                }}
                aria-label={`Close ${tab.title}`}
                className="p-0.5 rounded text-zinc-500 hover:text-white hover:bg-white/[0.1] opacity-60 group-hover:opacity-100 transition-opacity"
              >
                <X className="w-3 h-3" />
              </button>
            )}
          </div>
        );
      })}

      <button
        type="button"
        onClick={onNewTab}
        title="New tab (Ctrl+T)"
        aria-label="New tab"
        className="w-7 h-7 rounded-md flex items-center justify-center text-zinc-400 hover:text-white hover:bg-white/[0.07] transition-colors shrink-0"
      >
        <Plus className="w-3.5 h-3.5" />
      </button>
    </div>
  );
}
