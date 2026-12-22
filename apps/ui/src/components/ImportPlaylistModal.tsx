import { useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  AlertTriangle,
  ArrowRight,
  CheckCircle2,
  FileUp,
  Link2,
  Loader2,
  Music,
  RefreshCw,
  XCircle,
} from "lucide-react";
import { api } from "../api";
import type {
  ExternalPlaylist,
  MatchCandidate,
  MatchedImportTrack,
  PlaylistSummary,
  Track,
} from "../types";
import { formatArtists, formatDuration } from "../types";
import { Artwork, Modal, btnPrimary, btnSecondary, inputClass, thumb } from "./HomeView";

interface ImportMatchProgress {
  request_id: string;
  completed: number;
  total: number;
  current_title: string;
}

interface ImportPlaylistModalProps {
  playlists: PlaylistSummary[];
  initialTargetPlaylistId?: string | null;
  initialUrl?: string | null;
  autoStartSync?: boolean;
  onClose: () => void;
  onCompleted: (res: {
    playlistId: string;
    browseId: string;
    title: string;
    thumbnailUrl: string | null;
    addedCount: number;
    skippedDuplicates: number;
    isSync: boolean;
  }) => void;
  onNotify: (msg: string) => void;
}

const PRIVACY_OPTIONS = [
  { value: "PRIVATE", label: "Private" },
  { value: "UNLISTED", label: "Unlisted" },
  { value: "PUBLIC", label: "Public" },
];

type Phase = "source" | "fetching" | "matching" | "review" | "saving";
type ReviewFilter = "all" | "selected" | "issues";

function confidenceBadge(c: MatchCandidate["confidence"]) {
  if (c === "exact") {
    return {
      label: "Exact",
      cls: "bg-emerald-500/15 text-emerald-300 border-emerald-500/35",
    };
  }
  if (c === "good") {
    return {
      label: "Good",
      cls: "bg-sky-500/15 text-sky-300 border-sky-500/35",
    };
  }
  return {
    label: "Review",
    cls: "bg-amber-500/15 text-amber-300 border-amber-500/35",
  };
}

export function ImportPlaylistModal({
  playlists,
  initialTargetPlaylistId = null,
  initialUrl = null,
  autoStartSync = false,
  onClose,
  onCompleted,
  onNotify,
}: ImportPlaylistModalProps) {
  const editablePlaylists = useMemo(
    () => playlists.filter((p) => p.id !== "LM" && p.browse_id !== "VLLM"),
    [playlists]
  );

  const [inputMode, setInputMode] = useState<"url" | "file">("url");
  const [urlInput, setUrlInput] = useState(initialUrl ?? "");
  const [destMode, setDestMode] = useState<"new" | "existing">(
    initialTargetPlaylistId ? "existing" : "new"
  );
  const [targetPlaylistId, setTargetPlaylistId] = useState<string>(
    initialTargetPlaylistId ?? editablePlaylists[0]?.id ?? ""
  );
  const [newTitle, setNewTitle] = useState("");
  const [privacy, setPrivacy] = useState("PRIVATE");
  const [enableAutoSync, setEnableAutoSync] = useState(false);
  const [autoSyncInterval, setAutoSyncInterval] = useState(60);

  const [phase, setPhase] = useState<Phase>("source");
  const [error, setError] = useState<string | null>(null);
  const [external, setExternal] = useState<ExternalPlaylist | null>(null);
  const [matches, setMatches] = useState<MatchedImportTrack[]>([]);
  // Index -> chosen candidate index (0 = best, 1.. = alternatives[i-1])
  const [chosenCand, setChosenCand] = useState<Record<number, number>>({});
  const [selectedRows, setSelectedRows] = useState<Set<number>>(new Set());
  const [reviewFilter, setReviewFilter] = useState<ReviewFilter>("all");
  const [progress, setProgress] = useState<{
    completed: number;
    total: number;
    currentTitle: string;
  }>({ completed: 0, total: 0, currentTitle: "" });

  const requestIdRef = useRef<string | null>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);

  // Listen for live track-matching progress events
  useEffect(() => {
    const unlisten = listen<ImportMatchProgress>("import-match-progress", (ev) => {
      const p = ev.payload;
      if (p.request_id !== requestIdRef.current) return;
      setProgress({
        completed: p.completed,
        total: p.total,
        currentTitle: p.current_title,
      });
    });
    return () => {
      unlisten.then((u) => u()).catch(() => {});
    };
  }, []);

  // Cancel any in-flight backend matching if modal closes
  useEffect(() => {
    return () => {
      if (requestIdRef.current) {
        api.cancelImportMatch(requestIdRef.current).catch(() => {});
      }
    };
  }, []);

  const runMatchPipeline = async (parsed: ExternalPlaylist, explicitTargetId?: string | null) => {
    setExternal(parsed);
    setNewTitle(parsed.title);
    setError(null);
    setPhase("matching");
    setProgress({ completed: 0, total: parsed.tracks.length, currentTitle: "" });

    const reqId = `imp-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;
    requestIdRef.current = reqId;

    const targetId =
      explicitTargetId !== undefined
        ? explicitTargetId
        : destMode === "existing" && targetPlaylistId
          ? targetPlaylistId
          : null;

    try {
      const res = await api.matchImportTracks(parsed.tracks, targetId, reqId);
      if (requestIdRef.current !== reqId) return;
      requestIdRef.current = null;

      setMatches(res);
      setChosenCand({});
      // Auto-select exact & good matches that aren't already in the target playlist;
      // leave "low" confidence matches unchecked so the user can review them first.
      const initialSelected = new Set<number>();
      res.forEach((m, idx) => {
        if (m.best && !m.already_in_target && m.best.confidence !== "low") {
          initialSelected.add(idx);
        }
      });
      setSelectedRows(initialSelected);
      setReviewFilter("all");
      setPhase("review");
    } catch (err) {
      if (requestIdRef.current !== reqId) return;
      requestIdRef.current = null;
      const msg = String(err);
      if (!msg.toLowerCase().includes("cancelled")) {
        setError(msg);
      }
      setPhase("source");
    }
  };

  const handleFetchUrl = async (overrideUrl?: string, explicitTargetId?: string | null) => {
    const raw = (overrideUrl ?? urlInput).trim();
    if (!raw) {
      setError("Paste an Apple Music or Spotify playlist link first.");
      return;
    }
    setError(null);
    setPhase("fetching");
    try {
      const parsed = await api.parseImportPlaylistUrl(raw);
      await runMatchPipeline(parsed, explicitTargetId);
    } catch (err) {
      setError(String(err));
      setPhase("source");
    }
  };

  // Auto-start when opened via 1-click "Sync from Apple Music / Spotify" in PlaylistView
  const autoStartedRef = useRef(false);
  useEffect(() => {
    if (autoStartSync && initialUrl && !autoStartedRef.current) {
      autoStartedRef.current = true;
      void handleFetchUrl(initialUrl, initialTargetPlaylistId ?? null);
    }
  }, [autoStartSync, initialUrl, initialTargetPlaylistId]);

  const handleFileSelected = async (file: File | null | undefined) => {
    if (!file) return;
    setError(null);
    setPhase("fetching");
    try {
      const content = await file.text();
      const parsed = await api.parseImportPlaylistFile(file.name, content);
      await runMatchPipeline(parsed);
    } catch (err) {
      setError(String(err));
      setPhase("source");
    } finally {
      if (fileInputRef.current) fileInputRef.current.value = "";
    }
  };

  const handleCancelMatching = () => {
    if (requestIdRef.current) {
      api.cancelImportMatch(requestIdRef.current).catch(() => {});
      requestIdRef.current = null;
    }
    setPhase("source");
  };

  const getActiveCandidate = (row: MatchedImportTrack, idx: number): MatchCandidate | null => {
    const pick = chosenCand[idx] ?? 0;
    if (pick === 0) return row.best;
    return row.alternatives[pick - 1] ?? row.best;
  };

  const summary = useMemo(() => {
    let exact = 0;
    let good = 0;
    let low = 0;
    let already = 0;
    let unmatched = 0;
    matches.forEach((m, idx) => {
      if (m.already_in_target && (chosenCand[idx] ?? 0) === 0) {
        already += 1;
        return;
      }
      const cand = getActiveCandidate(m, idx);
      if (!cand) unmatched += 1;
      else if (cand.confidence === "exact") exact += 1;
      else if (cand.confidence === "good") good += 1;
      else low += 1;
    });
    return { exact, good, low, already, unmatched };
  }, [matches, chosenCand]);

  const visibleRows = useMemo(() => {
    return matches
      .map((row, idx) => ({ row, idx }))
      .filter(({ row, idx }) => {
        if (reviewFilter === "all") return true;
        if (reviewFilter === "selected") return selectedRows.has(idx);
        const cand = getActiveCandidate(row, idx);
        return !cand || cand.confidence === "low";
      });
  }, [matches, reviewFilter, selectedRows, chosenCand]);

  const handleCommit = async () => {
    if (!external) return;
    const videoIds: string[] = [];
    const selectedTracks: Track[] = [];
    const seenIds = new Set<string>();
    matches.forEach((row, idx) => {
      if (!selectedRows.has(idx)) return;
      const cand = getActiveCandidate(row, idx);
      if (cand && !seenIds.has(cand.track.video_id)) {
        seenIds.add(cand.track.video_id);
        videoIds.push(cand.track.video_id);
        selectedTracks.push(cand.track);
      }
    });

    const isSync = destMode === "existing" && Boolean(targetPlaylistId);
    if (!isSync && !newTitle.trim()) {
      setError("Enter a name for the new playlist.");
      return;
    }
    if (videoIds.length === 0 && !isSync) {
      setError("Select at least one matched track to import.");
      return;
    }

    setPhase("saving");
    setError(null);
    try {
      const targetName = isSync
        ? editablePlaylists.find((p) => p.id === targetPlaylistId)?.title ?? external.title
        : newTitle.trim();
      const result = await api.commitImportPlaylist({
        targetPlaylistId: isSync ? targetPlaylistId : null,
        title: newTitle.trim() || external.title,
        description:
          external.source_kind === "apple_music"
            ? "Imported from Apple Music via YTM Desktop"
            : external.source_kind === "spotify"
              ? "Imported from Spotify via YTM Desktop"
              : "Imported via YTM Desktop",
        privacy,
        videoIds,
        tracks: selectedTracks,
        sourceKind: external.source_kind,
        sourceUrl: external.source_url,
        sourceTitle: external.title,
        autoSync: external.source_url ? enableAutoSync : null,
        syncIntervalMins: external.source_url ? autoSyncInterval : null,
      });

      onCompleted({
        playlistId: result.playlist_id,
        browseId: result.browse_id,
        title: targetName,
        thumbnailUrl: result.thumbnail_url ?? selectedTracks[0]?.thumbnail_url ?? null,
        addedCount: result.added_count,
        skippedDuplicates: result.skipped_duplicates,
        isSync,
      });
      onClose();
    } catch (err) {
      const msg = String(err);
      setError(msg);
      onNotify(`Import failed: ${msg}`);
      setPhase("review");
    }
  };

  const titleText =
    autoStartSync && external
      ? `Sync "${external.title}"`
      : "Import / Sync Playlist";

  return (
    <Modal title={titleText} className="max-w-2xl" onClose={onClose}>
      {phase === "source" && (
        <div className="space-y-4">
          <div className="flex items-center gap-1 p-1 rounded-lg bg-surface-0 border border-white/[0.06]">
            <button
              type="button"
              onClick={() => {
                setInputMode("url");
                setError(null);
              }}
              className={`flex-1 flex items-center justify-center gap-1.5 py-1.5 rounded-md text-xs font-medium transition-colors ${
                inputMode === "url"
                  ? "bg-surface-2 text-white shadow-sm"
                  : "text-zinc-400 hover:text-zinc-200"
              }`}
            >
              <Link2 className="w-3.5 h-3.5" />
              Apple Music / Spotify Link
            </button>
            <button
              type="button"
              onClick={() => {
                setInputMode("file");
                setError(null);
              }}
              className={`flex-1 flex items-center justify-center gap-1.5 py-1.5 rounded-md text-xs font-medium transition-colors ${
                inputMode === "file"
                  ? "bg-surface-2 text-white shadow-sm"
                  : "text-zinc-400 hover:text-zinc-200"
              }`}
            >
              <FileUp className="w-3.5 h-3.5" />
              Export File (XML / TXT / CSV / M3U)
            </button>
          </div>

          {inputMode === "url" ? (
            <div className="space-y-2">
              <label className="block space-y-1.5">
                <span className="text-xs font-medium text-zinc-300">Playlist link</span>
                <input
                  data-autofocus
                  type="url"
                  value={urlInput}
                  onChange={(e) => setUrlInput(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") {
                      e.preventDefault();
                      void handleFetchUrl();
                    }
                  }}
                  placeholder="https://music.apple.com/.../playlist/... or https://open.spotify.com/playlist/..."
                  className={inputClass}
                />
              </label>
              <p className="text-[0.72rem] text-zinc-400 leading-relaxed">
                Works with shared Apple Music and public Spotify playlists. Saved links let you 1-click re-sync newly added songs later without duplicates.
              </p>
            </div>
          ) : (
            <div className="space-y-2.5">
              <input
                ref={fileInputRef}
                type="file"
                accept=".xml,.txt,.tsv,.csv,.m3u,.m3u8"
                onChange={(e) => void handleFileSelected(e.target.files?.[0])}
                className="hidden"
              />
              <button
                type="button"
                onClick={() => fileInputRef.current?.click()}
                onDragOver={(e) => {
                  e.preventDefault();
                }}
                onDrop={(e) => {
                  e.preventDefault();
                  void handleFileSelected(e.dataTransfer.files?.[0]);
                }}
                className="w-full py-7 px-4 rounded-xl border border-dashed border-white/[0.14] hover:border-accent/60 bg-surface-0/70 hover:bg-surface-0 transition-colors flex flex-col items-center gap-2 text-center"
              >
                <FileUp className="w-6 h-6 text-accent" />
                <div className="text-xs font-medium text-zinc-100">
                  Choose a playlist file or drop it here
                </div>
                <div className="text-[0.72rem] text-zinc-400">
                  Apple Music XML / TXT export · Spotify CSV (Exportify) · M3U / M3U8
                </div>
              </button>
              <p className="text-[0.72rem] text-zinc-400 leading-relaxed">
                Tip for private or 300+ song Apple Music playlists: in Apple Music choose{" "}
                <span className="text-zinc-200">File → Library → Export Playlist</span> (.xml or .txt) and import it here.
              </p>
            </div>
          )}

          {/* Destination: New vs Sync into Existing */}
          <div className="rounded-xl bg-surface-0/60 border border-white/[0.06] p-3.5 space-y-2.5">
            <div className="text-xs font-medium text-zinc-200">Destination</div>
            <div className="flex flex-wrap items-center gap-4 text-xs">
              <label className="flex items-center gap-2 cursor-pointer text-zinc-200">
                <input
                  type="radio"
                  name="import-dest"
                  checked={destMode === "new"}
                  onChange={() => setDestMode("new")}
                  className="accent-[var(--ytm-accent)]"
                />
                Create new playlist
              </label>
              <label
                className={`flex items-center gap-2 text-zinc-200 ${
                  editablePlaylists.length === 0 ? "opacity-40 cursor-not-allowed" : "cursor-pointer"
                }`}
              >
                <input
                  type="radio"
                  name="import-dest"
                  disabled={editablePlaylists.length === 0}
                  checked={destMode === "existing"}
                  onChange={() => {
                    setDestMode("existing");
                    if (!targetPlaylistId && editablePlaylists[0]) {
                      setTargetPlaylistId(editablePlaylists[0].id);
                    }
                  }}
                  className="accent-[var(--ytm-accent)]"
                />
                Sync into existing playlist (adds missing tracks only)
              </label>
            </div>

            {destMode === "existing" && editablePlaylists.length > 0 && (
              <select
                value={targetPlaylistId}
                onChange={(e) => setTargetPlaylistId(e.target.value)}
                aria-label="Target playlist"
                className={inputClass}
              >
                {editablePlaylists.map((pl) => (
                  <option key={pl.id} value={pl.id} className="bg-surface-2">
                    {pl.title}
                    {pl.track_count ? ` (${pl.track_count})` : ""}
                  </option>
                ))}
              </select>
            )}
          </div>

          {error && (
            <p role="alert" className="text-xs text-rose-400 leading-relaxed">
              {error}
            </p>
          )}

          <div className="flex justify-end gap-2 pt-1">
            <button type="button" onClick={onClose} className={btnSecondary}>
              Cancel
            </button>
            {inputMode === "url" && (
              <button
                type="button"
                onClick={() => void handleFetchUrl()}
                disabled={!urlInput.trim()}
                className={btnPrimary}
              >
                Fetch &amp; match tracks
                <ArrowRight className="w-3.5 h-3.5" />
              </button>
            )}
          </div>
        </div>
      )}

      {(phase === "fetching" || phase === "matching") && (
        <div className="py-8 space-y-4 text-center">
          <Loader2 className="w-6 h-6 text-accent animate-spin mx-auto" />
          <div className="space-y-1">
            <div className="text-sm font-semibold text-white">
              {phase === "fetching"
                ? "Reading playlist..."
                : `Matching tracks on YouTube Music (${progress.completed} / ${progress.total})`}
            </div>
            <p className="text-xs text-zinc-400 truncate max-w-md mx-auto">
              {phase === "fetching"
                ? "Extracting track titles, artists, durations, and explicit flags."
                : progress.currentTitle || "Searching official audio catalog..."}
            </p>
          </div>
          {phase === "matching" && progress.total > 0 && (
            <div className="max-w-md mx-auto h-1.5 rounded-full bg-surface-0 overflow-hidden">
              <div
                className="h-full bg-accent transition-all duration-150"
                style={{
                  width: `${Math.min(100, Math.round((progress.completed / progress.total) * 100))}%`,
                }}
              />
            </div>
          )}
          <div className="pt-2">
            <button type="button" onClick={handleCancelMatching} className={btnSecondary}>
              Cancel
            </button>
          </div>
        </div>
      )}

      {(phase === "review" || phase === "saving") && external && (
        <div className="space-y-4">
          {external.truncated_warning && (
            <div className="flex items-start gap-2.5 p-3 rounded-xl bg-amber-500/10 border border-amber-500/30 text-xs text-amber-200 leading-relaxed">
              <AlertTriangle className="w-4 h-4 text-amber-400 shrink-0 mt-0.5" />
              <span>{external.truncated_warning}</span>
            </div>
          )}

          {/* New playlist name + privacy */}
          {destMode === "new" ? (
            <div className="grid grid-cols-1 sm:grid-cols-3 gap-2.5">
              <label className="sm:col-span-2 block space-y-1">
                <span className="text-[0.72rem] font-medium text-zinc-400">Playlist name</span>
                <input
                  type="text"
                  maxLength={150}
                  value={newTitle}
                  onChange={(e) => setNewTitle(e.target.value)}
                  className={inputClass}
                />
              </label>
              <label className="block space-y-1">
                <span className="text-[0.72rem] font-medium text-zinc-400">Privacy</span>
                <select
                  value={privacy}
                  onChange={(e) => setPrivacy(e.target.value)}
                  className={inputClass}
                >
                  {PRIVACY_OPTIONS.map((o) => (
                    <option key={o.value} value={o.value} className="bg-surface-2">
                      {o.label}
                    </option>
                  ))}
                </select>
              </label>
            </div>
          ) : (
            <div className="flex items-center justify-between px-3 py-2 rounded-lg bg-surface-0/70 border border-white/[0.06] text-xs">
              <span className="text-zinc-400">
                Syncing into{" "}
                <span className="text-white font-semibold">
                  {editablePlaylists.find((p) => p.id === targetPlaylistId)?.title ?? "Playlist"}
                </span>
              </span>
              <span className="text-zinc-400 tabular-nums">
                {summary.already} already in playlist
              </span>
            </div>
          )}

          {/* Match summary & filter bar */}
          <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
            <div className="flex flex-wrap items-center gap-1.5">
              <span className="px-2 py-0.5 rounded-full bg-emerald-500/15 text-emerald-300 text-[0.7rem] font-medium tabular-nums">
                {summary.exact} exact
              </span>
              {summary.good > 0 && (
                <span className="px-2 py-0.5 rounded-full bg-sky-500/15 text-sky-300 text-[0.7rem] font-medium tabular-nums">
                  {summary.good} good
                </span>
              )}
              {summary.low > 0 && (
                <span className="px-2 py-0.5 rounded-full bg-amber-500/15 text-amber-300 text-[0.7rem] font-medium tabular-nums">
                  {summary.low} review
                </span>
              )}
              {summary.unmatched > 0 && (
                <span className="px-2 py-0.5 rounded-full bg-rose-500/15 text-rose-300 text-[0.7rem] font-medium tabular-nums">
                  {summary.unmatched} unmatched
                </span>
              )}
            </div>

            <div className="flex items-center gap-1">
              {(
                [
                  ["all", "All"],
                  ["selected", `Selected (${selectedRows.size})`],
                  ["issues", `Review (${summary.low + summary.unmatched})`],
                ] as const
              ).map(([id, label]) => (
                <button
                  key={id}
                  type="button"
                  onClick={() => setReviewFilter(id)}
                  className={`px-2 py-1 rounded-md text-[0.72rem] transition-colors ${
                    reviewFilter === id
                      ? "bg-surface-3 text-white font-medium"
                      : "text-zinc-400 hover:text-zinc-200"
                  }`}
                >
                  {label}
                </button>
              ))}
            </div>
          </div>

          {/* Track match review list */}
          <div className="max-h-72 overflow-y-auto rounded-xl bg-surface-0/60 border border-white/[0.06] divide-y divide-white/[0.05]">
            {visibleRows.length === 0 ? (
              <div className="py-8 text-center text-xs text-zinc-400">
                No tracks in this filter.
              </div>
            ) : (
              visibleRows.map(({ row, idx }) => {
                const pick = chosenCand[idx] ?? 0;
                const cand = getActiveCandidate(row, idx);
                const isAlready = row.already_in_target && pick === 0;
                const checked = selectedRows.has(idx);
                const allCands = [row.best, ...row.alternatives].filter(
                  (c): c is MatchCandidate => c !== null
                );

                return (
                  <div key={idx} className="px-3 py-2.5 flex items-start gap-2.5 text-xs">
                    <input
                      type="checkbox"
                      checked={checked}
                      disabled={!cand || isAlready || phase === "saving"}
                      onChange={() => {
                        setSelectedRows((prev) => {
                          const next = new Set(prev);
                          if (next.has(idx)) next.delete(idx);
                          else next.add(idx);
                          return next;
                        });
                      }}
                      className="mt-1 accent-[var(--ytm-accent)] w-3.5 h-3.5 shrink-0"
                    />

                    <div className="min-w-0 flex-1 space-y-1.5">
                      <div className="flex items-center justify-between gap-2">
                        <div className="min-w-0 truncate">
                          <span className="font-medium text-zinc-200">{row.source.title}</span>
                          {row.source.artist && (
                            <span className="text-zinc-400"> — {row.source.artist}</span>
                          )}
                        </div>
                        {isAlready ? (
                          <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-white/[0.06] text-zinc-400 text-[0.68rem] shrink-0">
                            <CheckCircle2 className="w-3 h-3 text-emerald-400" />
                            In playlist
                          </span>
                        ) : cand ? (
                          <span
                            className={`px-1.5 py-0.5 rounded border text-[0.66rem] font-semibold shrink-0 ${
                              confidenceBadge(cand.confidence).cls
                            }`}
                          >
                            {confidenceBadge(cand.confidence).label} · {cand.score}%
                          </span>
                        ) : (
                          <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-rose-500/15 text-rose-300 text-[0.68rem] shrink-0">
                            <XCircle className="w-3 h-3" />
                            Not found
                          </span>
                        )}
                      </div>

                      {cand && (
                        <div className="flex items-center gap-2 pl-2 border-l-2 border-white/[0.08]">
                          <Artwork
                            src={thumb(cand.track.thumbnail_url, 96)}
                            icon={Music}
                            className="w-7 h-7 rounded shrink-0"
                          />
                          <div className="min-w-0 flex-1">
                            <div className="text-[0.75rem] text-zinc-100 truncate">
                              {cand.track.title}
                            </div>
                            <div className="text-[0.7rem] text-zinc-400 truncate">
                              {formatArtists(cand.track)}
                              {cand.track.duration_secs
                                ? ` · ${formatDuration(cand.track.duration_secs)}`
                                : ""}
                            </div>
                          </div>

                          {allCands.length > 1 && !isAlready && (
                            <select
                              value={pick}
                              disabled={phase === "saving"}
                              aria-label="Choose alternate match"
                              onChange={(e) => {
                                const nextPick = Number(e.target.value);
                                setChosenCand((prev) => ({ ...prev, [idx]: nextPick }));
                                setSelectedRows((prev) => {
                                  const next = new Set(prev);
                                  next.add(idx);
                                  return next;
                                });
                              }}
                              className="h-7 max-w-[9.5rem] px-1.5 rounded-md bg-surface-1 border border-white/[0.08] text-[0.7rem] text-zinc-300 focus:outline-none focus:border-accent"
                            >
                              {allCands.map((alt, ai) => (
                                <option key={alt.track.video_id} value={ai} className="bg-surface-2">
                                  {ai === 0 ? "Best" : `Alt ${ai}`}: {alt.track.title.slice(0, 22)} (
                                  {alt.score}%)
                                </option>
                              ))}
                            </select>
                          )}
                        </div>
                      )}
                    </div>
                  </div>
                );
              })
            )}
          </div>

          {external.source_url && (
            <div className="flex flex-wrap items-center justify-between gap-2 px-3 py-2 rounded-lg bg-surface-0 border border-white/[0.06]">
              <label className="flex items-center gap-2 text-xs text-zinc-200 cursor-pointer select-none">
                <input
                  type="checkbox"
                  checked={enableAutoSync}
                  disabled={phase === "saving"}
                  onChange={(e) => setEnableAutoSync(e.target.checked)}
                  className="accent-[var(--ytm-accent)] rounded"
                />
                <span>
                  Auto-sync new tracks in background{" "}
                  <span className="text-zinc-400">(one-way, never removes your YTM songs)</span>
                </span>
              </label>
              {enableAutoSync && (
                <select
                  value={autoSyncInterval}
                  disabled={phase === "saving"}
                  onChange={(e) => setAutoSyncInterval(Number(e.target.value))}
                  aria-label="Auto-sync interval"
                  className="h-7 px-2 rounded-md bg-surface-1 border border-white/[0.08] text-xs text-zinc-200 focus:outline-none focus:border-accent"
                >
                  <option value={30} className="bg-surface-2">Every 30 min</option>
                  <option value={60} className="bg-surface-2">Every 1 hour</option>
                  <option value={180} className="bg-surface-2">Every 3 hours</option>
                  <option value={360} className="bg-surface-2">Every 6 hours</option>
                </select>
              )}
            </div>
          )}

          {error && (
            <p role="alert" className="text-xs text-rose-400">
              {error}
            </p>
          )}

          <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
            <button
              type="button"
              disabled={phase === "saving"}
              onClick={() => setPhase("source")}
              className="text-xs text-zinc-400 hover:text-white transition-colors"
            >
              ← Back
            </button>
            <div className="flex items-center gap-2">
              <button
                type="button"
                disabled={phase === "saving"}
                onClick={onClose}
                className={btnSecondary}
              >
                Cancel
              </button>
              {destMode === "existing" && selectedRows.size === 0 ? (
                <button
                  type="button"
                  disabled={phase === "saving"}
                  onClick={() => (external.source_url ? void handleCommit() : onClose())}
                  className={btnPrimary}
                >
                  {phase === "saving" ? (
                    <Loader2 className="w-3.5 h-3.5 animate-spin" />
                  ) : (
                    <CheckCircle2 className="w-3.5 h-3.5" />
                  )}
                  {external.source_url ? "Up to date · Save link" : "Already up to date"}
                </button>
              ) : (
                <button
                  type="button"
                  disabled={phase === "saving" || selectedRows.size === 0}
                  onClick={() => void handleCommit()}
                  className={btnPrimary}
                >
                  {phase === "saving" ? (
                    <Loader2 className="w-3.5 h-3.5 animate-spin" />
                  ) : destMode === "existing" ? (
                    <RefreshCw className="w-3.5 h-3.5" />
                  ) : null}
                  {phase === "saving"
                    ? "Saving to YouTube Music..."
                    : destMode === "existing"
                      ? `Sync ${selectedRows.size} new track${selectedRows.size === 1 ? "" : "s"}`
                      : `Import ${selectedRows.size} track${selectedRows.size === 1 ? "" : "s"}`}
                </button>
              )}
            </div>
          </div>
        </div>
      )}
    </Modal>
  );
}
