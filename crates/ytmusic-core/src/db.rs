use crate::data_dir;
use crate::models::{StreamInfo, Track};
use anyhow::Result;
use chrono::Utc;
use rusqlite::{params, Connection};
use std::path::PathBuf;

pub struct AppDb {
    conn: Connection,
}

impl AppDb {
    pub fn db_path() -> PathBuf {
        data_dir().join("ytmusic.db")
    }

    pub fn open() -> Result<Self> {
        let path = Self::db_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(&path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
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
            ",
        )?;
        Ok(Self { conn })
    }

    pub fn get_cache_json(&self, key: &str, max_age_secs: i64) -> Option<String> {
        let now = Utc::now().timestamp();
        let mut stmt = self
            .conn
            .prepare("SELECT json, updated_at FROM kv_cache WHERE key = ?1")
            .ok()?;
        let row: (String, i64) = stmt
            .query_row(params![key], |r| Ok((r.get(0)?, r.get(1)?)))
            .ok()?;
        if now - row.1 <= max_age_secs {
            Some(row.0)
        } else {
            None
        }
    }

    pub fn set_cache_json(&self, key: &str, json: &str) -> Result<()> {
        let now = Utc::now().timestamp();
        self.conn.execute(
            "INSERT INTO kv_cache (key, json, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET json = excluded.json, updated_at = excluded.updated_at",
            params![key, json, now],
        )?;
        Ok(())
    }

    pub fn invalidate_cache_prefix(&self, prefix: &str) -> Result<()> {
        let pattern = format!("{prefix}%");
        self.conn
            .execute("DELETE FROM kv_cache WHERE key LIKE ?1", params![pattern])?;
        Ok(())
    }

    pub fn clear_all_cache(&self) -> Result<()> {
        self.conn.execute("DELETE FROM kv_cache", [])?;
        self.conn.execute("DELETE FROM stream_cache", [])?;
        Ok(())
    }

    pub fn add_search_query(&self, query: &str) -> Result<()> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(());
        }
        let now = Utc::now().timestamp();
        self.conn.execute(
            "INSERT INTO search_history (query, used_at) VALUES (?1, ?2)
             ON CONFLICT(query) DO UPDATE SET used_at = excluded.used_at",
            params![trimmed, now],
        )?;
        Ok(())
    }

    pub fn list_search_history(&self, limit: usize) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT query FROM search_history ORDER BY used_at DESC LIMIT ?1")?;
        let rows = stmt
            .query_map(params![limit as i64], |r| r.get::<_, String>(0))?
            .filter_map(|r| r.ok())
            .collect();
        Ok(rows)
    }

    pub fn remove_search_query(&self, query: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM search_history WHERE query = ?1", params![query])?;
        Ok(())
    }

    pub fn record_local_play(&self, track: &Track) -> Result<()> {
        let now = Utc::now().timestamp();
        let json = serde_json::to_string(track)?;
        self.conn.execute(
            "INSERT INTO local_history (video_id, track_json, played_at) VALUES (?1, ?2, ?3)",
            params![track.video_id, json, now],
        )?;
        // Keep last 500 entries
        self.conn.execute(
            "DELETE FROM local_history WHERE id NOT IN (SELECT id FROM local_history ORDER BY played_at DESC LIMIT 500)",
            [],
        )?;
        Ok(())
    }

    pub fn list_local_history(&self, limit: usize) -> Result<Vec<Track>> {
        let mut stmt = self
            .conn
            .prepare("SELECT track_json FROM local_history ORDER BY played_at DESC LIMIT ?1")?;
        let rows = stmt
            .query_map(params![limit as i64], |r| r.get::<_, String>(0))?
            .filter_map(|r| r.ok())
            .filter_map(|j| serde_json::from_str::<Track>(&j).ok())
            .collect();
        Ok(rows)
    }

    pub fn get_cached_stream(&self, video_id: &str) -> Option<StreamInfo> {
        let now = Utc::now().timestamp();
        let mut stmt = self
            .conn
            .prepare("SELECT stream_json, expires_at FROM stream_cache WHERE video_id = ?1")
            .ok()?;
        let (json, expires_at): (String, i64) = stmt
            .query_row(params![video_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .ok()?;
        // Keep 120s safety margin before Google URL expiry
        if expires_at > now + 120 {
            serde_json::from_str(&json).ok()
        } else {
            None
        }
    }

    pub fn set_cached_stream(&self, stream: &StreamInfo) -> Result<()> {
        let json = serde_json::to_string(stream)?;
        self.conn.execute(
            "INSERT INTO stream_cache (video_id, stream_json, expires_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(video_id) DO UPDATE SET stream_json = excluded.stream_json, expires_at = excluded.expires_at",
            params![stream.video_id, json, stream.expires_at],
        )?;
        Ok(())
    }

    pub fn invalidate_cached_stream(&self, video_id: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM stream_cache WHERE video_id = ?1",
            params![video_id],
        )?;
        Ok(())
    }
}
