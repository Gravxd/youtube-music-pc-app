import { useEffect, useRef } from "react";
import { ArrowRight, Sparkles, Star, X } from "lucide-react";
import { CHANGELOG, compareVersions, type ChangeKind } from "../changelog";

interface ChangelogModalProps {
  open: boolean;
  currentVersion: string;
  previousVersion: string | null;
  onStarGitHub: () => void;
  onClose: () => void;
}

function kindBadge(kind: ChangeKind) {
  switch (kind) {
    case "added":
      return {
        label: "Added",
        cls: "bg-emerald-500/15 text-emerald-300 border-emerald-500/35",
      };
    case "improved":
      return {
        label: "Improved",
        cls: "bg-sky-500/15 text-sky-300 border-sky-500/35",
      };
    case "fixed":
      return {
        label: "Fixed",
        cls: "bg-amber-500/15 text-amber-300 border-amber-500/35",
      };
  }
}

export function ChangelogModal({
  open,
  currentVersion,
  previousVersion,
  onStarGitHub,
  onClose,
}: ChangelogModalProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    if (open && !dialog.open) {
      dialog.showModal();
      dialog.focus();
    } else if (!open && dialog.open) {
      dialog.close();
    }
  }, [open]);

  if (!open) return null;

  const isUpgrade =
    previousVersion !== null && compareVersions(currentVersion, previousVersion) > 0;

  const relevantReleases = isUpgrade
    ? CHANGELOG.filter(
        (r) =>
          compareVersions(r.version, previousVersion) > 0 &&
          compareVersions(r.version, currentVersion) <= 0
      )
    : CHANGELOG.slice(0, 2);

  const releases =
    relevantReleases.length > 0 ? relevantReleases : CHANGELOG.slice(0, 1);

  return (
    <dialog
      ref={dialogRef}
      tabIndex={-1}
      aria-label="What's New in YTM Desktop"
      onClose={onClose}
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
      className="!m-auto w-[calc(100%-2rem)] max-w-xl max-h-[82vh] p-0 rounded-2xl bg-surface-1 border border-white/[0.09] text-zinc-100 shadow-2xl outline-none overflow-hidden backdrop:bg-black/75 backdrop:backdrop-blur-sm"
    >
      <div className="flex flex-col max-h-[82vh]">
        {/* Header */}
        <div className="px-6 py-5 border-b border-white/[0.08] flex items-start justify-between gap-4 bg-gradient-to-r from-accent/[0.12] via-transparent to-transparent">
          <div className="flex items-center gap-3.5">
            <div className="w-10 h-10 rounded-full bg-[#ff0033] flex items-center justify-center shrink-0 shadow-md shadow-[#ff0033]/25">
              <svg viewBox="0 0 24 24" className="w-5 h-5" aria-hidden="true">
                <circle cx="12" cy="12" r="9.2" fill="none" stroke="white" strokeWidth="1.5" strokeOpacity="0.95" />
                <polygon points="10,8.2 16.4,12 10,15.8" fill="white" />
              </svg>
            </div>
            <div>
              <div className="flex items-center gap-2 flex-wrap">
                <h2 className="font-brand font-bold text-lg text-white leading-none tracking-tight">
                  What&apos;s New in YTM Desktop
                </h2>
                {isUpgrade ? (
                  <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-accent/15 border border-accent/35 text-xs font-semibold text-accent tabular-nums">
                    v{previousVersion}
                    <ArrowRight className="w-2.5 h-2.5" />
                    v{currentVersion}
                  </span>
                ) : (
                  <span className="px-2 py-0.5 rounded-full bg-accent/15 border border-accent/35 text-xs font-semibold text-accent tabular-nums">
                    v{currentVersion}
                  </span>
                )}
              </div>
              <p className="text-xs text-zinc-400 mt-1.5 flex items-center gap-1.5">
                <Sparkles className="w-3 h-3 text-accent" />
                {isUpgrade
                  ? "Here's what changed in your update."
                  : "Highlights and release notes for this version."}
              </p>
            </div>
          </div>

          <button
            type="button"
            onClick={onClose}
            aria-label="Close What's New"
            className="p-1.5 rounded-lg text-zinc-400 hover:text-white hover:bg-surface-2 transition-colors"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Scrollable release entries */}
        <div className="flex-1 overflow-y-auto px-6 py-5 space-y-6">
          {releases.map((rel) => (
            <div key={rel.version} className="space-y-3">
              <div className="flex items-center justify-between gap-2">
                <div className="text-sm font-semibold text-white">
                  {rel.headline}
                </div>
                <span className="text-xs font-semibold text-zinc-400 tabular-nums shrink-0">
                  v{rel.version}
                </span>
              </div>

              <ul className="space-y-2.5">
                {rel.changes.map((item, idx) => {
                  const badge = kindBadge(item.kind);
                  return (
                    <li
                      key={idx}
                      className="flex items-start gap-2.5 text-xs text-zinc-300 leading-relaxed"
                    >
                      <span
                        className={`mt-0.5 px-1.5 py-0.5 rounded-md border text-[0.68rem] font-bold uppercase tracking-wide shrink-0 w-16 text-center ${badge.cls}`}
                      >
                        {badge.label}
                      </span>
                      <span>{item.text}</span>
                    </li>
                  );
                })}
              </ul>
            </div>
          ))}
        </div>

        {/* Footer */}
        <div className="px-6 py-3.5 border-t border-white/[0.08] bg-surface-0/50 flex items-center justify-between gap-3">
          <button
            type="button"
            onClick={onStarGitHub}
            className="text-xs font-medium text-zinc-400 hover:text-amber-300 flex items-center gap-1.5 transition-colors"
          >
            <Star className="w-3.5 h-3.5 text-amber-400" />
            Enjoying YTM Desktop? Star on GitHub
          </button>
          <button
            type="button"
            onClick={onClose}
            className="px-5 py-2 rounded-xl bg-accent hover:bg-accent/90 text-xs font-semibold text-white shadow-sm transition-colors"
          >
            Got it
          </button>
        </div>
      </div>
    </dialog>
  );
}
