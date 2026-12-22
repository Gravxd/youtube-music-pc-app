import { invoke } from "@tauri-apps/api/core";
import type {
  AccountInfo,
  AppConfig,
  ArtistDetail,
  AudioDeviceInfo,
  CacheStats,
  DaemonCommand,
  ExternalPlaylist,
  ExternalTrack,
  HistoryEntry,
  HomeFeed,
  HomeShelf,
  ImportCommitResult,
  LikeStatus,
  ListeningStats,
  LyricsResult,
  MatchedImportTrack,
  PlayerSnapshot,
  PlaylistDetail,
  PlaylistSummary,
  PlaylistSyncLink,
  ScrobblerStatus,
  SearchResults,
  ShelfItem,
  StreamDeckStatus,
  Track,
  UpdateState,
  VaultStatus,
  YtdlpStatus,
} from "./types";

export const api = {
  // Daemon & Playback
  getPlayerSnapshot: () => invoke<PlayerSnapshot>("get_player_snapshot"),
  sendCommand: (command: DaemonCommand) =>
    invoke<PlayerSnapshot>("send_daemon_command", { command }),
  restartDaemon: () => invoke<void>("restart_daemon"),

  // Auth & Vault
  startGoogleLogin: () => invoke<void>("start_google_login"),
  getAccountInfo: () => invoke<AccountInfo>("get_account_info"),
  signOut: () => invoke<void>("sign_out"),
  getVaultStatus: () => invoke<VaultStatus>("get_vault_status"),

  // Browse & Library
  getHome: (params?: string, forceRefresh?: boolean) =>
    invoke<HomeFeed>("get_home", { params: params ?? null, forceRefresh: forceRefresh ?? false }),
  getExplore: (forceRefresh?: boolean) =>
    invoke<HomeFeed>("get_explore", { forceRefresh: forceRefresh ?? false }),
  getMoodPage: (browseId: string, params?: string) =>
    invoke<HomeFeed>("get_mood_page", { browseId, params: params ?? null }),
  getLibraryPlaylists: (forceRefresh?: boolean) =>
    invoke<PlaylistSummary[]>("get_library_playlists", { forceRefresh: forceRefresh ?? false }),
  getLibraryAlbums: () => invoke<ShelfItem[]>("get_library_albums"),
  getLibraryArtists: () => invoke<ShelfItem[]>("get_library_artists"),
  getHistory: () => invoke<Track[]>("get_history"),
  getLocalHistory: (limit = 60) => invoke<HistoryEntry[]>("get_local_history", { limit }),
  getListeningStats: (days?: number | null) =>
    invoke<ListeningStats>("get_listening_stats", { days: days ?? null }),
  getCurrentArtworkDataUrl: () => invoke<string | null>("get_current_artwork_data_url"),
  getPlaylist: (browseId: string, forceRefresh?: boolean) =>
    invoke<PlaylistDetail>("get_playlist", { browseId, forceRefresh: forceRefresh ?? false }),
  getPlaylistContinuation: (continuation: string, playlistId?: string) =>
    invoke<[Track[], string | null]>("get_playlist_continuation", {
      continuation,
      playlistId: playlistId ?? null,
    }),
  getArtist: (browseId: string) => invoke<ArtistDetail>("get_artist", { browseId }),

  // Search
  searchMusic: (query: string, filter?: string) =>
    invoke<SearchResults>("search_music", { query, filter: filter ?? null }),
  searchSuggestions: (query: string) =>
    invoke<string[]>("search_suggestions", { query }),
  getSearchHistory: () => invoke<string[]>("get_search_history"),
  removeSearchHistory: (query: string) => invoke<void>("remove_search_history", { query }),

  // Lyrics & Related
  getLyrics: (
    videoId: string,
    meta?: { title?: string; artist?: string; album?: string | null; durationSecs?: number | null }
  ) =>
    invoke<LyricsResult>("get_lyrics", {
      videoId,
      title: meta?.title ?? null,
      artist: meta?.artist ?? null,
      album: meta?.album ?? null,
      durationSecs: meta?.durationSecs ?? null,
    }),
  getRelated: (videoId: string) => invoke<HomeShelf[]>("get_related", { videoId }),

  // Mutations
  setLikeStatus: (videoId: string, status: LikeStatus) =>
    invoke<void>("set_like_status", { videoId, status }),
  createPlaylist: (title: string, description: string, privacy: string, videoIds: string[] = []) =>
    invoke<string>("create_playlist", { title, description, privacy, videoIds }),
  deletePlaylist: (playlistId: string) => invoke<void>("delete_playlist", { playlistId }),
  addToPlaylist: (playlistId: string, videoId: string) =>
    invoke<void>("add_to_playlist", { playlistId, videoId }),
  removeFromPlaylist: (playlistId: string, videoId: string, setVideoId: string) =>
    invoke<void>("remove_from_playlist", { playlistId, videoId, setVideoId }),
  removeManyFromPlaylist: (
    playlistId: string,
    items: { video_id: string; set_video_id: string }[]
  ) => invoke<number>("remove_many_from_playlist", { playlistId, items }),
  movePlaylistItem: (
    playlistId: string,
    setVideoId: string,
    successorSetVideoId: string | null
  ) =>
    invoke<void>("move_playlist_item", {
      playlistId,
      setVideoId,
      successorSetVideoId,
    }),
  parseImportPlaylistUrl: (url: string) =>
    invoke<ExternalPlaylist>("parse_import_playlist_url", { url }),
  parseImportPlaylistFile: (fileName: string, content: string) =>
    invoke<ExternalPlaylist>("parse_import_playlist_file", { fileName, content }),
  cancelImportMatch: (requestId?: string) =>
    invoke<void>("cancel_import_match", { requestId: requestId ?? null }),
  matchImportTracks: (
    tracks: ExternalTrack[],
    targetPlaylistId: string | null,
    requestId: string
  ) =>
    invoke<MatchedImportTrack[]>("match_import_tracks", {
      tracks,
      targetPlaylistId,
      requestId,
    }),
  commitImportPlaylist: (args: {
    targetPlaylistId: string | null;
    title: string;
    description: string;
    privacy: string;
    videoIds: string[];
    tracks?: Track[];
    sourceKind?: string | null;
    sourceUrl?: string | null;
    sourceTitle?: string | null;
    autoSync?: boolean | null;
    syncIntervalMins?: number | null;
  }) =>
    invoke<ImportCommitResult>("commit_import_playlist", {
      targetPlaylistId: args.targetPlaylistId,
      title: args.title,
      description: args.description,
      privacy: args.privacy,
      videoIds: args.videoIds,
      tracks: args.tracks ?? null,
      sourceKind: args.sourceKind ?? null,
      sourceUrl: args.sourceUrl ?? null,
      sourceTitle: args.sourceTitle ?? null,
      autoSync: args.autoSync ?? null,
      syncIntervalMins: args.syncIntervalMins ?? null,
    }),
  getPlaylistSyncLink: (playlistId: string) =>
    invoke<PlaylistSyncLink | null>("get_playlist_sync_link", { playlistId }),
  updatePlaylistSyncSettings: (
    playlistId: string,
    autoSync: boolean,
    syncIntervalMins: number
  ) =>
    invoke<PlaylistSyncLink | null>("update_playlist_sync_settings", {
      playlistId,
      autoSync,
      syncIntervalMins,
    }),
  removePlaylistSyncLink: (playlistId: string) =>
    invoke<void>("remove_playlist_sync_link", { playlistId }),
  setArtistSubscription: (channelId: string, subscribe: boolean) =>
    invoke<void>("set_artist_subscription", { channelId, subscribe }),

  // Scrobblers (DPAPI encrypted)
  getScrobblerStatus: () => invoke<ScrobblerStatus>("get_scrobbler_status"),
  connectListenBrainz: (token: string) =>
    invoke<ScrobblerStatus>("connect_listenbrainz", { token }),
  disconnectListenBrainz: () => invoke<ScrobblerStatus>("disconnect_listenbrainz"),
  startLastfmAuth: (apiKey: string, apiSecret: string) =>
    invoke<string>("start_lastfm_auth", { apiKey, apiSecret }),
  completeLastfmAuth: (token: string) =>
    invoke<ScrobblerStatus>("complete_lastfm_auth", { token }),
  saveLastfmSession: (
    apiKey: string,
    apiSecret: string,
    sessionKey: string,
    username?: string | null
  ) =>
    invoke<ScrobblerStatus>("save_lastfm_session", {
      apiKey,
      apiSecret,
      sessionKey,
      username: username ?? null,
    }),
  disconnectLastfm: () => invoke<ScrobblerStatus>("disconnect_lastfm"),

  // Mini-Player window
  openMiniPlayer: () => invoke<void>("open_mini_player"),
  closeMiniPlayer: () => invoke<void>("close_mini_player"),
  restoreMainFromMini: () => invoke<void>("restore_main_from_mini"),

  // Settings, Audio, yt-dlp, Cache
  getConfig: () => invoke<AppConfig>("get_config"),
  saveConfig: (config: AppConfig) => invoke<void>("save_config", { config }),
  listAudioDevices: () => invoke<AudioDeviceInfo[]>("list_audio_devices"),
  getYtdlpStatus: () => invoke<YtdlpStatus>("get_ytdlp_status"),
  installYtdlp: () => invoke<YtdlpStatus>("install_ytdlp"),
  getCacheStats: () => invoke<CacheStats>("get_cache_stats"),
  clearCache: () => invoke<void>("clear_cache"),

  // Stream Deck
  getStreamDeckStatus: () => invoke<StreamDeckStatus>("get_stream_deck_status"),
  installStreamDeckPlugin: () => invoke<StreamDeckStatus>("install_stream_deck_plugin"),
  uninstallStreamDeckPlugin: () => invoke<StreamDeckStatus>("uninstall_stream_deck_plugin"),

  // Updates & GitHub
  getAppVersion: () => invoke<string>("get_app_version"),
  getGithubUrl: () => invoke<string>("get_github_url"),
  getUpdateState: () => invoke<UpdateState>("get_update_state"),
  checkForUpdates: () => invoke<UpdateState>("check_for_updates"),
  installUpdate: () => invoke<void>("install_update"),
  revealMainWindow: () => invoke<void>("reveal_main_window"),
  openExternalUrl: (url: string) => invoke<void>("open_external_url", { url }),
};
