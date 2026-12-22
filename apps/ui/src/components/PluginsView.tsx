import React, { useState } from "react";
import {
  ChevronDown,
  CircleGauge,
  Download,
  Heart,
  LayoutGrid,
  ListMusic,
  Play,
  SkipBack,
  SkipForward,
  Trash2,
  VolumeX,
  type LucideIcon,
} from "lucide-react";
import { api } from "../api";
import { ErrorState, useLoader } from "./HomeView";
import { ActionButton, StatusBadge } from "./SettingsView";

const ACTIONS: { icon: LucideIcon; name: string; description: string }[] = [
  { icon: Play, name: "Play / Pause", description: "Shows live artwork for the current track" },
  { icon: SkipForward, name: "Next Track", description: "Skips to the next song" },
  { icon: SkipBack, name: "Previous Track", description: "Goes back to the previous song" },
  { icon: Heart, name: "Like Track", description: "Toggles a like on the current song" },
  { icon: VolumeX, name: "Mute", description: "Mutes and unmutes YTM Desktop" },
  { icon: CircleGauge, name: "Volume Dial", description: "Stream Deck+: rotate for volume, press to mute" },
  { icon: ListMusic, name: "Play Playlist", description: "Starts a chosen playlist with one press" },
];

const ENDPOINTS = [
  { method: "GET", path: "/status", description: "Current player snapshot as JSON" },
  { method: "GET", path: "/events", description: "Live player snapshots as server-sent events (SSE)" },
  { method: "GET", path: "/artwork/current", description: "Artwork image for the current track" },
  { method: "POST", path: "/command", description: "Runs a command and returns the updated snapshot" },
];

const COMMAND_EXAMPLE = `POST http://127.0.0.1:47831/command
X-YTMV2-Token: <token>
Content-Type: application/json

{ "type": "toggle_play" }`;

function ApiReference() {
  const [open, setOpen] = useState(false);

  return (
    <section className="ytm-surface rounded-xl">
      <button
        onClick={() => setOpen((v) => !v)}
        aria-expanded={open}
        className="w-full flex items-center justify-between gap-4 p-4 rounded-xl text-left"
      >
        <span>
          <span className="block text-sm font-semibold text-white">Local API</span>
          <span className="block mt-0.5 text-xs text-zinc-400">
            Build your own integrations against <code className="text-zinc-300">127.0.0.1:47831</code>
          </span>
        </span>
        <ChevronDown className={`w-4 h-4 text-zinc-400 shrink-0 transition-transform ${open ? "rotate-180" : ""}`} />
      </button>

      {open && (
        <div className="px-4 pb-4 space-y-4">
          <p className="text-xs text-zinc-400 leading-relaxed">
            Send your local token in the <code className="text-zinc-200">X-YTMV2-Token</code> header with every
            request (the Stream Deck plugin reads it automatically). It is stored in{" "}
            <code className="text-zinc-200 break-all">%APPDATA%\grav\YTMDesktop\data\ipc.token</code>; treat it like a
            password. Requests from web pages are always rejected.
          </p>
          <div className="rounded-lg bg-surface-0 border border-white/[0.06] divide-y divide-white/[0.06]">
            {ENDPOINTS.map((endpoint) => (
              <div key={endpoint.path} className="flex flex-wrap items-baseline gap-x-3 gap-y-1 px-3 py-2.5 text-xs">
                <span className="w-10 font-mono text-xs font-semibold text-accent">{endpoint.method}</span>
                <code className="w-32 text-zinc-100">{endpoint.path}</code>
                <span className="text-zinc-400">{endpoint.description}</span>
              </div>
            ))}
          </div>
          <pre className="p-3 rounded-lg bg-surface-0 border border-white/[0.06] text-xs leading-relaxed text-zinc-300 overflow-x-auto select-text">
            {COMMAND_EXAMPLE}
          </pre>
        </div>
      )}
    </section>
  );
}

export function PluginsView({
  daemonRunning,
  onNotify,
}: {
  daemonRunning: boolean;
  onNotify: (msg: string) => void;
}) {
  const { data: status, error, reload, setData } = useLoader(() => api.getStreamDeckStatus(), []);

  const install = async () => {
    const updating = !!status?.plugin_installed;
    try {
      const next = await api.installStreamDeckPlugin();
      setData(() => next);
      onNotify(updating ? "Stream Deck plugin updated" : "Stream Deck plugin installed");
    } catch (err) {
      onNotify(`Couldn't install plugin: ${String(err)}`);
    }
  };

  const uninstall = async () => {
    try {
      const next = await api.uninstallStreamDeckPlugin();
      setData(() => next);
      onNotify("Stream Deck plugin removed");
    } catch (err) {
      onNotify(`Couldn't uninstall plugin: ${String(err)}`);
    }
  };

  const installLabel = !status?.plugin_installed
    ? "Install plugin"
    : status.update_available
      ? "Update plugin"
      : "Reinstall plugin";

  return (
    <div className="p-6 max-w-4xl mx-auto space-y-6">
      <div>
        <h1 className="text-xl font-semibold text-white">Plugins</h1>
        <p className="mt-1 text-xs text-zinc-400">Connect YTM Desktop to your hardware and your own tools.</p>
      </div>

      <section className="ytm-surface rounded-xl">
        {status ? (
          <div className="p-4 space-y-4">
            <div className="flex flex-wrap items-start justify-between gap-4">
              <div className="flex items-start gap-3.5 min-w-0">
                <div
                  className="w-11 h-11 rounded-lg bg-[#0d0d10] border border-white/[0.1] flex items-center justify-center shrink-0"
                  aria-hidden="true"
                >
                  <svg width="26" height="19" viewBox="0 0 28 20" fill="none">
                    <rect x="0.75" y="0.75" width="26.5" height="18.5" rx="3" stroke="#52525b" strokeWidth="1.2" fill="#16161a" />
                    <rect x="3.5" y="3.5" width="3.5" height="3.2" rx="0.8" fill="#ff0033" />
                    <rect x="8.3" y="3.5" width="3.5" height="3.2" rx="0.8" fill="#f4f4f5" />
                    <rect x="13.1" y="3.5" width="3.5" height="3.2" rx="0.8" fill="#f4f4f5" />
                    <rect x="17.9" y="3.5" width="3.5" height="3.2" rx="0.8" fill="#f4f4f5" />
                    <rect x="22.7" y="3.5" width="1.8" height="3.2" rx="0.6" fill="#71717a" />
                    <rect x="3.5" y="8.4" width="3.5" height="3.2" rx="0.8" fill="#f4f4f5" />
                    <rect x="8.3" y="8.4" width="3.5" height="3.2" rx="0.8" fill="#ff0033" />
                    <rect x="13.1" y="8.4" width="3.5" height="3.2" rx="0.8" fill="#f4f4f5" />
                    <rect x="17.9" y="8.4" width="3.5" height="3.2" rx="0.8" fill="#f4f4f5" />
                    <rect x="22.7" y="8.4" width="1.8" height="3.2" rx="0.6" fill="#71717a" />
                    <rect x="3.5" y="13.3" width="3.5" height="3.2" rx="0.8" fill="#71717a" />
                    <rect x="8.3" y="13.3" width="3.5" height="3.2" rx="0.8" fill="#71717a" />
                    <rect x="13.1" y="13.3" width="3.5" height="3.2" rx="0.8" fill="#71717a" />
                    <rect x="17.9" y="13.3" width="3.5" height="3.2" rx="0.8" fill="#71717a" />
                    <rect x="22.7" y="13.3" width="1.8" height="3.2" rx="0.6" fill="#71717a" />
                  </svg>
                </div>
                <div className="min-w-0">
                  <h2 className="text-sm font-semibold text-white">Elgato Stream Deck</h2>
                  <p className="mt-0.5 text-xs text-zinc-400">
                    Control playback, likes and volume from your keys and dials.
                  </p>
                </div>
              </div>
              <div className="flex items-center gap-2">
                {status.plugin_installed && (
                  <ActionButton icon={Trash2} onClick={uninstall}>
                    Uninstall
                  </ActionButton>
                )}
                <ActionButton
                  icon={Download}
                  primary={!status.plugin_installed || status.update_available}
                  disabled={!status.stream_deck_detected}
                  onClick={install}
                >
                  {installLabel}
                </ActionButton>
              </div>
            </div>

            <div className="flex flex-wrap gap-2">
              <StatusBadge ok={status.stream_deck_detected}>
                {status.stream_deck_detected ? "Stream Deck detected" : "Stream Deck not found"}
              </StatusBadge>
              <StatusBadge ok={status.plugin_installed && !status.update_available}>
                {status.plugin_installed ? `Installed ${status.installed_version ?? "unknown"}` : "Not installed"}
                {` / Bundled ${status.bundled_version}`}
              </StatusBadge>
              <StatusBadge ok={daemonRunning}>{daemonRunning ? "Daemon IPC live" : "Daemon IPC offline"}</StatusBadge>
            </div>

            <p className="text-xs text-zinc-500">
              {status.stream_deck_detected
                ? "Installing, updating or removing the plugin restarts the Stream Deck app if it's open."
                : "Install the Elgato Stream Deck app, then come back to add the plugin."}
            </p>
          </div>
        ) : error ? (
          <ErrorState message={error} onRetry={reload} />
        ) : (
          <div className="p-4 flex items-center gap-3 animate-pulse" aria-label="Loading">
            <div className="w-10 h-10 rounded-lg bg-surface-3" />
            <div className="space-y-2">
              <div className="h-3 w-40 rounded bg-surface-3" />
              <div className="h-2.5 w-64 rounded bg-surface-3" />
            </div>
          </div>
        )}
      </section>

      <section className="space-y-3">
        <h2 className="text-base font-semibold text-white">Included actions</h2>
        <div className="grid grid-cols-[repeat(auto-fill,minmax(15rem,1fr))] gap-2">
          {ACTIONS.map(({ icon: Icon, name, description }) => (
            <div key={name} className="ytm-surface flex items-center gap-3 p-3 rounded-xl">
              <span className="w-11 h-11 rounded-lg bg-surface-0 border border-white/[0.08] flex items-center justify-center shrink-0 text-zinc-100">
                <Icon className="w-5 h-5" />
              </span>
              <div className="min-w-0">
                <div className="text-xs font-medium text-zinc-100">{name}</div>
                <div className="mt-0.5 text-xs text-zinc-400 leading-snug">{description}</div>
              </div>
            </div>
          ))}
        </div>
      </section>

      <ApiReference />
    </div>
  );
}
