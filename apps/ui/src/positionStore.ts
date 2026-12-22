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

const listeners = new Set<() => void>();

function emit() {
  for (const fn of listeners) fn();
}

export const positionStore = {
  syncFromSnapshot(snap: PlayerSnapshot) {
    state = {
      positionSecs: snap.position_secs,
      durationSecs: snap.duration_secs,
      isPlaying: snap.is_playing,
      isBuffering: snap.is_buffering,
      playbackSpeed: snap.playback_speed || 1,
      updatedAt: performance.now(),
    };
    emit();
  },

  updateTick(tick: PositionTick) {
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
