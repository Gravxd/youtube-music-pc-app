import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  ArrowLeft,
  ArrowRight,
  Bell,
  Check,
  Crown,
  Download,
  Headphones,
  LayoutGrid,
  Loader2,
  LogIn,
  PictureInPicture2,
  ShieldCheck,
  Sliders,
  Sparkles,
  User,
  Zap,
} from "lucide-react";
import { api } from "../api";
import type { AccountInfo, AppConfig, AudioQuality, StreamDeckStatus, YtdlpStatus } from "../types";
import { Artwork, btnPrimary, btnSecondary, inputClass } from "./HomeView";
import { OutputDeviceSelect, StatusBadge, Toggle } from "./SettingsView";
import {
  AVATAR_PRESETS,
  UserAvatar,
  extractFirstName,
  getDisplayName,
  getInitials,
} from "../utils/profile";

interface SetupWizardProps {
  initialConfig: AppConfig;
  account: AccountInfo;
  onSignIn: () => void;
  onComplete: (saved: AppConfig) => Promise<void>;
  onNotify: (msg: string) => void;
}

const STEPS = [
  { label: "Welcome", icon: Sparkles },
  { label: "Audio", icon: Headphones },
  { label: "Extras", icon: LayoutGrid },
  { label: "Ready", icon: Check },
] as const;

const QUALITIES: { value: AudioQuality; label: string; desc: string }[] = [
  { value: "normal", label: "Normal", desc: "Balanced bandwidth & fast caching" },
  { value: "high", label: "High (256 kbps)", desc: "Crispest quality for headphones & speakers" },
];

export function SetupWizard({
  initialConfig,
  account,
  onSignIn,
  onComplete,
  onNotify,
}: SetupWizardProps) {
  const [step, setStep] = useState(0);
  const [draft, setDraft] = useState<AppConfig>(initialConfig);
  const [saving, setSaving] = useState(false);
  const [streamDeck, setStreamDeck] = useState<StreamDeckStatus | null>(null);
  const [installingSd, setInstallingSd] = useState(false);
  const [ytdlp, setYtdlp] = useState<YtdlpStatus | null>(null);
  const [installingYtdlp, setInstallingYtdlp] = useState(false);

  useEffect(() => {
    api.getStreamDeckStatus().then(setStreamDeck).catch(() => {});
    api.getYtdlpStatus().then(setYtdlp).catch(() => {});
    const unlistenInstalling = listen<boolean>("ytdlp-installing", (ev) => {
      setInstallingYtdlp(Boolean(ev.payload));
    });
    const unlistenStatus = listen<YtdlpStatus>("ytdlp-status", (ev) => {
      setYtdlp(ev.payload);
      setInstallingYtdlp(false);
    });
    return () => {
      unlistenInstalling.then((u) => u()).catch(() => {});
      unlistenStatus.then((u) => u()).catch(() => {});
    };
  }, []);

  const update = (patch: Partial<AppConfig>) => {
    setDraft((prev) => ({ ...prev, ...patch }));
  };

  const finish = async () => {
    setSaving(true);
    try {
      const finalCfg: AppConfig = { ...draft, setup_completed: true };
      await onComplete(finalCfg);
    } finally {
      setSaving(false);
    }
  };

  const installStreamDeck = async () => {
    setInstallingSd(true);
    try {
      const next = await api.installStreamDeckPlugin();
      setStreamDeck(next);
      onNotify("Stream Deck plugin installed");
    } catch (e) {
      onNotify(`Stream Deck install failed: ${String(e)}`);
    } finally {
      setInstallingSd(false);
    }
  };

  const installYtdlp = async () => {
    setInstallingYtdlp(true);
    try {
      const next = await api.installYtdlp();
      setYtdlp(next);
      onNotify("Playback engine ready");
    } catch (e) {
      onNotify(`Playback engine setup failed: ${String(e)}`);
    } finally {
      setInstallingYtdlp(false);
    }
  };

  return (
    <div className="flex-1 w-full bg-surface-0 flex flex-col justify-between overflow-hidden relative">
      {/* Subtle ambient glow */}
      <div
        className="pointer-events-none absolute -top-40 left-1/2 -translate-x-1/2 w-[36rem] h-[22rem] rounded-full opacity-15 blur-3xl"
        style={{ background: "radial-gradient(circle, var(--ytm-accent, #ff0033) 0%, transparent 70%)" }}
      />

      {/* Top header + step pills */}
      <header className="relative z-10 px-8 pt-5 pb-4 flex flex-wrap items-center justify-between gap-4 border-b border-white/[0.06]">
        <div className="flex items-center gap-3">
          <span className="w-8 h-8 rounded-full bg-[#ff0033] flex items-center justify-center shrink-0 shadow-[0_4px_14px_rgba(255,0,51,0.35)]">
            <span className="w-5 h-5 rounded-full border-[1.75px] border-white/90 flex items-center justify-center">
              <span className="w-0 h-0 ml-[1.5px] border-t-[4px] border-t-transparent border-b-[4px] border-b-transparent border-l-[7px] border-l-white" />
            </span>
          </span>
          <div>
            <div className="font-brand font-bold text-base text-white leading-none">YTM Desktop</div>
            <div className="text-xs text-zinc-400 mt-0.5">Quick Setup</div>
          </div>
        </div>

        <div className="flex items-center gap-1.5">
          {STEPS.map((s, idx) => {
            const done = idx < step;
            const active = idx === step;
            return (
              <button
                key={s.label}
                type="button"
                onClick={() => idx <= step && setStep(idx)}
                className={`px-3 py-1.5 rounded-full text-xs font-medium flex items-center gap-1.5 transition-all ${
                  active
                    ? "bg-accent text-white font-semibold"
                    : done
                      ? "bg-surface-2 text-zinc-200 hover:bg-surface-3"
                      : "bg-surface-1 text-zinc-500 cursor-default"
                }`}
              >
                <span className="w-4 h-4 rounded-full bg-black/25 flex items-center justify-center text-[10px]">
                  {done ? <Check className="w-2.5 h-2.5" /> : idx + 1}
                </span>
                {s.label}
              </button>
            );
          })}
        </div>
      </header>

      {/* Main wizard step content */}
      <main className="relative z-10 flex-1 overflow-y-auto px-8 py-6 flex items-center justify-center">
        <div className="w-full max-w-2xl">
          {step === 0 && (
            <div className="space-y-6 text-center">
              <div className="space-y-2.5">
                <div className="inline-flex items-center gap-2 px-3 py-1 rounded-full bg-accent/15 border border-accent/30 text-accent text-xs font-semibold">
                  Fast · Native Windows 11 · Lightweight
                </div>
                <h1 className="font-brand text-3xl font-extrabold tracking-tight text-white">
                  Welcome to YTM Desktop
                </h1>
                <p className="text-xs text-zinc-400 max-w-lg mx-auto leading-relaxed">
                  Let&apos;s get your music playing in less than a minute. Connect your Google account or start with recommended settings right away.
                </p>
              </div>

              <div className="grid grid-cols-3 gap-3 text-left">
                <div className="ytm-surface rounded-xl p-3.5">
                  <Zap className="w-4 h-4 text-accent mb-2" />
                  <div className="text-xs font-semibold text-zinc-100">Instant Playback</div>
                  <p className="text-[0.72rem] text-zinc-400 mt-1 leading-relaxed">
                    Pure-Rust audio engine with instant starts and automatic session restore.
                  </p>
                </div>
                <div className="ytm-surface rounded-xl p-3.5">
                  <Sliders className="w-4 h-4 text-sky-400 mb-2" />
                  <div className="text-xs font-semibold text-zinc-100">Native Audio &amp; EQ</div>
                  <p className="text-[0.72rem] text-zinc-400 mt-1 leading-relaxed">
                    WASAPI output selection, 10-band EQ, loudness normalization, and crossfade.
                  </p>
                </div>
                <div className="ytm-surface rounded-xl p-3.5">
                  <ShieldCheck className="w-4 h-4 text-emerald-400 mb-2" />
                  <div className="text-xs font-semibold text-zinc-100">Private by Default</div>
                  <p className="text-[0.72rem] text-zinc-400 mt-1 leading-relaxed">
                    Your Google sign-in stays on this PC and is encrypted with Windows DPAPI.
                  </p>
                </div>
              </div>

              {/* Google Sign-In card */}
              <div className="ytm-surface rounded-xl p-4 flex flex-wrap items-center justify-between gap-4 text-left">
                <div className="flex items-center gap-3 min-w-0">
                  <UserAvatar
                    account={account}
                    config={draft}
                    size="md"
                    className="border border-white/[0.1]"
                  />
                  <div className="min-w-0">
                    <div className="flex items-center gap-2">
                      <span className="text-xs font-semibold text-white truncate">
                        {account.signed_in
                          ? getDisplayName(draft, account) ?? account.name ?? "Signed in with Google"
                          : "Connect YouTube Music"}
                      </span>
                      {account.is_premium && (
                        <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-full bg-amber-500/20 border border-amber-400/40 text-amber-200 text-[9px] font-bold uppercase">
                          <Crown className="w-2.5 h-2.5 text-amber-300" fill="currentColor" />
                          Premium
                        </span>
                      )}
                    </div>
                    <p className="text-xs text-zinc-400 mt-0.5">
                      {account.signed_in
                        ? "Your playlists, likes, and personalized mixes are synced."
                        : "Sync your playlists, liked songs, and mixes — or skip and browse publicly."}
                    </p>
                  </div>
                </div>
                {account.signed_in ? (
                  <StatusBadge ok>Connected</StatusBadge>
                ) : (
                  <button type="button" onClick={onSignIn} className={btnPrimary}>
                    <LogIn className="w-3.5 h-3.5" />
                    Sign in with Google
                  </button>
                )}
              </div>

              {/* Personalize display name & avatar */}
              <div className="ytm-surface rounded-xl p-4 text-left space-y-3">
                <div className="flex flex-wrap items-center justify-between gap-3">
                  <div>
                    <div className="text-xs font-semibold text-zinc-100">What should we call you?</div>
                    <div className="text-[0.72rem] text-zinc-400 mt-0.5">
                      Optional local name &amp; avatar — defaults to your Google first name.
                    </div>
                  </div>
                  <input
                    type="text"
                    maxLength={40}
                    value={draft.display_name ?? ""}
                    onChange={(e) => update({ display_name: e.target.value || null })}
                    placeholder={extractFirstName(account.name) ?? "Your name"}
                    aria-label="What should we call you"
                    className={`${inputClass} !w-52`}
                  />
                </div>
                <div className="flex flex-wrap items-center gap-2 pt-1">
                  <button
                    type="button"
                    onClick={() => update({ avatar_preset: null })}
                    className={`flex items-center gap-1.5 pl-1 pr-2 py-1 rounded-full border text-[0.72rem] transition-colors ${
                      !draft.avatar_preset || draft.avatar_preset === "google"
                        ? "border-accent bg-accent/15 text-white font-medium"
                        : "border-white/[0.08] bg-surface-0 text-zinc-300 hover:border-white/[0.2]"
                    }`}
                  >
                    <Artwork src={account.avatar_url} icon={User} className="w-5 h-5 rounded-full" />
                    Google
                  </button>
                  <button
                    type="button"
                    onClick={() => update({ avatar_preset: "initials" })}
                    className={`flex items-center gap-1.5 pl-1 pr-2 py-1 rounded-full border text-[0.72rem] transition-colors ${
                      draft.avatar_preset === "initials"
                        ? "border-accent bg-accent/15 text-white font-medium"
                        : "border-white/[0.08] bg-surface-0 text-zinc-300 hover:border-white/[0.2]"
                    }`}
                  >
                    <span className="w-5 h-5 rounded-full bg-accent text-white text-[0.62rem] font-bold flex items-center justify-center">
                      {getInitials(getDisplayName(draft, account) ?? account.name)}
                    </span>
                    Initials
                  </button>
                  {AVATAR_PRESETS.map((preset) => {
                    const Icon = preset.icon;
                    const selected = draft.avatar_preset === preset.id;
                    return (
                      <button
                        key={preset.id}
                        type="button"
                        title={preset.label}
                        onClick={() => update({ avatar_preset: preset.id })}
                        className={`p-0.5 rounded-full border-2 transition-transform hover:scale-105 ${
                          selected ? "border-white scale-105" : "border-transparent"
                        }`}
                      >
                        <span
                          className={`w-6 h-6 rounded-full bg-gradient-to-br ${preset.gradient} text-white flex items-center justify-center`}
                        >
                          <Icon className="w-3 h-3" />
                        </span>
                      </button>
                    );
                  })}
                </div>
              </div>

              <div className="pt-1 flex flex-col items-center gap-1.5">
                <button
                  type="button"
                  disabled={saving}
                  onClick={finish}
                  className={`${btnSecondary} px-4 py-2`}
                >
                  {saving ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <Zap className="w-3.5 h-3.5 text-accent" />}
                  {saving ? "Starting..." : "Quick Start with Recommended Settings"}
                </button>
                <span className="text-[0.7rem] text-zinc-500">
                  Or click Continue below to pick your speakers, crossfade, and extras.
                </span>
              </div>
            </div>
          )}

          {step === 1 && (
            <div className="space-y-5">
              <div>
                <h2 className="font-brand text-2xl font-bold text-white">Audio &amp; Playback Feel</h2>
                <p className="text-xs text-zinc-400 mt-1">
                  Pick your playback device and tune how tracks flow together. You can change these anytime in Settings.
                </p>
              </div>

              <div className="ytm-surface rounded-xl divide-y divide-white/[0.06]">
                <div className="flex flex-wrap items-center justify-between gap-4 px-4 py-3.5">
                  <div>
                    <div className="text-xs font-medium text-zinc-100">Audio output device</div>
                    <div className="text-xs text-zinc-400 mt-0.5">
                      System Default automatically follows your Windows audio switcher.
                    </div>
                  </div>
                  <OutputDeviceSelect
                    value={draft.output_device}
                    onChange={(output_device) => update({ output_device })}
                  />
                </div>

                <div className="px-4 py-3.5 space-y-2.5">
                  <div className="text-xs font-medium text-zinc-100">Streaming quality</div>
                  <div className="grid grid-cols-2 gap-2.5">
                    {QUALITIES.map((q) => {
                      const active = draft.audio_quality === q.value;
                      return (
                        <button
                          key={q.value}
                          type="button"
                          onClick={() => update({ audio_quality: q.value })}
                          className={`text-left p-3 rounded-xl border transition-all ${
                            active
                              ? "bg-accent/15 border-accent text-white"
                              : "bg-surface-0 border-white/[0.08] text-zinc-300 hover:border-white/[0.18]"
                          }`}
                        >
                          <div className="text-xs font-semibold">{q.label}</div>
                          <div className="text-[0.7rem] text-zinc-400 mt-0.5">{q.desc}</div>
                        </button>
                      );
                    })}
                  </div>
                </div>

                <div className="flex items-center justify-between gap-4 px-4 py-3.5">
                  <div>
                    <div className="text-xs font-medium text-zinc-100">Loudness normalization</div>
                    <div className="text-xs text-zinc-400 mt-0.5">
                      Keeps quiet and loud songs at a comfortable, consistent volume.
                    </div>
                  </div>
                  <Toggle
                    label="Loudness normalization"
                    checked={draft.loudness_normalization}
                    onChange={(loudness_normalization) => update({ loudness_normalization })}
                  />
                </div>

                <div className="flex flex-wrap items-center justify-between gap-4 px-4 py-3.5">
                  <div>
                    <div className="text-xs font-medium text-zinc-100">Smooth crossfade</div>
                    <div className="text-xs text-zinc-400 mt-0.5">
                      Blend the end of one song seamlessly into the next (0s = crisp gapless).
                    </div>
                  </div>
                  <div className="flex items-center gap-3">
                    <input
                      type="range"
                      min={0}
                      max={12}
                      step={1}
                      value={draft.crossfade_secs}
                      onChange={(e) => update({ crossfade_secs: Number(e.target.value) })}
                      className="ytm-slider w-36"
                      aria-label="Crossfade seconds"
                    />
                    <span className="w-10 text-right text-xs font-medium tabular-nums text-zinc-200">
                      {draft.crossfade_secs === 0 ? "Off" : `${draft.crossfade_secs}s`}
                    </span>
                  </div>
                </div>

                <div className="flex items-center justify-between gap-4 px-4 py-3.5">
                  <div>
                    <div className="text-xs font-medium text-zinc-100">Launch on Windows startup</div>
                    <div className="text-xs text-zinc-400 mt-0.5">
                      Start the lightweight background audio player quietly when you sign in.
                    </div>
                  </div>
                  <Toggle
                    label="Launch on Windows startup"
                    checked={draft.launch_on_startup}
                    onChange={(launch_on_startup) => update({ launch_on_startup })}
                  />
                </div>

                <div className="flex flex-wrap items-center justify-between gap-4 px-4 py-3.5">
                  <div>
                    <div className="text-xs font-medium text-zinc-100">Playback engine (yt-dlp)</div>
                    <div className="text-xs text-zinc-400 mt-0.5">
                      Verified automatically on first launch for instant, reliable streaming.
                    </div>
                  </div>
                  {ytdlp?.installed ? (
                    <StatusBadge ok>
                      Ready{ytdlp.version ? ` (${ytdlp.version})` : ""}
                    </StatusBadge>
                  ) : installingYtdlp ? (
                    <span className="inline-flex items-center gap-1.5 text-xs text-zinc-300">
                      <Loader2 className="w-3.5 h-3.5 animate-spin text-accent" />
                      Setting up...
                    </span>
                  ) : (
                    <button
                      type="button"
                      onClick={installYtdlp}
                      className={btnSecondary}
                    >
                      <Download className="w-3.5 h-3.5" />
                      Install now
                    </button>
                  )}
                </div>
              </div>
            </div>
          )}

          {step === 2 && (
            <div className="space-y-5">
              <div>
                <h2 className="font-brand text-2xl font-bold text-white">Optional Extras</h2>
                <p className="text-xs text-zinc-400 mt-1">
                  Personalize how YTM Desktop fits into your desktop setup.
                </p>
              </div>

              <div className="ytm-surface rounded-xl divide-y divide-white/[0.06]">
                <div className="flex flex-wrap items-center justify-between gap-4 px-4 py-3.5">
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-2">
                      <LayoutGrid className="w-4 h-4 text-accent shrink-0" />
                      <span className="text-xs font-semibold text-zinc-100">Elgato Stream Deck Plugin</span>
                      {streamDeck && (
                        <StatusBadge ok={streamDeck.plugin_installed || streamDeck.stream_deck_detected}>
                          {streamDeck.plugin_installed
                            ? "Installed"
                            : streamDeck.stream_deck_detected
                              ? "Detected"
                              : "Not found"}
                        </StatusBadge>
                      )}
                    </div>
                    <p className="text-xs text-zinc-400 mt-1">
                      Control playback, live artwork, likes, playlists, and volume dials directly from your Stream Deck.
                    </p>
                  </div>
                  {streamDeck?.stream_deck_detected && !streamDeck.plugin_installed && (
                    <button
                      type="button"
                      disabled={installingSd}
                      onClick={installStreamDeck}
                      className={btnPrimary}
                    >
                      {installingSd ? (
                        <Loader2 className="w-3.5 h-3.5 animate-spin" />
                      ) : (
                        <Download className="w-3.5 h-3.5" />
                      )}
                      Install Plugin
                    </button>
                  )}
                </div>

                <div className="flex items-center justify-between gap-4 px-4 py-3.5">
                  <div>
                    <div className="text-xs font-medium text-zinc-100 flex items-center gap-2">
                      <Sparkles className="w-3.5 h-3.5 text-amber-400" />
                      Dynamic album-art tinting
                    </div>
                    <div className="text-xs text-zinc-400 mt-0.5">
                      Subtly tints ambient glows using colors from the current song&apos;s cover art.
                    </div>
                  </div>
                  <Toggle
                    label="Dynamic album-art tinting"
                    checked={draft.dynamic_accent}
                    onChange={(dynamic_accent) => update({ dynamic_accent })}
                  />
                </div>

                <div className="flex items-center justify-between gap-4 px-4 py-3.5">
                  <div>
                    <div className="text-xs font-medium text-zinc-100 flex items-center gap-2">
                      <PictureInPicture2 className="w-3.5 h-3.5 text-sky-400" />
                      Resume last session
                    </div>
                    <div className="text-xs text-zinc-400 mt-0.5">
                      Remembers your queue and track position across restarts (restored paused so it never blasts audio).
                    </div>
                  </div>
                  <Toggle
                    label="Resume last session"
                    checked={draft.resume_last_session}
                    onChange={(resume_last_session) => update({ resume_last_session })}
                  />
                </div>

                <div className="flex items-center justify-between gap-4 px-4 py-3.5">
                  <div>
                    <div className="text-xs font-medium text-zinc-100 flex items-center gap-2">
                      <Bell className="w-3.5 h-3.5 text-zinc-400" />
                      Now-Playing desktop notifications
                    </div>
                    <div className="text-xs text-zinc-400 mt-0.5">
                      Show a quiet Windows toast when the track changes (off by default).
                    </div>
                  </div>
                  <Toggle
                    label="Now-Playing desktop notifications"
                    checked={draft.now_playing_notifications}
                    onChange={(now_playing_notifications) => update({ now_playing_notifications })}
                  />
                </div>
              </div>

              <p className="text-xs text-zinc-500 px-1">
                Tip: Pop out the always-on-top <span className="text-zinc-300 font-medium">Mini-Player</span> anytime from the player bar, and connect <span className="text-zinc-300 font-medium">Last.fm / ListenBrainz</span> in Settings → Integrations.
              </p>
            </div>
          )}

          {step === 3 && (
            <div className="text-center space-y-6 py-2">
              <div className="w-14 h-14 rounded-2xl bg-emerald-500/15 border border-emerald-500/35 text-emerald-400 flex items-center justify-center mx-auto">
                <Check className="w-7 h-7" />
              </div>
              <div>
                <h2 className="font-brand text-3xl font-extrabold text-white">You&apos;re All Set</h2>
                <p className="text-xs text-zinc-400 mt-1.5 max-w-md mx-auto leading-relaxed">
                  Everything is tuned and ready. You can re-run this wizard or adjust any preference anytime in Settings.
                </p>
              </div>

              <div className="grid grid-cols-2 gap-3 text-left max-w-lg mx-auto">
                <div className="ytm-surface rounded-xl p-3.5">
                  <div className="text-[0.7rem] text-zinc-400">Account</div>
                  <div className="text-xs font-semibold text-white mt-0.5 truncate">
                    {account.signed_in ? account.name ?? "Signed in" : "Browsing signed out"}
                  </div>
                </div>
                <div className="ytm-surface rounded-xl p-3.5">
                  <div className="text-[0.7rem] text-zinc-400">Audio Output</div>
                  <div className="text-xs font-semibold text-white mt-0.5 truncate">
                    {draft.output_device ?? "System Default"}
                  </div>
                </div>
                <div className="ytm-surface rounded-xl p-3.5">
                  <div className="text-[0.7rem] text-zinc-400">Playback Feel</div>
                  <div className="text-xs font-semibold text-white mt-0.5">
                    {draft.loudness_normalization ? "Normalized" : "Raw"} ·{" "}
                    {draft.crossfade_secs > 0 ? `${draft.crossfade_secs}s crossfade` : "Gapless"}
                  </div>
                </div>
                <div className="ytm-surface rounded-xl p-3.5">
                  <div className="text-[0.7rem] text-zinc-400">Extras</div>
                  <div className="text-xs font-semibold text-white mt-0.5">
                    {draft.dynamic_accent ? "Dynamic tint" : "Fixed accent"} ·{" "}
                    {draft.resume_last_session ? "Resume on" : "Fresh start"}
                  </div>
                </div>
              </div>
            </div>
          )}
        </div>
      </main>

      {/* Bottom footer navigation */}
      <footer className="relative z-10 px-8 py-4 border-t border-white/[0.06] flex items-center justify-between">
        <div>
          {step > 0 ? (
            <button
              type="button"
              onClick={() => setStep((s) => Math.max(0, s - 1))}
              className={btnSecondary}
            >
              <ArrowLeft className="w-3.5 h-3.5" />
              Back
            </button>
          ) : (
            <button
              type="button"
              disabled={saving}
              onClick={finish}
              className="text-xs text-zinc-400 hover:text-zinc-200 transition-colors"
            >
              Skip setup
            </button>
          )}
        </div>

        <div className="flex items-center gap-2">
          {step < STEPS.length - 1 ? (
            <button
              type="button"
              onClick={() => setStep((s) => Math.min(STEPS.length - 1, s + 1))}
              className={btnPrimary}
            >
              Continue
              <ArrowRight className="w-3.5 h-3.5" />
            </button>
          ) : (
            <button
              type="button"
              disabled={saving}
              onClick={finish}
              className={`${btnPrimary} px-5`}
            >
              {saving ? (
                <Loader2 className="w-3.5 h-3.5 animate-spin" />
              ) : (
                <Check className="w-3.5 h-3.5" />
              )}
              {saving ? "Finishing..." : "Start Listening"}
            </button>
          )}
        </div>
      </footer>
    </div>
  );
}
