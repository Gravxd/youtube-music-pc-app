import React, { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api } from "./api";
import type {
  AccountInfo,
  AppConfig,
  PlayerSnapshot,
  PlaylistSummary,
  Route,
  Track,
  UpdateState,
} from "./types";
import { TitleBar } from "./components/TitleBar";
import { Sidebar } from "./components/Sidebar";
import { PlayerBar } from "./components/PlayerBar";
import { RightDrawer } from "./components/RightDrawer";
import { TrackContextMenu } from "./components/TrackContextMenu";
import { CommandPalette } from "./components/CommandPalette";
import { HomeView } from "./components/HomeView";
import { ExploreView } from "./components/ExploreView";
import { SearchView } from "./components/SearchView";
import { LibraryView } from "./components/LibraryView";
import { PlaylistView } from "./components/PlaylistView";
import { ArtistView } from "./components/ArtistView";
import { EqModal } from "./components/EqModal";
import { ChangelogModal } from "./components/ChangelogModal";
import { SettingsView } from "./components/SettingsView";
import { PluginsView } from "./components/PluginsView";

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
  queue_notice: null,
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
}

function sameRoute(a: Route, b: Route): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

export default function App() {
  const [nav, setNav] = useState<{ stack: NavEntry[]; index: number }>({
    stack: [{ route: { name: "home" }, scrollTop: 0 }],
    index: 0,
  });
  const route = nav.stack[nav.index]?.route ?? { name: "home" };
  const mainRef = useRef<HTMLElement>(null);

  const [snapshot, setSnapshot] = useState<PlayerSnapshot>(EMPTY_SNAPSHOT);
  const [config, setConfig] = useState<AppConfig | null>(null);
  const [account, setAccount] = useState<AccountInfo>(EMPTY_ACCOUNT);
  const [playlists, setPlaylists] = useState<PlaylistSummary[]>([]);
  const [appVersion, setAppVersion] = useState("0.1.0");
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
  const [drawerTab, setDrawerTab] = useState<"queue" | "lyrics" | "related" | null>("queue");
  const [showEq, setShowEq] = useState(false);
  const [showPalette, setShowPalette] = useState(false);
  const [toast, setToast] = useState<string | null>(null);
  const [ctxMenu, setCtxMenu] = useState<{
    x: number;
    y: number;
    track: Track;
    playlistId?: string;
  } | null>(null);

  const notify = useCallback((msg: string) => {
    setToast(msg);
  }, []);

  useEffect(() => {
    if (!toast) return;
    const t = setTimeout(() => setToast(null), 3200);
    return () => clearTimeout(t);
  }, [toast]);

  const navigate = useCallback((next: Route) => {
    const curScroll = mainRef.current?.scrollTop ?? 0;
    setNav((prev) => {
      const current = prev.stack[prev.index];
      if (current && sameRoute(current.route, next)) return prev;
      const updatedStack = prev.stack.slice(0, prev.index + 1);
      if (updatedStack[prev.index]) {
        updatedStack[prev.index] = { ...updatedStack[prev.index], scrollTop: curScroll };
      }
      updatedStack.push({ route: next, scrollTop: 0 });
      return { stack: updatedStack, index: updatedStack.length - 1 };
    });
    requestAnimationFrame(() => {
      if (mainRef.current) mainRef.current.scrollTop = 0;
    });
  }, []);

  const goBack = useCallback(() => {
    const curScroll = mainRef.current?.scrollTop ?? 0;
    setNav((prev) => {
      if (prev.index <= 0) return prev;
      const stack = [...prev.stack];
      stack[prev.index] = { ...stack[prev.index], scrollTop: curScroll };
      const nextIdx = prev.index - 1;
      const targetScroll = stack[nextIdx]?.scrollTop ?? 0;
      requestAnimationFrame(() => {
        if (mainRef.current) mainRef.current.scrollTop = targetScroll;
      });
      return { stack, index: nextIdx };
    });
  }, []);

  const goForward = useCallback(() => {
    const curScroll = mainRef.current?.scrollTop ?? 0;
    setNav((prev) => {
      if (prev.index >= prev.stack.length - 1) return prev;
      const stack = [...prev.stack];
      stack[prev.index] = { ...stack[prev.index], scrollTop: curScroll };
      const nextIdx = prev.index + 1;
      const targetScroll = stack[nextIdx]?.scrollTop ?? 0;
      requestAnimationFrame(() => {
        if (mainRef.current) mainRef.current.scrollTop = targetScroll;
      });
      return { stack, index: nextIdx };
    });
  }, []);

  const refreshPlaylists = useCallback(async (force = false) => {
    try {
      const list = await api.getLibraryPlaylists(force);
      setPlaylists(list);
    } catch {
      setPlaylists([]);
    }
  }, []);

  // Initial load + graceful window reveal + live daemon SSE bridge
  useEffect(() => {
    const bootStartedAt = performance.now();
    // Reveal the already-sized, already-centered window on the first painted frame
    requestAnimationFrame(() => {
      requestAnimationFrame(() => {
        api.revealMainWindow().catch(() => {});
      });
    });

    const dismissBootSplash = () => {
      const el = document.getElementById("boot-splash");
      if (!el || el.classList.contains("boot-splash-hide")) return;
      const elapsed = performance.now() - bootStartedAt;
      const wait = Math.max(0, 260 - elapsed);
      window.setTimeout(() => {
        el.classList.add("boot-splash-hide");
        window.setTimeout(() => el.remove(), 280);
      }, wait);
    };

    const splashCeiling = window.setTimeout(dismissBootSplash, 950);

    Promise.allSettled([
      api.getConfig().then(setConfig),
      api.getPlayerSnapshot().then(setSnapshot),
      api.getAccountInfo().then((acct) => {
        setAccount(acct);
        if (acct.signed_in) return refreshPlaylists(false);
      }),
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
          } else if (seen !== ver) {
            setPreviousVersion(seen);
            setChangelogOpen(true);
            localStorage.setItem(seenKey, ver);
          }
        } catch {
          // ignore storage errors
        }
      })
      .catch(() => {});
    api.getGithubUrl().then(setGithubUrl).catch(() => {});
    api.getUpdateState().then(setUpdateState).catch(() => {});

    const unlistenSnap = listen<PlayerSnapshot>("daemon-snapshot", (ev) => {
      setSnapshot(ev.payload);
    });
    const unlistenUpdate = listen<UpdateState>("update-state", (ev) => {
      setUpdateState(ev.payload);
    });
    const unlistenAuth = listen<AccountInfo>("auth-changed", (ev) => {
      setAccount(ev.payload);
      if (ev.payload.signed_in) {
        notify(`Signed in as ${ev.payload.name ?? "Google Account"}`);
        refreshPlaylists(true);
      } else {
        setPlaylists([]);
        notify("Signed out");
      }
    });
    const unlistenAuthErr = listen<string>("auth-error", (ev) => {
      notify(`Sign-in error: ${ev.payload}`);
    });

    return () => {
      unlistenSnap.then((u) => u()).catch(() => {});
      unlistenUpdate.then((u) => u()).catch(() => {});
      unlistenAuth.then((u) => u()).catch(() => {});
      unlistenAuthErr.then((u) => u()).catch(() => {});
    };
  }, [notify, refreshPlaylists]);

  // Apply accessibility / theme preferences to document root
  useEffect(() => {
    if (!config) return;
    const root = document.documentElement;
    // 100% default = 18px root scale so cards, lists, and controls match Spotify's desktop footprint
    root.style.fontSize = `${(18 * (config.ui_scale || 1)).toFixed(2)}px`;
    const hex = (config.accent_color || "#ff0033").replace("#", "");
    root.style.setProperty("--ytm-accent", `#${hex}`);
    if (/^[0-9a-fA-F]{6}$/.test(hex)) {
      const r = parseInt(hex.slice(0, 2), 16);
      const g = parseInt(hex.slice(2, 4), 16);
      const b = parseInt(hex.slice(4, 6), 16);
      root.style.setProperty("--ytm-accent-rgb", `${r} ${g} ${b}`);
      root.style.setProperty("--ytm-accent-soft", `rgba(${r}, ${g}, ${b}, 0.14)`);
    }
    root.classList.toggle("reduced-motion", !!config.reduced_motion);
    root.classList.toggle("high-contrast", !!config.high_contrast_borders);
  }, [config]);

  // Surface daemon playback errors and dynamic queue updates cleanly
  useEffect(() => {
    if (snapshot.last_error) {
      notify(snapshot.last_error);
    }
  }, [snapshot.last_error, notify]);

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
      if (!inInteractive && e.code === "Space") {
        e.preventDefault();
        api.sendCommand({ type: "toggle_play" }).catch(() => {});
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
  }, [goBack, goForward, toggleSidebar]);

  const sendCmd = useCallback(
    (cmd: Parameters<typeof api.sendCommand>[0]) => {
      api
        .sendCommand(cmd)
        .then(setSnapshot)
        .catch((err) => notify(String(err)));
    },
    [notify]
  );

  const handlePlayTrack = useCallback(
    (track: Track, context?: Track[], startIndex?: number) => {
      sendCmd({
        type: "play_track",
        track,
        context_tracks: context,
        start_index: startIndex,
      });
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

  const currentVideoId = snapshot.current_track?.video_id ?? null;

  return (
    <div className="h-screen w-screen flex flex-col bg-surface-1 text-zinc-100 overflow-hidden">
      <TitleBar
        canGoBack={nav.index > 0}
        canGoForward={nav.index < nav.stack.length - 1}
        sidebarCollapsed={sidebarCollapsed}
        onToggleSidebar={toggleSidebar}
        onBack={goBack}
        onForward={goForward}
        onNavigate={navigate}
        onOpenPalette={() => setShowPalette(true)}
        account={account}
        onSignIn={handleSignIn}
        daemonRunning={snapshot.daemon_running}
      />

      <div className="flex-1 flex min-h-0 overflow-hidden">
        <Sidebar
          route={route}
          playlists={playlists}
          account={account}
          appVersion={appVersion}
          updateState={updateState}
          collapsed={sidebarCollapsed}
          onNavigate={navigate}
          onCreatePlaylist={() => navigate({ name: "library", tab: "playlists" })}
          onInstallUpdate={handleInstallUpdate}
          onStarGitHub={handleStarGitHub}
        />

        <main ref={mainRef} className="flex-1 min-w-0 overflow-y-auto">
          {route.name === "home" && (
            <HomeView
              route={route}
              account={account}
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
              playlists={playlists}
              currentVideoId={currentVideoId}
              isPlaying={snapshot.is_playing}
              onRefreshPlaylists={() => refreshPlaylists(true)}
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
              currentVideoId={currentVideoId}
              isPlaying={snapshot.is_playing}
              onNavigate={navigate}
              onPlayTrack={handlePlayTrack}
              onOpenContextMenu={handleOpenContextMenu}
              onNotify={notify}
              onPlaylistsChanged={() => refreshPlaylists(true)}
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
              onOpenContextMenu={handleOpenContextMenu}
              onNotify={notify}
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
              onSaveConfig={handleSaveConfig}
              onSignIn={handleSignIn}
              onSignOut={handleSignOut}
              onCheckUpdates={handleCheckUpdates}
              onInstallUpdate={handleInstallUpdate}
              onOpenChangelog={() => {
                setPreviousVersion(null);
                setChangelogOpen(true);
              }}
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
            onClose={() => setDrawerTab(null)}
            onPlayQueueIndex={(index) =>
              sendCmd({ type: "play_queue_index", index })
            }
            onRemoveQueueItem={(index) =>
              sendCmd({ type: "remove_from_queue", index })
            }
            onMoveQueueItem={(from, to) =>
              sendCmd({ type: "move_queue_item", from, to })
            }
            onClearQueue={() => sendCmd({ type: "clear_queue" })}
            onToggleAutoplay={(enabled) =>
              sendCmd({ type: "set_autoplay", enabled })
            }
            onPlayTrack={(t) => handlePlayTrack(t)}
            onSeek={(position_secs) => sendCmd({ type: "seek", position_secs })}
            onNavigate={navigate}
          />
        )}
      </div>

      <PlayerBar
        snapshot={snapshot}
        drawerTab={drawerTab}
        eqEnabled={!!config?.eq.enabled}
        onToggleDrawer={(tab) =>
          setDrawerTab((cur) => (cur === tab ? null : tab))
        }
        onOpenEq={() => setShowEq(true)}
        onTogglePlay={() => sendCmd({ type: "toggle_play" })}
        onNext={() => sendCmd({ type: "next" })}
        onPrev={() => sendCmd({ type: "previous" })}
        onSeek={(position_secs) => sendCmd({ type: "seek", position_secs })}
        onVolume={(volume) => sendCmd({ type: "set_volume", volume })}
        onToggleMute={() => sendCmd({ type: "toggle_mute" })}
        onToggleShuffle={() => sendCmd({ type: "toggle_shuffle" })}
        onCycleRepeat={() => sendCmd({ type: "cycle_repeat" })}
        onToggleLike={() => sendCmd({ type: "toggle_like" })}
        onDislike={() => {
          if (snapshot.current_track) {
            const next =
              snapshot.current_track.like_status === "disliked"
                ? "indifferent"
                : "disliked";
            sendCmd({
              type: "set_like_status",
              video_id: snapshot.current_track.video_id,
              status: next,
            });
          }
        }}
        onNavigate={navigate}
      />

      {showEq && config && (
        <EqModal
          config={config}
          onClose={() => setShowEq(false)}
          onSaveConfig={handleSaveConfig}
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
          onOpenEq={() => setShowEq(true)}
          onTogglePlay={() => sendCmd({ type: "toggle_play" })}
          onNext={() => sendCmd({ type: "next" })}
        />
      )}

      {ctxMenu && (
        <TrackContextMenu
          x={ctxMenu.x}
          y={ctxMenu.y}
          track={ctxMenu.track}
          playlistId={ctxMenu.playlistId}
          playlists={playlists}
          onClose={() => setCtxMenu(null)}
          onPlayNow={(t) => handlePlayTrack(t)}
          onPlayNext={(t) =>
            sendCmd({ type: "add_to_queue", track: t, play_next: true })
          }
          onAddToQueue={(t) =>
            sendCmd({ type: "add_to_queue", track: t, play_next: false })
          }
          onStartRadio={(t) => handlePlayTrack(t)}
          onToggleLike={(t) => {
            const next = t.like_status === "liked" ? "indifferent" : "liked";
            api
              .setLikeStatus(t.video_id, next)
              .then(() => notify(next === "liked" ? "Added to Liked Songs" : "Removed like"))
              .catch((e) => notify(String(e)));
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
              .then(() => notify("Removed from playlist"))
              .catch((e) => notify(String(e)));
          }}
          onNavigate={navigate}
          onCopyLink={(vid) => {
            navigator.clipboard?.writeText(`https://music.youtube.com/watch?v=${vid}`);
            notify("Copied YouTube Music link");
          }}
        />
      )}

      {toast && (
        <div className="fixed bottom-24 right-5 z-50 px-3.5 py-2 rounded-lg bg-surface-3 border border-white/[0.12] shadow-xl text-xs text-zinc-100 max-w-sm">
          {toast}
        </div>
      )}
    </div>
  );
}
