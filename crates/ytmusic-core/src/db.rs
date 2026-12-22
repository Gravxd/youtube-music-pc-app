use crate::data_dir;
use crate::importer::PlaylistSyncLink;
use crate::models::{
    DailyPlayStat, HistoryEntry, ListeningStats, SavedSessionState, StreamInfo, TopArtistStat,
    TopTrackStat, Track,
};
use anyhow::Result;
use chrono::{Duration, Local, TimeZone, Timelike, Utc};
use parking_lot::Mutex;
use rusqlite::{params, Connection};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::OnceLock;

static SHARED_CONN: OnceLock<Mutex<Option<Connection>>> = OnceLock::new();

fn conn_slot() -> &'static Mutex<Option<Connection>> {
    SHARED_CONN.get_or_init(|| Mutex::new(None))
}

pub struct AppDb;

impl AppDb {
    pub fn db_path() -> PathBuf {
        data_dir().join("ytmusic.db")
    }

    pub fn open() -> Result<Self> {
        let mut slot = conn_slot().lock();
        if slot.is_none() {
            let path = Self::db_path();
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let conn = Connection::open(&path)?;
            conn.pragma_update(None, "journal_mode", "WAL")?;
            conn.pragma_update(None, "synchronous", "NORMAL")?;
            conn.pragma_update(None, "user_version", 1)?;
            conn.execute_batch(
                "
                CREATE TABLE IF NOT EXISTS kv_cache (
                    key TEXT PRIMARY KEY,
                    json TEXT NOT NULL,
                    updated_at INTEGER NOT NULL
                );

                CREATE TABLE IF NOT EXISTS search_history (
                    query TEXT PRIMARY KEY,
                    used_at INTEGER NOT NULL
                );

                CREATE TABLE IF NOT EXISTS local_history (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    video_id TEXT NOT NULL,
                    track_json TEXT NOT NULL,
                    played_at INTEGER NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_local_history_played_at ON local_history(played_at DESC);

                CREATE TABLE IF NOT EXISTS stream_cache (
                    video_id TEXT PRIMARY KEY,
                    stream_json TEXT NOT NULL,
                    expires_at INTEGER NOT NULL
                );

                CREATE TABLE IF NOT EXISTS queue_state (
                    id INTEGER PRIMARY KEY CHECK (id = 1),
                    state_json TEXT NOT NULL,
                    updated_at INTEGER NOT NULL
                );

                CREATE TABLE IF NOT EXISTS playlist_sync_links (
                    playlist_id TEXT PRIMARY KEY,
                    source_kind TEXT NOT NULL,
                    source_url TEXT NOT NULL,
                    source_title TEXT NOT NULL,
                    last_synced_at INTEGER NOT NULL,
                    auto_sync INTEGER NOT NULL DEFAULT 0,
                    sync_interval_mins INTEGER NOT NULL DEFAULT 60
                );
                ",
            )?;

            // Migrate existing playlist_sync_links tables that predate auto_sync columns
            let _ = conn.execute(
                "ALTER TABLE playlist_sync_links ADD COLUMN auto_sync INTEGER NOT NULL DEFAULT 0",
                [],
            );
            let _ = conn.execute(
                "ALTER TABLE playlist_sync_links ADD COLUMN sync_interval_mins INTEGER NOT NULL DEFAULT 60",
                [],
            );

            // Prune stale cache entries on first open so the database does not grow unbounded
            let now = Utc::now().timestamp();
            let _ = conn.execute(
                "DELETE FROM kv_cache WHERE updated_at < ?1",
                params![now - 86_400 * 14],
            );
            let _ = conn.execute(
                "DELETE FROM stream_cache WHERE expires_at < ?1",
                params![now],
            );

            *slot = Some(conn);
        }
        Ok(Self)
    }

    fn with_conn<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let slot = conn_slot().lock();
        let conn = slot
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Database connection not initialized"))?;
        f(conn)
    }

    pub fn get_cache_json(&self, key: &str, max_age_secs: i64) -> Option<String> {
        self.get_cache_json_with_age(key, max_age_secs)
            .map(|(json, _)| json)
    }

    pub fn get_cache_json_with_age(&self, key: &str, max_age_secs: i64) -> Option<(String, i64)> {
        let now = Utc::now().timestamp();
        self.with_conn(|conn| {
            let mut stmt =
                conn.prepare_cached("SELECT json, updated_at FROM kv_cache WHERE key = ?1")?;
            let row: (String, i64) =
                stmt.query_row(params![key], |r| Ok((r.get(0)?, r.get(1)?)))?;
            let age = now.saturating_sub(row.1);
            Ok(if age <= max_age_secs {
                Some((row.0, age))
            } else {
                None
            })
        })
        .ok()
        .flatten()
    }

    pub fn set_cache_json(&self, key: &str, json: &str) -> Result<()> {
        let now = Utc::now().timestamp();
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO kv_cache (key, json, updated_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(key) DO UPDATE SET json = excluded.json, updated_at = excluded.updated_at",
                params![key, json, now],
            )?;
            Ok(())
        })
    }

    pub fn invalidate_cache_prefix(&self, prefix: &str) -> Result<()> {
        let escaped = prefix
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        let pattern = format!("{escaped}%");
        self.with_conn(|conn| {
            conn.execute(
                "DELETE FROM kv_cache WHERE key LIKE ?1 ESCAPE '\\'",
                params![pattern],
            )?;
            Ok(())
        })
    }

    pub fn clear_all_cache(&self) -> Result<()> {
        self.with_conn(|conn| {
            conn.execute("DELETE FROM kv_cache", [])?;
            conn.execute("DELETE FROM stream_cache", [])?;
            Ok(())
        })
    }

    pub fn clear_user_history(&self) -> Result<()> {
        self.with_conn(|conn| {
            conn.execute("DELETE FROM search_history", [])?;
            conn.execute("DELETE FROM local_history", [])?;
            conn.execute("DELETE FROM queue_state", [])?;
            conn.execute("DELETE FROM playlist_sync_links", [])?;
            Ok(())
        })
    }

    pub fn save_playlist_sync_link(&self, link: &PlaylistSyncLink) -> Result<()> {
        let pid = link.playlist_id.strip_prefix("VL").unwrap_or(&link.playlist_id);
        let interval = link.sync_interval_mins.clamp(15, 1440);
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO playlist_sync_links (playlist_id, source_kind, source_url, source_title, last_synced_at, auto_sync, sync_interval_mins)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT(playlist_id) DO UPDATE SET
                   source_kind = excluded.source_kind,
                   source_url = excluded.source_url,
                   source_title = excluded.source_title,
                   last_synced_at = excluded.last_synced_at,
                   auto_sync = excluded.auto_sync,
                   sync_interval_mins = excluded.sync_interval_mins",
                params![
                    pid,
                    link.source_kind,
                    link.source_url,
                    link.source_title,
                    link.last_synced_at,
                    i64::from(link.auto_sync),
                    interval as i64,
                ],
            )?;
            Ok(())
        })
    }

    pub fn get_playlist_sync_link(&self, playlist_id: &str) -> Option<PlaylistSyncLink> {
        let pid = playlist_id.strip_prefix("VL").unwrap_or(playlist_id);
        self.with_conn(|conn| {
            let mut stmt = conn.prepare_cached(
                "SELECT playlist_id, source_kind, source_url, source_title, last_synced_at, auto_sync, sync_interval_mins
                 FROM playlist_sync_links WHERE playlist_id = ?1",
            )?;
            let link = stmt.query_row(params![pid], |r| {
                Ok(PlaylistSyncLink {
                    playlist_id: r.get(0)?,
                    source_kind: r.get(1)?,
                    source_url: r.get(2)?,
                    source_title: r.get(3)?,
                    last_synced_at: r.get(4)?,
                    auto_sync: r.get::<_, i64>(5).unwrap_or(0) != 0,
                    sync_interval_mins: r.get::<_, i64>(6).unwrap_or(60).clamp(15, 1440) as u32,
                })
            })?;
            Ok(Some(link))
        })
        .ok()
        .flatten()
    }

    pub fn list_playlist_sync_links(&self) -> Vec<PlaylistSyncLink> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare_cached(
                "SELECT playlist_id, source_kind, source_url, source_title, last_synced_at, auto_sync, sync_interval_mins
                 FROM playlist_sync_links ORDER BY last_synced_at ASC",
            )?;
            let rows = stmt
                .query_map([], |r| {
                    Ok(PlaylistSyncLink {
                        playlist_id: r.get(0)?,
                        source_kind: r.get(1)?,
                        source_url: r.get(2)?,
                        source_title: r.get(3)?,
                        last_synced_at: r.get(4)?,
                        auto_sync: r.get::<_, i64>(5).unwrap_or(0) != 0,
                        sync_interval_mins: r.get::<_, i64>(6).unwrap_or(60).clamp(15, 1440) as u32,
                    })
                })?
                .filter_map(|r| r.ok())
                .collect();
            Ok(rows)
        })
        .unwrap_or_default()
    }

    pub fn update_playlist_sync_settings(
        &self,
        playlist_id: &str,
        auto_sync: bool,
        sync_interval_mins: u32,
    ) -> Result<Option<PlaylistSyncLink>> {
        let pid = playlist_id.strip_prefix("VL").unwrap_or(playlist_id);
        let interval = sync_interval_mins.clamp(15, 1440);
        self.with_conn(|conn| {
            conn.execute(
                "UPDATE playlist_sync_links SET auto_sync = ?2, sync_interval_mins = ?3 WHERE playlist_id = ?1",
                params![pid, i64::from(auto_sync), interval as i64],
            )?;
            Ok(())
        })?;
        Ok(self.get_playlist_sync_link(pid))
    }

    pub fn touch_playlist_sync_timestamp(&self, playlist_id: &str, ts: i64) -> Result<()> {
        let pid = playlist_id.strip_prefix("VL").unwrap_or(playlist_id);
        self.with_conn(|conn| {
            conn.execute(
                "UPDATE playlist_sync_links SET last_synced_at = ?2 WHERE playlist_id = ?1",
                params![pid, ts],
            )?;
            Ok(())
        })
    }

    pub fn remove_playlist_sync_link(&self, playlist_id: &str) -> Result<()> {
        let pid = playlist_id.strip_prefix("VL").unwrap_or(playlist_id);
        self.with_conn(|conn| {
            conn.execute(
                "DELETE FROM playlist_sync_links WHERE playlist_id = ?1",
                params![pid],
            )?;
            Ok(())
        })
    }

    pub fn save_session_state(&self, state: &SavedSessionState) -> Result<()> {
        let now = Utc::now().timestamp();
        let json = serde_json::to_string(state)?;
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO queue_state (id, state_json, updated_at) VALUES (1, ?1, ?2)
                 ON CONFLICT(id) DO UPDATE SET state_json = excluded.state_json, updated_at = excluded.updated_at",
                params![json, now],
            )?;
            Ok(())
        })
    }

    pub fn load_session_state(&self) -> Option<SavedSessionState> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare_cached("SELECT state_json FROM queue_state WHERE id = 1")?;
            let json: String = stmt.query_row([], |r| r.get(0))?;
            Ok(serde_json::from_str::<SavedSessionState>(&json).ok())
        })
        .ok()
        .flatten()
    }

    pub fn clear_session_state(&self) -> Result<()> {
        self.with_conn(|conn| {
            conn.execute("DELETE FROM queue_state", [])?;
            Ok(())
        })
    }

    pub fn add_search_query(&self, query: &str) -> Result<()> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(());
        }
        let now = Utc::now().timestamp();
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO search_history (query, used_at) VALUES (?1, ?2)
                 ON CONFLICT(query) DO UPDATE SET used_at = excluded.used_at",
                params![trimmed, now],
            )?;
            Ok(())
        })
    }

    pub fn list_search_history(&self, limit: usize) -> Result<Vec<String>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare_cached(
                "SELECT query FROM search_history ORDER BY used_at DESC LIMIT ?1",
            )?;
            let rows = stmt
                .query_map(params![limit as i64], |r| r.get::<_, String>(0))?
                .filter_map(|r| r.ok())
                .collect();
            Ok(rows)
        })
    }

    pub fn remove_search_query(&self, query: &str) -> Result<()> {
        self.with_conn(|conn| {
            conn.execute("DELETE FROM search_history WHERE query = ?1", params![query])?;
            Ok(())
        })
    }

    pub fn record_local_play(&self, track: &Track) -> Result<()> {
        let now = Utc::now().timestamp();
        let json = serde_json::to_string(track)?;
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO local_history (video_id, track_json, played_at) VALUES (?1, ?2, ?3)",
                params![track.video_id, json, now],
            )?;
            // Keep last 5,000 entries for local history & listening stats
            conn.execute(
                "DELETE FROM local_history WHERE id NOT IN (SELECT id FROM local_history ORDER BY played_at DESC LIMIT 5000)",
                [],
            )?;
            Ok(())
        })
    }

    pub fn list_local_history(&self, limit: usize) -> Result<Vec<Track>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare_cached(
                "SELECT track_json FROM local_history ORDER BY played_at DESC LIMIT ?1",
            )?;
            let rows = stmt
                .query_map(params![limit as i64], |r| r.get::<_, String>(0))?
                .filter_map(|r| r.ok())
                .filter_map(|j| serde_json::from_str::<Track>(&j).ok())
                .collect();
            Ok(rows)
        })
    }

    pub fn list_local_history_entries(&self, limit: usize) -> Result<Vec<HistoryEntry>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare_cached(
                "SELECT track_json, played_at FROM local_history ORDER BY played_at DESC LIMIT ?1",
            )?;
            let rows = stmt
                .query_map(params![limit as i64], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
                })?
                .filter_map(|r| r.ok())
                .filter_map(|(json, played_at)| {
                    serde_json::from_str::<Track>(&json)
                        .ok()
                        .map(|track| HistoryEntry { track, played_at })
                })
                .collect();
            Ok(rows)
        })
    }

    pub fn get_listening_stats(&self, days: Option<i64>) -> Result<ListeningStats> {
        let cutoff = days
            .filter(|d| *d > 0)
            .map(|d| Utc::now().timestamp() - d * 86_400)
            .unwrap_or(0);

        let entries: Vec<(Track, i64)> = self.with_conn(|conn| {
            let mut stmt = conn.prepare_cached(
                "SELECT track_json, played_at FROM local_history WHERE played_at >= ?1 ORDER BY played_at DESC",
            )?;
            let rows = stmt
                .query_map(params![cutoff], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
                })?
                .filter_map(|r| r.ok())
                .filter_map(|(json, ts)| serde_json::from_str::<Track>(&json).ok().map(|t| (t, ts)))
                .collect();
            Ok(rows)
        })?;

        let mut total_plays = 0u64;
        let mut total_duration_secs = 0u64;
        let mut unique_tracks = HashSet::<String>::new();
        let mut unique_artists = HashSet::<String>::new();
        let mut track_map = HashMap::<String, (Track, u64, u64)>::new();
        let mut artist_map =
            HashMap::<String, (String, Option<String>, Option<String>, u64, u64)>::new();
        let mut day_map = HashMap::<String, (u64, u64)>::new();
        let mut hour_counts = [0u64; 24];

        for (track, ts) in entries {
            total_plays += 1;
            let dur = track.duration_secs.unwrap_or(180);
            total_duration_secs += dur;
            unique_tracks.insert(track.video_id.clone());

            let t_entry = track_map
                .entry(track.video_id.clone())
                .or_insert_with(|| (track.clone(), 0, 0));
            t_entry.1 += 1;
            t_entry.2 += dur;

            if track.artists.is_empty() {
                let name = "Unknown Artist".to_string();
                unique_artists.insert(name.to_lowercase());
                let a = artist_map.entry(name.to_lowercase()).or_insert((
                    name,
                    None,
                    track.thumbnail_url.clone(),
                    0,
                    0,
                ));
                a.3 += 1;
                a.4 += dur;
            } else {
                for artist in &track.artists {
                    let key = artist.name.trim().to_lowercase();
                    if key.is_empty() {
                        continue;
                    }
                    unique_artists.insert(key.clone());
                    let a = artist_map.entry(key).or_insert((
                        artist.name.clone(),
                        artist.browse_id.clone(),
                        track.thumbnail_url.clone(),
                        0,
                        0,
                    ));
                    if a.1.is_none() && artist.browse_id.is_some() {
                        a.1 = artist.browse_id.clone();
                    }
                    if a.2.is_none() && track.thumbnail_url.is_some() {
                        a.2 = track.thumbnail_url.clone();
                    }
                    a.3 += 1;
                    a.4 += dur;
                }
            }

            if let Some(dt) = Local.timestamp_opt(ts, 0).single() {
                let day_key = dt.format("%Y-%m-%d").to_string();
                let d_entry = day_map.entry(day_key).or_insert((0, 0));
                d_entry.0 += 1;
                d_entry.1 += dur;
                hour_counts[dt.hour() as usize % 24] += 1;
            }
        }

        let mut top_tracks: Vec<TopTrackStat> = track_map
            .into_values()
            .map(|(track, play_count, total_secs)| TopTrackStat {
                track,
                play_count,
                total_secs,
            })
            .collect();
        top_tracks.sort_by(|a, b| {
            b.play_count
                .cmp(&a.play_count)
                .then_with(|| b.total_secs.cmp(&a.total_secs))
        });
        top_tracks.truncate(10);

        let mut top_artists: Vec<TopArtistStat> = artist_map
            .into_values()
            .map(|(name, browse_id, thumbnail_url, play_count, total_secs)| TopArtistStat {
                name,
                browse_id,
                thumbnail_url,
                play_count,
                total_secs,
            })
            .collect();
        top_artists.sort_by(|a, b| {
            b.play_count
                .cmp(&a.play_count)
                .then_with(|| b.total_secs.cmp(&a.total_secs))
        });
        top_artists.truncate(10);

        // Last 14 calendar days in chronological order for clean bar chart rendering
        let today = Local::now().date_naive();
        let mut daily_plays = Vec::with_capacity(14);
        for offset in (0..14).rev() {
            let date = today - Duration::days(offset);
            let key = date.format("%Y-%m-%d").to_string();
            let (play_count, duration_secs) = day_map.get(&key).copied().unwrap_or((0, 0));
            daily_plays.push(DailyPlayStat {
                date: key,
                play_count,
                duration_secs,
            });
        }

        let peak_hour = hour_counts
            .iter()
            .enumerate()
            .filter(|(_, &c)| c > 0)
            .max_by_key(|(_, &c)| c)
            .map(|(h, _)| h as u8);

        Ok(ListeningStats {
            total_plays,
            total_duration_secs,
            unique_tracks: unique_tracks.len() as u64,
            unique_artists: unique_artists.len() as u64,
            top_tracks,
            top_artists,
            daily_plays,
            peak_hour,
        })
    }

    pub fn get_cached_stream(&self, video_id: &str) -> Option<StreamInfo> {
        let now = Utc::now().timestamp();
        self.with_conn(|conn| {
            let mut stmt = conn.prepare_cached(
                "SELECT stream_json, expires_at FROM stream_cache WHERE video_id = ?1",
            )?;
            let (json, expires_at): (String, i64) =
                stmt.query_row(params![video_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
            if expires_at > now + 120 {
                Ok(serde_json::from_str(&json).ok())
            } else {
                Ok(None)
            }
        })
        .ok()
        .flatten()
    }

    pub fn set_cached_stream(&self, stream: &StreamInfo) -> Result<()> {
        let json = serde_json::to_string(stream)?;
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO stream_cache (video_id, stream_json, expires_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(video_id) DO UPDATE SET stream_json = excluded.stream_json, expires_at = excluded.expires_at",
                params![stream.video_id, json, stream.expires_at],
            )?;
            Ok(())
        })
    }

    pub fn invalidate_cached_stream(&self, video_id: &str) -> Result<()> {
        self.with_conn(|conn| {
            conn.execute(
                "DELETE FROM stream_cache WHERE video_id = ?1",
                params![video_id],
            )?;
            Ok(())
        })
    }
}
