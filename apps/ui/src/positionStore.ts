import { useSyncExternalStore } from "react";
import type { PlayerSnapshot, PositionTick } from "./types";

export interface PlaybackPosition {
  positionSecs: number;
  durationSecs: number;
  isPlaying: boolean;
  isBuffering: boolean;
  playbackSpeed: number;
  updatedAt: number;
}

let state: PlaybackPosition = {
  positionSecs: 0,
  durationSecs: 0,
  isPlaying: false,
  isBuffering: false,
  playbackSpeed: 1,
  updatedAt: performance.now(),
};

// Briefly ignore stale pre-seek ticks already in flight over SSE so releasing the scrubber never bounces back
let optimisticSeekTarget: number | null = null;
let optimisticSeekUntil = 0;

function isStalePreSeekPos(incomingSecs: number): boolean {
  if (optimisticSeekTarget === null) return false;
  const now = performance.now();
  if (now >= optimisticSeekUntil) {
    optimisticSeekTarget = null;
    return false;
  }
  if (Math.abs(incomingSecs - optimisticSeekTarget) <= 1.5) {
    optimisticSeekTarget = null;
    return false;
  }
  return true;
}

const listeners = new Set<() => void>();

function emit() {
  for (const fn of listeners) fn();
}

export const positionStore = {
  syncFromSnapshot(snap: PlayerSnapshot) {
    const posSecs = isStalePreSeekPos(snap.position_secs) ? state.positionSecs : snap.position_secs;
    state = {
      positionSecs: posSecs,
      durationSecs: snap.duration_secs,
      isPlaying: snap.is_playing,
      isBuffering: snap.is_buffering,
      playbackSpeed: snap.playback_speed || 1,
      updatedAt: performance.now(),
    };
    emit();
  },

  updateTick(tick: PositionTick) {
    if (isStalePreSeekPos(tick.position_secs)) return;
    state = {
      positionSecs: tick.position_secs,
      durationSecs: tick.duration_secs,
      isPlaying: tick.is_playing,
      isBuffering: tick.is_buffering,
      playbackSpeed: tick.playback_speed || state.playbackSpeed || 1,
      updatedAt: performance.now(),
    };
    emit();
  },

  seekOptimistic(positionSecs: number) {
    const clamped =
      state.durationSecs > 0
        ? Math.max(0, Math.min(state.durationSecs, positionSecs))
        : Math.max(0, positionSecs);
    optimisticSeekTarget = clamped;
    optimisticSeekUntil = performance.now() + 450;
    state = {
      ...state,
      positionSecs: clamped,
      updatedAt: performance.now(),
    };
    emit();
  },

  /** Interpolated current playback position in seconds, accounting for playback speed. */
  getInterpolatedSecs(): number {
    if (!state.isPlaying) return state.positionSecs;
    const elapsed = Math.max(0, (performance.now() - state.updatedAt) / 1000) * (state.playbackSpeed || 1);
    const next = state.positionSecs + elapsed;
    return state.durationSecs > 0 ? Math.min(state.durationSecs, next) : next;
  },

  getSnapshot(): PlaybackPosition {
    return state;
  },

  subscribe(listener: () => void): () => void {
    listeners.add(listener);
    return () => listeners.delete(listener);
  },
};

export function usePlaybackPosition(): PlaybackPosition {
  return useSyncExternalStore(positionStore.subscribe, positionStore.getSnapshot);
}
