import React from "react";
import { RotateCcw } from "lucide-react";
import type { AppConfig } from "../types";
import { Modal, Pill, btnSecondary } from "./HomeView";
import { LoudnessSlider, OutputDeviceSelect, Toggle, useConfigDraft } from "./SettingsView";

const FREQUENCIES = ["31Hz", "62Hz", "125Hz", "250Hz", "500Hz", "1kHz", "2kHz", "4kHz", "8kHz", "16kHz"];
const MAX_GAIN = 12;
const SAVE_DELAY = 150;

const PRESETS: Record<string, number[]> = {
  Flat: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
  "Bass Boost": [6, 5, 4, 2.5, 1, 0, 0, 0, 0, 0],
  Vocal: [-2, -2, -1, 0.5, 2, 3.5, 3.5, 2.5, 1, 0],
  Electronic: [5, 4, 1.5, 0, -1.5, 0.5, 1, 2, 4, 4.5],
  Rock: [4, 3, 2, 0.5, -1, -0.5, 1, 2.5, 3.5, 4],
  Acoustic: [2.5, 2.5, 2, 1, 1.5, 1, 1.5, 2, 2, 1.5],
  "Late Night": [-4, -3, -1.5, 0, 1.5, 2, 2, 1, -1, -2],
};

function formatGain(gain: number): string {
  return gain > 0 ? `+${gain}` : String(gain);
}

export function EqModal({
  config,
  onClose,
  onSaveConfig,
}: {
  config: AppConfig;
  onClose: () => void;
  onSaveConfig: (next: AppConfig) => Promise<void>;
}) {
  const { draft, update } = useConfigDraft(config, onSaveConfig);
  const { eq } = draft;

  const applyPreset = (preset: string) => update({ eq: { enabled: true, preset, bands: [...PRESETS[preset]] } });

  const setBand = (index: number, gain: number) =>
    update(
      { eq: { enabled: true, preset: "Custom", bands: eq.bands.map((b, i) => (i === index ? gain : b)) } },
      SAVE_DELAY
    );

  return (
    <Modal title="Equalizer & output" className="max-w-2xl" onClose={onClose}>
      <div className="space-y-5">
        <div className="flex items-center justify-between gap-4">
          <div>
            <p className="text-xs font-medium text-zinc-100">Enable equalizer</p>
            <p className="mt-0.5 text-xs text-zinc-400">Preset: {eq.preset}</p>
          </div>
          <Toggle
            label="Enable equalizer"
            checked={eq.enabled}
            onChange={(enabled) => update({ eq: { ...eq, enabled } })}
          />
        </div>

        <div className="flex flex-wrap items-center gap-2">
          {Object.keys(PRESETS).map((preset) => (
            <Pill key={preset} active={eq.preset === preset} onClick={() => applyPreset(preset)}>
              {preset}
            </Pill>
          ))}
          <button onClick={() => applyPreset("Flat")} className={`${btnSecondary} ml-auto !py-1.5`}>
            <RotateCcw className="w-3.5 h-3.5" />
            Reset
          </button>
        </div>

        <div className="flex gap-2 p-4 rounded-xl bg-surface-0 border border-white/[0.06]">
          <div
            aria-hidden
            className="flex flex-col justify-between h-44 mt-6 text-right text-[0.68rem] leading-none tabular-nums text-zinc-500"
          >
            <span>+12</span>
            <span>0</span>
            <span>-12</span>
          </div>
          <div className={`flex-1 grid grid-cols-10 transition-opacity ${eq.enabled ? "" : "opacity-50"}`}>
            {FREQUENCIES.map((frequency, i) => {
              const gain = eq.bands[i] ?? 0;
              return (
                <div key={frequency} className="flex flex-col items-center">
                  <span className="h-6 text-xs tabular-nums text-zinc-300">{formatGain(gain)}</span>
                  <div className="relative w-full h-44 flex items-center justify-center">
                    <span className="absolute inset-x-0 top-1/2 h-px bg-white/[0.08]" />
                    <input
                      type="range"
                      min={-MAX_GAIN}
                      max={MAX_GAIN}
                      step={0.5}
                      value={gain}
                      onChange={(e) => setBand(i, Number(e.target.value))}
                      onDoubleClick={() => setBand(i, 0)}
                      aria-label={`${frequency} gain`}
                      aria-orientation="vertical"
                      aria-valuetext={`${formatGain(gain)} dB`}
                      title="Double-click to reset"
                      className="ytm-slider absolute w-44 -rotate-90"
                    />
                  </div>
                  <span className="mt-2 text-[0.68rem] text-zinc-400">{frequency}</span>
                </div>
              );
            })}
          </div>
        </div>

        <div className="rounded-xl bg-surface-2 border border-white/[0.06] divide-y divide-white/[0.06]">
          <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-3">
            <span className="text-xs font-medium text-zinc-100">Loudness normalization</span>
            <div className="flex items-center gap-4">
              <LoudnessSlider
                value={draft.target_loudness_lufs}
                disabled={!draft.loudness_normalization}
                onChange={(target_loudness_lufs) => update({ target_loudness_lufs }, SAVE_DELAY)}
              />
              <Toggle
                label="Loudness normalization"
                checked={draft.loudness_normalization}
                onChange={(loudness_normalization) => update({ loudness_normalization })}
              />
            </div>
          </div>
          <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-3">
            <span className="text-xs font-medium text-zinc-100">Output device (WASAPI)</span>
            <OutputDeviceSelect
              value={draft.output_device}
              onChange={(output_device) => update({ output_device })}
            />
          </div>
        </div>
      </div>
    </Modal>
  );
}
