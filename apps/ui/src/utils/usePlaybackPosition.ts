import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import type { PlayerSnapshot } from "../types";

interface PlaybackProgressPayload {
  position_secs: number;
  duration_secs: number;
  is_playing: boolean;
  playback_speed: number;
}

/**
 * Tracks live playback position locally between state changes + lightweight 2s daemon
 * drift-correction heartbeats, so <App> and long track lists never re-render while playing.
 */
export function usePlaybackPosition(
  snapshot: PlayerSnapshot,
  tickMs = 250,
  enabled = true
): { position: number; duration: number } {
  const initialDur = Math.max(
    snapshot.duration_secs || snapshot.current_track?.duration_secs || 0,
    0
  );
  const [pos, setPos] = useState(snapshot.position_secs);
  const [dur, setDur] = useState(initialDur);

  const anchorRef = useRef({
    basePos: snapshot.position_secs,
    baseAt: performance.now(),
    speed: snapshot.playback_speed || 1,
    duration: initialDur,
  });

  // Re-anchor whenever a real daemon state snapshot arrives (play, pause, seek, track change, speed)
  useEffect(() => {
    const nextDur = Math.max(
      snapshot.duration_secs || snapshot.current_track?.duration_secs || 0,
      0
    );
    anchorRef.current = {
      basePos: snapshot.position_secs,
      baseAt: performance.now(),
      speed: snapshot.playback_speed || 1,
      duration: nextDur,
    };
    setPos(snapshot.position_secs);
    setDur(nextDur);
  }, [
    snapshot.revision,
    snapshot.position_secs,
    snapshot.duration_secs,
    snapshot.playback_speed,
    snapshot.current_track?.video_id,
  ]);

  // Listen to 250ms position ticks + 2s progress heartbeats from daemon for tight sync
  useEffect(() => {
    if (!enabled) return;
    const unlistenPos = listen<PlaybackProgressPayload>("daemon-position", (ev) => {
      const p = ev.payload;
      const nextDur = Math.max(p.duration_secs || anchorRef.current.duration, 0);
      anchorRef.current = {
        basePos: p.position_secs,
        baseAt: performance.now(),
        speed: p.playback_speed || anchorRef.current.speed || 1,
        duration: nextDur,
      };
      setPos(p.position_secs);
      if (nextDur > 0) setDur(nextDur);
    });
    const unlistenProg = listen<PlaybackProgressPayload>("daemon-progress", (ev) => {
      const p = ev.payload;
      const nextDur = Math.max(p.duration_secs || anchorRef.current.duration, 0);
      anchorRef.current = {
        basePos: p.position_secs,
        baseAt: performance.now(),
        speed: p.playback_speed || 1,
        duration: nextDur,
      };
      setPos(p.position_secs);
      if (nextDur > 0) setDur(nextDur);
    });
    return () => {
      unlistenPos.then((u) => u()).catch(() => {});
      unlistenProg.then((u) => u()).catch(() => {});
    };
  }, [enabled]);

  // Smooth local clock strictly while playing (rAF when tickMs <= 34 for Spotify-smooth lyrics, 0 timers when paused)
  useEffect(() => {
    if (!enabled || !snapshot.is_playing) return;
    if (tickMs <= 34) {
      let rafId = 0;
      const step = () => {
        const a = anchorRef.current;
        const elapsed = ((performance.now() - a.baseAt) / 1000) * a.speed;
        const next = a.duration > 0 ? Math.min(a.duration, a.basePos + elapsed) : a.basePos + elapsed;
        setPos(next);
        rafId = requestAnimationFrame(step);
      };
      rafId = requestAnimationFrame(step);
      return () => cancelAnimationFrame(rafId);
    }
    const id = window.setInterval(() => {
      const a = anchorRef.current;
      const elapsed = ((performance.now() - a.baseAt) / 1000) * a.speed;
      const next = a.duration > 0 ? Math.min(a.duration, a.basePos + elapsed) : a.basePos + elapsed;
      setPos(next);
    }, tickMs);
    return () => window.clearInterval(id);
  }, [enabled, snapshot.is_playing, tickMs]);

  return { position: pos, duration: dur };
}
