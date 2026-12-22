import React, { useCallback, useEffect, useRef, useState } from "react";
import {
  ArrowDownCircle,
  CheckCircle2,
  ChevronDown,
  Crown,
  Database,
  Download,
  Keyboard,
  Loader2,
  LogIn,
  LogOut,
  Plug,
  RefreshCw,
  RotateCcw,
  ShieldCheck,
  SlidersHorizontal,
  Star,
  Trash2,
  User,
  Volume2,
  type LucideIcon,
} from "lucide-react";
import { api } from "../api";
import type {
  AccountInfo,
  AppConfig,
  AudioDeviceInfo,
  AudioQuality,
  HotkeyConfig,
  UpdateState,
} from "../types";
import { formatBytes } from "../types";
import { Artwork, btnPrimary, btnSecondary, inputClass, useLoader } from "./HomeView";

type SettingsTab = "general" | "audio" | "integrations" | "account";
type HotkeyAction = Exclude<keyof HotkeyConfig, "enabled">;
type UpdateConfig = (patch: Partial<AppConfig>, delay?: number) => void;

const SLIDER_DELAY = 150;

const TABS: { id: SettingsTab; label: string; icon: LucideIcon }[] = [
  { id: "general", label: "General", icon: SlidersHorizontal },
  { id: "audio", label: "Audio", icon: Volume2 },
  { id: "integrations", label: "Integrations", icon: Plug },
  { id: "account", label: "Account & Security", icon: ShieldCheck },
];

const ACCENT_COLORS = [
  { name: "YouTube Red", value: "#ff0033" },
  { name: "Crimson", value: "#e11d48" },
  { name: "Coral", value: "#ff4e45" },
  { name: "Amber", value: "#f59e0b" },
  { name: "Green", value: "#22c55e" },
  { name: "Blue", value: "#3ea6ff" },
  { name: "Violet", value: "#7c5cff" },
  { name: "Pink", value: "#ec4899" },
];

const AUDIO_QUALITIES: { value: AudioQuality; label: string }[] = [
  { value: "low", label: "Low" },
  { value: "normal", label: "Normal" },
  { value: "high", label: "High (256 kbps)" },
];

const HOTKEYS: { action: HotkeyAction; label: string; fallback: string }[] = [
  { action: "play_pause", label: "Play / Pause", fallback: "Ctrl+Alt+Space" },
  { action: "next_track", label: "Next track", fallback: "Ctrl+Alt+Right" },
  { action: "prev_track", label: "Previous track", fallback: "Ctrl+Alt+Left" },
  { action: "volume_up", label: "Volume up", fallback: "Ctrl+Alt+Up" },
  { action: "volume_down", label: "Volume down", fallback: "Ctrl+Alt+Down" },
  { action: "toggle_like", label: "Like / Unlike", fallback: "Ctrl+Alt+L" },
  { action: "toggle_mute", label: "Mute / Unmute", fallback: "Ctrl+Alt+M" },
];

// Key names understood by the daemon's hotkey parser
const HOTKEY_KEYS: Record<string, string> = {
  Space: "Space",
  ArrowLeft: "Left",
  ArrowRight: "Right",
  ArrowUp: "Up",
  ArrowDown: "Down",
  MediaPlayPause: "MediaPlayPause",
  MediaTrackNext: "MediaNext",
  MediaTrackPrevious: "MediaPrev",
};

/** Holds an editable copy of the config; `delay` debounces saves while a slider is dragged. */
export function useConfigDraft(config: AppConfig, onSave: (next: AppConfig) => Promise<void>) {
  const [draft, setDraft] = useState(config);
  const latest = useRef(config);
  const save = useRef(onSave);
  const timer = useRef<number | null>(null);
  save.current = onSave;

  const flush = useCallback(() => {
    if (timer.current === null) return;
    clearTimeout(timer.current);
    timer.current = null;
    void save.current(latest.current);
  }, []);

  const update = useCallback<UpdateConfig>(
    (patch, delay = 0) => {
      latest.current = { ...latest.current, ...patch };
      setDraft(latest.current);
      if (timer.current !== null) clearTimeout(timer.current);
      timer.current = window.setTimeout(flush, delay);
    },
    [flush]
  );

  useEffect(() => {
    if (timer.current !== null) return;
    latest.current = config;
    setDraft(config);
  }, [config]);

  useEffect(() => flush, [flush]);

  return { draft, update };
}

export function Toggle({
  label,
  checked,
  disabled = false,
  onChange,
}: {
  label: string;
  checked: boolean;
  disabled?: boolean;
  onChange: (checked: boolean) => void;
}) {
  return (
    <button
      role="switch"
      aria-checked={checked}
      aria-label={label}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className={`relative w-9 h-5 rounded-full shrink-0 transition-colors disabled:opacity-40 ${
        checked ? "bg-accent" : "bg-white/[0.16]"
      }`}
    >
      <span
        className={`absolute top-0.5 left-0.5 w-4 h-4 rounded-full bg-white transition-transform ${
          checked ? "translate-x-4" : ""
        }`}
      />
    </button>
  );
}

export function LoudnessSlider({
  value,
  disabled,
  onChange,
}: {
  value: number;
  disabled: boolean;
  onChange: (value: number) => void;
}) {
  return (
    <div className={`flex items-center gap-3 ${disabled ? "opacity-40" : ""}`}>
      <input
        type="range"
        min={-18}
        max={-10}
        step={0.5}
        value={value}
        disabled={disabled}
        onChange={(e) => onChange(Number(e.target.value))}
        aria-label="Target loudness"
        aria-valuetext={`${value} LUFS`}
        className="ytm-slider w-40"
      />
      <span className="w-16 text-right text-xs tabular-nums text-zinc-300">{value} LUFS</span>
    </div>
  );
}

export function OutputDeviceSelect({
  value,
  onChange,
}: {
  value: string | null;
  onChange: (device: string | null) => void;
}) {
  const [devices, setDevices] = useState<AudioDeviceInfo[] | null>(null);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    api.listAudioDevices().then(setDevices, () => setFailed(true));
  }, []);

  const systemDefault = devices?.find((d) => d.is_default);
  const missing = value && devices && !devices.some((d) => d.name === value);

  // The daemon selects WASAPI devices by friendly name, not endpoint id
  return (
    <div className="w-64 max-w-full">
      <select
        value={value ?? ""}
        onChange={(e) => onChange(e.target.value || null)}
        aria-label="Audio output device"
        className={inputClass}
      >
        <option value="" className="bg-surface-2">
          System default{systemDefault ? ` (${systemDefault.name})` : ""}
        </option>
        {value && !devices && (
          <option value={value} className="bg-surface-2">
            {value}
          </option>
        )}
        {missing && (
          <option value={value} className="bg-surface-2">
            {value} (disconnected)
          </option>
        )}
        {devices?.map((device) => (
          <option key={device.id} value={device.name} className="bg-surface-2">
            {device.name}
          </option>
        ))}
      </select>
      {failed && <p className="mt-1 text-xs text-rose-400">Couldn&apos;t list audio devices</p>}
    </div>
  );
}

export function ActionButton({
  icon: Icon,
  primary = false,
  disabled = false,
  onClick,
  children,
}: {
  icon: LucideIcon;
  primary?: boolean;
  disabled?: boolean;
  onClick: () => Promise<void>;
  children: React.ReactNode;
}) {
  const [busy, setBusy] = useState(false);

  const run = async () => {
    setBusy(true);
    try {
      await onClick();
    } finally {
      setBusy(false);
    }
  };

  return (
    <button onClick={run} disabled={busy || disabled} className={`${primary ? btnPrimary : btnSecondary} shrink-0`}>
      {busy ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <Icon className="w-3.5 h-3.5" />}
      {children}
    </button>
  );
}

export function StatusBadge({ ok, children }: { ok: boolean; children: React.ReactNode }) {
  return (
    <span
      className={`inline-flex items-center gap-1.5 px-2 py-0.5 rounded-md text-xs font-medium shrink-0 ${
        ok ? "bg-emerald-500/10 text-emerald-400" : "bg-white/[0.06] text-zinc-400"
      }`}
    >
      <span className={`w-1.5 h-1.5 rounded-full ${ok ? "bg-emerald-400" : "bg-zinc-500"}`} />
      {children}
    </span>
  );
}

function Section({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <section className="space-y-2">
      <h2 className="px-1 text-xs font-semibold text-zinc-400">{title}</h2>
      <div className="ytm-surface rounded-xl divide-y divide-white/[0.06]">{children}</div>
    </section>
  );
}

function Row({
  title,
  description,
  children,
}: {
  title: string;
  description?: React.ReactNode;
  children?: React.ReactNode;
}) {
  return (
    <div className="flex flex-wrap items-center justify-between gap-x-6 gap-y-2.5 px-4 py-3">
      <div className="min-w-0 flex-1 basis-52">
        <div className="text-xs font-medium text-zinc-100">{title}</div>
        {description && <div className="mt-0.5 text-xs text-zinc-400 leading-relaxed break-words">{description}</div>}
      </div>
      {children}
    </div>
  );
}

function ToggleRow({
  title,
  description,
  checked,
  disabled,
  onChange,
}: {
  title: string;
  description?: string;
  checked: boolean;
  disabled?: boolean;
  onChange: (checked: boolean) => void;
}) {
  return (
    <Row title={title} description={description}>
      <Toggle label={title} checked={checked} disabled={disabled} onChange={onChange} />
    </Row>
  );
}

function ScaleSlider({ value, onCommit }: { value: number; onCommit: (value: number) => void }) {
  const saved = Math.round(value * 100);
  const [percent, setPercent] = useState(saved);

  useEffect(() => setPercent(saved), [saved]);

  // Applying the scale mid-drag would move the slider out from under the pointer
  const commit = () => {
    if (percent !== saved) onCommit(percent / 100);
  };

  return (
    <div className="flex items-center gap-3">
      <input
        type="range"
        min={80}
        max={125}
        step={5}
        value={percent}
        onChange={(e) => setPercent(Number(e.target.value))}
        onPointerUp={commit}
        onKeyUp={commit}
        onBlur={commit}
        aria-label="Interface scale"
        aria-valuetext={`${percent}%`}
        className="ytm-slider w-40"
      />
      <span className="w-10 text-right text-xs tabular-nums text-zinc-300">{percent}%</span>
    </div>
  );
}

function hotkeyFromEvent(e: React.KeyboardEvent): string | null {
  const key = HOTKEY_KEYS[e.code] ?? /^(?:Key([A-Z])|Digit(\d)|(F(?:[1-9]|1[0-2])))$/.exec(e.code)?.slice(1).find(Boolean);
  if (!key) return null;

  const modifiers = [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift", e.metaKey && "Win"].filter(
    (m): m is string => !!m
  );
  // A bare letter or arrow would be captured system-wide
  const standalone = key.startsWith("Media") || /^F\d/.test(key);
  const hasModifier = modifiers.some((m) => m !== "Shift");
  return standalone || hasModifier ? [...modifiers, key].join("+") : null;
}

function HotkeyInput({
  label,
  value,
  disabled,
  onChange,
}: {
  label: string;
  value: string;
  disabled: boolean;
  onChange: (binding: string) => void;
}) {
  const [recording, setRecording] = useState(false);

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (!recording || e.key === "Tab") return;
    e.preventDefault();
    e.stopPropagation();
    if (e.key === "Escape") {
      setRecording(false);
    } else if (e.key === "Backspace" || e.key === "Delete") {
      onChange("");
      setRecording(false);
    } else {
      const binding = hotkeyFromEvent(e);
      if (!binding) return;
      onChange(binding);
      setRecording(false);
    }
  };

  return (
    <button
      disabled={disabled}
      onClick={() => setRecording(true)}
      onKeyDown={onKeyDown}
      onKeyUp={(e) => recording && e.preventDefault()}
      onBlur={() => setRecording(false)}
      aria-label={`${label} hotkey: ${value || "not set"}`}
      className={`min-w-40 px-3 py-1.5 rounded-lg bg-surface-0 border text-xs tabular-nums transition-colors disabled:opacity-40 ${
        recording ? "border-accent text-accent" : "border-white/[0.08] text-zinc-200 hover:border-white/[0.2]"
      }`}
    >
      {recording ? "Press keys..." : value || "Not set"}
    </button>
  );
}

function GeneralTab({
  config,
  update,
  appVersion,
  updateState,
  onCheckUpdates,
  onInstallUpdate,
  onOpenChangelog,
  onStarGitHub,
}: {
  config: AppConfig;
  update: UpdateConfig;
  appVersion: string;
  updateState: UpdateState;
  onCheckUpdates: () => void;
  onInstallUpdate: () => void;
  onOpenChangelog: () => void;
  onStarGitHub: () => void;
}) {
  const accent = config.accent_color.toLowerCase();
  const isCustom = !ACCENT_COLORS.some((c) => c.value === accent);
  const [manualCheckPhase, setManualCheckPhase] = useState<"idle" | "checking" | "checked">("idle");
  const sawCheckingRef = useRef(false);

  useEffect(() => {
    if (manualCheckPhase !== "checking") return;
    if (updateState.state === "checking") {
      sawCheckingRef.current = true;
      return;
    }
    if (sawCheckingRef.current || updateState.state === "error" || updateState.state === "ready" || updateState.state === "downloading") {
      sawCheckingRef.current = false;
      setManualCheckPhase("checked");
    }
  }, [updateState.state, manualCheckPhase]);

  // Separate effect so changing `manualCheckPhase` to "checked" does not immediately clear its own timer
  useEffect(() => {
    if (manualCheckPhase !== "checked" || updateState.state !== "up_to_date") return;
    const t = window.setTimeout(() => setManualCheckPhase("idle"), 4500);
    return () => window.clearTimeout(t);
  }, [manualCheckPhase, updateState.state]);

  const handleCheckClick = () => {
    sawCheckingRef.current = false;
    setManualCheckPhase("checking");
    onCheckUpdates();
  };

  return (
    <>
      <Section title="Startup">
        <ToggleRow
          title="Launch on Windows startup"
          description="Starts the YTM Desktop background player when you sign in to Windows."
          checked={config.launch_on_startup}
          onChange={(launch_on_startup) => update({ launch_on_startup })}
        />
      </Section>

      <Section title="Appearance">
        <Row title="Interface scale" description="Resizes text and controls across the app.">
          <ScaleSlider value={config.ui_scale} onCommit={(ui_scale) => update({ ui_scale })} />
        </Row>
        <Row title="Accent color">
          <div className="flex flex-wrap items-center gap-2">
            {ACCENT_COLORS.map((color) => (
              <button
                key={color.value}
                title={color.name}
                aria-label={color.name}
                aria-pressed={accent === color.value}
                onClick={() => update({ accent_color: color.value })}
                style={{ backgroundColor: color.value }}
                className={`w-6 h-6 rounded-full border-2 transition-transform hover:scale-110 ${
                  accent === color.value ? "border-white" : "border-transparent"
                }`}
              />
            ))}
            <label
              title="Custom color"
              className={`flex items-center gap-1.5 pl-1.5 pr-2 py-1 rounded-lg border text-xs cursor-pointer focus-within:border-accent ${
                isCustom ? "border-white/[0.3] text-white" : "border-white/[0.08] text-zinc-400 hover:text-zinc-200"
              }`}
            >
              <input
                type="color"
                value={accent}
                onChange={(e) => update({ accent_color: e.target.value }, SLIDER_DELAY)}
                aria-label="Custom accent color"
                className="w-4 h-4 p-0 border-0 bg-transparent cursor-pointer"
              />
              Custom
            </label>
          </div>
        </Row>
      </Section>

      <Section title="Accessibility">
        <ToggleRow
          title="Reduced motion"
          description="Turns off animations and transitions."
          checked={config.reduced_motion}
          onChange={(reduced_motion) => update({ reduced_motion })}
        />
        <ToggleRow
          title="High-contrast borders"
          description="Makes the edges of cards and panels easier to see."
          checked={config.high_contrast_borders}
          onChange={(high_contrast_borders) => update({ high_contrast_borders })}
        />
      </Section>

      <Section title="Updates & About">
        <ToggleRow
          title="Automatically check for updates"
          description="Quietly checks GitHub Releases on startup and in the background. Fails silently when offline."
          checked={config.auto_check_updates ?? true}
          onChange={(auto_check_updates) => update({ auto_check_updates })}
        />
        <div className="px-4 py-3.5 space-y-3">
          <div className="flex items-center justify-between gap-4">
            <div className="space-y-1 min-w-0">
              <div className="flex items-center gap-2 flex-wrap">
                <span className="text-[13px] font-semibold text-white">YTM Desktop</span>
                <span className="px-2 py-0.5 rounded-full bg-accent/15 border border-accent/35 text-accent text-xs font-semibold tabular-nums">
                  v{appVersion}
                </span>
                <button
                  type="button"
                  onClick={onOpenChangelog}
                  className="text-xs font-medium text-zinc-400 hover:text-accent underline decoration-zinc-700 hover:decoration-accent underline-offset-2 transition-colors"
                >
                  What&apos;s New
                </button>
                <button
                  type="button"
                  onClick={onStarGitHub}
                  className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-surface-0 hover:bg-amber-400/10 border border-white/[0.08] hover:border-amber-400/35 text-xs font-medium text-zinc-300 hover:text-amber-300 transition-colors"
                >
                  <Star className="w-3 h-3 text-amber-400" />
                  Star on GitHub
                </button>
                <span className="text-xs text-zinc-500">· Published by Grav</span>
              </div>
              <div className="text-xs text-zinc-400">
                {updateState.state === "error"
                  ? updateState.message
                  : updateState.state === "ready"
                    ? `Version v${updateState.version} is downloaded and checksum-verified — ready to install.`
                    : updateState.state === "downloading"
                      ? `Downloading YTM Desktop v${updateState.version} (${updateState.percent}%)...`
                      : manualCheckPhase === "checked" && updateState.state === "up_to_date"
                        ? "You're running the latest version of YTM Desktop."
                        : (config.auto_check_updates ?? true)
                          ? "Checks automatically on startup via SHA-256 verified GitHub Releases."
                          : "Automatic update checks are off. Click Check for updates anytime."}
              </div>
            </div>
            <div className="flex items-center gap-2 shrink-0">
              {updateState.state === "ready" ? (
                <button
                  type="button"
                  onClick={onInstallUpdate}
                  className="px-3.5 py-2 rounded-xl bg-emerald-500 hover:bg-emerald-400 text-zinc-950 text-xs font-semibold flex items-center gap-1.5 shadow-sm shadow-emerald-500/25 transition-all"
                >
                  <ArrowDownCircle className="w-3.5 h-3.5" />
                  Restart &amp; Update v{updateState.version}
                </button>
              ) : updateState.state === "downloading" ? (
                <button
                  type="button"
                  disabled
                  className="px-3.5 py-2 rounded-xl bg-accent/15 border border-accent/40 text-accent text-xs font-semibold flex items-center gap-1.5 tabular-nums transition-all"
                >
                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                  Downloading {updateState.percent}%
                </button>
              ) : manualCheckPhase === "checking" || updateState.state === "checking" ? (
                <button
                  type="button"
                  disabled
                  className={btnSecondary}
                >
                  <Loader2 className="w-3.5 h-3.5 animate-spin text-accent" />
                  Checking...
                </button>
              ) : manualCheckPhase === "checked" && updateState.state === "up_to_date" ? (
                <button
                  type="button"
                  onClick={handleCheckClick}
                  className="px-3.5 py-1.5 rounded-lg bg-emerald-500/15 border border-emerald-500/35 text-emerald-300 text-xs font-semibold flex items-center gap-1.5 transition-all"
                >
                  <CheckCircle2 className="w-3.5 h-3.5" />
                  Up to Date
                </button>
              ) : (
                <button
                  type="button"
                  onClick={handleCheckClick}
                  className={btnSecondary}
                >
                  <RefreshCw className="w-3.5 h-3.5 text-zinc-400" />
                  {updateState.state === "error" ? "Retry Update" : "Check for Updates"}
                </button>
              )}
            </div>
          </div>

          {updateState.state === "downloading" && (
            <div className="h-1.5 rounded-full bg-surface-0 overflow-hidden">
              <div
                className="h-full bg-accent transition-all duration-200"
                style={{ width: `${updateState.percent}%` }}
              />
            </div>
          )}
        </div>
      </Section>
    </>
  );
}

function AudioTab({
  config,
  update,
  onNotify,
}: {
  config: AppConfig;
  update: UpdateConfig;
  onNotify: (msg: string) => void;
}) {
  const { data: ytdlp, error, setData } = useLoader(() => api.getYtdlpStatus(), []);

  const install = async () => {
    try {
      const status = await api.installYtdlp();
      setData(() => status);
      onNotify(status.version ? `yt-dlp ${status.version} is ready` : "yt-dlp is ready");
    } catch (err) {
      onNotify(`Couldn't install yt-dlp: ${String(err)}`);
    }
  };

  const describeYtdlp = () => {
    if (error) return `Couldn't check status: ${error}`;
    if (!ytdlp) return "Checking...";
    if (!ytdlp.installed) return "Not installed. Some tracks may fail to play without it.";
    return `Version ${ytdlp.version ?? "unknown"}${ytdlp.path ? ` • ${ytdlp.path}` : ""}`;
  };

  return (
    <>
      <Section title="Output">
        <Row title="Output device" description="Audio plays through WASAPI on the selected device.">
          <OutputDeviceSelect
            value={config.output_device}
            onChange={(output_device) => update({ output_device })}
          />
        </Row>
        <Row title="Audio quality" description="Applies from the next track.">
          <div role="radiogroup" aria-label="Audio quality" className="flex p-0.5 rounded-lg bg-surface-0">
            {AUDIO_QUALITIES.map(({ value, label }) => (
              <button
                key={value}
                role="radio"
                aria-checked={config.audio_quality === value}
                onClick={() => update({ audio_quality: value })}
                className={`px-3 py-1.5 rounded-md text-xs font-medium transition-colors ${
                  config.audio_quality === value ? "bg-surface-3 text-white" : "text-zinc-400 hover:text-zinc-100"
                }`}
              >
                {label}
              </button>
            ))}
          </div>
        </Row>
      </Section>

      <Section title="Playback">
        <ToggleRow
          title="Loudness normalization"
          description="Evens out volume differences between tracks."
          checked={config.loudness_normalization}
          onChange={(loudness_normalization) => update({ loudness_normalization })}
        />
        <Row title="Target loudness" description="Lower values leave more headroom.">
          <LoudnessSlider
            value={config.target_loudness_lufs}
            disabled={!config.loudness_normalization}
            onChange={(target_loudness_lufs) => update({ target_loudness_lufs }, SLIDER_DELAY)}
          />
        </Row>
        <ToggleRow
          title="Gapless playback"
          description="Prepares the next track early so albums flow without pauses."
          checked={config.gapless_playback}
          onChange={(gapless_playback) => update({ gapless_playback })}
        />
        <ToggleRow
          title="Autoplay radio"
          description="Keeps playing similar music when the queue runs out."
          checked={config.autoplay_radio}
          onChange={(autoplay_radio) => update({ autoplay_radio })}
        />
      </Section>

      <Section title="Stream resolver">
        <ToggleRow
          title="Use yt-dlp for playback"
          description="Recommended for reliable high-speed streaming and caching; falls back to the built-in resolver if unavailable."
          checked={config.prefer_ytdlp_fallback}
          onChange={(prefer_ytdlp_fallback) => update({ prefer_ytdlp_fallback })}
        />
        <Row title="yt-dlp" description={describeYtdlp()}>
          <ActionButton icon={Download} onClick={install}>
            {ytdlp?.installed ? "Update yt-dlp" : "Install yt-dlp"}
          </ActionButton>
        </Row>
      </Section>
    </>
  );
}

function IntegrationsTab({
  config,
  update,
  onNotify,
}: {
  config: AppConfig;
  update: UpdateConfig;
  onNotify: (msg: string) => void;
}) {
  const cache = useLoader(() => api.getCacheStats(), []);
  const { hotkeys } = config;

  const setHotkey = (action: HotkeyAction, binding: string) => {
    const conflict = HOTKEYS.find((h) => h.action !== action && binding && hotkeys[h.action] === binding);
    if (conflict) {
      onNotify(`${binding} is already used for ${conflict.label}`);
      return;
    }
    update({ hotkeys: { ...hotkeys, [action]: binding } });
  };

  const resetHotkeys = () => {
    const defaults = Object.fromEntries(HOTKEYS.map((h) => [h.action, h.fallback])) as Record<HotkeyAction, string>;
    update({ hotkeys: { ...defaults, enabled: hotkeys.enabled } });
  };

  const clearCache = async () => {
    try {
      await api.clearCache();
      cache.reload();
      onNotify("Cache cleared");
    } catch (err) {
      onNotify(`Couldn't clear cache: ${String(err)}`);
    }
  };

  const restartDaemon = async () => {
    try {
      await api.restartDaemon();
      onNotify("Background daemon is restarting");
    } catch (err) {
      onNotify(`Couldn't restart daemon: ${String(err)}`);
    }
  };

  const describeCache = () => {
    if (cache.error) return `Couldn't read cache: ${cache.error}`;
    if (!cache.data) return "Calculating...";
    const { db_bytes, artwork_bytes, data_dir } = cache.data;
    return (
      <>
        Database {formatBytes(db_bytes)} • Audio &amp; artwork cache {formatBytes(artwork_bytes)}
        <span className="block text-zinc-400">{data_dir}</span>
      </>
    );
  };

  return (
    <>
      <Section title="Windows & Discord">
        <ToggleRow
          title="Windows media controls"
          description="Shows the current track in the Windows media flyout (SMTC) and responds to media keys."
          checked={config.smtc_enabled}
          onChange={(smtc_enabled) => update({ smtc_enabled })}
        />
        <ToggleRow
          title="Discord Rich Presence"
          description="Shares what you're listening to on your Discord profile (requires your own Discord Application ID)."
          checked={config.discord_rpc_enabled}
          onChange={(discord_rpc_enabled) => update({ discord_rpc_enabled })}
        />
        <Row
          title="Discord Application ID"
          description="Create an app at discord.com/developers/applications and paste its numeric Application ID here."
        >
          <input
            type="text"
            inputMode="numeric"
            value={config.discord_rpc_app_id ?? ""}
            disabled={!config.discord_rpc_enabled}
            onChange={(e) => {
              const cleaned = e.target.value.replace(/\s+/g, "");
              update({ discord_rpc_app_id: cleaned || null }, SLIDER_DELAY);
            }}
            placeholder="e.g. 1234567890123456789"
            aria-label="Discord Application ID"
            className={`${inputClass} w-64 max-w-full disabled:opacity-40`}
          />
        </Row>
        <ToggleRow
          title="Show when paused"
          description="Keeps the Discord status visible while playback is paused."
          checked={config.discord_rpc_show_paused}
          disabled={!config.discord_rpc_enabled}
          onChange={(discord_rpc_show_paused) => update({ discord_rpc_show_paused })}
        />
      </Section>

      <Section title="Global hotkeys">
        <ToggleRow
          title="Enable global hotkeys"
          description="Control playback from any app. Select a binding and press new keys, or Backspace to clear it."
          checked={hotkeys.enabled}
          onChange={(enabled) => update({ hotkeys: { ...hotkeys, enabled } })}
        />
        {HOTKEYS.map(({ action, label }) => (
          <Row key={action} title={label}>
            <HotkeyInput
              label={label}
              value={hotkeys[action]}
              disabled={!hotkeys.enabled}
              onChange={(binding) => setHotkey(action, binding)}
            />
          </Row>
        ))}
        <Row title="Default bindings">
          <button onClick={resetHotkeys} className={btnSecondary}>
            <Keyboard className="w-3.5 h-3.5" />
            Reset hotkeys
          </button>
        </Row>
      </Section>

      <Section title="Maintenance">
        <Row title="Local cache" description={describeCache()}>
          <ActionButton icon={Trash2} onClick={clearCache}>
            Clear cache
          </ActionButton>
        </Row>
        <Row title="Background daemon" description="Restarting stops playback for a moment.">
          <ActionButton icon={RotateCcw} onClick={restartDaemon}>
            Restart daemon
          </ActionButton>
        </Row>
      </Section>
    </>
  );
}

function AccountTab({
  account,
  onSignIn,
  onSignOut,
}: {
  account: AccountInfo;
  onSignIn: () => void;
  onSignOut: () => void;
}) {
  const { data: vault, error } = useLoader(() => api.getVaultStatus(), [account.signed_in]);
  const [showTechnical, setShowTechnical] = useState(false);

  return (
    <>
      <Section title="Google account">
        <div className="flex flex-wrap items-center gap-4 p-4">
          <Artwork src={account.avatar_url} icon={User} className="w-14 h-14 rounded-full shrink-0 border border-white/[0.1]" />
          <div className="min-w-0 flex-1">
            <div className="flex items-center gap-2.5 flex-wrap">
              <span className="font-brand text-base font-bold text-white truncate">
                {account.signed_in ? account.name ?? "Google Account" : "Not signed in"}
              </span>
              {account.is_premium && (
                <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-gradient-to-r from-amber-500/25 via-yellow-400/20 to-amber-500/25 border border-amber-400/45 text-amber-200 text-[0.68rem] font-bold uppercase tracking-wider">
                  <Crown className="w-3 h-3 text-amber-300" fill="currentColor" />
                  Premium
                </span>
              )}
            </div>
            <p className="mt-0.5 text-xs text-zinc-400 truncate">
              {account.signed_in
                ? account.handle ?? "Connected to YouTube Music"
                : "Sign in to sync your library, likes and playlists."}
            </p>
          </div>
          {account.signed_in ? (
            <button onClick={onSignOut} className={btnSecondary}>
              <LogOut className="w-3.5 h-3.5" />
              Sign out
            </button>
          ) : (
            <button onClick={onSignIn} className={btnPrimary}>
              <LogIn className="w-3.5 h-3.5" />
              Sign in with Google
            </button>
          )}
        </div>
        <Row
          title="Privacy & local encryption"
          description="Your sign-in stays on this PC and is encrypted with your Windows account. Signing out clears all stored credentials."
        >
          <StatusBadge ok={vault ? vault.dpapi_encrypted : true}>Protected</StatusBadge>
        </Row>
      </Section>

      <section className="ytm-surface rounded-xl overflow-hidden">
        <button
          type="button"
          onClick={() => setShowTechnical((v) => !v)}
          aria-expanded={showTechnical}
          className="w-full flex items-center justify-between gap-4 px-4 py-3.5 text-left hover:bg-white/[0.03] transition-colors"
        >
          <div>
            <div className="text-xs font-semibold text-zinc-200">Advanced &amp; Technical Security Info</div>
            <div className="mt-0.5 text-xs text-zinc-500">
              Vault path, isolation status, and local API diagnostics
            </div>
          </div>
          <ChevronDown
            className={`w-4 h-4 text-zinc-400 shrink-0 transition-transform ${showTechnical ? "rotate-180" : ""}`}
          />
        </button>

        {showTechnical && (
          <div className="border-t border-white/[0.06] divide-y divide-white/[0.06]">
            {vault ? (
              <>
                <Row
                  title="Windows DPAPI vault"
                  description={
                    <>
                      Session cookies encrypted with your Windows user profile.
                      <span className="block text-zinc-500 mt-0.5 break-all">{vault.vault_path}</span>
                    </>
                  }
                >
                  <StatusBadge ok={vault.dpapi_encrypted}>
                    {!vault.dpapi_encrypted
                      ? "Not encrypted"
                      : vault.vault_exists
                        ? "Encryption active"
                        : "Ready, no session stored"}
                  </StatusBadge>
                </Row>
                <Row
                  title="Isolated sign-in profile"
                  description="Google sign-in and background cookie rotation run in an isolated WebView2 profile separate from the main UI."
                >
                  <StatusBadge ok>Isolated</StatusBadge>
                </Row>
                <Row
                  title="Browser request blocking"
                  description="The local API validates Host headers and rejects any request with an Origin header so websites can't control YTM Desktop."
                >
                  <StatusBadge ok={vault.origin_header_blocked}>
                    {vault.origin_header_blocked ? "Blocked" : "Off"}
                  </StatusBadge>
                </Row>
                <Row title="Loopback endpoint" description="Only reachable from this PC with a private token.">
                  <code className="text-xs text-zinc-300">{vault.ipc_endpoint}</code>
                </Row>
              </>
            ) : (
              <Row
                title="Vault status"
                description={error ? `Couldn't read vault status: ${error}` : "Checking..."}
              >
                <Database className="w-4 h-4 text-zinc-500" />
              </Row>
            )}
          </div>
        )}
      </section>
    </>
  );
}

export function SettingsView({
  initialTab,
  config,
  account,
  appVersion,
  updateState,
  onTabChange,
  onSaveConfig,
  onSignIn,
  onSignOut,
  onCheckUpdates,
  onInstallUpdate,
  onOpenChangelog,
  onStarGitHub,
  onNotify,
}: {
  initialTab?: "general" | "audio" | "integrations" | "account";
  config: AppConfig;
  account: AccountInfo;
  appVersion: string;
  updateState: UpdateState;
  onTabChange: (tab: SettingsTab) => void;
  onSaveConfig: (next: AppConfig) => Promise<void>;
  onSignIn: () => void;
  onSignOut: () => void;
  onCheckUpdates: () => void;
  onInstallUpdate: () => void;
  onOpenChangelog: () => void;
  onStarGitHub: () => void;
  onNotify: (msg: string) => void;
}) {
  // Route owns the active tab so TitleBar/Sidebar shortcuts always switch cleanly
  const tab: SettingsTab = initialTab ?? "general";
  const { draft, update } = useConfigDraft(config, onSaveConfig);

  return (
    <div className="p-6 max-w-4xl mx-auto space-y-6">
      <h1 className="text-xl font-semibold text-white">Settings</h1>

      <div role="tablist" aria-label="Settings" className="flex gap-1 border-b border-white/[0.06] overflow-x-auto">
        {TABS.map(({ id, label, icon: Icon }) => (
          <button
            key={id}
            role="tab"
            aria-selected={tab === id}
            onClick={() => tab !== id && onTabChange(id)}
            className={`shrink-0 flex items-center gap-1.5 px-3 py-2.5 -outline-offset-2 text-xs font-medium border-b-2 transition-colors ${
              tab === id ? "border-accent text-white" : "border-transparent text-zinc-400 hover:text-zinc-100"
            }`}
          >
            <Icon className="w-3.5 h-3.5" />
            {label}
          </button>
        ))}
      </div>

      {tab === "general" && (
        <GeneralTab
          config={draft}
          update={update}
          appVersion={appVersion}
          updateState={updateState}
          onCheckUpdates={onCheckUpdates}
          onInstallUpdate={onInstallUpdate}
          onOpenChangelog={onOpenChangelog}
          onStarGitHub={onStarGitHub}
        />
      )}
      {tab === "audio" && <AudioTab config={draft} update={update} onNotify={onNotify} />}
      {tab === "integrations" && <IntegrationsTab config={draft} update={update} onNotify={onNotify} />}
      {tab === "account" && <AccountTab account={account} onSignIn={onSignIn} onSignOut={onSignOut} />}
    </div>
  );
}
