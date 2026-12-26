import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api } from "./api";
import { compareVersions } from "./changelog";
import { positionStore } from "./positionStore";
import type {
  AccountInfo,
  AppConfig,
  LikeStatus,
  PlayerSnapshot,
  PlaylistSummary,
  PositionTick,
  Route,
  Track,
  UpdateState,
} from "./types";
import { TitleBar } from "./components/TitleBar";
import { TabBar } from "./components/TabBar";
import { Sidebar } from "./components/Sidebar";
import { PlayerBar } from "./components/PlayerBar";
import { RightDrawer, type DrawerTab } from "./components/RightDrawer";
import { TrackContextMenu } from "./components/TrackContextMenu";
import { CommandPalette } from "./components/CommandPalette";
import { HomeView, NewTabContext } from "./components/HomeView";
import { ExploreView } from "./components/ExploreView";
import { SearchView } from "./components/SearchView";
import { CreatePlaylistModal, LibraryView } from "./components/LibraryView";
import { ImportPlaylistModal } from "./components/ImportPlaylistModal";
import { PlaylistView } from "./components/PlaylistView";
import { ArtistView } from "./components/ArtistView";
import { StatsView } from "./components/StatsView";
import { EqModal } from "./components/EqModal";
import { ChangelogModal } from "./components/ChangelogModal";
import { SettingsView } from "./components/SettingsView";
import { PluginsView } from "./components/PluginsView";
import { SetupWizard } from "./components/SetupWizard";
import { NowPlayingOverlay } from "./components/NowPlayingOverlay";
import { extractDominantRgb } from "./utils/colorExtract";

const EMPTY_SNAPSHOT: PlayerSnapshot = {
  daemon_running: false,
  is_playing: false,
  is_buffering: false,
  current_track: null,
  position_secs: 0,
  duration_secs: 0,
  volume: 0.75,
  muted: false,
  shuffle: false,
  repeat: "off",
  autoplay: true,
  queue: [],
  queue_index: null,
  codec_label: null,
  bitrate_kbps: null,
  resolver_label: null,
  loudness_db: null,
  output_device: null,
  last_error: null,
  error_seq: 0,
  queue_notice: null,
  playback_speed: 1.0,
  sleep_timer_ends_at: null,
  sleep_timer_end_of_track: false,
  crossfade_secs: 0,
  revision: 0,
};

const EMPTY_ACCOUNT: AccountInfo = {
  signed_in: false,
  name: null,
  handle: null,
  avatar_url: null,
  is_premium: false,
  cookie_count: 0,
};

interface NavEntry {
  route: Route;
  scrollTop: number;
  title?: string;
}

interface TabState {
  id: string;
  stack: NavEntry[];
  index: number;
}

function sameRoute(a: Route, b: Route): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

function defaultTitleForRoute(route: Route, playlists: PlaylistSummary[]): string {
  switch (route.name) {
    case "home":
      return route.moodTitle ? `Home · ${route.moodTitle}` : "Home";
    case "explore":
      return "Explore";
    case "search":
      return route.query ? `Search: ${route.query}` : "Search";
    case "library":
      if (route.tab === "history") return "History";
      if (route.tab === "liked") return "Liked Songs";
      if (route.tab === "albums") return "Albums";
      if (route.tab === "artists") return "Artists";
      return "Library";
    case "playlist": {
      if (route.browseId === "VLLM") return "Liked Music";
      const match = playlists.find(
        (p) => p.browse_id === route.browseId || p.id === route.browseId
      );
      return match?.title ?? "Playlist";
    }
    case "artist":
      return "Artist";
    case "stats":
      return "Recap & Stats";
    case "plugins":
      return "Plugins";
    case "settings":
      return "Settings";
  }
}

let tabSeq = 1;
function makeTab(route: Route, title?: string): TabState {
  return {
    id: `tab-${tabSeq++}`,
    stack: [{ route, scrollTop: 0, title }],
    index: 0,
  };
}

function parseHexRgb(hexStr: string): string {
  const hex = (hexStr || "#ff0033").replace("#", "");
  if (/^[0-9a-fA-F]{6}$/.test(hex)) {
    const r = parseInt(hex.slice(0, 2), 16);
    const g = parseInt(hex.slice(2, 4), 16);
    const b = parseInt(hex.slice(4, 6), 16);
    return `${r} ${g} ${b}`;
  }
  return "255 0 51";
}

export default function App() {
  const [tabs, setTabs] = useState<TabState[]>(() => [makeTab({ name: "home" })]);
  const [activeTabId, setActiveTabId] = useState<string>(() => "tab-1");
  const mainRef = useRef<HTMLElement>(null);

  const activeTab = useMemo(
    () => tabs.find((t) => t.id === activeTabId) ?? tabs[0],
    [tabs, activeTabId]
  );
  const route = activeTab.stack[activeTab.index]?.route ?? { name: "home" };

  const [snapshot, setSnapshot] = useState<PlayerSnapshot>(EMPTY_SNAPSHOT);
  const [config, setConfig] = useState<AppConfig | null>(null);
  const [showWizard, setShowWizard] = useState(false);
  const [account, setAccount] = useState<AccountInfo>(EMPTY_ACCOUNT);
  const [accountLoaded, setAccountLoaded] = useState(false);
  const [playlists, setPlaylists] = useState<PlaylistSummary[]>([]);
  const [playlistsLoaded, setPlaylistsLoaded] = useState(false);
  const [appVersion, setAppVersion] = useState("0.3.1");
  const [previousVersion, setPreviousVersion] = useState<string | null>(null);
  const [changelogOpen, setChangelogOpen] = useState(false);
  const [githubUrl, setGithubUrl] = useState("https://github.com/Gravxd/youtube-music-pc-app");
  const [updateState, setUpdateState] = useState<UpdateState>({ state: "idle" });
  const [sidebarCollapsed, setSidebarCollapsed] = useState(() => {
    try {
      return localStorage.getItem("ytmv2_sidebar_collapsed") === "1";
    } catch {
      return false;
    }
  });
  const [drawerTab, setDrawerTab] = useState<DrawerTab | null>("queue");
  const [showEq, setShowEq] = useState(false);
  const [showPalette, setShowPalette] = useState(false);
  const [creatingPlaylist, setCreatingPlaylist] = useState(false);
  const [importModal, setImportModal] = useState<{
    targetPlaylistId?: string | null;
    sourceUrl?: string | null;
    autoStartSync?: boolean;
  } | null>(null);
  const [playlistRefreshSeq, setPlaylistRefreshSeq] = useState(0);
  const [nowPlayingOpen, setNowPlayingOpen] = useState(false);
  const [toast, setToast] = useState<string | null>(null);
  const [likeOverrides, setLikeOverrides] = useState<Record<string, LikeStatus>>({});
  const [removedTrackEvent, setRemovedTrackEvent] = useState<{
    playlistId: string;
    setVideoId: string;
    seq: number;
  } | null>(null);
  const [ctxMenu, setCtxMenu] = useState<{
    x: number;
    y: number;
    track: Track;
    playlistId?: string;
  } | null>(null);

  const artworkRgbCacheRef = useRef<Map<string, [number, number, number]>>(new Map());
  const snapshotRevisionRef = useRef(0);
  const resyncInFlightRef = useRef(false);

  const notify = useCallback((msg: string) => {
    setToast(msg);
  }, []);

  const applySnapshot = useCallback((next: PlayerSnapshot) => {
    setSnapshot((prev) => {
      // Allow instant SQLite cold-boot preview to populate PlayerBar before daemon connects
      if (!next.daemon_running) {
        if (!prev.current_track && next.current_track) {
          positionStore.syncFromSnapshot(next);
          return next;
        }
        return { ...prev, daemon_running: false, is_playing: false, is_buffering: false };
      }
      // Reject stale out-of-order snapshots (allow reset when daemon restarts at low revision)
      const daemonRestarted = !prev.daemon_running || (next.revision <= 3 && prev.revision > 10);
      if (!daemonRestarted && next.revision < prev.revision) {
        return prev;
      }
      snapshotRevisionRef.current = next.revision;
      positionStore.syncFromSnapshot(next);
      return next;
    });
  }, []);

  useEffect(() => {
    if (!toast) return;
    const t = setTimeout(() => setToast(null), 3200);
    return () => clearTimeout(t);
  }, [toast]);

  const navigate = useCallback(
    (next: Route) => {
      const curScroll = mainRef.current?.scrollTop ?? 0;
      setTabs((prev) =>
        prev.map((tab) => {
          if (tab.id !== activeTabId) return tab;
          const current = tab.stack[tab.index];
          if (current && sameRoute(current.route, next)) return tab;
          const updatedStack = tab.stack.slice(0, tab.index + 1);
          if (updatedStack[tab.index]) {
            updatedStack[tab.index] = {
              ...updatedStack[tab.index],
              scrollTop: curScroll,
            };
          }
          updatedStack.push({ route: next, scrollTop: 0 });
          return { ...tab, stack: updatedStack, index: updatedStack.length - 1 };
        })
      );
      requestAnimationFrame(() => {
        if (mainRef.current) mainRef.current.scrollTop = 0;
      });
    },
    [activeTabId]
  );

  const openInNewTab = useCallback(
    (next: Route, title?: string) => {
      const curScroll = mainRef.current?.scrollTop ?? 0;
      const created = makeTab(next, title);
      setTabs((prev) => [
        ...prev.map((tab) => {
          if (tab.id !== activeTabId) return tab;
          const stack = [...tab.stack];
          if (stack[tab.index]) {
            stack[tab.index] = { ...stack[tab.index], scrollTop: curScroll };
          }
          return { ...tab, stack };
        }),
        created,
      ]);
      setActiveTabId(created.id);
      requestAnimationFrame(() => {
        if (mainRef.current) mainRef.current.scrollTop = 0;
      });
    },
    [activeTabId]
  );

  const selectTab = useCallback(
    (targetId: string) => {
      if (targetId === activeTabId) return;
      const curScroll = mainRef.current?.scrollTop ?? 0;
      let targetScroll = 0;
      setTabs((prev) =>
        prev.map((tab) => {
          if (tab.id === activeTabId) {
            const stack = [...tab.stack];
            if (stack[tab.index]) {
              stack[tab.index] = { ...stack[tab.index], scrollTop: curScroll };
            }
            return { ...tab, stack };
          }
          if (tab.id === targetId) {
            targetScroll = tab.stack[tab.index]?.scrollTop ?? 0;
          }
          return tab;
        })
      );
      setActiveTabId(targetId);
      requestAnimationFrame(() => {
        if (mainRef.current) mainRef.current.scrollTop = targetScroll;
      });
    },
    [activeTabId]
  );

  const closeTab = useCallback(
    (targetId: string) => {
      setTabs((prev) => {
        if (prev.length <= 1) {
          const reset = makeTab({ name: "home" });
          setActiveTabId(reset.id);
          return [reset];
        }
        const idx = prev.findIndex((t) => t.id === targetId);
        if (idx < 0) return prev;
        const remaining = prev.filter((t) => t.id !== targetId);
        if (targetId === activeTabId) {
          const nextTab = remaining[Math.min(idx, remaining.length - 1)];
          setActiveTabId(nextTab.id);
          const scrollTop = nextTab.stack[nextTab.index]?.scrollTop ?? 0;
          requestAnimationFrame(() => {
            if (mainRef.current) mainRef.current.scrollTop = scrollTop;
          });
        }
        return remaining;
      });
    },
    [activeTabId]
  );

  const updateActiveTabTitle = useCallback(
    (title: string) => {
      setTabs((prev) =>
        prev.map((tab) => {
          if (tab.id !== activeTabId) return tab;
          const cur = tab.stack[tab.index];
          if (!cur || cur.title === title) return tab;
          const stack = [...tab.stack];
          stack[tab.index] = { ...cur, title };
          return { ...tab, stack };
        })
      );
    },
    [activeTabId]
  );

  const goBack = useCallback(() => {
    const curScroll = mainRef.current?.scrollTop ?? 0;
    setTabs((prev) =>
      prev.map((tab) => {
        if (tab.id !== activeTabId || tab.index <= 0) return tab;
        const stack = [...tab.stack];
        stack[tab.index] = { ...stack[tab.index], scrollTop: curScroll };
        const nextIdx = tab.index - 1;
        const targetScroll = stack[nextIdx]?.scrollTop ?? 0;
        requestAnimationFrame(() => {
          if (mainRef.current) mainRef.current.scrollTop = targetScroll;
        });
        return { ...tab, stack, index: nextIdx };
      })
    );
  }, [activeTabId]);

  const goForward = useCallback(() => {
    const curScroll = mainRef.current?.scrollTop ?? 0;
    setTabs((prev) =>
      prev.map((tab) => {
        if (tab.id !== activeTabId || tab.index >= tab.stack.length - 1) return tab;
        const stack = [...tab.stack];
        stack[tab.index] = { ...stack[tab.index], scrollTop: curScroll };
        const nextIdx = tab.index + 1;
        const targetScroll = stack[nextIdx]?.scrollTop ?? 0;
        requestAnimationFrame(() => {
          if (mainRef.current) mainRef.current.scrollTop = targetScroll;
        });
        return { ...tab, stack, index: nextIdx };
      })
    );
  }, [activeTabId]);

  const refreshPlaylists = useCallback(
    async (force = false) => {
      try {
        const list = await api.getLibraryPlaylists(force);
        setPlaylists(list);
      } catch (err) {
        if (force) {
          notify(`Couldn't refresh playlists: ${String(err)}`);
        }
      } finally {
        setPlaylistsLoaded(true);
      }
    },
    [notify]
  );

  // Sync daemon's active track like status into shared likeOverrides
  useEffect(() => {
    const cur = snapshot.current_track;
    if (!cur) return;
    setLikeOverrides((prev) =>
      prev[cur.video_id] === cur.like_status ? prev : { ...prev, [cur.video_id]: cur.like_status }
    );
  }, [snapshot.current_track?.video_id, snapshot.current_track?.like_status]);

  const recordLikeOverride = useCallback((videoId: string, status: LikeStatus) => {
    setLikeOverrides((prev) => ({ ...prev, [videoId]: status }));
  }, []);

  // Initial load + graceful window reveal + live daemon SSE bridge
  useEffect(() => {
    const bootStartedAt = performance.now();
    requestAnimationFrame(() => {
      requestAnimationFrame(() => {
        api.revealMainWindow().catch(() => {});
      });
    });

    const dismissBootSplash = () => {
      const el = document.getElementById("boot-splash");
      if (!el || el.classList.contains("boot-splash-hide")) return;
      const elapsed = performance.now() - bootStartedAt;
      const wait = Math.max(0, 60 - elapsed);
      window.setTimeout(() => {
        el.classList.add("boot-splash-hide");
        window.setTimeout(() => el.remove(), 160);
      }, wait);
    };

    const splashCeiling = window.setTimeout(dismissBootSplash, 500);

    Promise.allSettled([
      api.getConfig().then(setConfig),
      api.getPlayerSnapshot().then(applySnapshot),
      api
        .getAccountInfo()
        .then((acct) => {
          setAccount(acct);
          setAccountLoaded(true);
          if (!acct.signed_in) {
            setPlaylists([]);
            setPlaylistsLoaded(true);
          }
        })
        .catch(() => {
          setAccountLoaded(true);
        }),
      refreshPlaylists(false),
    ]).finally(() => {
      window.clearTimeout(splashCeiling);
      dismissBootSplash();
    });

    api
      .getAppVersion()
      .then((ver) => {
        setAppVersion(ver);
        try {
          const seenKey = "ytmv2.lastSeenVersion";
          const seen = localStorage.getItem(seenKey);
          if (!seen) {
            localStorage.setItem(seenKey, ver);
          } else if (compareVersions(ver, seen) > 0) {
            setPreviousVersion(seen);
            setChangelogOpen(true);
            localStorage.setItem(seenKey, ver);
          } else if (seen !== ver) {
            // Silently sync stored version on downgrade without showing a "What's New" modal
            localStorage.setItem(seenKey, ver);
          }
        } catch {
          // ignore storage errors
        }
      })
      .catch(() => {});
    api.getGithubUrl().then(setGithubUrl).catch(() => {});
    api.getUpdateState().then(setUpdateState).catch(() => {});

    const resyncSnapshot = () => {
      if (resyncInFlightRef.current) return;
      resyncInFlightRef.current = true;
      api
        .getPlayerSnapshot()
        .then((snap) => {
          // Ignore transient offline fallback snapshots on focus/tick resyncs; SSE reports real disconnects
          if (snap.daemon_running) {
            applySnapshot(snap);
          }
        })
        .catch(() => {})
        .finally(() => {
          resyncInFlightRef.current = false;
        });
    };

    const unlistenSnap = listen<PlayerSnapshot>("daemon-snapshot", (ev) => {
      applySnapshot(ev.payload);
    });
    const unlistenPos = listen<PositionTick>("daemon-position", (ev) => {
      positionStore.updateTick(ev.payload);
      // If a snapshot event was missed while backgrounded, pull fresh state immediately
      if (ev.payload.revision > snapshotRevisionRef.current) {
        resyncSnapshot();
      }
    });
    const onFocus = () => resyncSnapshot();
    const onVisibility = () => {
      if (!document.hidden) resyncSnapshot();
    };
    window.addEventListener("focus", onFocus);
    document.addEventListener("visibilitychange", onVisibility);
    const unlistenUpdate = listen<UpdateState>("update-state", (ev) => {
      setUpdateState(ev.payload);
    });
    const unlistenAuth = listen<AccountInfo>("auth-changed", (ev) => {
      setAccount(ev.payload);
      setAccountLoaded(true);
      if (ev.payload.signed_in) {
        notify(`Signed in as ${ev.payload.name ?? "Google Account"}`);
        setPlaylistsLoaded(false);
        void refreshPlaylists(true);
      } else {
        setPlaylists([]);
        setPlaylistsLoaded(true);
        setLikeOverrides({});
        notify("Signed out");
      }
    });
    const unlistenAuthErr = listen<string>("auth-error", (ev) => {
      notify(`Sign-in error: ${ev.payload}`);
    });
    const unlistenAutoSync = listen<{
      playlist_id: string;
      browse_id: string;
      source_title: string;
      source_kind: string;
      added_count: number;
    }>("playlist-auto-synced", (ev) => {
      const p = ev.payload;
      const src = p.source_kind === "apple_music" ? "Apple Music" : "Spotify";
      notify(
        `Auto-synced ${p.added_count} new track${p.added_count === 1 ? "" : "s"} from ${src}`
      );
      setPlaylistRefreshSeq((s) => s + 1);
      void refreshPlaylists(true);
    });
    const unlistenPlaylistsUpdated = listen<PlaylistSummary[]>("playlists-updated", (ev) => {
      if (Array.isArray(ev.payload) && ev.payload.length > 0) {
        setPlaylists(ev.payload);
        setPlaylistsLoaded(true);
      }
    });

    return () => {
      window.removeEventListener("focus", onFocus);
      document.removeEventListener("visibilitychange", onVisibility);
      unlistenSnap.then((u) => u()).catch(() => {});
      unlistenPos.then((u) => u()).catch(() => {});
      unlistenUpdate.then((u) => u()).catch(() => {});
      unlistenAuth.then((u) => u()).catch(() => {});
      unlistenAuthErr.then((u) => u()).catch(() => {});
      unlistenAutoSync.then((u) => u()).catch(() => {});
      unlistenPlaylistsUpdated.then((u) => u()).catch(() => {});
    };
  }, [applySnapshot, notify, refreshPlaylists]);

  // Apply accessibility / theme preferences to document root
  useEffect(() => {
    if (!config) return;
    const root = document.documentElement;
    root.style.fontSize = `${(18 * (config.ui_scale || 1)).toFixed(2)}px`;
    const accentHex = config.accent_color || "#ff0033";
    const rgb = parseHexRgb(accentHex);
    root.style.setProperty("--ytm-accent", accentHex);
    root.style.setProperty("--ytm-accent-rgb", rgb);
    root.style.setProperty("--ytm-accent-soft", `rgba(${rgb.replace(/ /g, ", ")}, 0.14)`);
    if (!config.dynamic_accent) {
      root.style.setProperty("--ytm-ambient-rgb", rgb);
    }
    root.classList.toggle("reduced-motion", !!config.reduced_motion);
    root.classList.toggle("high-contrast", !!config.high_contrast_borders);
  }, [config]);

  // Dynamic album-art ambient tinting
  const currentVideoId = snapshot.current_track?.video_id ?? null;
  useEffect(() => {
    if (!config) return;
    const root = document.documentElement;
    const fallbackRgb = parseHexRgb(config.accent_color || "#ff0033");

    if (!config.dynamic_accent || !currentVideoId) {
      root.style.setProperty("--ytm-ambient-rgb", fallbackRgb);
      return;
    }

    const cached = artworkRgbCacheRef.current.get(currentVideoId);
    if (cached) {
      root.style.setProperty("--ytm-ambient-rgb", `${cached[0]} ${cached[1]} ${cached[2]}`);
      return;
    }

    let cancelled = false;
    api
      .getCurrentArtworkDataUrl()
      .then((dataUrl) => (dataUrl ? extractDominantRgb(dataUrl) : null))
      .then((rgb) => {
        if (cancelled) return;
        if (rgb) {
          if (artworkRgbCacheRef.current.size >= 40) {
            const oldest = artworkRgbCacheRef.current.keys().next().value;
            if (oldest) artworkRgbCacheRef.current.delete(oldest);
          }
          artworkRgbCacheRef.current.set(currentVideoId, rgb);
          root.style.setProperty("--ytm-ambient-rgb", `${rgb[0]} ${rgb[1]} ${rgb[2]}`);
        } else {
          root.style.setProperty("--ytm-ambient-rgb", fallbackRgb);
        }
      })
      .catch(() => {
        if (!cancelled) root.style.setProperty("--ytm-ambient-rgb", fallbackRgb);
      });

    return () => {
      cancelled = true;
    };
  }, [config?.dynamic_accent, config?.accent_color, currentVideoId]);

  // Surface daemon playback errors (using error_seq so repeated identical errors still toast) and queue/timer notices
  useEffect(() => {
    if (snapshot.last_error) {
      notify(snapshot.last_error);
    }
  }, [snapshot.error_seq, snapshot.last_error, notify]);

  useEffect(() => {
    if (snapshot.queue_notice) {
      notify(snapshot.queue_notice);
    }
  }, [snapshot.queue_notice, notify]);

  const toggleSidebar = useCallback(() => {
    setSidebarCollapsed((prev) => {
      const next = !prev;
      try {
        localStorage.setItem("ytmv2_sidebar_collapsed", next ? "1" : "0");
      } catch {
        // ignore storage errors
      }
      return next;
    });
  }, []);

  // Global in-app keyboard + mouse side-button shortcuts
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const el = e.target as HTMLElement | null;
      const tag = el?.tagName;
      const role = el?.getAttribute("role");
      const inInteractive =
        tag === "INPUT" ||
        tag === "TEXTAREA" ||
        tag === "SELECT" ||
        tag === "BUTTON" ||
        tag === "A" ||
        tag === "SUMMARY" ||
        role === "button" ||
        role === "switch" ||
        role === "slider" ||
        Boolean(el?.isContentEditable);

      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setShowPalette((v) => !v);
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "b") {
        e.preventDefault();
        toggleSidebar();
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "t") {
        e.preventDefault();
        openInNewTab({ name: "home" }, "Home");
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "w") {
        e.preventDefault();
        closeTab(activeTabId);
        return;
      }
      if (e.ctrlKey && e.key === "Tab" && tabs.length > 1) {
        e.preventDefault();
        const curIdx = tabs.findIndex((t) => t.id === activeTabId);
        const dir = e.shiftKey ? -1 : 1;
        const nextIdx = (curIdx + dir + tabs.length) % tabs.length;
        selectTab(tabs[nextIdx].id);
        return;
      }
      if ((e.altKey && e.key === "ArrowLeft") || e.key === "BrowserBack") {
        e.preventDefault();
        goBack();
        return;
      }
      if ((e.altKey && e.key === "ArrowRight") || e.key === "BrowserForward") {
        e.preventDefault();
        goForward();
        return;
      }
      if (!inInteractive && !e.ctrlKey && !e.metaKey && !e.altKey && e.key.toLowerCase() === "f") {
        if (snapshot.current_track) {
          e.preventDefault();
          setNowPlayingOpen((v) => !v);
        }
        return;
      }
      if (!inInteractive && e.code === "Space") {
        e.preventDefault();
        api.sendCommand({ type: "toggle_play" }).then(applySnapshot).catch(() => {});
      }
    };
    const onMouseUp = (e: MouseEvent) => {
      if (e.button === 3) {
        e.preventDefault();
        goBack();
      } else if (e.button === 4) {
        e.preventDefault();
        goForward();
      }
    };
    const onAuxClick = (e: MouseEvent) => {
      if (e.button === 3 || e.button === 4) {
        e.preventDefault();
      }
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("mouseup", onMouseUp);
    window.addEventListener("auxclick", onAuxClick);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("mouseup", onMouseUp);
      window.removeEventListener("auxclick", onAuxClick);
    };
  }, [
    applySnapshot,
    goBack,
    goForward,
    toggleSidebar,
    openInNewTab,
    closeTab,
    selectTab,
    activeTabId,
    tabs,
    snapshot.current_track,
  ]);

  const sendCmd = useCallback(
    (cmd: Parameters<typeof api.sendCommand>[0]) =>
      api
        .sendCommand(cmd)
        .then(applySnapshot)
        .catch((err) => notify(String(err))),
    [applySnapshot, notify]
  );

  const handlePlayTrack = useCallback(
    (track: Track, context?: Track[], startIndex?: number, shuffle?: boolean) => {
      void sendCmd({
        type: "play_track",
        track,
        context_tracks: context,
        start_index: startIndex,
        shuffle,
      });
    },
    [sendCmd]
  );

  const handleStartRadio = useCallback(
    (track: Track) => {
      void sendCmd({ type: "start_radio", track });
    },
    [sendCmd]
  );

  const handleSaveConfig = useCallback(
    async (next: AppConfig) => {
      setConfig(next);
      try {
        await api.saveConfig(next);
      } catch (e) {
        notify(`Failed saving settings: ${String(e)}`);
      }
    },
    [notify]
  );

  const handleCompleteWizard = useCallback(
    async (saved: AppConfig) => {
      await handleSaveConfig(saved);
      setShowWizard(false);
    },
    [handleSaveConfig]
  );

  const handleSignIn = useCallback(() => {
    api.startGoogleLogin().catch((e) => notify(String(e)));
  }, [notify]);

  const handleSignOut = useCallback(() => {
    api.signOut().catch((e) => notify(String(e)));
  }, [notify]);

  const handleOpenContextMenu = useCallback(
    (e: React.MouseEvent, track: Track, playlistId?: string) => {
      e.preventDefault();
      e.stopPropagation();
      setCtxMenu({ x: e.clientX, y: e.clientY, track, playlistId });
    },
    []
  );

  const handleDropTrackToPlaylist = useCallback(
    (playlistId: string, playlistTitle: string, track: Track) => {
      api
        .addToPlaylist(playlistId, track.video_id)
        .then(() => notify(`Added "${track.title}" to ${playlistTitle}`))
        .catch((e) => notify(`Couldn't add to playlist: ${String(e)}`));
    },
    [notify]
  );

  const handleOpenMiniPlayer = useCallback(() => {
    api.openMiniPlayer().catch((e) => notify(`Couldn't open Mini-Player: ${String(e)}`));
  }, [notify]);

  const handleInstallUpdate = useCallback(() => {
    api.installUpdate().catch((e) => notify(`Update failed: ${String(e)}`));
  }, [notify]);

  const handleCheckUpdates = useCallback(() => {
    api
      .checkForUpdates()
      .then(setUpdateState)
      .catch((e) => notify(`Update check failed: ${String(e)}`));
  }, [notify]);

  const handleStarGitHub = useCallback(() => {
    api.openExternalUrl(githubUrl).catch((e) => notify(String(e)));
  }, [githubUrl, notify]);

  const handleToggleDrawer = useCallback((tab: "queue" | "lyrics") => {
    setDrawerTab((cur) => (cur === tab ? null : tab));
  }, []);

  const handleCloseDrawer = useCallback(() => setDrawerTab(null), []);
  const handleOpenEq = useCallback(() => setShowEq(true), []);
  const handleOpenPalette = useCallback(() => setShowPalette(true), []);
  const handleCreatePlaylist = useCallback(() => setCreatingPlaylist(true), []);
  const handleOpenImport = useCallback(
    (targetPlaylistId?: string | null, sourceUrl?: string | null, autoStartSync = false) => {
      if (!account.signed_in) {
        notify("Sign in with your Google account to import playlists");
        return;
      }
      setImportModal({ targetPlaylistId, sourceUrl, autoStartSync });
    },
    [account.signed_in, notify]
  );
  const handleTogglePlay = useCallback(() => void sendCmd({ type: "toggle_play" }), [sendCmd]);
  const handleNext = useCallback(() => void sendCmd({ type: "next" }), [sendCmd]);
  const handlePrev = useCallback(() => void sendCmd({ type: "previous" }), [sendCmd]);
  const handleSeek = useCallback(
    (position_secs: number) => {
      positionStore.seekOptimistic(position_secs);
      void sendCmd({ type: "seek", position_secs });
    },
    [sendCmd]
  );
  const handleVolume = useCallback((volume: number) => sendCmd({ type: "set_volume", volume }), [sendCmd]);
  const handleToggleMute = useCallback(() => void sendCmd({ type: "toggle_mute" }), [sendCmd]);
  const handleToggleShuffle = useCallback(() => void sendCmd({ type: "toggle_shuffle" }), [sendCmd]);
  const handleCycleRepeat = useCallback(() => void sendCmd({ type: "cycle_repeat" }), [sendCmd]);
  const handleToggleLike = useCallback(() => void sendCmd({ type: "toggle_like" }), [sendCmd]);
  const handleDislike = useCallback(() => {
    const cur = snapshot.current_track;
    if (!cur) return;
    const effective = likeOverrides[cur.video_id] ?? cur.like_status;
    const next: LikeStatus = effective === "disliked" ? "indifferent" : "disliked";
    void sendCmd({ type: "set_like_status", video_id: cur.video_id, status: next });
  }, [likeOverrides, sendCmd, snapshot.current_track]);

  const handlePlayQueueIndex = useCallback(
    (index: number) => void sendCmd({ type: "play_queue_index", index }),
    [sendCmd]
  );
  const handleRemoveQueueItem = useCallback(
    (index: number) => void sendCmd({ type: "remove_from_queue", index }),
    [sendCmd]
  );
  const handleMoveQueueItem = useCallback(
    (from: number, to: number) => void sendCmd({ type: "move_queue_item", from, to }),
    [sendCmd]
  );
  const handleClearQueue = useCallback(() => void sendCmd({ type: "clear_queue" }), [sendCmd]);
  const handleToggleAutoplay = useCallback(
    (enabled: boolean) => {
      setConfig((prev) => (prev ? { ...prev, autoplay_radio: enabled } : prev));
      void sendCmd({ type: "set_autoplay", enabled });
    },
    [sendCmd]
  );

  const tabBarItems = useMemo(
    () =>
      tabs.map((t) => {
        const cur = t.stack[t.index];
        const r = cur?.route ?? { name: "home" };
        return {
          id: t.id,
          route: r,
          title: cur?.title ?? defaultTitleForRoute(r, playlists),
        };
      }),
    [tabs, playlists]
  );

  const inSetupWizard = Boolean(config && (!config.setup_completed || showWizard));

  if (inSetupWizard && config) {
    return (
      <div className="h-screen w-screen flex flex-col bg-surface-0 text-zinc-100 overflow-hidden">
        <TitleBar
          canGoBack={false}
          canGoForward={false}
          sidebarCollapsed={false}
          onToggleSidebar={() => {}}
          onBack={() => {}}
          onForward={() => {}}
          onNavigate={() => {}}
          onOpenPalette={() => {}}
          account={account}
          onSignIn={handleSignIn}
          daemonRunning={snapshot.daemon_running}
        />
        <SetupWizard
          initialConfig={config}
          account={account}
          onSignIn={handleSignIn}
          onComplete={handleCompleteWizard}
          onNotify={notify}
        />
        {toast && (
          <div
            role="status"
            aria-live="polite"
            className="fixed bottom-6 right-5 z-50 px-3.5 py-2 rounded-lg bg-surface-3 border border-white/[0.12] shadow-xl text-xs text-zinc-100 max-w-sm"
          >
            {toast}
          </div>
        )}
      </div>
    );
  }

  return (
    <NewTabContext.Provider value={openInNewTab}>
      <div className="h-screen w-screen flex flex-col bg-surface-1 text-zinc-100 overflow-hidden">
        <TitleBar
          canGoBack={activeTab.index > 0}
          canGoForward={activeTab.index < activeTab.stack.length - 1}
          sidebarCollapsed={sidebarCollapsed}
          searchQuery={route.name === "search" ? route.query ?? "" : undefined}
          onToggleSidebar={toggleSidebar}
          onBack={goBack}
          onForward={goForward}
          onNavigate={navigate}
          onOpenPalette={handleOpenPalette}
          account={account}
          config={config}
          onSignIn={handleSignIn}
          daemonRunning={snapshot.daemon_running}
        />

        <TabBar
          tabs={tabBarItems}
          activeTabId={activeTab.id}
          onSelectTab={selectTab}
          onCloseTab={closeTab}
          onNewTab={() => openInNewTab({ name: "home" }, "Home")}
        />

        <div className="flex-1 flex min-h-0 overflow-hidden">
          <Sidebar
            route={route}
            playlists={playlists}
            playlistsLoaded={playlistsLoaded}
            account={account}
            accountLoaded={accountLoaded}
            appVersion={appVersion}
            updateState={updateState}
            collapsed={sidebarCollapsed}
            onNavigate={navigate}
            onOpenInNewTab={openInNewTab}
            onDropTrackToPlaylist={handleDropTrackToPlaylist}
            onCreatePlaylist={handleCreatePlaylist}
            onInstallUpdate={handleInstallUpdate}
            onStarGitHub={handleStarGitHub}
          />

          <main ref={mainRef} className="flex-1 min-w-0 overflow-y-auto">
            {route.name === "home" && (
              <HomeView
                route={route}
                account={account}
                config={config}
                accountLoaded={accountLoaded}
                currentVideoId={currentVideoId}
                isPlaying={snapshot.is_playing}
                onNavigate={navigate}
                onPlayTrack={handlePlayTrack}
                onOpenContextMenu={handleOpenContextMenu}
                onSignIn={handleSignIn}
              />
            )}
            {route.name === "explore" && (
              <ExploreView
                currentVideoId={currentVideoId}
                isPlaying={snapshot.is_playing}
                onNavigate={navigate}
                onPlayTrack={handlePlayTrack}
                onOpenContextMenu={handleOpenContextMenu}
              />
            )}
            {route.name === "search" && (
              <SearchView
                initialQuery={route.query}
                currentVideoId={currentVideoId}
                isPlaying={snapshot.is_playing}
                onNavigate={navigate}
                onPlayTrack={handlePlayTrack}
                onOpenContextMenu={handleOpenContextMenu}
              />
            )}
            {route.name === "library" && (
              <LibraryView
                initialTab={route.tab}
                account={account}
                accountLoaded={accountLoaded}
                playlists={playlists}
                playlistsLoaded={playlistsLoaded}
                currentVideoId={currentVideoId}
                isPlaying={snapshot.is_playing}
                likeOverrides={likeOverrides}
                onLikeChanged={recordLikeOverride}
                onRefreshPlaylists={() => refreshPlaylists(true)}
                onOpenImport={() => handleOpenImport(null, null, false)}
                onNavigate={navigate}
                onPlayTrack={handlePlayTrack}
                onOpenContextMenu={handleOpenContextMenu}
                onSignIn={handleSignIn}
                onNotify={notify}
              />
            )}
            {route.name === "playlist" && (
              <PlaylistView
                browseId={route.browseId}
                refreshSeq={playlistRefreshSeq}
                currentVideoId={currentVideoId}
                isPlaying={snapshot.is_playing}
                likeOverrides={likeOverrides}
                onLikeChanged={recordLikeOverride}
                removedTrackEvent={removedTrackEvent}
                onNavigate={navigate}
                onPlayTrack={handlePlayTrack}
                onOpenContextMenu={handleOpenContextMenu}
                onNotify={notify}
                onPlaylistsChanged={() => refreshPlaylists(true)}
                onOpenSync={(pid, url, autoStart) =>
                  handleOpenImport(pid, url ?? null, Boolean(autoStart))
                }
                onTitleResolved={updateActiveTabTitle}
              />
            )}
            {route.name === "artist" && (
              <ArtistView
                browseId={route.browseId}
                account={account}
                currentVideoId={currentVideoId}
                isPlaying={snapshot.is_playing}
                onNavigate={navigate}
                onPlayTrack={handlePlayTrack}
                onStartRadio={handleStartRadio}
                onOpenContextMenu={handleOpenContextMenu}
                onNotify={notify}
                onTitleResolved={updateActiveTabTitle}
              />
            )}
            {route.name === "stats" && (
              <StatsView
                currentVideoId={currentVideoId}
                onNavigate={navigate}
                onPlayTrack={handlePlayTrack}
              />
            )}
            {route.name === "plugins" && (
              <PluginsView
                daemonRunning={snapshot.daemon_running}
                onNotify={notify}
              />
            )}
            {route.name === "settings" && config && (
              <SettingsView
                initialTab={route.tab}
                config={config}
                account={account}
                appVersion={appVersion}
                updateState={updateState}
                onTabChange={(tab) => navigate({ name: "settings", tab })}
                onSaveConfig={handleSaveConfig}
                onSignIn={handleSignIn}
                onSignOut={handleSignOut}
                onCheckUpdates={handleCheckUpdates}
                onInstallUpdate={handleInstallUpdate}
                onOpenChangelog={() => {
                  setPreviousVersion(null);
                  setChangelogOpen(true);
                }}
                onRerunWizard={() => setShowWizard(true)}
                onStarGitHub={handleStarGitHub}
                onNotify={notify}
              />
            )}
          </main>

          {drawerTab && (
            <RightDrawer
              tab={drawerTab}
              snapshot={snapshot}
              onChangeTab={setDrawerTab}
              onClose={handleCloseDrawer}
              onPlayQueueIndex={handlePlayQueueIndex}
              onRemoveQueueItem={handleRemoveQueueItem}
              onMoveQueueItem={handleMoveQueueItem}
              onClearQueue={handleClearQueue}
              onToggleAutoplay={handleToggleAutoplay}
              onPlayTrack={handlePlayTrack}
              onSeek={handleSeek}
              onNavigate={navigate}
            />
          )}
        </div>

        <PlayerBar
          snapshot={snapshot}
          likeOverride={currentVideoId ? likeOverrides[currentVideoId] : undefined}
          drawerTab={drawerTab}
          eqEnabled={!!config?.eq.enabled}
          onToggleDrawer={handleToggleDrawer}
          onOpenEq={handleOpenEq}
          onOpenMiniPlayer={handleOpenMiniPlayer}
          onOpenNowPlaying={() => setNowPlayingOpen(true)}
          onTogglePlay={handleTogglePlay}
          onNext={handleNext}
          onPrev={handlePrev}
          onSeek={handleSeek}
          onVolume={handleVolume}
          onToggleMute={handleToggleMute}
          onToggleShuffle={handleToggleShuffle}
          onCycleRepeat={handleCycleRepeat}
          onToggleLike={handleToggleLike}
          onDislike={handleDislike}
          onSetSpeed={(speed) => sendCmd({ type: "set_playback_speed", speed })}
          onSetSleepTimer={(minutes, endOfTrack) =>
            sendCmd({
              type: "set_sleep_timer",
              minutes,
              end_of_track: Boolean(endOfTrack),
            })
          }
          onNavigate={navigate}
        />

        {nowPlayingOpen && (
          <NowPlayingOverlay
            snapshot={snapshot}
            likeOverride={currentVideoId ? likeOverrides[currentVideoId] : undefined}
            onClose={() => setNowPlayingOpen(false)}
            onTogglePlay={handleTogglePlay}
            onNext={handleNext}
            onPrev={handlePrev}
            onSeek={handleSeek}
            onVolume={handleVolume}
            onToggleMute={handleToggleMute}
            onToggleShuffle={handleToggleShuffle}
            onCycleRepeat={handleCycleRepeat}
            onToggleLike={handleToggleLike}
            onDislike={handleDislike}
            onNavigate={navigate}
          />
        )}

        {showEq && config && (
          <EqModal
            config={config}
            onClose={() => setShowEq(false)}
            onSaveConfig={handleSaveConfig}
          />
        )}

        {creatingPlaylist && (
          <CreatePlaylistModal
            onClose={() => setCreatingPlaylist(false)}
            onCreated={(title) => {
              setCreatingPlaylist(false);
              notify(`Created "${title}"`);
              void refreshPlaylists(true);
            }}
          />
        )}

        {importModal && (
          <ImportPlaylistModal
            playlists={playlists}
            initialTargetPlaylistId={importModal.targetPlaylistId}
            initialUrl={importModal.sourceUrl}
            autoStartSync={importModal.autoStartSync}
            onClose={() => setImportModal(null)}
            onCompleted={({
              playlistId,
              browseId,
              title,
              thumbnailUrl,
              addedCount,
              skippedDuplicates,
              isSync,
            }) => {
              setImportModal(null);
              const msg = isSync
                ? addedCount > 0
                  ? `Synced ${addedCount} new track${addedCount === 1 ? "" : "s"} into "${title}"${skippedDuplicates > 0 ? ` (${skippedDuplicates} already present)` : ""}`
                  : `"${title}" is already up to date`
                : `Imported "${title}" (${addedCount} track${addedCount === 1 ? "" : "s"})`;
              notify(msg);

              // Show the newly created playlist in the sidebar immediately without waiting on YouTube indexing
              if (!isSync) {
                const optimistic: PlaylistSummary = {
                  id: playlistId,
                  browse_id: browseId,
                  title,
                  subtitle: `${addedCount} song${addedCount === 1 ? "" : "s"}`,
                  track_count: `${addedCount} song${addedCount === 1 ? "" : "s"}`,
                  thumbnail_url: thumbnailUrl,
                  is_editable: true,
                };
                setPlaylists((prev) => {
                  if (prev.some((p) => p.id === playlistId || p.browse_id === browseId)) {
                    return prev;
                  }
                  const likedIdx = prev.findIndex((p) => p.id === "LM" || p.browse_id === "VLLM");
                  if (likedIdx >= 0) {
                    const next = [...prev];
                    next.splice(likedIdx + 1, 0, optimistic);
                    return next;
                  }
                  return [optimistic, ...prev];
                });
                // Re-sync official sidebar list once YouTube finishes indexing the new playlist
                window.setTimeout(() => {
                  api
                    .getLibraryPlaylists(true)
                    .then((fresh) => {
                      setPlaylists((prev) => {
                        if (fresh.some((p) => p.id === playlistId || p.browse_id === browseId)) {
                          return fresh;
                        }
                        const kept = prev.find(
                          (p) => p.id === playlistId || p.browse_id === browseId
                        );
                        if (!kept) return fresh;
                        const likedIdx = fresh.findIndex(
                          (p) => p.id === "LM" || p.browse_id === "VLLM"
                        );
                        const next = [...fresh];
                        next.splice(likedIdx >= 0 ? likedIdx + 1 : 0, 0, kept);
                        return next;
                      });
                    })
                    .catch(() => {});
                }, 2500);
              } else {
                void refreshPlaylists(true);
              }

              setPlaylistRefreshSeq((s) => s + 1);
              navigate({ name: "playlist", browseId });
            }}
            onNotify={notify}
          />
        )}

        <ChangelogModal
          open={changelogOpen}
          currentVersion={appVersion}
          previousVersion={previousVersion}
          onStarGitHub={handleStarGitHub}
          onClose={() => setChangelogOpen(false)}
        />

        {showPalette && (
          <CommandPalette
            playlists={playlists}
            onClose={() => setShowPalette(false)}
            onNavigate={navigate}
            onOpenEq={handleOpenEq}
            onOpenMiniPlayer={handleOpenMiniPlayer}
            onOpenNowPlaying={() => {
              if (snapshot.current_track) setNowPlayingOpen(true);
            }}
            onOpenImport={
              account.signed_in ? () => handleOpenImport(null, null, false) : undefined
            }
            onNewTab={() => openInNewTab({ name: "home" }, "Home")}
            onTogglePlay={handleTogglePlay}
            onNext={handleNext}
          />
        )}

        {ctxMenu && (
          <TrackContextMenu
            x={ctxMenu.x}
            y={ctxMenu.y}
            track={ctxMenu.track}
            likeStatus={likeOverrides[ctxMenu.track.video_id]}
            playlistId={ctxMenu.playlistId}
            playlists={playlists}
            onClose={() => setCtxMenu(null)}
            onPlayNow={(t) => handlePlayTrack(t)}
            onPlayNext={(t) =>
              void sendCmd({ type: "add_to_queue", track: t, play_next: true })
            }
            onAddToQueue={(t) =>
              void sendCmd({ type: "add_to_queue", track: t, play_next: false })
            }
            onStartRadio={handleStartRadio}
            onToggleLike={(t) => {
              const curStatus = likeOverrides[t.video_id] ?? t.like_status;
              const next: LikeStatus = curStatus === "liked" ? "indifferent" : "liked";
              recordLikeOverride(t.video_id, next);
              api
                .setLikeStatus(t.video_id, next)
                .then(() =>
                  notify(next === "liked" ? "Added to Liked Songs" : "Removed like")
                )
                .catch((e) => {
                  recordLikeOverride(t.video_id, curStatus);
                  notify(String(e));
                });
            }}
            onAddToPlaylist={(pid, vid) => {
              api
                .addToPlaylist(pid, vid)
                .then(() => notify("Added to playlist"))
                .catch((e) => notify(String(e)));
            }}
            onRemoveFromPlaylist={(pid, vid, setVid) => {
              api
                .removeFromPlaylist(pid, vid, setVid)
                .then(() => {
                  setRemovedTrackEvent((prev) => ({
                    playlistId: pid,
                    setVideoId: setVid,
                    seq: (prev?.seq ?? 0) + 1,
                  }));
                  notify("Removed from playlist");
                })
                .catch((e) => notify(String(e)));
            }}
            onNavigate={navigate}
            onCopyLink={(vid) => {
              const url = `https://music.youtube.com/watch?v=${vid}`;
              if (navigator.clipboard?.writeText) {
                navigator.clipboard
                  .writeText(url)
                  .then(() => notify("Copied YouTube Music link"))
                  .catch(() => notify("Could not copy link to clipboard"));
              } else {
                notify("Clipboard unavailable");
              }
            }}
          />
        )}

        {toast && (
          <div
            role="status"
            aria-live="polite"
            className="fixed bottom-24 right-5 z-50 px-3.5 py-2 rounded-lg bg-surface-3 border border-white/[0.12] shadow-xl text-xs text-zinc-100 max-w-sm"
          >
            {toast}
          </div>
        )}
      </div>
    </NewTabContext.Provider>
  );
}
