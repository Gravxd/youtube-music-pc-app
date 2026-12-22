import React, { useCallback, useEffect, useRef, useState } from "react";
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
import { Sidebar } from "./components/Sidebar";
import { PlayerBar } from "./components/PlayerBar";
import { RightDrawer } from "./components/RightDrawer";
import { TrackContextMenu } from "./components/TrackContextMenu";
import { CommandPalette } from "./components/CommandPalette";
import { HomeView } from "./components/HomeView";
import { ExploreView } from "./components/ExploreView";
import { SearchView } from "./components/SearchView";
import { CreatePlaylistModal, LibraryView } from "./components/LibraryView";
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
  error_seq: 0,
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
  const [nav, setNav] = useState<{ stack: NavEntry[]; index: number; pendingScroll: number | null }>({
    stack: [{ route: { name: "home" }, scrollTop: 0 }],
    index: 0,
    pendingScroll: null,
  });
  const route = nav.stack[nav.index]?.route ?? { name: "home" };
  const mainRef = useRef<HTMLElement>(null);

  const [snapshot, setSnapshot] = useState<PlayerSnapshot>(EMPTY_SNAPSHOT);
  const [config, setConfig] = useState<AppConfig | null>(null);
  const [account, setAccount] = useState<AccountInfo>(EMPTY_ACCOUNT);
  const [accountLoaded, setAccountLoaded] = useState(false);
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
  const [creatingPlaylist, setCreatingPlaylist] = useState(false);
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

  const notify = useCallback((msg: string) => {
    setToast(msg);
  }, []);

  const applySnapshot = useCallback((next: PlayerSnapshot) => {
    setSnapshot((prev) => {
      // Preserve last known settings if daemon temporarily drops offline
      if (!next.daemon_running) {
        return { ...prev, daemon_running: false, is_playing: false, is_buffering: false };
      }
      // Reject stale out-of-order snapshots (allow reset when daemon restarts at low revision)
      const daemonRestarted = !prev.daemon_running || (next.revision <= 3 && prev.revision > 10);
      if (!daemonRestarted && next.revision < prev.revision) {
        return prev;
      }
      positionStore.syncFromSnapshot(next);
      return next;
    });
  }, []);

  useEffect(() => {
    if (!toast) return;
    const t = setTimeout(() => setToast(null), 3200);
    return () => clearTimeout(t);
  }, [toast]);

  // Restore saved scroll position after route switches / back-forward navigation
  useEffect(() => {
    if (nav.pendingScroll === null) return;
    const target = nav.pendingScroll;
    let attempts = 0;
    let rafId = 0;
    const tryRestore = () => {
      const el = mainRef.current;
      if (!el) return;
      el.scrollTop = target;
      attempts += 1;
      if (target > 0 && el.scrollTop < target - 20 && attempts < 18) {
        rafId = requestAnimationFrame(tryRestore);
      }
    };
    rafId = requestAnimationFrame(tryRestore);
    return () => cancelAnimationFrame(rafId);
  }, [nav.index, nav.pendingScroll]);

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
      return { stack: updatedStack, index: updatedStack.length - 1, pendingScroll: 0 };
    });
  }, []);

  const goBack = useCallback(() => {
    const curScroll = mainRef.current?.scrollTop ?? 0;
    setNav((prev) => {
      if (prev.index <= 0) return prev;
      const stack = [...prev.stack];
      stack[prev.index] = { ...stack[prev.index], scrollTop: curScroll };
      const nextIdx = prev.index - 1;
      return { stack, index: nextIdx, pendingScroll: stack[nextIdx]?.scrollTop ?? 0 };
    });
  }, []);

  const goForward = useCallback(() => {
    const curScroll = mainRef.current?.scrollTop ?? 0;
    setNav((prev) => {
      if (prev.index >= prev.stack.length - 1) return prev;
      const stack = [...prev.stack];
      stack[prev.index] = { ...stack[prev.index], scrollTop: curScroll };
      const nextIdx = prev.index + 1;
      return { stack, index: nextIdx, pendingScroll: stack[nextIdx]?.scrollTop ?? 0 };
    });
  }, []);

  const refreshPlaylists = useCallback(
    async (force = false) => {
      try {
        const list = await api.getLibraryPlaylists(force);
        setPlaylists(list);
      } catch (err) {
        if (force) {
          notify(`Couldn't refresh playlists: ${String(err)}`);
        }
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
      const wait = Math.max(0, 260 - elapsed);
      window.setTimeout(() => {
        el.classList.add("boot-splash-hide");
        window.setTimeout(() => el.remove(), 280);
      }, wait);
    };

    const splashCeiling = window.setTimeout(dismissBootSplash, 950);

    Promise.allSettled([
      api.getConfig().then(setConfig),
      api.getPlayerSnapshot().then(applySnapshot),
      api
        .getAccountInfo()
        .then((acct) => {
          setAccount(acct);
          setAccountLoaded(true);
          if (acct.signed_in) return refreshPlaylists(false);
        })
        .catch(() => {
          setAccountLoaded(true);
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

    const unlistenSnap = listen<PlayerSnapshot>("daemon-snapshot", (ev) => {
      applySnapshot(ev.payload);
    });
    const unlistenPos = listen<PositionTick>("daemon-position", (ev) => {
      positionStore.updateTick(ev.payload);
    });
    const unlistenUpdate = listen<UpdateState>("update-state", (ev) => {
      setUpdateState(ev.payload);
    });
    const unlistenAuth = listen<AccountInfo>("auth-changed", (ev) => {
      setAccount(ev.payload);
      setAccountLoaded(true);
      if (ev.payload.signed_in) {
        notify(`Signed in as ${ev.payload.name ?? "Google Account"}`);
        refreshPlaylists(true);
      } else {
        setPlaylists([]);
        setLikeOverrides({});
        notify("Signed out");
      }
    });
    const unlistenAuthErr = listen<string>("auth-error", (ev) => {
      notify(`Sign-in error: ${ev.payload}`);
    });

    return () => {
      unlistenSnap.then((u) => u()).catch(() => {});
      unlistenPos.then((u) => u()).catch(() => {});
      unlistenUpdate.then((u) => u()).catch(() => {});
      unlistenAuth.then((u) => u()).catch(() => {});
      unlistenAuthErr.then((u) => u()).catch(() => {});
    };
  }, [applySnapshot, notify, refreshPlaylists]);

  // Apply accessibility / theme preferences to document root
  useEffect(() => {
    if (!config) return;
    const root = document.documentElement;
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

  // Surface daemon playback errors (using error_seq so repeated identical errors still toast)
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
  }, [applySnapshot, goBack, goForward, toggleSidebar]);

  const sendCmd = useCallback(
    (cmd: Parameters<typeof api.sendCommand>[0]) =>
      api
        .sendCommand(cmd)
        .then(applySnapshot)
        .catch((err) => notify(String(err))),
    [applySnapshot, notify]
  );

  const handlePlayTrack = useCallback(
    (track: Track, context?: Track[], startIndex?: number) => {
      void sendCmd({
        type: "play_track",
        track,
        context_tracks: context,
        start_index: startIndex,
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

  const handleToggleDrawer = useCallback((tab: "queue" | "lyrics") => {
    setDrawerTab((cur) => (cur === tab ? null : tab));
  }, []);

  const handleCloseDrawer = useCallback(() => setDrawerTab(null), []);
  const handleOpenEq = useCallback(() => setShowEq(true), []);
  const handleOpenPalette = useCallback(() => setShowPalette(true), []);
  const handleCreatePlaylist = useCallback(() => setCreatingPlaylist(true), []);
  const handleTogglePlay = useCallback(() => void sendCmd({ type: "toggle_play" }), [sendCmd]);
  const handleNext = useCallback(() => void sendCmd({ type: "next" }), [sendCmd]);
  const handlePrev = useCallback(() => void sendCmd({ type: "previous" }), [sendCmd]);
  const handleSeek = useCallback((position_secs: number) => void sendCmd({ type: "seek", position_secs }), [sendCmd]);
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

  const currentVideoId = snapshot.current_track?.video_id ?? null;

  return (
    <div className="h-screen w-screen flex flex-col bg-surface-1 text-zinc-100 overflow-hidden">
      <TitleBar
        canGoBack={nav.index > 0}
        canGoForward={nav.index < nav.stack.length - 1}
        sidebarCollapsed={sidebarCollapsed}
        searchQuery={route.name === "search" ? route.query ?? "" : undefined}
        onToggleSidebar={toggleSidebar}
        onBack={goBack}
        onForward={goForward}
        onNavigate={navigate}
        onOpenPalette={handleOpenPalette}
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
          onCreatePlaylist={handleCreatePlaylist}
          onInstallUpdate={handleInstallUpdate}
          onStarGitHub={handleStarGitHub}
        />

        <main ref={mainRef} className="flex-1 min-w-0 overflow-y-auto">
          {route.name === "home" && (
            <HomeView
              route={route}
              account={account}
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
              playlists={playlists}
              currentVideoId={currentVideoId}
              isPlaying={snapshot.is_playing}
              likeOverrides={likeOverrides}
              onLikeChanged={recordLikeOverride}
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
              likeOverrides={likeOverrides}
              onLikeChanged={recordLikeOverride}
              removedTrackEvent={removedTrackEvent}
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
              onStartRadio={handleStartRadio}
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
  );
}
