import type { Track } from "../types";

export const DRAG_TRACK_MIME = "application/x-ytm-track";

export interface DraggedTrackPayload {
  track: Track;
  sourcePlaylistId?: string;
  sourceIndex?: number;
}

// WebView2 restricts reading custom DataTransfer types during dragover,
// so keep an in-memory reference while a drag is active.
let activeDrag: DraggedTrackPayload | null = null;

export function beginTrackDrag(
  e: React.DragEvent,
  payload: DraggedTrackPayload
) {
  activeDrag = payload;
  e.dataTransfer.effectAllowed = "copyMove";
  try {
    e.dataTransfer.setData(DRAG_TRACK_MIME, JSON.stringify(payload));
    e.dataTransfer.setData("text/plain", payload.track.title);
  } catch {
    // ignore dataTransfer errors
  }
}

export function getActiveDraggedTrack(): DraggedTrackPayload | null {
  return activeDrag;
}

export function readDroppedTrack(e: React.DragEvent): DraggedTrackPayload | null {
  if (activeDrag) return activeDrag;
  try {
    const raw = e.dataTransfer.getData(DRAG_TRACK_MIME);
    if (raw) return JSON.parse(raw) as DraggedTrackPayload;
  } catch {
    // ignore parse errors
  }
  return null;
}

export function endTrackDrag() {
  activeDrag = null;
}
