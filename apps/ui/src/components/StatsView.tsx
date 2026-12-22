import React, { useMemo, useState } from "react";
import {
  BarChart3,
  Clock,
  Disc3,
  Flame,
  Music2,
  Play,
  Users,
} from "lucide-react";
import { api } from "../api";
import type { Route, Track } from "../types";
import { formatArtists } from "../types";
import {
  Artwork,
  EmptyState,
  ErrorState,
  ListSkeleton,
  Pill,
  RefreshButton,
  thumb,
  useLoader,
} from "./HomeView";

type RangeOption = { label: string; days: number | null };

const RANGES: RangeOption[] = [
  { label: "Last 7 days", days: 7 },
  { label: "Last 30 days", days: 30 },
  { label: "All time", days: null },
];

function formatListeningTime(totalSecs: number): string {
  const mins = Math.round(totalSecs / 60);
  if (mins < 60) return `${mins} min`;
  const hrs = Math.floor(mins / 60);
  const rem = mins % 60;
  return rem > 0 ? `${hrs}h ${rem}m` : `${hrs}h`;
}

function formatHour(hour: number): string {
  const h = hour % 12 === 0 ? 12 : hour % 12;
  const suffix = hour < 12 ? "AM" : "PM";
  return `${h}:00 ${suffix}`;
}

export function StatsView({
  currentVideoId,
  onNavigate,
  onPlayTrack,
}: {
  currentVideoId: string | null;
  onNavigate: (r: Route) => void;
  onPlayTrack: (track: Track, context?: Track[], startIndex?: number) => void;
}) {
  const [days, setDays] = useState<number | null>(30);
  const { data: stats, error, loading, reload } = useLoader(
    () => api.getListeningStats(days),
    [days]
  );

  const maxDayPlays = useMemo(
    () => Math.max(1, ...(stats?.daily_plays.map((d) => d.play_count) ?? [1])),
    [stats]
  );

  const maxTrackPlays = useMemo(
    () => Math.max(1, ...(stats?.top_tracks.map((t) => t.play_count) ?? [1])),
    [stats]
  );

  return (
    <div className="p-6 max-w-5xl mx-auto space-y-6">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div>
          <h1 className="font-brand text-2xl font-bold text-white flex items-center gap-2.5">
            <BarChart3 className="w-5 h-5 text-accent" />
            Listening Recap &amp; Stats
          </h1>
          <p className="mt-1 text-xs text-zinc-400">
            Computed 100% locally from your private listening history on this PC.
          </p>
        </div>

        <div className="flex items-center gap-2">
          <div className="flex items-center gap-1.5">
            {RANGES.map((r) => (
              <Pill key={r.label} active={days === r.days} onClick={() => setDays(r.days)}>
                {r.label}
              </Pill>
            ))}
          </div>
          <RefreshButton loading={loading} onClick={reload} />
        </div>
      </div>

      {!stats ? (
        error ? (
          <ErrorState message={error} onRetry={reload} />
        ) : (
          <ListSkeleton rows={6} />
        )
      ) : stats.total_plays === 0 ? (
        <EmptyState
          icon={BarChart3}
          title="No listening stats yet"
          description="Play some music in YTM Desktop and your top artists, top tracks, and daily trends will appear here."
        />
      ) : (
        <>
          {/* KPI Summary Cards */}
          <div className="grid grid-cols-2 lg:grid-cols-4 gap-3">
            <div className="ytm-surface rounded-xl p-4">
              <div className="flex items-center justify-between text-xs text-zinc-400">
                <span>Tracks Played</span>
                <Music2 className="w-4 h-4 text-accent" />
              </div>
              <div className="mt-2 font-brand text-2xl font-bold text-white tabular-nums">
                {stats.total_plays.toLocaleString()}
              </div>
            </div>

            <div className="ytm-surface rounded-xl p-4">
              <div className="flex items-center justify-between text-xs text-zinc-400">
                <span>Listening Time</span>
                <Clock className="w-4 h-4 text-sky-400" />
              </div>
              <div className="mt-2 font-brand text-2xl font-bold text-white tabular-nums">
                {formatListeningTime(stats.total_duration_secs)}
              </div>
            </div>

            <div className="ytm-surface rounded-xl p-4">
              <div className="flex items-center justify-between text-xs text-zinc-400">
                <span>Unique Songs</span>
                <Disc3 className="w-4 h-4 text-emerald-400" />
              </div>
              <div className="mt-2 font-brand text-2xl font-bold text-white tabular-nums">
                {stats.unique_tracks.toLocaleString()}
              </div>
            </div>

            <div className="ytm-surface rounded-xl p-4">
              <div className="flex items-center justify-between text-xs text-zinc-400">
                <span>Unique Artists</span>
                <Users className="w-4 h-4 text-amber-400" />
              </div>
              <div className="mt-2 flex items-baseline justify-between gap-2">
                <span className="font-brand text-2xl font-bold text-white tabular-nums">
                  {stats.unique_artists.toLocaleString()}
                </span>
                {stats.peak_hour !== null && (
                  <span className="inline-flex items-center gap-1 text-[0.7rem] text-zinc-400" title="Peak listening hour">
                    <Flame className="w-3 h-3 text-amber-400" />
                    {formatHour(stats.peak_hour)}
                  </span>
                )}
              </div>
            </div>
          </div>

          {/* Daily Activity Bar Chart (Last 14 Days) */}
          <section className="ytm-surface rounded-xl p-4 space-y-3">
            <div className="flex items-center justify-between">
              <h2 className="text-xs font-semibold text-zinc-200">Daily Activity (Last 14 Days)</h2>
              <span className="text-[0.72rem] text-zinc-400">Plays per day</span>
            </div>
            <div className="h-36 flex items-end gap-2 pt-3">
              {stats.daily_plays.map((d) => {
                const pct = Math.max(4, Math.round((d.play_count / maxDayPlays) * 100));
                const shortDay = d.date.slice(5);
                return (
                  <div
                    key={d.date}
                    title={`${d.date}: ${d.play_count} ${d.play_count === 1 ? "play" : "plays"} (${formatListeningTime(d.duration_secs)})`}
                    className="flex-1 flex flex-col items-center gap-1.5 h-full justify-end group"
                  >
                    <span className="text-[10px] tabular-nums text-zinc-400 opacity-0 group-hover:opacity-100 transition-opacity">
                      {d.play_count}
                    </span>
                    <div className="w-full flex-1 flex items-end">
                      <div
                        className={`w-full rounded-t-md transition-all ${
                          d.play_count > 0
                            ? "bg-accent/80 group-hover:bg-accent"
                            : "bg-white/[0.06]"
                        }`}
                        style={{ height: `${d.play_count > 0 ? pct : 4}%` }}
                      />
                    </div>
                    <span className="text-[10px] tabular-nums text-zinc-500">{shortDay}</span>
                  </div>
                );
              })}
            </div>
          </section>

          {/* Top Tracks & Top Artists */}
          <div className="grid grid-cols-1 lg:grid-cols-12 gap-5">
            <section className="lg:col-span-7 ytm-surface rounded-xl p-4 space-y-3">
              <div className="flex items-center justify-between">
                <h2 className="text-sm font-semibold text-white">Top Tracks</h2>
                <span className="text-xs text-zinc-400">Click to play</span>
              </div>
              <div className="space-y-1.5">
                {stats.top_tracks.map((item, idx) => {
                  const isCurrent = item.track.video_id === currentVideoId;
                  const barPct = Math.round((item.play_count / maxTrackPlays) * 100);
                  const allTop = stats.top_tracks.map((t) => t.track);
                  return (
                    <button
                      key={item.track.video_id}
                      type="button"
                      onClick={() => onPlayTrack(item.track, allTop, idx)}
                      className="group w-full flex items-center gap-3 p-2 rounded-lg hover:bg-white/[0.05] text-left transition-colors"
                    >
                      <span className="w-5 text-center text-xs font-semibold tabular-nums text-zinc-500">
                        {idx + 1}
                      </span>
                      <div className="relative w-10 h-10 rounded-md overflow-hidden shrink-0">
                        <Artwork src={thumb(item.track.thumbnail_url, 96)} className="w-full h-full" />
                        <span className="absolute inset-0 bg-black/50 opacity-0 group-hover:opacity-100 flex items-center justify-center transition-opacity">
                          <Play className="w-3.5 h-3.5 text-white" fill="currentColor" />
                        </span>
                      </div>
                      <div className="min-w-0 flex-1 space-y-1">
                        <div className="flex items-center justify-between gap-2">
                          <span
                            className={`text-xs font-medium truncate ${
                              isCurrent ? "text-accent" : "text-zinc-100"
                            }`}
                          >
                            {item.track.title}
                          </span>
                          <span className="text-[0.72rem] tabular-nums text-zinc-400 shrink-0">
                            {item.play_count} {item.play_count === 1 ? "play" : "plays"}
                          </span>
                        </div>
                        <div className="text-[0.72rem] text-zinc-400 truncate">
                          {formatArtists(item.track)}
                        </div>
                        <div className="h-1 rounded-full bg-white/[0.06] overflow-hidden">
                          <div
                            className="h-full rounded-full bg-accent/70"
                            style={{ width: `${barPct}%` }}
                          />
                        </div>
                      </div>
                    </button>
                  );
                })}
              </div>
            </section>

            <section className="lg:col-span-5 ytm-surface rounded-xl p-4 space-y-3">
              <h2 className="text-sm font-semibold text-white">Top Artists</h2>
              <div className="space-y-1.5">
                {stats.top_artists.map((artist, idx) => (
                  <button
                    key={`${artist.name}-${idx}`}
                    type="button"
                    disabled={!artist.browse_id}
                    onClick={() =>
                      artist.browse_id &&
                      onNavigate({ name: "artist", browseId: artist.browse_id })
                    }
                    className="w-full flex items-center gap-3 p-2 rounded-lg hover:bg-white/[0.05] disabled:hover:bg-transparent text-left transition-colors"
                  >
                    <span className="w-5 text-center text-xs font-semibold tabular-nums text-zinc-500">
                      {idx + 1}
                    </span>
                    <Artwork
                      src={thumb(artist.thumbnail_url, 96)}
                      icon={Users}
                      className="w-10 h-10 rounded-full shrink-0"
                    />
                    <div className="min-w-0 flex-1">
                      <div className="text-xs font-medium text-zinc-100 truncate">
                        {artist.name}
                      </div>
                      <div className="text-[0.72rem] text-zinc-400">
                        {artist.play_count} {artist.play_count === 1 ? "play" : "plays"} ·{" "}
                        {formatListeningTime(artist.total_secs)}
                      </div>
                    </div>
                  </button>
                ))}
              </div>
            </section>
          </div>
        </>
      )}
    </div>
  );
}
