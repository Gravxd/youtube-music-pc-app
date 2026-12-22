import { useSyncExternalStore } from "react";
import type { PlayerSnapshot, PositionTick } from "./types";

export interface PlaybackPosition {
  positionSecs: number;
  durationSecs: number;
  isPlaying: boolean;
  isBuffering: boolean;
  updatedAt: number;
}

let state: PlaybackPosition = {
  positionSecs: 0,
  durationSecs: 0,
  isPlaying: false,
  isBuffering: false,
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
      updatedAt: performance.now(),
    };
    emit();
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
