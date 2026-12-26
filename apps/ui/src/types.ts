export type RepeatMode = "off" | "all" | "one";
export type LikeStatus = "liked" | "disliked" | "indifferent";
export type AudioQuality = "low" | "normal" | "high";

export interface ArtistRef {
  name: string;
  browse_id: string | null;
}

export interface AlbumRef {
  name: string;
  browse_id: string | null;
}

export interface Track {
  video_id: string;
  title: string;
  artists: ArtistRef[];
  album: AlbumRef | null;
  duration_secs: number | null;
  duration_text: string | null;
  thumbnail_url: string | null;
  is_explicit: boolean;
  like_status: LikeStatus;
  set_video_id: string | null;
  playlist_id: string | null;
}

export interface ShelfItem {
  id: string;
  kind: "track" | "playlist" | "album" | "artist" | "video";
  title: string;
  subtitle: string;
  thumbnail_url: string | null;
  video_id: string | null;
  browse_id: string | null;
  playlist_id: string | null;
  track: Track | null;
}

export interface HomeShelf {
  title: string;
  subtitle: string | null;
  browse_id: string | null;
  layout: "carousel" | "quick_picks" | "moods";
  items: ShelfItem[];
}

export interface MoodPill {
  title: string;
  browse_id: string;
  params: string | null;
  color: string | null;
}

export interface HomeFeed {
  moods: MoodPill[];
  shelves: HomeShelf[];
  continuation: string | null;
}

export interface PlaylistSummary {
  id: string;
  browse_id: string;
  title: string;
  subtitle: string;
  track_count: string | null;
  thumbnail_url: string | null;
  is_editable: boolean;
}

export interface PlaylistDetail {
  id: string;
  browse_id: string;
  title: string;
  description: string | null;
  author: string | null;
  year: string | null;
  track_count_text: string | null;
  duration_text: string | null;
  thumbnail_url: string | null;
  is_album: boolean;
  is_editable: boolean;
  tracks: Track[];
  continuation: string | null;
}

export interface ArtistDetail {
  browse_id: string;
  channel_id: string | null;
  name: string;
  description: string | null;
  subscribers: string | null;
  subscribed: boolean;
  thumbnail_url: string | null;
  shuffle_playlist_id: string | null;
  radio_playlist_id: string | null;
  top_songs: Track[];
  shelves: HomeShelf[];
}

export interface SearchSection {
  title: string;
  items: ShelfItem[];
}

export interface SearchResults {
  query: string;
  filter: string | null;
  top_result: ShelfItem | null;
  sections: SearchSection[];
}

export interface LyricLine {
  start_ms: number;
  end_ms: number;
  text: string;
}

export interface LyricsResult {
  lyrics: string | null;
  source: string | null;
  has_timestamps: boolean;
  lines: LyricLine[];
}

export interface AccountInfo {
  signed_in: boolean;
  name: string | null;
  handle: string | null;
  avatar_url: string | null;
  is_premium: boolean;
  cookie_count: number;
}

export interface EqSettings {
  enabled: boolean;
  preset: string;
  bands: number[]; // length 10
}

export interface HotkeyConfig {
  enabled: boolean;
  play_pause: string;
  next_track: string;
  prev_track: string;
  volume_up: string;
  volume_down: string;
  toggle_like: string;
  toggle_mute: string;
}

export interface WindowBounds {
  x: number;
  y: number;
  width: number;
  height: number;
  maximized: boolean;
}

export interface AppConfig {
  setup_completed: boolean;
  output_device: string | null;
  volume: number;
  muted: boolean;
  audio_quality: AudioQuality;
  loudness_normalization: boolean;
  target_loudness_lufs: number;
  gapless_playback: boolean;
  crossfade_secs: number;
  playback_speed: number;
  autoplay_radio: boolean;
  resume_last_session: boolean;
  eq: EqSettings;
  smtc_enabled: boolean;
  discord_rpc_enabled: boolean;
  discord_rpc_show_paused: boolean;
  discord_rpc_app_id?: string | null;
  now_playing_notifications: boolean;
  scrobble_lastfm_enabled: boolean;
  scrobble_listenbrainz_enabled: boolean;
  hotkeys: HotkeyConfig;
  launch_on_startup: boolean;
  start_minimized: boolean;
  ui_scale: number;
  accent_color: string;
  dynamic_accent: boolean;
  reduced_motion: boolean;
  high_contrast_borders: boolean;
  stream_deck_enabled: boolean;
  prefer_ytdlp_fallback: boolean;
  custom_ytdlp_path: string | null;
  cache_limit_mb: number;
  report_playback_history: boolean;
  auto_check_updates: boolean;
  display_name?: string | null;
  avatar_preset?: string | null;
  window_bounds?: WindowBounds | null;
}

export interface AudioDeviceInfo {
  id: string;
  name: string;
  is_default: boolean;
}

export interface PlayerSnapshot {
  daemon_running: boolean;
  is_playing: boolean;
  is_buffering: boolean;
  current_track: Track | null;
  position_secs: number;
  duration_secs: number;
  volume: number;
  muted: boolean;
  shuffle: boolean;
  repeat: RepeatMode;
  autoplay: boolean;
  queue: Track[];
  queue_index: number | null;
  codec_label: string | null;
  bitrate_kbps: number | null;
  resolver_label: string | null;
  loudness_db: number | null;
  output_device: string | null;
  last_error: string | null;
  error_seq?: number;
  queue_notice: string | null;
  playback_speed: number;
  sleep_timer_ends_at: number | null;
  sleep_timer_end_of_track: boolean;
  crossfade_secs: number;
  revision: number;
}

export interface PositionTick {
  position_secs: number;
  duration_secs: number;
  is_playing: boolean;
  is_buffering: boolean;
  playback_speed?: number;
  revision: number;
}

export interface VaultStatus {
  dpapi_encrypted: boolean;
  vault_exists: boolean;
  vault_path: string;
  scrobbler_vault_path: string;
  ipc_endpoint: string;
  origin_header_blocked: boolean;
}

export interface HistoryEntry {
  track: Track;
  played_at: number;
}

export interface TopTrackStat {
  track: Track;
  play_count: number;
  total_secs: number;
}

export interface TopArtistStat {
  name: string;
  browse_id: string | null;
  thumbnail_url: string | null;
  play_count: number;
  total_secs: number;
}

export interface DailyPlayStat {
  date: string;
  play_count: number;
  duration_secs: number;
}

export interface ListeningStats {
  total_plays: number;
  total_duration_secs: number;
  unique_tracks: number;
  unique_artists: number;
  top_tracks: TopTrackStat[];
  top_artists: TopArtistStat[];
  daily_plays: DailyPlayStat[];
  peak_hour: number | null;
}

export interface ScrobblerStatus {
  lastfm_connected: boolean;
  lastfm_username: string | null;
  lastfm_has_keys: boolean;
  listenbrainz_connected: boolean;
  listenbrainz_username: string | null;
  dpapi_encrypted: boolean;
}

export interface YtdlpStatus {
  installed: boolean;
  path: string | null;
  version: string | null;
}

export interface CacheStats {
  db_bytes: number;
  artwork_bytes: number;
  data_dir: string;
}

export interface StreamDeckStatus {
  stream_deck_detected: boolean;
  plugin_installed: boolean;
  installed_version: string | null;
  bundled_version: string;
  update_available: boolean;
  plugin_dir: string;
}

export type ImportSourceKind = "apple_music" | "spotify" | "file";

export interface ExternalTrack {
  title: string;
  artist: string;
  album: string | null;
  duration_secs: number | null;
  is_explicit: boolean | null;
}

export interface ExternalPlaylist {
  source_kind: ImportSourceKind;
  source_url: string | null;
  title: string;
  subtitle: string | null;
  tracks: ExternalTrack[];
  total_track_count: number | null;
  truncated_warning: string | null;
}

export interface MatchCandidate {
  track: Track;
  score: number;
  confidence: "exact" | "good" | "low";
}

export interface MatchedImportTrack {
  source: ExternalTrack;
  best: MatchCandidate | null;
  alternatives: MatchCandidate[];
  already_in_target: boolean;
}

export interface PlaylistSyncLink {
  playlist_id: string;
  source_kind: string;
  source_url: string;
  source_title: string;
  last_synced_at: number;
  auto_sync: boolean;
  sync_interval_mins: number;
}

export interface ImportCommitResult {
  playlist_id: string;
  browse_id: string;
  added_count: number;
  skipped_duplicates: number;
  thumbnail_url: string | null;
}

export type UpdateState =
  | { state: "idle" }
  | { state: "checking" }
  | { state: "up_to_date"; current_version: string }
  | { state: "available"; version: string; notes: string }
  | {
      state: "downloading";
      version: string;
      percent: number;
      transferred: number;
      total: number;
    }
  | { state: "ready"; version: string; notes: string }
  | { state: "error"; message: string };

export type DaemonCommand =
  | {
      type: "play_track";
      track: Track;
      context_tracks?: Track[];
      start_index?: number;
      shuffle?: boolean;
    }
  | { type: "play_queue_index"; index: number }
  | { type: "play_playlist"; playlist_id: string; shuffle?: boolean }
  | { type: "start_radio"; track: Track }
  | { type: "add_to_queue"; track: Track; play_next?: boolean }
  | { type: "remove_from_queue"; index: number }
  | { type: "move_queue_item"; from: number; to: number }
  | { type: "clear_queue" }
  | { type: "toggle_play" }
  | { type: "play" }
  | { type: "pause" }
  | { type: "next" }
  | { type: "previous" }
  | { type: "seek"; position_secs: number }
  | { type: "set_volume"; volume: number }
  | { type: "adjust_volume"; delta: number }
  | { type: "toggle_mute" }
  | { type: "toggle_shuffle" }
  | { type: "cycle_repeat" }
  | { type: "set_repeat"; mode: RepeatMode }
  | { type: "set_autoplay"; enabled: boolean }
  | { type: "toggle_like" }
  | { type: "set_like_status"; video_id: string; status: LikeStatus }
  | { type: "set_playback_speed"; speed: number }
  | { type: "set_sleep_timer"; minutes: number | null; end_of_track?: boolean }
  | { type: "reload_config" }
  | { type: "reload_auth" }
  | { type: "reload_scrobblers" }
  | { type: "shutdown" };

export type Route =
  | { name: "home"; moodParams?: string; moodTitle?: string }
  | { name: "explore" }
  | { name: "search"; query?: string }
  | { name: "library"; tab?: "playlists" | "liked" | "albums" | "artists" | "history" }
  | { name: "playlist"; browseId: string }
  | { name: "artist"; browseId: string }
  | { name: "stats" }
  | { name: "plugins" }
  | { name: "settings"; tab?: "general" | "audio" | "integrations" | "account" };

export function formatDuration(secs: number | null | undefined): string {
  if (!secs || !Number.isFinite(secs) || secs < 0) return "0:00";
  const s = Math.floor(secs);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const rem = s % 60;
  if (h > 0) {
    return `${h}:${String(m).padStart(2, "0")}:${String(rem).padStart(2, "0")}`;
  }
  return `${m}:${String(rem).padStart(2, "0")}`;
}

export function formatArtists(track: Track): string {
  if (!track.artists || track.artists.length === 0) return "Unknown Artist";
  return track.artists.map((a) => a.name).join(", ");
}

export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}
