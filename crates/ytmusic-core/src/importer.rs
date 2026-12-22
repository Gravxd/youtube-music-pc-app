use crate::innertube::InnerTubeClient;
use crate::models::Track;
use anyhow::{anyhow, Result};
use reqwest::header::{ACCEPT, ACCEPT_LANGUAGE, USER_AGENT};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::sync::OnceLock;

const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const MAX_IMPORT_TRACKS: usize = 2000;
const MAX_HTML_BYTES: usize = 8 * 1024 * 1024;

fn import_http_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(20))
            .connect_timeout(std::time::Duration::from_secs(10))
            .pool_max_idle_per_host(2)
            .build()
            .expect("failed to build importer http client")
    })
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ImportSourceKind {
    AppleMusic,
    Spotify,
    File,
}

impl ImportSourceKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::AppleMusic => "apple_music",
            Self::Spotify => "spotify",
            Self::File => "file",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExternalTrack {
    pub title: String,
    pub artist: String,
    #[serde(default)]
    pub album: Option<String>,
    #[serde(default)]
    pub duration_secs: Option<u64>,
    #[serde(default)]
    pub is_explicit: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExternalPlaylist {
    pub source_kind: ImportSourceKind,
    pub source_url: Option<String>,
    pub title: String,
    pub subtitle: Option<String>,
    pub tracks: Vec<ExternalTrack>,
    pub total_track_count: Option<usize>,
    pub truncated_warning: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchCandidate {
    pub track: Track,
    pub score: u32,
    /// "exact" (>= 78) | "good" (52..=77) | "low" (30..=51)
    pub confidence: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchedImportTrack {
    pub source: ExternalTrack,
    pub best: Option<MatchCandidate>,
    pub alternatives: Vec<MatchCandidate>,
    pub already_in_target: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistSyncLink {
    pub playlist_id: String,
    pub source_kind: String,
    pub source_url: String,
    pub source_title: String,
    pub last_synced_at: i64,
    #[serde(default)]
    pub auto_sync: bool,
    #[serde(default = "default_sync_interval_mins")]
    pub sync_interval_mins: u32,
}

fn default_sync_interval_mins() -> u32 {
    60
}

/// Fetches and parses a shared Apple Music or Spotify playlist URL (strictly HTTPS + allowlisted hosts).
pub async fn fetch_external_playlist_url(raw_input: &str) -> Result<ExternalPlaylist> {
    let trimmed = raw_input.trim();
    if trimmed.is_empty() {
        return Err(anyhow!("Paste an Apple Music or Spotify playlist link"));
    }

    // Allow spotify:playlist:<id> URIs as a convenience
    if let Some(sp_id) = trimmed.strip_prefix("spotify:playlist:") {
        let clean_id = sp_id.split(['?', '#', ':']).next().unwrap_or("").trim();
        return fetch_spotify_playlist(clean_id).await;
    }

    let parsed = reqwest::Url::parse(trimmed)
        .map_err(|_| anyhow!("That doesn't look like a valid playlist link"))?;
    if parsed.scheme() != "https" {
        return Err(anyhow!("Only https:// playlist links are supported"));
    }
    let host = parsed
        .host_str()
        .map(|h| h.to_ascii_lowercase())
        .ok_or_else(|| anyhow!("Invalid playlist URL host"))?;

    if host == "music.apple.com" || host == "embed.music.apple.com" {
        fetch_apple_music_playlist(&parsed).await
    } else if host == "open.spotify.com" {
        let segments: Vec<&str> = parsed
            .path_segments()
            .map(|s| s.filter(|p| !p.is_empty()).collect())
            .unwrap_or_default();
        // Supports /playlist/{id}, /embed/playlist/{id}, /intl-xx/playlist/{id}
        let playlist_id = segments
            .windows(2)
            .find_map(|w| (w[0] == "playlist").then_some(w[1]))
            .ok_or_else(|| anyhow!("Could not find a Spotify playlist ID in that link"))?;
        fetch_spotify_playlist(playlist_id).await
    } else {
        Err(anyhow!(
            "Supported links: Apple Music (music.apple.com) and Spotify (open.spotify.com)"
        ))
    }
}

async fn fetch_html(url: &str) -> Result<String> {
    let resp = import_http_client()
        .get(url)
        .header(USER_AGENT, BROWSER_UA)
        .header(ACCEPT, "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8")
        .header(ACCEPT_LANGUAGE, "en-US,en;q=0.9")
        .send()
        .await
        .map_err(|e| anyhow!("Network request failed: {}", e.without_url()))?;

    let status = resp.status();
    if status.as_u16() == 404 {
        return Err(anyhow!(
            "Playlist not found (404). Make sure it is set to Public/Shared, or export it as a file."
        ));
    }
    if !status.is_success() {
        return Err(anyhow!(
            "Could not load playlist page (HTTP {status}). If it's private, export it as a file instead."
        ));
    }
    if resp
        .content_length()
        .is_some_and(|len| len as usize > MAX_HTML_BYTES)
    {
        return Err(anyhow!("Playlist page exceeded maximum allowed size"));
    }
    let bytes = resp.bytes().await?;
    if bytes.len() > MAX_HTML_BYTES {
        return Err(anyhow!("Playlist page exceeded maximum allowed size"));
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

async fn fetch_apple_music_playlist(url: &reqwest::Url) -> Result<ExternalPlaylist> {
    // Normalize embed.music.apple.com -> music.apple.com and strip tracking query params
    let mut clean_url = url.clone();
    let _ = clean_url.set_host(Some("music.apple.com"));
    clean_url.set_query(None);
    clean_url.set_fragment(None);

    let path = clean_url.path();
    if !path.contains("/playlist/") && !path.contains("/album/") {
        return Err(anyhow!(
            "Please paste an Apple Music playlist link (e.g. https://music.apple.com/.../playlist/...)"
        ));
    }

    let html = fetch_html(clean_url.as_str()).await?;
    parse_apple_music_html(&html, clean_url.as_str())
}

pub fn parse_apple_music_html(html: &str, source_url: &str) -> Result<ExternalPlaylist> {
    // Primary path: Apple Music's embedded `<script id="serialized-server-data">` JSON
    if let Some(script_json) = extract_script_by_id(html, "serialized-server-data") {
        if let Ok(val) = serde_json::from_str::<Value>(&script_json) {
            if let Some(mut pl) = parse_apple_serialized_data(&val, source_url) {
                if !pl.tracks.is_empty() {
                    pl.tracks.truncate(MAX_IMPORT_TRACKS);
                    return Ok(pl);
                }
            }
        }
    }

    // Fallback path: `<script type="application/ld+json">` MusicPlaylist schema
    for ld_json in extract_ld_json_blocks(html) {
        if let Ok(val) = serde_json::from_str::<Value>(&ld_json) {
            if let Some(mut pl) = parse_apple_ld_json(&val, source_url) {
                if !pl.tracks.is_empty() {
                    pl.tracks.truncate(MAX_IMPORT_TRACKS);
                    return Ok(pl);
                }
            }
        }
    }

    Err(anyhow!(
        "Couldn't read tracks from that Apple Music page. Make sure the playlist is shared publicly (Show on My Profile / Link Sharing), or export it in Apple Music via File → Library → Export Playlist (.xml / .txt) and use File Import."
    ))
}

fn parse_apple_serialized_data(root: &Value, source_url: &str) -> Option<ExternalPlaylist> {
    let data = root.get("data").unwrap_or(root);
    let page = if let Some(arr) = data.as_array() {
        arr.first()?
    } else {
        data
    };
    let sections = page.pointer("/data/sections").and_then(|v| v.as_array())?;

    let mut title = String::from("Imported Apple Music Playlist");
    let mut subtitle: Option<String> = None;
    let mut total_track_count: Option<usize> = None;
    let mut tracks = Vec::new();

    for sec in sections {
        let kind = sec.get("itemKind").and_then(|v| v.as_str()).unwrap_or("");
        let Some(items) = sec.get("items").and_then(|v| v.as_array()) else {
            continue;
        };
        if kind == "containerDetailHeaderLockup" {
            if let Some(h) = items.first() {
                if let Some(t) = h.get("title").and_then(|v| v.as_str()) {
                    if !t.trim().is_empty() {
                        title = t.trim().to_string();
                    }
                }
                subtitle = h
                    .get("subtitle")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty());
                total_track_count = h
                    .get("trackCount")
                    .and_then(|v| v.as_u64())
                    .map(|n| n as usize);
            }
        } else if kind == "trackLockup" {
            for item in items {
                let Some(t) = item.get("title").and_then(|v| v.as_str()) else {
                    continue;
                };
                let track_title = t.trim().to_string();
                if track_title.is_empty() {
                    continue;
                }
                let artist = item
                    .get("artistName")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .or_else(|| {
                        let joined: Vec<&str> = item
                            .get("subtitleLinks")
                            .and_then(|v| v.as_array())
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(|l| l.get("title").and_then(|v| v.as_str()))
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                    .collect()
                            })
                            .unwrap_or_default();
                        (!joined.is_empty()).then(|| joined.join(", "))
                    })
                    .unwrap_or_default();

                let album = item
                    .get("tertiaryLinks")
                    .and_then(|v| v.as_array())
                    .and_then(|arr| arr.first())
                    .and_then(|l| l.get("title"))
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty());

                let duration_secs = item
                    .get("duration")
                    .and_then(|v| v.as_u64())
                    .map(|ms| if ms > 10_000 { (ms + 500) / 1000 } else { ms })
                    .filter(|&s| s > 0);

                let is_explicit = item.get("showExplicitBadge").and_then(|v| v.as_bool());

                tracks.push(ExternalTrack {
                    title: track_title,
                    artist,
                    album,
                    duration_secs,
                    is_explicit,
                });
            }
        }
    }

    if tracks.is_empty() {
        return None;
    }

    let truncated_warning = total_track_count.and_then(|total| {
        if total > tracks.len() {
            Some(format!(
                "Apple Music's public web page returned {} of {} tracks. To import every track, export the playlist from Apple Music (File → Library → Export Playlist as XML or TXT) and use File Import.",
                tracks.len(),
                total
            ))
        } else {
            None
        }
    });

    Some(ExternalPlaylist {
        source_kind: ImportSourceKind::AppleMusic,
        source_url: Some(source_url.to_string()),
        title,
        subtitle,
        tracks,
        total_track_count,
        truncated_warning,
    })
}

fn parse_apple_ld_json(val: &Value, source_url: &str) -> Option<ExternalPlaylist> {
    let ty = val.get("@type").and_then(|v| v.as_str()).unwrap_or("");
    if ty != "MusicPlaylist" && ty != "MusicAlbum" {
        return None;
    }
    let title = val
        .get("name")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Imported Apple Music Playlist".to_string());
    let arr = val.get("track").and_then(|v| v.as_array())?;
    let mut tracks = Vec::new();
    for item in arr {
        let Some(t) = item.get("name").and_then(|v| v.as_str()) else {
            continue;
        };
        let artist = item
            .pointer("/byArtist/0/name")
            .or_else(|| item.pointer("/byArtist/name"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let album = item
            .pointer("/inAlbum/name")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let duration_secs = item
            .get("duration")
            .and_then(|v| v.as_str())
            .and_then(parse_iso8601_duration);
        tracks.push(ExternalTrack {
            title: t.trim().to_string(),
            artist,
            album,
            duration_secs,
            is_explicit: None,
        });
    }
    if tracks.is_empty() {
        return None;
    }
    Some(ExternalPlaylist {
        source_kind: ImportSourceKind::AppleMusic,
        source_url: Some(source_url.to_string()),
        title,
        subtitle: None,
        tracks,
        total_track_count: val
            .get("numTracks")
            .and_then(|v| v.as_u64())
            .map(|n| n as usize),
        truncated_warning: None,
    })
}

async fn fetch_spotify_playlist(playlist_id: &str) -> Result<ExternalPlaylist> {
    let clean_id = playlist_id.trim();
    if clean_id.is_empty()
        || clean_id.len() > 64
        || !clean_id.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return Err(anyhow!("Invalid Spotify playlist ID"));
    }
    let embed_url = format!("https://open.spotify.com/embed/playlist/{clean_id}");
    let canonical_url = format!("https://open.spotify.com/playlist/{clean_id}");
    let html = fetch_html(&embed_url).await?;
    parse_spotify_embed_html(&html, &canonical_url)
}

pub fn parse_spotify_embed_html(html: &str, source_url: &str) -> Result<ExternalPlaylist> {
    let script_json = extract_script_by_id(html, "__NEXT_DATA__").ok_or_else(|| {
        anyhow!(
            "Couldn't read that Spotify playlist. Make sure it is public, or export it as CSV (e.g. via Exportify) and use File Import."
        )
    })?;
    let val: Value = serde_json::from_str(&script_json)
        .map_err(|e| anyhow!("Failed parsing Spotify playlist metadata: {e}"))?;
    let entity = val
        .pointer("/props/pageProps/state/data/entity")
        .ok_or_else(|| anyhow!("Spotify playlist data was empty or private"))?;

    let title = entity
        .get("name")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Imported Spotify Playlist".to_string());
    let subtitle = entity
        .get("subtitle")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let track_list = entity
        .get("trackList")
        .and_then(|v| v.as_array())
        .ok_or_else(|| anyhow!("No tracks found in that Spotify playlist"))?;

    let mut tracks = Vec::new();
    for item in track_list.iter().take(MAX_IMPORT_TRACKS) {
        let Some(t) = item.get("title").and_then(|v| v.as_str()) else {
            continue;
        };
        let track_title = t.trim().to_string();
        if track_title.is_empty() {
            continue;
        }
        // Spotify embed uses non-breaking spaces in artist lists; normalize them
        let artist = item
            .get("subtitle")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .replace('\u{00A0}', " ")
            .trim()
            .to_string();
        let duration_secs = item
            .get("duration")
            .and_then(|v| v.as_u64())
            .map(|ms| (ms + 500) / 1000)
            .filter(|&s| s > 0);
        let is_explicit = item.get("isExplicit").and_then(|v| v.as_bool());
        tracks.push(ExternalTrack {
            title: track_title,
            artist,
            album: None,
            duration_secs,
            is_explicit,
        });
    }

    if tracks.is_empty() {
        return Err(anyhow!("That Spotify playlist has no playable tracks"));
    }

    let truncated_warning = if tracks.len() >= 100 {
        Some(
            "Spotify's public embed returns up to the first 100 tracks. For larger or private Spotify playlists, export a CSV (e.g. Exportify) and use File Import."
                .to_string(),
        )
    } else {
        None
    };

    Ok(ExternalPlaylist {
        source_kind: ImportSourceKind::Spotify,
        source_url: Some(source_url.to_string()),
        title,
        subtitle,
        tracks,
        total_track_count: None,
        truncated_warning,
    })
}

/// Parses an exported Apple Music / iTunes `.xml`, `.txt` (TSV), `.csv`, or `.m3u` / `.m3u8` file.
pub fn parse_external_playlist_file(file_name: &str, content: &str) -> Result<ExternalPlaylist> {
    let trimmed = content.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return Err(anyhow!("The selected file is empty"));
    }
    let stem = std::path::Path::new(file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Imported Playlist".to_string());
    let ext = std::path::Path::new(file_name)
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    let mut pl = if ext == "xml" || trimmed.starts_with("<?xml") || trimmed.contains("<plist") {
        parse_apple_music_plist_xml(trimmed, &stem)?
    } else if ext == "m3u" || ext == "m3u8" || trimmed.starts_with("#EXTM3U") {
        parse_m3u_playlist(trimmed, &stem)?
    } else if ext == "txt" || ext == "tsv" || looks_like_tsv(trimmed) {
        parse_delimited_playlist(trimmed, '\t', &stem)?
    } else {
        parse_delimited_playlist(trimmed, ',', &stem)?
    };

    if pl.tracks.is_empty() {
        return Err(anyhow!(
            "No tracks were found in \"{file_name}\". Supported formats: Apple Music XML / TXT export, Spotify/Exportify CSV, or M3U/M3U8."
        ));
    }
    pl.tracks.truncate(MAX_IMPORT_TRACKS);
    Ok(pl)
}

fn looks_like_tsv(content: &str) -> bool {
    let first_line = content.lines().next().unwrap_or("");
    let tabs = first_line.matches('\t').count();
    let commas = first_line.matches(',').count();
    tabs >= 2 && tabs >= commas
}

fn parse_apple_music_plist_xml(xml: &str, fallback_title: &str) -> Result<ExternalPlaylist> {
    // Apple Music / iTunes playlist export XML stores track dicts under <key>Tracks</key><dict>
    // and playlist metadata + ordered Track IDs under <key>Playlists</key><array><dict>
    let tracks_section = xml
        .find("<key>Tracks</key>")
        .map(|idx| &xml[idx..])
        .unwrap_or(xml);
    let tracks_end = tracks_section
        .find("<key>Playlists</key>")
        .unwrap_or(tracks_section.len());
    let track_blob = &tracks_section[..tracks_end];

    let mut by_id: std::collections::HashMap<String, ExternalTrack> =
        std::collections::HashMap::new();
    let mut ordered_fallback: Vec<ExternalTrack> = Vec::new();

    let mut cursor = 0usize;
    while let Some(rel_start) = track_blob[cursor..].find("<dict>") {
        let start = cursor + rel_start + 6;
        let Some(rel_end) = track_blob[start..].find("</dict>") else {
            break;
        };
        let block = &track_blob[start..start + rel_end];
        cursor = start + rel_end + 7;

        // Skip outer wrapper dict that contains nested <dict>
        if block.contains("<dict>") {
            cursor = start;
            continue;
        }

        let name = extract_plist_value(block, "Name");
        let artist = extract_plist_value(block, "Artist")
            .or_else(|| extract_plist_value(block, "Album Artist"))
            .unwrap_or_default();
        let album = extract_plist_value(block, "Album");
        let track_id = extract_plist_value(block, "Track ID");
        let duration_secs = extract_plist_value(block, "Total Time")
            .and_then(|s| s.parse::<u64>().ok())
            .map(|ms| (ms + 500) / 1000)
            .filter(|&s| s > 0);
        let is_explicit = block.contains("<key>Explicit</key><true/>").then_some(true);

        if let Some(title) = name.filter(|s| !s.is_empty()) {
            let track = ExternalTrack {
                title,
                artist,
                album,
                duration_secs,
                is_explicit,
            };
            if let Some(id) = track_id {
                by_id.insert(id, track.clone());
            }
            ordered_fallback.push(track);
        }
    }

    // Preserve exact playlist order from <key>Playlists</key> if present
    let mut playlist_title = fallback_title.to_string();
    let mut ordered_tracks = Vec::new();
    if let Some(pl_idx) = xml.find("<key>Playlists</key>") {
        let pl_sec = &xml[pl_idx..];
        if let Some(name) = extract_plist_value(pl_sec, "Name") {
            if !name.is_empty() && name != "Library" {
                playlist_title = name;
            }
        }
        let mut c = 0usize;
        while let Some(pos) = pl_sec[c..].find("<key>Track ID</key>") {
            let after = c + pos + "<key>Track ID</key>".len();
            if let Some(id) = extract_next_xml_tag_value(&pl_sec[after..]) {
                if let Some(tr) = by_id.get(&id) {
                    ordered_tracks.push(tr.clone());
                }
            }
            c = after;
        }
    }

    let tracks = if !ordered_tracks.is_empty() {
        ordered_tracks
    } else {
        ordered_fallback
    };

    Ok(ExternalPlaylist {
        source_kind: ImportSourceKind::File,
        source_url: None,
        title: playlist_title,
        subtitle: Some("Apple Music XML export".to_string()),
        tracks,
        total_track_count: None,
        truncated_warning: None,
    })
}

fn parse_m3u_playlist(content: &str, fallback_title: &str) -> Result<ExternalPlaylist> {
    let mut title = fallback_title.to_string();
    let mut tracks = Vec::new();
    for line in content.lines() {
        let l = line.trim();
        if let Some(name) = l.strip_prefix("#PLAYLIST:") {
            if !name.trim().is_empty() {
                title = name.trim().to_string();
            }
        } else if let Some(rest) = l.strip_prefix("#EXTINF:") {
            let (dur_part, label) = rest.split_once(',').unwrap_or(("", rest));
            let dur_raw = dur_part.split_whitespace().next().unwrap_or("");
            let duration_secs = dur_raw
                .parse::<i64>()
                .ok()
                .filter(|&d| d > 0)
                .map(|d| d as u64);
            let label = label.trim();
            if label.is_empty() {
                continue;
            }
            let (artist, track_title) = if let Some((a, t)) = label.split_once(" - ") {
                (a.trim().to_string(), t.trim().to_string())
            } else {
                (String::new(), label.to_string())
            };
            if !track_title.is_empty() {
                tracks.push(ExternalTrack {
                    title: track_title,
                    artist,
                    album: None,
                    duration_secs,
                    is_explicit: None,
                });
            }
        }
    }
    Ok(ExternalPlaylist {
        source_kind: ImportSourceKind::File,
        source_url: None,
        title,
        subtitle: Some("M3U playlist file".to_string()),
        tracks,
        total_track_count: None,
        truncated_warning: None,
    })
}

fn parse_delimited_playlist(
    content: &str,
    delimiter: char,
    fallback_title: &str,
) -> Result<ExternalPlaylist> {
    let rows = parse_delimited_rows(content, delimiter);
    if rows.len() < 2 {
        return Err(anyhow!(
            "Playlist file must contain a header row and at least one track"
        ));
    }
    let headers: Vec<String> = rows[0]
        .iter()
        .map(|h| h.trim().to_ascii_lowercase())
        .collect();

    let find_col = |names: &[&str]| -> Option<usize> {
        headers
            .iter()
            .position(|h| names.iter().any(|n| h == n || h.contains(n)))
    };

    let title_col = find_col(&["track name", "song name", "title", "name"])
        .ok_or_else(|| anyhow!("Could not find a Title / Name column in the file header"))?;
    let artist_col = find_col(&["artist name", "artists", "artist"]);
    let album_col = find_col(&["album name", "album"]);
    let dur_col = find_col(&["duration (ms)", "duration_ms", "duration", "time", "length"]);
    let explicit_col = find_col(&["explicit"]);

    let mut tracks = Vec::new();
    for row in rows.iter().skip(1) {
        let track_title = row.get(title_col).map(|s| s.trim()).unwrap_or("");
        if track_title.is_empty() {
            continue;
        }
        let artist = artist_col
            .and_then(|c| row.get(c))
            .map(|s| {
                s.split(';')
                    .map(str::trim)
                    .filter(|p| !p.is_empty())
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        let album = album_col
            .and_then(|c| row.get(c))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let duration_secs = dur_col
            .and_then(|c| row.get(c))
            .and_then(|s| parse_duration_field(s.trim()));
        let is_explicit = explicit_col.and_then(|c| row.get(c)).and_then(|s| {
            match s.trim().to_ascii_lowercase().as_str() {
                "true" | "1" | "yes" => Some(true),
                "false" | "0" | "no" => Some(false),
                _ => None,
            }
        });
        tracks.push(ExternalTrack {
            title: track_title.to_string(),
            artist,
            album,
            duration_secs,
            is_explicit,
        });
    }

    Ok(ExternalPlaylist {
        source_kind: ImportSourceKind::File,
        source_url: None,
        title: fallback_title.to_string(),
        subtitle: Some(if delimiter == '\t' {
            "Exported playlist text file".to_string()
        } else {
            "CSV playlist file".to_string()
        }),
        tracks,
        total_track_count: None,
        truncated_warning: None,
    })
}

fn parse_delimited_rows(content: &str, delimiter: char) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut in_quotes = false;
    let mut chars = content.chars().peekable();

    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cell.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                cell.push(c);
            }
        } else if c == '"' && cell.is_empty() {
            in_quotes = true;
        } else if c == delimiter {
            row.push(std::mem::take(&mut cell));
        } else if c == '\n' {
            row.push(std::mem::take(&mut cell));
            if row.iter().any(|s| !s.trim().is_empty()) {
                rows.push(std::mem::take(&mut row));
            } else {
                row.clear();
            }
        } else if c != '\r' {
            cell.push(c);
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        if row.iter().any(|s| !s.trim().is_empty()) {
            rows.push(row);
        }
    }
    rows
}

fn parse_duration_field(s: &str) -> Option<u64> {
    if s.is_empty() {
        return None;
    }
    if let Some(secs) = crate::innertube::parse_duration_secs(s) {
        return Some(secs);
    }
    let n = s.parse::<u64>().ok()?;
    if n == 0 {
        return None;
    }
    // Heuristic: values > 36000 are almost certainly milliseconds (10+ hours in seconds vs 36s in ms)
    Some(if n > 36_000 { (n + 500) / 1000 } else { n })
}

fn parse_iso8601_duration(s: &str) -> Option<u64> {
    let rest = s.strip_prefix("PT")?;
    let mut total = 0u64;
    let mut num = 0u64;
    for c in rest.chars() {
        if let Some(d) = c.to_digit(10) {
            num = num.saturating_mul(10).saturating_add(d as u64);
        } else {
            match c {
                'H' => total = total.saturating_add(num.saturating_mul(3600)),
                'M' => total = total.saturating_add(num.saturating_mul(60)),
                'S' => total = total.saturating_add(num),
                _ => {}
            }
            num = 0;
        }
    }
    (total > 0).then_some(total)
}

fn extract_script_by_id(html: &str, id: &str) -> Option<String> {
    let needle = format!("id=\"{id}\"");
    let alt_needle = format!("id='{id}'");
    let pos = html.find(&needle).or_else(|| html.find(&alt_needle))?;
    let after_id = &html[pos..];
    let gt = after_id.find('>')?;
    let body = &after_id[gt + 1..];
    let end = body.find("</script>")?;
    Some(body[..end].trim().to_string())
}

fn extract_ld_json_blocks(html: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cursor = 0usize;
    while let Some(pos) = html[cursor..].find("application/ld+json") {
        let abs = cursor + pos;
        let Some(gt) = html[abs..].find('>') else {
            break;
        };
        let start = abs + gt + 1;
        let Some(end) = html[start..].find("</script>") else {
            break;
        };
        out.push(html[start..start + end].trim().to_string());
        cursor = start + end + 9;
    }
    out
}

fn extract_plist_value(block: &str, key: &str) -> Option<String> {
    let needle = format!("<key>{key}</key>");
    let pos = block.find(&needle)?;
    let after = &block[pos + needle.len()..];
    extract_next_xml_tag_value(after).map(|s| unescape_xml(&s))
}

fn extract_next_xml_tag_value(s: &str) -> Option<String> {
    let lt = s.find('<')?;
    let rest = &s[lt + 1..];
    let gt = rest.find('>')?;
    let tag_name = rest[..gt].split_whitespace().next()?;
    if tag_name.ends_with('/') {
        return None;
    }
    let body = &rest[gt + 1..];
    let close = format!("</{tag_name}>");
    let end = body.find(&close)?;
    Some(body[..end].trim().to_string())
}

fn unescape_xml(s: &str) -> String {
    let mut out = s
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'");
    // Handle numeric XML entities like &#38; or &#x27;
    while let Some(start) = out.find("&#") {
        let Some(rel_end) = out[start..].find(';') else {
            break;
        };
        let entity = &out[start + 2..start + rel_end];
        let parsed = if let Some(hex) = entity.strip_prefix('x').or_else(|| entity.strip_prefix('X')) {
            u32::from_str_radix(hex, 16).ok()
        } else {
            entity.parse::<u32>().ok()
        };
        if let Some(ch) = parsed.and_then(char::from_u32) {
            out.replace_range(start..=start + rel_end, &ch.to_string());
        } else {
            break;
        }
    }
    out
}

// --- Multi-signal Track Matching Engine ---

const VERSION_MODIFIERS: &[&str] = &[
    "remix",
    "live",
    "acoustic",
    "instrumental",
    "karaoke",
    "sped up",
    "slowed",
    "cover",
    "nightcore",
    "8d",
    "extended",
    "radio edit",
    "clean",
    "demo",
    "unplugged",
];

fn normalize_for_match(raw: &str) -> String {
    let mut s = raw
        .to_lowercase()
        .replace(['\u{2018}', '\u{2019}', '`'], "'")
        .replace(['\u{201C}', '\u{201D}'], "\"")
        .replace('\u{00A0}', " ");

    // Strip common trailing/bracketed noise like "(feat. X)", "[Official Video]", "(Remastered 2011)"
    for (open, close) in [('(', ')'), ('[', ']')] {
        while let Some(start) = s.find(open) {
            let Some(rel_end) = s[start..].find(close) else {
                break;
            };
            let inside = s[start + 1..start + rel_end].trim();
            let keep = VERSION_MODIFIERS.iter().any(|m| inside.contains(m));
            if keep {
                // Keep meaningful version tags as plain words so remix/live matching stays accurate
                let replacement = format!(" {inside} ");
                s.replace_range(start..=start + rel_end, &replacement);
            } else {
                s.replace_range(start..=start + rel_end, " ");
            }
        }
    }

    // Strip unbracketed "feat. ..." / "ft. ..." suffixes
    for feat in [" feat. ", " feat ", " ft. ", " ft ", " featuring "] {
        if let Some(idx) = s.find(feat) {
            s.truncate(idx);
        }
    }

    s.chars()
        .map(|c| {
            if c.is_alphanumeric() || c.is_whitespace() {
                c
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn word_set(normalized: &str) -> HashSet<&str> {
    normalized
        .split_whitespace()
        .filter(|w| !w.is_empty())
        .collect()
}

fn token_similarity(a: &str, b: &str) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    if a == b {
        return 1.0;
    }
    let sa = word_set(a);
    let sb = word_set(b);
    let inter = sa.intersection(&sb).count();
    let union = sa.union(&sb).count();
    let jaccard = if union > 0 {
        inter as f64 / union as f64
    } else {
        0.0
    };
    let containment = if a.contains(b) || b.contains(a) {
        0.85
    } else {
        0.0
    };
    jaccard.max(containment)
}

fn active_modifiers(raw: &str) -> HashSet<&'static str> {
    let lower = raw.to_lowercase();
    VERSION_MODIFIERS
        .iter()
        .copied()
        .filter(|m| lower.contains(m))
        .collect()
}

fn primary_artist(artist: &str) -> String {
    artist
        .split([',', '&', '•'])
        .next()
        .unwrap_or(artist)
        .trim()
        .to_string()
}

pub fn score_candidate(src: &ExternalTrack, cand: &Track) -> u32 {
    let src_title = normalize_for_match(&src.title);
    let cand_title = normalize_for_match(&cand.title);
    let title_sim = token_similarity(&src_title, &cand_title);

    let src_artist = normalize_for_match(&src.artist);
    let cand_artist_raw = cand
        .artists
        .iter()
        .map(|a| a.name.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    let cand_artist = normalize_for_match(&cand_artist_raw);

    let artist_sim = if src_artist.is_empty() {
        0.6
    } else {
        let full = token_similarity(&src_artist, &cand_artist);
        let prim = token_similarity(
            &normalize_for_match(&primary_artist(&src.artist)),
            &cand_artist,
        );
        full.max(prim)
    };

    let mut score: f64 = title_sim * 50.0 + artist_sim * 35.0;

    // Duration closeness catches wrong radio edits, 1-hour loops, and previews
    if let (Some(sd), Some(cd)) = (src.duration_secs, cand.duration_secs) {
        let diff = sd.abs_diff(cd);
        if diff <= 3 {
            score += 15.0;
        } else if diff <= 8 {
            score += 9.0;
        } else if diff <= 15 {
            score += 3.0;
        } else if diff >= 35 {
            score -= 22.0;
        } else if diff >= 20 {
            score -= 10.0;
        }
    }

    // Version modifier parity: heavily penalize karaoke/cover/remix/live unless source asks for it
    let src_mods = active_modifiers(&src.title);
    let cand_mods = active_modifiers(&cand.title);
    for m in &cand_mods {
        if !src_mods.contains(m) {
            score -= if matches!(*m, "karaoke" | "cover" | "sped up" | "slowed" | "nightcore" | "8d") {
                35.0
            } else {
                18.0
            };
        }
    }
    for m in &src_mods {
        if !cand_mods.contains(m) {
            score -= 15.0;
        } else {
            score += 6.0;
        }
    }

    // Explicit flag parity (helps distinguish clean vs explicit studio versions)
    if let Some(exp) = src.is_explicit {
        if exp == cand.is_explicit {
            score += 4.0;
        } else {
            score -= 4.0;
        }
    }

    // Album name bonus when both are present
    if let (Some(sa), Some(ca)) = (src.album.as_deref(), cand.album.as_ref().map(|a| a.name.as_str()))
    {
        if token_similarity(&normalize_for_match(sa), &normalize_for_match(ca)) >= 0.7 {
            score += 5.0;
        }
    }

    score.clamp(0.0, 100.0).round() as u32
}

fn confidence_label(score: u32) -> &'static str {
    if score >= 78 {
        "exact"
    } else if score >= 52 {
        "good"
    } else {
        "low"
    }
}

/// Searches YouTube Music for an external track and ranks candidates using multi-signal scoring.
pub async fn match_external_track(
    client: &InnerTubeClient,
    src: &ExternalTrack,
    existing_video_ids: &HashSet<String>,
) -> MatchedImportTrack {
    let clean_title = normalize_for_match(&src.title);
    let clean_artist = normalize_for_match(&primary_artist(&src.artist));
    let query = if clean_artist.is_empty() {
        clean_title.clone()
    } else {
        format!("{clean_title} {clean_artist}")
    };

    let mut seen_vids = HashSet::new();
    let mut raw_tracks: Vec<Track> = Vec::new();

    // 1. Always try official YouTube Music "songs" filter first so studio audio beats music videos/covers
    if let Ok(res) = client.search(&query, Some("songs")).await {
        collect_tracks_from_search(&res, &mut seen_vids, &mut raw_tracks);
    }

    let mut ranked = rank_candidates(src, &raw_tracks);

    // 2. Fallback to unfiltered search only if songs search had no strong match (e.g. SoundCloud/YT exclusives)
    let best_score = ranked.first().map(|c| c.score).unwrap_or(0);
    if best_score < 62 {
        if let Ok(res) = client.search(&query, None).await {
            collect_tracks_from_search(&res, &mut seen_vids, &mut raw_tracks);
            ranked = rank_candidates(src, &raw_tracks);
        }
    }

    // Keep candidates scoring >= 30
    ranked.retain(|c| c.score >= 30);
    ranked.truncate(4);

    let best = if ranked.is_empty() {
        None
    } else {
        Some(ranked.remove(0))
    };
    let already_in_target = best
        .as_ref()
        .is_some_and(|b| existing_video_ids.contains(&b.track.video_id));

    MatchedImportTrack {
        source: src.clone(),
        best,
        alternatives: ranked,
        already_in_target,
    }
}

fn collect_tracks_from_search(
    res: &crate::models::SearchResults,
    seen: &mut HashSet<String>,
    out: &mut Vec<Track>,
) {
    if let Some(ref top) = res.top_result {
        if let Some(ref t) = top.track {
            if seen.insert(t.video_id.clone()) {
                out.push(t.clone());
            }
        }
    }
    for sec in &res.sections {
        for item in &sec.items {
            if let Some(ref t) = item.track {
                if seen.insert(t.video_id.clone()) {
                    out.push(t.clone());
                }
            }
        }
    }
}

fn rank_candidates(src: &ExternalTrack, tracks: &[Track]) -> Vec<MatchCandidate> {
    let mut ranked: Vec<MatchCandidate> = tracks
        .iter()
        .map(|t| {
            let score = score_candidate(src, t);
            MatchCandidate {
                track: t.clone(),
                score,
                confidence: confidence_label(score).to_string(),
            }
        })
        .collect();
    ranked.sort_by_key(|a| std::cmp::Reverse(a.score));
    ranked
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{AlbumRef, ArtistRef};

    #[test]
    fn parses_apple_music_serialized_server_data() {
        let html = r#"<html><head></head><body><script type="application/json" id="serialized-server-data">{"data":[{"data":{"sections":[{"itemKind":"containerDetailHeaderLockup","items":[{"title":"Late Night Drive","subtitle":"Curated","trackCount":2}]},{"itemKind":"trackLockup","items":[{"title":"Blinding Lights","artistName":"The Weeknd","duration":200040,"showExplicitBadge":false,"tertiaryLinks":[{"title":"After Hours"}]},{"title":"Starboy","subtitleLinks":[{"title":"The Weeknd"},{"title":"Daft Punk"}],"duration":230453,"showExplicitBadge":true}]}]}}]}</script></body></html>"#;
        let pl = parse_apple_music_html(html, "https://music.apple.com/us/playlist/test/pl.123")
            .expect("should parse apple music html");
        assert_eq!(pl.title, "Late Night Drive");
        assert_eq!(pl.tracks.len(), 2);
        assert_eq!(pl.tracks[0].title, "Blinding Lights");
        assert_eq!(pl.tracks[0].artist, "The Weeknd");
        assert_eq!(pl.tracks[0].album.as_deref(), Some("After Hours"));
        assert_eq!(pl.tracks[0].duration_secs, Some(200));
        assert_eq!(pl.tracks[1].artist, "The Weeknd, Daft Punk");
        assert_eq!(pl.tracks[1].is_explicit, Some(true));
        assert!(pl.truncated_warning.is_none());
    }

    #[test]
    fn parses_spotify_embed_next_data() {
        let html = r#"<html><script id="__NEXT_DATA__" type="application/json">{"props":{"pageProps":{"state":{"data":{"entity":{"name":"Focus Mix","subtitle":"Spotify","trackList":[{"title":"Nuvole Bianche","subtitle":"Ludovico\u00a0Einaudi","duration":357706,"isExplicit":false}]}}}}}}</script></html>"#;
        let pl = parse_spotify_embed_html(html, "https://open.spotify.com/playlist/abc")
            .expect("should parse spotify embed");
        assert_eq!(pl.title, "Focus Mix");
        assert_eq!(pl.tracks.len(), 1);
        assert_eq!(pl.tracks[0].artist, "Ludovico Einaudi");
        assert_eq!(pl.tracks[0].duration_secs, Some(358));
    }

    #[test]
    fn parses_apple_music_xml_export_preserving_order_and_entities() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>Tracks</key><dict>
  <key>10</key><dict><key>Track ID</key><integer>10</integer><key>Name</key><string>Rock &amp; Roll</string><key>Artist</key><string>Led Zeppelin</string><key>Album</key><string>Led Zeppelin IV</string><key>Total Time</key><integer>220500</integer></dict>
  <key>20</key><dict><key>Track ID</key><integer>20</integer><key>Name</key><string>Don&#39;t Stop Me Now</string><key>Artist</key><string>Queen</string><key>Total Time</key><integer>209400</integer></dict>
</dict>
<key>Playlists</key><array><dict><key>Name</key><string>Classics</string><key>Playlist Items</key><array>
  <dict><key>Track ID</key><integer>20</integer></dict>
  <dict><key>Track ID</key><integer>10</integer></dict>
</array></dict></array>
</dict></plist>"#;
        let pl = parse_external_playlist_file("Classics.xml", xml).expect("should parse xml");
        assert_eq!(pl.title, "Classics");
        assert_eq!(pl.tracks.len(), 2);
        assert_eq!(pl.tracks[0].title, "Don't Stop Me Now");
        assert_eq!(pl.tracks[1].title, "Rock & Roll");
        assert_eq!(pl.tracks[1].duration_secs, Some(221));
    }

    #[test]
    fn parses_csv_with_quoted_commas_and_m3u8() {
        let csv = "Track Name,Artist Name(s),Album Name,Duration (ms),Explicit\n\"Hello, World\",\"Daft Punk; Pharrell\",Random Access Memories,248000,false\n";
        let pl = parse_external_playlist_file("export.csv", csv).expect("should parse csv");
        assert_eq!(pl.tracks.len(), 1);
        assert_eq!(pl.tracks[0].title, "Hello, World");
        assert_eq!(pl.tracks[0].artist, "Daft Punk, Pharrell");
        assert_eq!(pl.tracks[0].duration_secs, Some(248));

        let m3u = "#EXTM3U\n#PLAYLIST:Gym\n#EXTINF:195,Eminem - Lose Yourself\n/music/lose.mp3\n";
        let pl2 = parse_external_playlist_file("gym.m3u8", m3u).expect("should parse m3u8");
        assert_eq!(pl2.title, "Gym");
        assert_eq!(pl2.tracks[0].artist, "Eminem");
        assert_eq!(pl2.tracks[0].title, "Lose Yourself");
        assert_eq!(pl2.tracks[0].duration_secs, Some(195));
    }

    #[test]
    fn matcher_prefers_official_studio_version_over_karaoke_and_remix() {
        let src = ExternalTrack {
            title: "Blinding Lights".to_string(),
            artist: "The Weeknd".to_string(),
            album: Some("After Hours".to_string()),
            duration_secs: Some(200),
            is_explicit: Some(false),
        };
        let studio = Track {
            video_id: "fHI8X4OXluQ".to_string(),
            title: "Blinding Lights".to_string(),
            artists: vec![ArtistRef {
                name: "The Weeknd".to_string(),
                browse_id: None,
            }],
            album: Some(AlbumRef {
                name: "After Hours".to_string(),
                browse_id: None,
            }),
            duration_secs: Some(200),
            is_explicit: false,
            ..Default::default()
        };
        let karaoke = Track {
            video_id: "abcdefghijk".to_string(),
            title: "Blinding Lights (Karaoke Version)".to_string(),
            artists: vec![ArtistRef {
                name: "Karaoke Stars".to_string(),
                browse_id: None,
            }],
            duration_secs: Some(205),
            ..Default::default()
        };
        let remix = Track {
            video_id: "12345678901".to_string(),
            title: "Blinding Lights (Major Lazer Remix)".to_string(),
            artists: vec![ArtistRef {
                name: "The Weeknd".to_string(),
                browse_id: None,
            }],
            duration_secs: Some(265),
            ..Default::default()
        };

        let s_studio = score_candidate(&src, &studio);
        let s_remix = score_candidate(&src, &remix);
        let s_karaoke = score_candidate(&src, &karaoke);
        assert!(s_studio >= 90, "expected >= 90, got {s_studio}");
        assert!(s_studio > s_remix + 25);
        assert!(s_studio > s_karaoke + 45);
    }
}
