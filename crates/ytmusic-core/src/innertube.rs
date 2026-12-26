use crate::models::{
    is_valid_video_id, AccountInfo, AlbumRef, ArtistDetail, ArtistRef, AudioQuality, HomeFeed,
    HomeShelf, LikeStatus, LyricLine, LyricsResult, MoodPill, PlaylistDetail, PlaylistSummary,
    SearchResults, SearchSection, ShelfItem, StreamInfo, Track, UpNextResult,
};
use crate::secrets::GoogleAuthSession;
use anyhow::{anyhow, Context, Result};
use chrono::Utc;
use parking_lot::RwLock;
use reqwest::header::{HeaderMap, HeaderValue, COOKIE, ORIGIN, REFERER, USER_AGENT};
use serde_json::{json, Value};
use sha1::{Digest, Sha1};

use std::sync::{Arc, OnceLock};

const YTM_ORIGIN: &str = "https://music.youtube.com";
const YTM_API_BASE: &str = "https://music.youtube.com/youtubei/v1";
const WEB_REMIX_CLIENT_VERSION: &str = "1.20251201.01.00";
const WEB_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

/// Shared HTTP/2 connection pool reused across all InnerTube calls (eliminates per-click TCP+TLS handshakes).
fn shared_http_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .gzip(true)
            .pool_max_idle_per_host(8)
            .pool_idle_timeout(std::time::Duration::from_secs(90))
            .tcp_keepalive(std::time::Duration::from_secs(30))
            .timeout(std::time::Duration::from_secs(20))
            .build()
            .expect("failed to build shared reqwest client")
    })
}

#[derive(Clone)]
pub struct InnerTubeClient {
    http: reqwest::Client,
    auth: Arc<RwLock<Option<GoogleAuthSession>>>,
    auth_epoch: Option<u64>,
}

impl InnerTubeClient {
    pub fn new(auth: Option<GoogleAuthSession>) -> Result<Self> {
        Ok(Self {
            http: shared_http_client().clone(),
            auth: Arc::new(RwLock::new(auth)),
            auth_epoch: None,
        })
    }

    pub fn from_vault() -> Result<Self> {
        let (epoch, auth) = crate::secrets::load_auth_session_with_epoch()
            .unwrap_or((0, None));
        Ok(Self {
            http: shared_http_client().clone(),
            auth: Arc::new(RwLock::new(auth)),
            auth_epoch: Some(epoch),
        })
    }

    pub fn is_authenticated(&self) -> bool {
        self.auth.read().as_ref().is_some_and(|a| a.is_valid())
    }

    pub fn auth_session(&self) -> Option<GoogleAuthSession> {
        self.auth.read().clone()
    }

    fn web_remix_context(&self) -> Value {
        json!({
            "client": {
                "clientName": "WEB_REMIX",
                "clientVersion": WEB_REMIX_CLIENT_VERSION,
                "hl": "en",
                "gl": "US",
                "platform": "DESKTOP",
                "userAgent": WEB_USER_AGENT
            },
            "user": {
                "lockedSafetyMode": false
            }
        })
    }

    fn build_headers(&self) -> Result<HeaderMap> {
        let mut headers = HeaderMap::new();
        headers.insert(USER_AGENT, HeaderValue::from_static(WEB_USER_AGENT));
        headers.insert(ORIGIN, HeaderValue::from_static(YTM_ORIGIN));
        headers.insert(
            REFERER,
            HeaderValue::from_static("https://music.youtube.com/"),
        );
        headers.insert("X-Origin", HeaderValue::from_static(YTM_ORIGIN));
        headers.insert("X-Goog-AuthUser", HeaderValue::from_static("0"));
        headers.insert("X-YouTube-Client-Name", HeaderValue::from_static("67"));
        headers.insert(
            "X-YouTube-Client-Version",
            HeaderValue::from_static(WEB_REMIX_CLIENT_VERSION),
        );

        if let Some(auth) = self.auth.read().as_ref() {
            if auth.is_valid() {
                let cookie_str = auth.cookie_header();
                if let Ok(val) = HeaderValue::from_str(&cookie_str) {
                    headers.insert(COOKIE, val);
                }
                let ts = Utc::now().timestamp();
                let mut auth_parts = Vec::new();
                let make_hash = |secret: &str| {
                    let mut hasher = Sha1::new();
                    hasher.update(format!("{ts} {secret} {YTM_ORIGIN}").as_bytes());
                    format!("{ts}_{:x}", hasher.finalize())
                };
                if let Some(s) = auth.cookies.get("SAPISID").or_else(|| auth.cookies.get("__Secure-3PAPISID")) {
                    auth_parts.push(format!("SAPISIDHASH {}", make_hash(s)));
                }
                if let Some(s) = auth.cookies.get("__Secure-1PAPISID") {
                    auth_parts.push(format!("SAPISID1PHASH {}", make_hash(s)));
                }
                if let Some(s) = auth.cookies.get("__Secure-3PAPISID") {
                    auth_parts.push(format!("SAPISID3PHASH {}", make_hash(s)));
                }
                if !auth_parts.is_empty() {
                    let auth_val = auth_parts.join(" ");
                    if let Ok(hv) = HeaderValue::from_str(&auth_val) {
                        headers.insert("Authorization", hv);
                    }
                }
            }
        }
        Ok(headers)
    }

    async fn post_endpoint(&self, endpoint: &str, mut body: Value) -> Result<Value> {
        if let Some(obj) = body.as_object_mut() {
            obj.entry("context")
                .or_insert_with(|| self.web_remix_context());
        }
        let url = format!("{YTM_API_BASE}/{endpoint}?prettyPrint=false");
        let resp = self
            .http
            .post(&url)
            .headers(self.build_headers()?)
            .json(&body)
            .send()
            .await
            .map_err(|e| anyhow!("InnerTube request failed ({endpoint}): {}", e.without_url()))?;

        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            let snippet: String = text.chars().take(280).collect();
            return Err(anyhow!(
                "InnerTube {endpoint} returned HTTP {status}: {snippet}"
            ));
        }

        // Persist any rotated session cookies (SIDCC, __Secure-1PSIDCC, __Secure-3PSIDCC, etc.)
        // under a cross-process vault lock and update in-memory cookies immediately.
        if let Some(epoch) = self.auth_epoch {
            let mut rotated: Vec<(String, String)> = Vec::new();
            for hv in resp.headers().get_all(reqwest::header::SET_COOKIE) {
                if let Ok(raw) = hv.to_str() {
                    if let Some(pair) = raw.split(';').next() {
                        if let Some((name, val)) = pair.split_once('=') {
                            let name = name.trim();
                            let val = val.trim();
                            if !name.is_empty() && !val.is_empty() {
                                rotated.push((name.to_string(), val.to_string()));
                            }
                        }
                    }
                }
            }
            if !rotated.is_empty() {
                if let Ok(Some(merged)) = crate::secrets::merge_rotated_cookies(epoch, &rotated) {
                    *self.auth.write() = Some(merged);
                }
            }
        }

        let json: Value = resp
            .json()
            .await
            .with_context(|| format!("Invalid JSON from InnerTube {endpoint}"))?;
        Ok(json)
    }

    pub async fn get_account_info(&self) -> Result<AccountInfo> {
        let Some(auth) = self.auth.read().clone() else {
            return Ok(AccountInfo::default());
        };
        if !auth.is_valid() {
            return Ok(AccountInfo::default());
        }

        let resp = self.post_endpoint("account/account_menu", json!({})).await?;
        let Some(header) = find_key(&resp, "activeAccountHeaderRenderer") else {
            // Session cookies expired or were rotated by Google — report honestly as signed out
            return Ok(AccountInfo::default());
        };
        let name = header.get("accountName").and_then(extract_text);
        let handle = header
            .get("channelHandle")
            .or_else(|| header.get("email"))
            .and_then(extract_text);
        let avatar_url = header
            .get("accountPhoto")
            .and_then(extract_best_thumbnail);

        let raw_str = resp.to_string();
        let is_premium = raw_str.contains("Music Premium")
            || raw_str.contains("Paid memberships")
            || raw_str.contains("YouTube Premium");

        Ok(AccountInfo {
            signed_in: true,
            name: name.or_else(|| auth.account_name.clone()),
            handle: handle.or_else(|| auth.account_handle.clone()),
            avatar_url: avatar_url.or_else(|| auth.avatar_url.clone()),
            is_premium: is_premium || auth.is_premium,
            cookie_count: auth.cookies.len(),
        })
    }

    pub async fn get_home(&self, params: Option<&str>, continuation: Option<&str>) -> Result<HomeFeed> {
        let body = if let Some(ctoken) = continuation {
            json!({ "continuation": ctoken })
        } else if let Some(p) = params {
            json!({ "browseId": "FEmusic_home", "params": p })
        } else {
            json!({ "browseId": "FEmusic_home" })
        };
        let resp = self.post_endpoint("browse", body).await?;
        Ok(parse_home_feed(&resp))
    }

    pub async fn get_explore(&self) -> Result<HomeFeed> {
        let resp = self
            .post_endpoint("browse", json!({ "browseId": "FEmusic_explore" }))
            .await?;
        Ok(parse_home_feed(&resp))
    }

    pub async fn get_mood_page(&self, browse_id: &str, params: Option<&str>) -> Result<HomeFeed> {
        let mut body = json!({ "browseId": browse_id });
        if let Some(p) = params {
            body["params"] = json!(p);
        }
        let resp = self.post_endpoint("browse", body).await?;
        Ok(parse_home_feed(&resp))
    }

    pub async fn get_library_playlists(&self) -> Result<Vec<PlaylistSummary>> {
        if !self.is_authenticated() {
            return Ok(Vec::new());
        }
        let resp = self
            .post_endpoint("browse", json!({ "browseId": "FEmusic_liked_playlists" }))
            .await?;
        let mut playlists = Vec::new();
        let mut items = Vec::new();
        collect_by_key(&resp, "musicTwoRowItemRenderer", &mut items);

        for item in items {
            let title = item.get("title").and_then(extract_text).unwrap_or_default();
            if title.is_empty() || title.eq_ignore_ascii_case("New playlist") {
                continue;
            }
            let browse_id = item
                .pointer("/navigationEndpoint/browseEndpoint/browseId")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if browse_id.is_empty() {
                continue;
            }
            let id = browse_id
                .strip_prefix("VL")
                .unwrap_or(&browse_id)
                .to_string();
            let subtitle = item
                .get("subtitle")
                .and_then(extract_text)
                .unwrap_or_default();
            let thumbnail_url = item
                .pointer("/thumbnailRenderer/musicThumbnailRenderer/thumbnail")
                .and_then(extract_best_thumbnail);

            let track_count = subtitle
                .split('•')
                .map(|s| s.trim())
                .find(|s| s.contains("song") || s.contains("track"))
                .map(|s| s.to_string());

            let is_editable = id != "LM" && !id.starts_with("RD");
            playlists.push(PlaylistSummary {
                id,
                browse_id,
                title,
                subtitle,
                track_count,
                thumbnail_url,
                is_editable,
            });
        }
        Ok(playlists)
    }

    pub async fn get_library_albums(&self) -> Result<Vec<ShelfItem>> {
        if !self.is_authenticated() {
            return Ok(Vec::new());
        }
        let resp = self
            .post_endpoint("browse", json!({ "browseId": "FEmusic_liked_albums" }))
            .await?;
        Ok(extract_two_row_items(&resp))
    }

    pub async fn get_library_artists(&self) -> Result<Vec<ShelfItem>> {
        if !self.is_authenticated() {
            return Ok(Vec::new());
        }
        let resp = self
            .post_endpoint(
                "browse",
                json!({ "browseId": "FEmusic_library_corpus_track_artists" }),
            )
            .await?;
        let mut out = Vec::new();
        let mut list_items = Vec::new();
        collect_by_key(&resp, "musicResponsiveListItemRenderer", &mut list_items);
        for item in list_items {
            if let Some(si) = parse_responsive_shelf_item(item) {
                out.push(si);
            }
        }
        if out.is_empty() {
            out = extract_two_row_items(&resp);
        }
        Ok(out)
    }

    pub async fn get_history(&self) -> Result<Vec<Track>> {
        if !self.is_authenticated() {
            return Ok(Vec::new());
        }
        let resp = self
            .post_endpoint("browse", json!({ "browseId": "FEmusic_history" }))
            .await?;
        let mut tracks = Vec::new();
        let mut list_items = Vec::new();
        collect_by_key(&resp, "musicResponsiveListItemRenderer", &mut list_items);
        for item in list_items {
            if let Some(t) = parse_responsive_track(item, None) {
                tracks.push(t);
            }
        }
        Ok(tracks)
    }

    pub async fn get_playlist(&self, browse_or_playlist_id: &str) -> Result<PlaylistDetail> {
        let browse_id = normalize_playlist_browse_id(browse_or_playlist_id);
        let resp = self
            .post_endpoint("browse", json!({ "browseId": browse_id }))
            .await?;

        // Return first page (~100 tracks) immediately for instant UI response;
        // PlaylistView loads continuation pages on demand or in background.
        let mut detail = parse_playlist_detail(&resp, &browse_id);

        // Fill album metadata on album tracks if missing
        if detail.is_album {
            let album_ref = AlbumRef {
                name: detail.title.clone(),
                browse_id: Some(detail.browse_id.clone()),
            };
            let fallback_artist = detail.author.clone();
            let fallback_thumb = detail.thumbnail_url.clone();
            for track in &mut detail.tracks {
                if track.album.is_none() {
                    track.album = Some(album_ref.clone());
                }
                if track.thumbnail_url.is_none() {
                    track.thumbnail_url = fallback_thumb.clone();
                }
                if track.artists.is_empty() {
                    if let Some(ref a) = fallback_artist {
                        track.artists.push(ArtistRef {
                            name: a.clone(),
                            browse_id: None,
                        });
                    }
                }
            }
        }

        Ok(detail)
    }

    pub async fn get_playlist_continuation(
        &self,
        continuation: &str,
        playlist_id: Option<&str>,
    ) -> Result<(Vec<Track>, Option<String>)> {
        let resp = self
            .post_endpoint("browse", json!({ "continuation": continuation }))
            .await?;
        Ok(parse_playlist_continuation_response(&resp, playlist_id))
    }

    pub async fn get_artist(&self, browse_id: &str) -> Result<ArtistDetail> {
        let resp = self
            .post_endpoint("browse", json!({ "browseId": browse_id }))
            .await?;

        let header = find_key(&resp, "musicImmersiveHeaderRenderer")
            .or_else(|| find_key(&resp, "musicVisualHeaderRenderer"))
            .or_else(|| find_key(&resp, "musicHeaderRenderer"));

        let name = header
            .and_then(|h| h.get("title"))
            .and_then(extract_text)
            .unwrap_or_else(|| "Artist".to_string());
        let description = header
            .and_then(|h| h.get("description"))
            .and_then(extract_text);
        let thumbnail_url = header
            .and_then(|h| h.get("thumbnail"))
            .and_then(extract_best_thumbnail);

        let sub_btn = header.and_then(|h| find_key(h, "subscribeButtonRenderer"));
        let subscribers = sub_btn
            .and_then(|s| s.get("subscriberCountText").or_else(|| s.get("longSubscriberCountText")))
            .and_then(extract_text);
        let subscribed = sub_btn
            .and_then(|s| s.get("subscribed"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let channel_id = sub_btn
            .and_then(|s| s.get("channelId"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());

        let shuffle_playlist_id = header
            .and_then(|h| h.pointer("/playButton/buttonRenderer/navigationEndpoint/watchEndpoint/playlistId"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let radio_playlist_id = header
            .and_then(|h| h.pointer("/startRadioButton/buttonRenderer/navigationEndpoint/watchEndpoint/playlistId"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());

        let mut top_songs = Vec::new();
        let mut music_shelves = Vec::new();
        collect_by_key(&resp, "musicShelfRenderer", &mut music_shelves);
        for shelf in music_shelves {
            let mut items = Vec::new();
            collect_by_key(shelf, "musicResponsiveListItemRenderer", &mut items);
            for item in items {
                if let Some(t) = parse_responsive_track(item, None) {
                    top_songs.push(t);
                }
            }
        }

        let mut shelves = Vec::new();
        let mut carousels = Vec::new();
        collect_by_key(&resp, "musicCarouselShelfRenderer", &mut carousels);
        for carousel in carousels {
            if let Some(s) = parse_carousel_shelf(carousel) {
                shelves.push(s);
            }
        }

        Ok(ArtistDetail {
            browse_id: browse_id.to_string(),
            channel_id,
            name,
            description,
            subscribers,
            subscribed,
            thumbnail_url,
            shuffle_playlist_id,
            radio_playlist_id,
            top_songs,
            shelves,
        })
    }

    pub async fn search(&self, query: &str, filter: Option<&str>) -> Result<SearchResults> {
        let mut body = json!({ "query": query });
        if let Some(f) = filter {
            if let Some(param) = search_filter_params(f) {
                body["params"] = json!(param);
            }
        }
        let resp = self.post_endpoint("search", body).await?;

        let mut top_result = None;
        if let Some(card) = find_key(&resp, "musicCardShelfRenderer") {
            top_result = parse_card_shelf_top_result(card);
        }

        let mut sections = Vec::new();
        let mut shelves = Vec::new();
        collect_by_key(&resp, "musicShelfRenderer", &mut shelves);
        for shelf in shelves {
            let title = shelf
                .get("title")
                .and_then(extract_text)
                .unwrap_or_else(|| "Results".to_string());
            let mut items = Vec::new();
            if let Some(contents) = shelf.get("contents").and_then(|c| c.as_array()) {
                for entry in contents {
                    if let Some(r) = entry.get("musicResponsiveListItemRenderer") {
                        if let Some(si) = parse_responsive_shelf_item(r) {
                            items.push(si);
                        }
                    }
                }
            }
            if !items.is_empty() {
                sections.push(SearchSection { title, items });
            }
        }

        Ok(SearchResults {
            query: query.to_string(),
            filter: filter.map(|s| s.to_string()),
            top_result,
            sections,
        })
    }

    pub async fn search_suggestions(&self, query: &str) -> Result<Vec<String>> {
        if query.trim().is_empty() {
            return Ok(Vec::new());
        }
        let resp = self
            .post_endpoint("music/get_search_suggestions", json!({ "input": query }))
            .await?;
        let mut suggestions = Vec::new();
        let mut nodes = Vec::new();
        collect_by_key(&resp, "searchSuggestionRenderer", &mut nodes);
        for n in nodes {
            if let Some(text) = n.get("suggestion").and_then(extract_text) {
                if !text.is_empty() {
                    suggestions.push(text);
                }
            }
        }
        Ok(suggestions)
    }

    pub async fn get_up_next(
        &self,
        video_id: &str,
        playlist_id: Option<&str>,
    ) -> Result<UpNextResult> {
        let radio_pid = playlist_id
            .map(|s| s.strip_prefix("VL").unwrap_or(s).to_string())
            .unwrap_or_else(|| format!("RDAMVM{video_id}"));
        let body = json!({
            "videoId": video_id,
            "playlistId": radio_pid,
            "isAudioOnly": true,
            "enablePersistentPlaylistPanel": true,
            "tunerSettingValue": "AUTOMIX_SETTING_NORMAL"
        });
        let resp = self.post_endpoint("next", body).await?;

        let tracks = extract_panel_tracks(&resp);

        let mut lyrics_browse_id = None;
        let mut related_browse_id = None;
        let mut tabs = Vec::new();
        collect_by_key(&resp, "tabRenderer", &mut tabs);
        for tab in tabs {
            let title = tab
                .get("title")
                .and_then(|t| t.as_str())
                .unwrap_or_default()
                .to_lowercase();
            let bid = tab
                .pointer("/endpoint/browseEndpoint/browseId")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            if title.contains("lyric") && bid.is_some() {
                lyrics_browse_id = bid;
            } else if title.contains("related") && bid.is_some() {
                related_browse_id = bid;
            }
        }

        let current_like_status = find_key(&resp, "likeButtonRenderer")
            .and_then(|lb| lb.get("likeStatus"))
            .and_then(|v| v.as_str())
            .map(parse_like_status);

        Ok(UpNextResult {
            tracks,
            lyrics_browse_id,
            related_browse_id,
            current_like_status,
        })
    }

    pub async fn get_lyrics(&self, video_id: &str) -> Result<LyricsResult> {
        let up_next = self.get_up_next(video_id, None).await?;
        let Some(browse_id) = up_next.lyrics_browse_id else {
            return Ok(LyricsResult::default());
        };
        let resp = self
            .post_endpoint("browse", json!({ "browseId": browse_id }))
            .await?;

        // Check for timed lyrics first (if returned)
        let mut timed_lines = Vec::new();
        let mut lyric_nodes = Vec::new();
        collect_by_key(&resp, "timedLyricsData", &mut lyric_nodes);
        if let Some(arr) = lyric_nodes.first().and_then(|v| v.as_array()) {
            for entry in arr {
                let text = entry
                    .get("lyricLine")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                let start_ms = entry
                    .pointer("/cueRange/startTimeMilliseconds")
                    .and_then(|v| v.as_str().and_then(|s| s.parse().ok()).or_else(|| v.as_u64()))
                    .unwrap_or(0);
                let end_ms = entry
                    .pointer("/cueRange/endTimeMilliseconds")
                    .and_then(|v| v.as_str().and_then(|s| s.parse().ok()).or_else(|| v.as_u64()))
                    .unwrap_or(start_ms + 3000);
                if !text.is_empty() {
                    timed_lines.push(LyricLine {
                        start_ms,
                        end_ms,
                        text,
                    });
                }
            }
        }

        if let Some(desc) = find_key(&resp, "musicDescriptionShelfRenderer") {
            let lyrics = desc.get("description").and_then(extract_text);
            let source = desc.get("footer").and_then(extract_text);
            return Ok(LyricsResult {
                lyrics,
                source,
                has_timestamps: !timed_lines.is_empty(),
                lines: timed_lines,
            });
        }

        if !timed_lines.is_empty() {
            let joined = timed_lines
                .iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            return Ok(LyricsResult {
                lyrics: Some(joined),
                source: None,
                has_timestamps: true,
                lines: timed_lines,
            });
        }

        Ok(LyricsResult::default())
    }

    pub async fn get_related(&self, video_id: &str) -> Result<Vec<HomeShelf>> {
        let up_next = self.get_up_next(video_id, None).await?;
        let Some(browse_id) = up_next.related_browse_id else {
            return Ok(Vec::new());
        };
        let resp = self
            .post_endpoint("browse", json!({ "browseId": browse_id }))
            .await?;
        Ok(parse_home_feed(&resp).shelves)
    }

    pub async fn set_like_status(&self, video_id: &str, status: LikeStatus) -> Result<()> {
        if !self.is_authenticated() {
            return Err(anyhow!("Sign in with your Google account to like tracks"));
        }
        let endpoint = match status {
            LikeStatus::Liked => "like/like",
            LikeStatus::Disliked => "like/dislike",
            LikeStatus::Indifferent => "like/removelike",
        };
        self.post_endpoint(endpoint, json!({ "target": { "videoId": video_id } }))
            .await?;
        Ok(())
    }

    pub async fn create_playlist(
        &self,
        title: &str,
        description: &str,
        privacy: &str,
        video_ids: &[String],
    ) -> Result<String> {
        if !self.is_authenticated() {
            return Err(anyhow!("Sign in with your Google account to create playlists"));
        }
        let mut body = json!({
            "title": title,
            "description": description,
            "privacyStatus": privacy
        });
        if !video_ids.is_empty() {
            body["videoIds"] = json!(video_ids);
        }
        let resp = self.post_endpoint("playlist/create", body).await?;
        resp.get("playlistId")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .ok_or_else(|| anyhow!("YouTube Music did not return a playlistId"))
    }

    pub async fn delete_playlist(&self, playlist_id: &str) -> Result<()> {
        if !self.is_authenticated() {
            return Err(anyhow!("Sign in with your Google account to delete playlists"));
        }
        let pid = playlist_id.strip_prefix("VL").unwrap_or(playlist_id);
        self.post_endpoint("playlist/delete", json!({ "playlistId": pid }))
            .await?;
        Ok(())
    }

    pub async fn add_to_playlist(&self, playlist_id: &str, video_id: &str) -> Result<()> {
        self.add_many_to_playlist(playlist_id, &[video_id.to_string()])
            .await?;
        Ok(())
    }

    pub async fn add_many_to_playlist(
        &self,
        playlist_id: &str,
        video_ids: &[String],
    ) -> Result<usize> {
        if !self.is_authenticated() {
            return Err(anyhow!("Sign in with your Google account to edit playlists"));
        }
        let valid: Vec<&str> = video_ids
            .iter()
            .map(|s| s.as_str())
            .filter(|v| is_valid_video_id(v))
            .collect();
        if valid.is_empty() {
            return Ok(0);
        }
        let pid = playlist_id.strip_prefix("VL").unwrap_or(playlist_id);
        let mut added = 0usize;
        // Batch up to 25 additions per browse/edit_playlist request with server-side dedupe skip
        for chunk in valid.chunks(25) {
            let actions: Vec<Value> = chunk
                .iter()
                .map(|vid| {
                    json!({
                        "action": "ACTION_ADD_VIDEO",
                        "addedVideoId": vid,
                        "dedupeOption": "DEDUPE_OPTION_SKIP"
                    })
                })
                .collect();
            self.post_endpoint(
                "browse/edit_playlist",
                json!({
                    "playlistId": pid,
                    "actions": actions
                }),
            )
            .await?;
            added += chunk.len();
        }
        Ok(added)
    }

    /// Collects all track video IDs across all pages of a playlist (used for duplicate-free re-sync).
    pub async fn get_all_playlist_video_ids(&self, playlist_id: &str) -> Result<Vec<String>> {
        let detail = self.get_playlist(playlist_id).await?;
        let mut ids: Vec<String> = detail.tracks.into_iter().map(|t| t.video_id).collect();
        let mut next = detail.continuation;
        let mut pages = 0usize;
        while let Some(token) = next {
            if pages >= 30 {
                break;
            }
            pages += 1;
            let (more, next_tok) = self
                .get_playlist_continuation(&token, Some(&detail.id))
                .await?;
            ids.extend(more.into_iter().map(|t| t.video_id));
            next = next_tok.filter(|t| t != &token);
        }
        Ok(ids)
    }

    pub async fn remove_from_playlist(
        &self,
        playlist_id: &str,
        video_id: &str,
        set_video_id: &str,
    ) -> Result<()> {
        self.remove_many_from_playlist(
            playlist_id,
            &[(video_id.to_string(), set_video_id.to_string())],
        )
        .await?;
        Ok(())
    }

    pub async fn remove_many_from_playlist(
        &self,
        playlist_id: &str,
        items: &[(String, String)],
    ) -> Result<usize> {
        if !self.is_authenticated() {
            return Err(anyhow!("Sign in with your Google account to edit playlists"));
        }
        let valid: Vec<(&str, &str)> = items
            .iter()
            .filter(|(vid, svid)| is_valid_video_id(vid) && !svid.trim().is_empty())
            .map(|(vid, svid)| (vid.as_str(), svid.as_str()))
            .collect();
        if valid.is_empty() {
            return Ok(0);
        }
        let pid = playlist_id.strip_prefix("VL").unwrap_or(playlist_id);
        let mut removed = 0usize;
        // Batch up to 50 removals per browse/edit_playlist request
        for chunk in valid.chunks(50) {
            let actions: Vec<Value> = chunk
                .iter()
                .map(|(vid, svid)| {
                    json!({
                        "action": "ACTION_REMOVE_VIDEO",
                        "removedVideoId": vid,
                        "setVideoId": svid
                    })
                })
                .collect();
            self.post_endpoint(
                "browse/edit_playlist",
                json!({
                    "playlistId": pid,
                    "actions": actions
                }),
            )
            .await?;
            removed += chunk.len();
        }
        Ok(removed)
    }

    /// Reorders an item inside a user-owned editable playlist using `ACTION_MOVE_VIDEO_BEFORE`.
    /// When `successor_set_video_id` is `None`, moves the item to the end of the playlist.
    pub async fn move_playlist_item(
        &self,
        playlist_id: &str,
        set_video_id: &str,
        successor_set_video_id: Option<&str>,
    ) -> Result<()> {
        if !self.is_authenticated() {
            return Err(anyhow!("Sign in with your Google account to reorder playlists"));
        }
        let pid = playlist_id.strip_prefix("VL").unwrap_or(playlist_id);
        let mut action = json!({
            "action": "ACTION_MOVE_VIDEO_BEFORE",
            "setVideoId": set_video_id
        });
        if let Some(succ) = successor_set_video_id.filter(|s| !s.is_empty()) {
            action["movedSetVideoIdSuccessor"] = json!(succ);
        }
        self.post_endpoint(
            "browse/edit_playlist",
            json!({
                "playlistId": pid,
                "actions": [action]
            }),
        )
        .await?;
        Ok(())
    }

    pub async fn set_artist_subscription(&self, channel_id: &str, subscribe: bool) -> Result<()> {
        if !self.is_authenticated() {
            return Err(anyhow!("Sign in with your Google account to subscribe to artists"));
        }
        let endpoint = if subscribe {
            "subscription/subscribe"
        } else {
            "subscription/unsubscribe"
        };
        self.post_endpoint(endpoint, json!({ "channelIds": [channel_id] }))
            .await?;
        Ok(())
    }

    /// Pure-Rust ultra-fast (~200ms) IOS head fetch: resolves the direct URL
    /// via warm HTTP/2 and downloads the first 1 MB immediately so playback starts
    /// at Spotify speed while the exact same itag finishes downloading in background.
    pub async fn fetch_ios_instant_head(
        &self,
        video_id: &str,
        quality: &AudioQuality,
    ) -> Result<(Vec<u8>, u64, u64, StreamInfo)> {
        const IOS_UA: &str =
            "com.google.ios.youtube/20.10.4 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X)";

        let body = json!({
            "videoId": video_id,
            "context": {
                "client": {
                    "clientName": "IOS",
                    "clientVersion": "20.10.4",
                    "deviceMake": "Apple",
                    "deviceModel": "iPhone16,2",
                    "osName": "iPhone",
                    "osVersion": "18.3.2.22D82",
                    "hl": "en",
                    "gl": "US"
                }
            },
            "contentCheckOk": true,
            "racyCheckOk": true
        });

        let resp = self
            .http
            .post("https://www.youtube.com/youtubei/v1/player?prettyPrint=false")
            .header(USER_AGENT, IOS_UA)
            .json(&body)
            .send()
            .await
            .map_err(|e| anyhow!("IOS player request failed: {}", e.without_url()))?;

        if !resp.status().is_success() {
            return Err(anyhow!("IOS player HTTP {}", resp.status()));
        }
        let json: Value = resp.json().await?;
        let status = json
            .pointer("/playabilityStatus/status")
            .and_then(|v| v.as_str())
            .unwrap_or("UNKNOWN");
        if status != "OK" {
            return Err(anyhow!("IOS playability: {status}"));
        }

        let formats = json
            .pointer("/streamingData/adaptiveFormats")
            .and_then(|v| v.as_array())
            .ok_or_else(|| anyhow!("No adaptiveFormats in IOS response"))?;

        let preferred_itags: &[u64] = match quality {
            AudioQuality::Low => &[139, 140],
            AudioQuality::Normal => &[140],
            AudioQuality::High => &[141, 140],
        };

        let (matched_itag, fmt) = preferred_itags
            .iter()
            .find_map(|&itag| {
                formats
                    .iter()
                    .find(|f| {
                        f.get("itag").and_then(|v| v.as_u64()) == Some(itag)
                            && f.get("url").is_some()
                    })
                    .map(|f| (itag, f))
            })
            .ok_or_else(|| anyhow!("No direct AAC MP4 format in IOS response"))?;

        let url = fmt
            .get("url")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("Missing URL"))?;

        let total_len = fmt
            .get("contentLength")
            .and_then(|v| {
                v.as_str()
                    .and_then(|s| s.parse::<u64>().ok())
                    .or_else(|| v.as_u64())
            })
            .or_else(|| {
                url.split(&['?', '&'][..])
                    .find_map(|kv| kv.strip_prefix("clen="))
                    .and_then(|v| v.parse::<u64>().ok())
            })
            .ok_or_else(|| anyhow!("Missing contentLength"))?;

        let head_end = (1024 * 1024u64 - 1).min(total_len.saturating_sub(1));
        let sep = if url.contains('?') { '&' } else { '?' };
        let head_url = format!("{url}{sep}range=0-{head_end}");

        let head_resp = self
            .http
            .get(&head_url)
            .header(USER_AGENT, IOS_UA)
            .send()
            .await
            .map_err(|e| anyhow!("IOS head range request failed: {}", e.without_url()))?;
        if !head_resp.status().is_success() {
            return Err(anyhow!("IOS head range HTTP {}", head_resp.status()));
        }
        let head_bytes = head_resp.bytes().await?.to_vec();
        if head_bytes.len() < 16_384 {
            return Err(anyhow!("IOS head too small ({} bytes)", head_bytes.len()));
        }

        let bitrate = fmt
            .get("averageBitrate")
            .or_else(|| fmt.get("bitrate"))
            .and_then(|v| v.as_u64())
            .unwrap_or(match matched_itag {
                141 => 256_000,
                139 => 48_000,
                _ => 128_000,
            });
        let sample_rate = fmt
            .get("audioSampleRate")
            .and_then(|v| {
                v.as_str()
                    .and_then(|s| s.parse().ok())
                    .or_else(|| v.as_u64())
            })
            .unwrap_or(44100) as u32;
        let duration_secs = fmt
            .get("approxDurationMs")
            .and_then(|v| v.as_str().and_then(|s| s.parse::<f64>().ok()))
            .map(|ms| ms / 1000.0);
        let loudness_db = extract_loudness_db(fmt, &json);

        let stream_info = StreamInfo {
            video_id: video_id.to_string(),
            url: String::new(),
            mime_type: "audio/mp4".to_string(),
            bitrate,
            sample_rate,
            loudness_db,
            duration_secs,
            codec: "AAC".to_string(),
            resolver: "instant".to_string(),
            expires_at: Utc::now().timestamp() + 86400,
            user_agent: None,
        };

        Ok((head_bytes, total_len, matched_itag, stream_info))
    }

    /// Fast direct InnerTube `player` resolution attempting client profiles that return direct audio/mp4 URLs.
    /// Intentionally sent without web session cookies to avoid mixing web cookies with mobile client identities.
    pub async fn resolve_direct_audio_stream(
        &self,
        video_id: &str,
        quality: &AudioQuality,
    ) -> Result<StreamInfo> {
        let profiles: &[(&str, &str, Value)] = &[
            (
                "ANDROID_VR",
                "com.google.android.apps.youtube.vr.oculus/1.65.10 (Linux; U; Android 12L; eureka-user Build/SQ3A.220605.009.A1) gzip",
                json!({
                    "clientName": "ANDROID_VR",
                    "clientVersion": "1.65.10",
                    "deviceMake": "Oculus",
                    "deviceModel": "Quest 3",
                    "osName": "Android",
                    "osVersion": "12L",
                    "androidSdkVersion": 32,
                    "hl": "en",
                    "gl": "US"
                }),
            ),
            (
                "IOS",
                "com.google.ios.youtube/20.10.4 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X)",
                json!({
                    "clientName": "IOS",
                    "clientVersion": "20.10.4",
                    "deviceMake": "Apple",
                    "deviceModel": "iPhone16,2",
                    "osName": "iPhone",
                    "osVersion": "18.3.2.22D82",
                    "hl": "en",
                    "gl": "US"
                }),
            ),
        ];

        let mut last_err = anyhow!("No playable audio stream returned by InnerTube");

        for (client_name, ua, client_ctx) in profiles {
            let mut headers = HeaderMap::new();
            headers.insert(USER_AGENT, HeaderValue::from_str(ua)?);

            let body = json!({
                "videoId": video_id,
                "context": {
                    "client": client_ctx
                },
                "contentCheckOk": true,
                "racyCheckOk": true
            });

            let resp = match self
                .http
                .post("https://www.youtube.com/youtubei/v1/player?prettyPrint=false")
                .headers(headers)
                .json(&body)
                .send()
                .await
            {
                Ok(r) => r,
                Err(e) => {
                    last_err = anyhow!("InnerTube player ({client_name}): {}", e.without_url());
                    continue;
                }
            };
            if !resp.status().is_success() {
                last_err = anyhow!("InnerTube player ({client_name}) HTTP {}", resp.status());
                continue;
            }
            let json: Value = match resp.json().await {
                Ok(v) => v,
                Err(e) => {
                    last_err = e.into();
                    continue;
                }
            };

            let status = json
                .pointer("/playabilityStatus/status")
                .and_then(|v| v.as_str())
                .unwrap_or("UNKNOWN");
            if status != "OK" {
                let reason = json
                    .pointer("/playabilityStatus/reason")
                    .and_then(|v| v.as_str())
                    .unwrap_or("unplayable");
                last_err = anyhow!("{client_name}: {status} ({reason})");
                continue;
            }

            if let Some(mut stream) =
                select_best_audio_format(video_id, &json, quality, "innertube")
            {
                stream.user_agent = Some((*ua).to_string());
                return Ok(stream);
            }
            last_err = anyhow!("{client_name}: no direct audio/mp4 format available");
        }

        Err(last_err)
    }
}

fn extract_loudness_db(fmt: &Value, player_json: &Value) -> Option<f32> {
    fmt.get("loudnessDb")
        .and_then(|v| v.as_f64())
        .or_else(|| {
            fmt.get("trackAbsoluteLoudnessLkfs")
                .and_then(|v| v.as_f64())
                .map(|lkfs| lkfs + 14.0)
        })
        .or_else(|| {
            player_json
                .pointer("/playerConfig/audioConfig/loudnessDb")
                .and_then(|v| v.as_f64())
        })
        .or_else(|| {
            player_json
                .pointer("/playerConfig/audioConfig/perceptualLoudnessDb")
                .and_then(|v| v.as_f64())
        })
        .map(|f| f as f32)
}

fn select_best_audio_format(
    video_id: &str,
    player_json: &Value,
    quality: &AudioQuality,
    resolver: &str,
) -> Option<StreamInfo> {
    let formats = player_json
        .pointer("/streamingData/adaptiveFormats")
        .and_then(|v| v.as_array())?;

    let expires_in = player_json
        .pointer("/streamingData/expiresInSeconds")
        .and_then(|v| {
            v.as_str()
                .and_then(|s| s.parse::<i64>().ok())
                .or_else(|| v.as_i64())
        })
        .unwrap_or(18000);

    // Filter to direct-URL audio/mp4 (AAC-LC / itag 141, 140, 139) which symphonia decodes natively in pure Rust
    let mut candidates: Vec<(u64, StreamInfo)> = Vec::new();
    for fmt in formats {
        let Some(url) = fmt.get("url").and_then(|v| v.as_str()) else {
            continue;
        };
        let mime = fmt
            .get("mimeType")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        if !mime.starts_with("audio/mp4") {
            continue;
        }
        let bitrate = fmt
            .get("averageBitrate")
            .or_else(|| fmt.get("bitrate"))
            .and_then(|v| v.as_u64())
            .unwrap_or(128_000);
        let sample_rate = fmt
            .get("audioSampleRate")
            .and_then(|v| {
                v.as_str()
                    .and_then(|s| s.parse().ok())
                    .or_else(|| v.as_u64())
            })
            .unwrap_or(44100) as u32;
        let duration_secs = fmt
            .get("approxDurationMs")
            .and_then(|v| v.as_str().and_then(|s| s.parse::<f64>().ok()))
            .map(|ms| ms / 1000.0);
        let loudness_db = extract_loudness_db(fmt, player_json);

        candidates.push((
            bitrate,
            StreamInfo {
                video_id: video_id.to_string(),
                url: url.to_string(),
                mime_type: mime.to_string(),
                bitrate,
                sample_rate,
                loudness_db,
                duration_secs,
                codec: "AAC".to_string(),
                resolver: resolver.to_string(),
                expires_at: Utc::now().timestamp() + expires_in,
                user_agent: None,
            },
        ));
    }

    if candidates.is_empty() {
        return None;
    }

    candidates.sort_by_key(|(br, _)| *br);
    match quality {
        AudioQuality::Low => candidates.first().map(|(_, s)| s.clone()),
        AudioQuality::Normal => candidates
            .iter()
            .find(|(br, _)| *br >= 110_000 && *br <= 160_000)
            .or_else(|| candidates.last())
            .map(|(_, s)| s.clone()),
        AudioQuality::High => candidates.last().map(|(_, s)| s.clone()),
    }
}

fn search_filter_params(filter: &str) -> Option<&'static str> {
    match filter {
        "songs" => Some("EgWKAQIIAWoKEAkQBRAKEAMQBA%3D%3D"),
        "videos" => Some("EgWKAQIQAWoKEAkQChAFEAMQBA%3D%3D"),
        "albums" => Some("EgWKAQIYAWoKEAkQChAFEAMQBA%3D%3D"),
        "artists" => Some("EgWKAQIgAWoKEAkQChAFEAMQBA%3D%3D"),
        "playlists" => Some("EgeKAQQoAEABagoQAxAEEAoQCRAF"),
        _ => None,
    }
}

pub fn normalize_playlist_browse_id(id: &str) -> String {
    if id.starts_with("VL") || id.starts_with("MPREb_") || id.starts_with("FEmusic_") {
        id.to_string()
    } else {
        format!("VL{id}")
    }
}

fn parse_home_feed(resp: &Value) -> HomeFeed {
    let mut moods = Vec::new();
    let mut chips = Vec::new();
    collect_by_key(resp, "chipCloudChipRenderer", &mut chips);
    for chip in chips {
        if let Some(title) = chip.get("text").and_then(extract_text) {
            let browse_id = chip
                .pointer("/navigationEndpoint/browseEndpoint/browseId")
                .and_then(|v| v.as_str())
                .unwrap_or("FEmusic_home")
                .to_string();
            let params = chip
                .pointer("/navigationEndpoint/browseEndpoint/params")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            moods.push(MoodPill {
                title,
                browse_id,
                params,
                color: None,
            });
        }
    }

    let mut shelves = Vec::new();
    let mut carousels = Vec::new();
    collect_by_key(resp, "musicCarouselShelfRenderer", &mut carousels);
    for carousel in carousels {
        if let Some(shelf) = parse_carousel_shelf(carousel) {
            shelves.push(shelf);
        }
    }

    let mut grids = Vec::new();
    collect_by_key(resp, "gridRenderer", &mut grids);
    for grid in grids {
        let title = grid
            .pointer("/header/gridHeaderRenderer/title")
            .and_then(extract_text)
            .unwrap_or_else(|| "Browse".to_string());
        let mut items = Vec::new();
        if let Some(arr) = grid.get("items").and_then(|v| v.as_array()) {
            for entry in arr {
                if let Some(r) = entry.get("musicTwoRowItemRenderer") {
                    if let Some(si) = parse_two_row_item(r) {
                        items.push(si);
                    }
                } else if let Some(btn) = entry.get("musicNavigationButtonRenderer") {
                    if let Some(label) = btn.get("buttonText").and_then(extract_text) {
                        let bid = btn
                            .pointer("/clickCommand/browseEndpoint/browseId")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string());
                        let params = btn
                            .pointer("/clickCommand/browseEndpoint/params")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string());
                        if let Some(b) = bid {
                            moods.push(MoodPill {
                                title: label,
                                browse_id: b,
                                params,
                                color: btn
                                    .pointer("/solid/leftStripeColor")
                                    .and_then(|v| v.as_u64())
                                    .map(|c| format!("#{:06x}", c & 0x00FF_FFFF)),
                            });
                        }
                    }
                }
            }
        }
        if !items.is_empty() {
            shelves.push(HomeShelf {
                title,
                subtitle: None,
                browse_id: None,
                layout: "carousel".to_string(),
                items,
            });
        }
    }

    let continuation = find_section_continuation_token(resp);
    HomeFeed {
        moods,
        shelves,
        continuation,
    }
}

fn parse_carousel_shelf(carousel: &Value) -> Option<HomeShelf> {
    let header = carousel.pointer("/header/musicCarouselShelfBasicHeaderRenderer");
    let title = header
        .and_then(|h| h.get("title"))
        .and_then(extract_text)
        .unwrap_or_default();
    if title.is_empty() {
        return None;
    }
    let subtitle = header.and_then(|h| h.get("strapline")).and_then(extract_text);
    let browse_id = header
        .and_then(|h| h.pointer("/moreContentButton/buttonRenderer/navigationEndpoint/browseEndpoint/browseId"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    let mut items = Vec::new();
    let mut is_quick_picks = false;
    if let Some(contents) = carousel.get("contents").and_then(|v| v.as_array()) {
        for entry in contents {
            if let Some(r) = entry.get("musicTwoRowItemRenderer") {
                if let Some(si) = parse_two_row_item(r) {
                    items.push(si);
                }
            } else if let Some(r) = entry.get("musicResponsiveListItemRenderer") {
                is_quick_picks = true;
                if let Some(si) = parse_responsive_shelf_item(r) {
                    items.push(si);
                }
            }
        }
    }

    if items.is_empty() {
        return None;
    }

    Some(HomeShelf {
        title,
        subtitle,
        browse_id,
        layout: if is_quick_picks {
            "quick_picks".to_string()
        } else {
            "carousel".to_string()
        },
        items,
    })
}

fn parse_two_row_item(item: &Value) -> Option<ShelfItem> {
    let title = item.get("title").and_then(extract_text)?;
    let subtitle = item.get("subtitle").and_then(extract_text).unwrap_or_default();
    let thumbnail_url = item
        .pointer("/thumbnailRenderer/musicThumbnailRenderer/thumbnail")
        .and_then(extract_best_thumbnail);

    let video_id = item
        .pointer("/navigationEndpoint/watchEndpoint/videoId")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let watch_playlist_id = item
        .pointer("/navigationEndpoint/watchEndpoint/playlistId")
        .or_else(|| item.pointer("/navigationEndpoint/watchPlaylistEndpoint/playlistId"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let browse_id = item
        .pointer("/navigationEndpoint/browseEndpoint/browseId")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let page_type = item
        .pointer("/navigationEndpoint/browseEndpoint/browseEndpointContextSupportedConfigs/browseEndpointContextMusicConfig/pageType")
        .and_then(|v| v.as_str())
        .unwrap_or_default();

    let kind = if video_id.is_some() {
        "track"
    } else if page_type.contains("ARTIST") {
        "artist"
    } else if page_type.contains("ALBUM") || browse_id.as_deref().unwrap_or("").starts_with("MPREb_") {
        "album"
    } else {
        "playlist"
    };

    let track = video_id.as_ref().map(|vid| Track {
        video_id: vid.clone(),
        title: title.clone(),
        artists: parse_artists_from_runs(item.get("subtitle")),
        album: None,
        duration_secs: None,
        duration_text: None,
        thumbnail_url: thumbnail_url.clone(),
        is_explicit: false,
        like_status: LikeStatus::Indifferent,
        set_video_id: None,
        playlist_id: watch_playlist_id.clone(),
    });

    let id = video_id
        .clone()
        .or_else(|| browse_id.clone())
        .or_else(|| watch_playlist_id.clone())
        .unwrap_or_else(|| title.clone());

    Some(ShelfItem {
        id,
        kind: kind.to_string(),
        title,
        subtitle,
        thumbnail_url,
        video_id,
        browse_id,
        playlist_id: watch_playlist_id,
        track,
    })
}

fn extract_two_row_items(resp: &Value) -> Vec<ShelfItem> {
    let mut nodes = Vec::new();
    collect_by_key(resp, "musicTwoRowItemRenderer", &mut nodes);
    nodes.into_iter().filter_map(parse_two_row_item).collect()
}

fn parse_responsive_shelf_item(item: &Value) -> Option<ShelfItem> {
    if let Some(track) = parse_responsive_track(item, None) {
        return Some(ShelfItem {
            id: track.video_id.clone(),
            kind: "track".to_string(),
            title: track.title.clone(),
            subtitle: track.artist_display(),
            thumbnail_url: track.thumbnail_url.clone(),
            video_id: Some(track.video_id.clone()),
            browse_id: None,
            playlist_id: track.playlist_id.clone(),
            track: Some(track),
        });
    }

    let cols = item.get("flexColumns").and_then(|v| v.as_array())?;
    let title = cols
        .first()
        .and_then(|c| c.pointer("/musicResponsiveListItemFlexColumnRenderer/text"))
        .and_then(extract_text)?;
    let subtitle = cols
        .get(1)
        .and_then(|c| c.pointer("/musicResponsiveListItemFlexColumnRenderer/text"))
        .and_then(extract_text)
        .unwrap_or_default();
    let thumbnail_url = item
        .pointer("/thumbnail/musicThumbnailRenderer/thumbnail")
        .and_then(extract_best_thumbnail);

    let browse_id = item
        .pointer("/navigationEndpoint/browseEndpoint/browseId")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())?;
    let page_type = item
        .pointer("/navigationEndpoint/browseEndpoint/browseEndpointContextSupportedConfigs/browseEndpointContextMusicConfig/pageType")
        .and_then(|v| v.as_str())
        .unwrap_or_default();

    let kind = if page_type.contains("ARTIST") {
        "artist"
    } else if page_type.contains("ALBUM") || browse_id.starts_with("MPREb_") {
        "album"
    } else {
        "playlist"
    };

    Some(ShelfItem {
        id: browse_id.clone(),
        kind: kind.to_string(),
        title,
        subtitle,
        thumbnail_url,
        video_id: None,
        browse_id: Some(browse_id),
        playlist_id: None,
        track: None,
    })
}

fn parse_responsive_track(item: &Value, playlist_id: Option<&str>) -> Option<Track> {
    let video_id = item
        .pointer("/playlistItemData/videoId")
        .or_else(|| item.pointer("/navigationEndpoint/watchEndpoint/videoId"))
        .or_else(|| {
            item.pointer("/overlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchEndpoint/videoId")
        })
        .or_else(|| {
            item.pointer("/flexColumns/0/musicResponsiveListItemFlexColumnRenderer/text/runs/0/navigationEndpoint/watchEndpoint/videoId")
        })
        .and_then(|v| v.as_str())?
        .to_string();

    let cols = item.get("flexColumns").and_then(|v| v.as_array())?;
    let title = cols
        .first()
        .and_then(|c| c.pointer("/musicResponsiveListItemFlexColumnRenderer/text"))
        .and_then(extract_text)
        .unwrap_or_else(|| "Untitled".to_string());

    let mut artists = Vec::new();
    let mut album = None;
    let mut duration_text = None;

    for col in cols.iter().skip(1) {
        if let Some(runs) = col
            .pointer("/musicResponsiveListItemFlexColumnRenderer/text/runs")
            .and_then(|v| v.as_array())
        {
            for run in runs {
                let text = run
                    .get("text")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .trim();
                if text.is_empty() || text == "•" || text == "," || text == "&" {
                    continue;
                }
                if let Some(bid) = run
                    .pointer("/navigationEndpoint/browseEndpoint/browseId")
                    .and_then(|v| v.as_str())
                {
                    let pt = run
                        .pointer("/navigationEndpoint/browseEndpoint/browseEndpointContextSupportedConfigs/browseEndpointContextMusicConfig/pageType")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default();
                    if pt.contains("ALBUM") || bid.starts_with("MPREb_") {
                        album = Some(AlbumRef {
                            name: text.to_string(),
                            browse_id: Some(bid.to_string()),
                        });
                    } else if pt.contains("ARTIST") || bid.starts_with("UC") {
                        artists.push(ArtistRef {
                            name: text.to_string(),
                            browse_id: Some(bid.to_string()),
                        });
                    }
                } else if parse_duration_secs(text).is_some() {
                    duration_text = Some(text.to_string());
                }
            }
        }
    }

    if artists.is_empty() {
        if let Some(second_col) = cols
            .get(1)
            .and_then(|c| c.pointer("/musicResponsiveListItemFlexColumnRenderer/text"))
        {
            artists = parse_artists_from_runs(Some(second_col));
        }
    }

    if duration_text.is_none() {
        if let Some(fixed) = item.get("fixedColumns").and_then(|v| v.as_array()) {
            for fc in fixed {
                if let Some(t) = fc
                    .pointer("/musicResponsiveListItemFixedColumnRenderer/text")
                    .and_then(extract_text)
                {
                    if parse_duration_secs(&t).is_some() {
                        duration_text = Some(t);
                        break;
                    }
                }
            }
        }
    }

    let duration_secs = duration_text.as_deref().and_then(parse_duration_secs);
    let thumbnail_url = item
        .pointer("/thumbnail/musicThumbnailRenderer/thumbnail")
        .and_then(extract_best_thumbnail);

    let is_explicit = item
        .get("badges")
        .map(|b| b.to_string().contains("MUSIC_EXPLICIT_BADGE"))
        .unwrap_or(false);

    let set_video_id = item
        .pointer("/playlistItemData/playlistSetVideoId")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    let like_status = find_key(item, "likeButtonRenderer")
        .and_then(|lb| lb.get("likeStatus"))
        .and_then(|v| v.as_str())
        .map(parse_like_status)
        .unwrap_or(LikeStatus::Indifferent);

    Some(Track {
        video_id,
        title,
        artists,
        album,
        duration_secs,
        duration_text,
        thumbnail_url,
        is_explicit,
        like_status,
        set_video_id,
        playlist_id: playlist_id.map(|s| s.to_string()),
    })
}

fn extract_panel_tracks(resp: &Value) -> Vec<Track> {
    let mut tracks = Vec::new();
    let mut seen = std::collections::HashSet::new();

    if let Some(contents) = find_key(resp, "playlistPanelRenderer")
        .and_then(|p| p.get("contents"))
        .and_then(|c| c.as_array())
    {
        for entry in contents {
            // Songs with a music-video counterpart come wrapped in `playlistPanelVideoWrapperRenderer`
            // with `primaryRenderer` (audio song) and `counterpart` (music video). Only keep primary.
            let renderer = entry.get("playlistPanelVideoRenderer").or_else(|| {
                entry.pointer(
                    "/playlistPanelVideoWrapperRenderer/primaryRenderer/playlistPanelVideoRenderer",
                )
            });
            if let Some(item) = renderer {
                if let Some(t) = parse_panel_track(item) {
                    if seen.insert(t.video_id.clone()) {
                        tracks.push(t);
                    }
                }
            }
        }
        return tracks;
    }

    let mut panel_items = Vec::new();
    collect_panel_video_renderers(resp, &mut panel_items);
    for item in panel_items {
        if let Some(t) = parse_panel_track(item) {
            if seen.insert(t.video_id.clone()) {
                tracks.push(t);
            }
        }
    }
    tracks
}

fn collect_panel_video_renderers<'a>(val: &'a Value, out: &mut Vec<&'a Value>) {
    match val {
        Value::Object(map) => {
            if let Some(found) = map.get("playlistPanelVideoRenderer") {
                out.push(found);
                return;
            }
            for (k, v) in map {
                if k == "counterpart" || k == "counterpartRenderer" {
                    continue;
                }
                collect_panel_video_renderers(v, out);
            }
        }
        Value::Array(arr) => {
            for v in arr {
                collect_panel_video_renderers(v, out);
            }
        }
        _ => {}
    }
}

fn parse_panel_track(item: &Value) -> Option<Track> {
    let video_id = item.get("videoId").and_then(|v| v.as_str())?.to_string();
    let title = item
        .get("title")
        .and_then(extract_text)
        .unwrap_or_else(|| "Untitled".to_string());
    let artists = parse_artists_from_runs(item.get("longBylineText").or_else(|| item.get("shortBylineText")));
    let duration_text = item.get("lengthText").and_then(extract_text);
    let duration_secs = duration_text.as_deref().and_then(parse_duration_secs);
    let thumbnail_url = item.get("thumbnail").and_then(extract_best_thumbnail);

    let mut album = None;
    if let Some(runs) = item.pointer("/longBylineText/runs").and_then(|v| v.as_array()) {
        for run in runs {
            if let Some(bid) = run
                .pointer("/navigationEndpoint/browseEndpoint/browseId")
                .and_then(|v| v.as_str())
            {
                if bid.starts_with("MPREb_") {
                    if let Some(name) = run.get("text").and_then(|v| v.as_str()) {
                        album = Some(AlbumRef {
                            name: name.to_string(),
                            browse_id: Some(bid.to_string()),
                        });
                    }
                }
            }
        }
    }

    Some(Track {
        video_id,
        title,
        artists,
        album,
        duration_secs,
        duration_text,
        thumbnail_url,
        is_explicit: item
            .get("badges")
            .map(|b| b.to_string().contains("MUSIC_EXPLICIT_BADGE"))
            .unwrap_or(false),
        like_status: LikeStatus::Indifferent,
        set_video_id: item
            .get("playlistSetVideoId")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()),
        playlist_id: None,
    })
}

fn parse_playlist_detail(resp: &Value, browse_id: &str) -> PlaylistDetail {
    let header = find_key(resp, "musicResponsiveHeaderRenderer")
        .or_else(|| find_key(resp, "musicDetailHeaderRenderer"))
        .or_else(|| find_key(resp, "musicEditablePlaylistDetailHeaderRenderer"));

    let actual_header = header
        .and_then(|h| h.pointer("/header/musicResponsiveHeaderRenderer"))
        .or_else(|| header.and_then(|h| h.pointer("/header/musicDetailHeaderRenderer")))
        .or(header);

    let is_editable = find_key(resp, "musicEditablePlaylistDetailHeaderRenderer").is_some();
    let title = actual_header
        .and_then(|h| h.get("title"))
        .and_then(extract_text)
        .unwrap_or_else(|| "Playlist".to_string());
    let description = actual_header
        .and_then(|h| {
            h.pointer("/description/musicDescriptionShelfRenderer/description")
                .or_else(|| h.get("description"))
        })
        .and_then(extract_text);
    let subtitle = actual_header
        .and_then(|h| h.get("subtitle"))
        .and_then(extract_text)
        .unwrap_or_default();
    let second_subtitle = actual_header
        .and_then(|h| h.get("secondSubtitle"))
        .and_then(extract_text)
        .unwrap_or_default();
    let strapline = actual_header
        .and_then(|h| h.get("straplineTextOne"))
        .and_then(extract_text);
    let thumbnail_url = actual_header
        .and_then(|h| h.get("thumbnail"))
        .and_then(extract_best_thumbnail);

    let id = browse_id.strip_prefix("VL").unwrap_or(browse_id).to_string();
    let is_album = browse_id.starts_with("MPREb_")
        || subtitle.contains("Album")
        || subtitle.contains("EP")
        || subtitle.contains("Single");

    let parts: Vec<&str> = second_subtitle.split('•').map(|s| s.trim()).collect();
    let track_count_text = parts.first().filter(|s| !s.is_empty()).map(|s| s.to_string());
    let duration_text = parts.get(1).filter(|s| !s.is_empty()).map(|s| s.to_string());

    let mut tracks = Vec::new();
    // Scope track extraction strictly to the playlist/album shelf so inline "Suggestions"
    // or related carousels on the same page are never mixed into the playlist's tracks.
    let shelf = find_key(resp, "musicPlaylistShelfRenderer")
        .or_else(|| find_key(resp, "musicShelfRenderer"));
    if let Some(contents) = shelf
        .and_then(|s| s.get("contents"))
        .and_then(|c| c.as_array())
    {
        for entry in contents {
            if let Some(item) = entry.get("musicResponsiveListItemRenderer") {
                if let Some(t) = parse_responsive_track(item, Some(&id)) {
                    tracks.push(t);
                }
            }
        }
    } else if let Some(s) = shelf {
        let mut list_items = Vec::new();
        collect_by_key(s, "musicResponsiveListItemRenderer", &mut list_items);
        for item in list_items {
            if let Some(t) = parse_responsive_track(item, Some(&id)) {
                tracks.push(t);
            }
        }
    }

    PlaylistDetail {
        id,
        browse_id: browse_id.to_string(),
        title,
        description,
        author: strapline.or_else(|| {
            subtitle
                .split('•')
                .nth(1)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        }),
        year: subtitle
            .split('•')
            .next_back()
            .map(|s| s.trim().to_string())
            .filter(|s| s.len() == 4 && s.chars().all(|c| c.is_ascii_digit())),
        track_count_text,
        duration_text,
        thumbnail_url,
        is_album,
        is_editable,
        tracks,
        continuation: find_playlist_continuation_token(resp),
    }
}

fn parse_card_shelf_top_result(card: &Value) -> Option<ShelfItem> {
    let title = card.get("title").and_then(extract_text)?;
    let subtitle = card
        .get("subtitle")
        .and_then(extract_text)
        .unwrap_or_default();
    let thumbnail_url = card
        .pointer("/thumbnail/musicThumbnailRenderer/thumbnail")
        .and_then(extract_best_thumbnail);
    let video_id = card
        .pointer("/onTap/watchEndpoint/videoId")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let browse_id = card
        .pointer("/onTap/browseEndpoint/browseId")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let page_type = card
        .pointer("/onTap/browseEndpoint/browseEndpointContextSupportedConfigs/browseEndpointContextMusicConfig/pageType")
        .and_then(|v| v.as_str())
        .unwrap_or_default();

    let kind = if video_id.is_some() {
        "track"
    } else if page_type.contains("ARTIST") {
        "artist"
    } else if page_type.contains("ALBUM") {
        "album"
    } else {
        "playlist"
    };

    let track = video_id.as_ref().map(|vid| Track {
        video_id: vid.clone(),
        title: title.clone(),
        artists: parse_artists_from_runs(card.get("subtitle")),
        album: None,
        duration_secs: None,
        duration_text: None,
        thumbnail_url: thumbnail_url.clone(),
        is_explicit: false,
        like_status: LikeStatus::Indifferent,
        set_video_id: None,
        playlist_id: None,
    });

    let id = video_id
        .clone()
        .or_else(|| browse_id.clone())
        .unwrap_or_else(|| title.clone());

    Some(ShelfItem {
        id,
        kind: kind.to_string(),
        title,
        subtitle,
        thumbnail_url,
        video_id,
        browse_id,
        playlist_id: None,
        track,
    })
}

fn parse_artists_from_runs(val: Option<&Value>) -> Vec<ArtistRef> {
    let Some(val) = val else {
        return Vec::new();
    };
    let Some(runs) = val.get("runs").and_then(|v| v.as_array()) else {
        return Vec::new();
    };

    // First pass: prefer runs explicitly linked to artist channels
    let mut linked = Vec::new();
    for run in runs {
        let text = run
            .get("text")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .trim();
        if text.is_empty() {
            continue;
        }
        if let Some(bid) = run
            .pointer("/navigationEndpoint/browseEndpoint/browseId")
            .and_then(|v| v.as_str())
        {
            let page_type = run
                .pointer("/navigationEndpoint/browseEndpoint/browseEndpointContextSupportedConfigs/browseEndpointContextMusicConfig/pageType")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            if page_type.contains("ARTIST") || bid.starts_with("UC") || bid.starts_with("MPLA") {
                linked.push(ArtistRef {
                    name: text.to_string(),
                    browse_id: Some(bid.to_string()),
                });
                if linked.len() >= 3 {
                    break;
                }
            }
        }
    }
    if !linked.is_empty() {
        return linked;
    }

    // Fallback pass: take runs before the first metadata separator (•) after an artist is found
    let mut out = Vec::new();
    for run in runs {
        let text = run
            .get("text")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .trim();
        if text == "•" {
            if !out.is_empty() {
                break;
            }
            continue;
        }
        let lower = text.to_lowercase();
        let is_year = text.len() == 4
            && text.bytes().all(|b| b.is_ascii_digit())
            && text
                .parse::<u32>()
                .is_ok_and(|y| (1900..=2100).contains(&y));
        if text.is_empty()
            || text == ","
            || text == "&"
            || lower == "song"
            || lower == "video"
            || lower == "album"
            || lower == "ep"
            || lower == "single"
            || lower.contains("views")
            || lower.contains("plays")
            || lower.contains("likes")
            || lower.contains("subscriber")
            || is_year
            || parse_duration_secs(text).is_some()
        {
            continue;
        }
        let bid = run
            .pointer("/navigationEndpoint/browseEndpoint/browseId")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        if let Some(ref b) = bid {
            if b.starts_with("MPREb_") {
                continue;
            }
        }
        out.push(ArtistRef {
            name: text.to_string(),
            browse_id: bid,
        });
        if out.len() >= 3 {
            break;
        }
    }
    out
}

fn parse_like_status(s: &str) -> LikeStatus {
    match s {
        "LIKE" => LikeStatus::Liked,
        "DISLIKE" => LikeStatus::Disliked,
        _ => LikeStatus::Indifferent,
    }
}

pub fn parse_duration_secs(text: &str) -> Option<u64> {
    let parts: Vec<&str> = text.trim().split(':').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return None;
    }
    let nums: Vec<u64> = parts
        .iter()
        .map(|p| p.parse::<u64>().ok())
        .collect::<Option<Vec<_>>>()?;
    match nums.len() {
        2 => Some(nums[0] * 60 + nums[1]),
        3 => Some(nums[0] * 3600 + nums[1] * 60 + nums[2]),
        _ => None,
    }
}

fn extract_text(val: &Value) -> Option<String> {
    if let Some(s) = val.get("simpleText").and_then(|v| v.as_str()) {
        return Some(s.to_string());
    }
    if let Some(runs) = val.get("runs").and_then(|v| v.as_array()) {
        let joined: String = runs
            .iter()
            .filter_map(|r| r.get("text").and_then(|t| t.as_str()))
            .collect();
        if !joined.is_empty() {
            return Some(joined);
        }
    }
    None
}

fn extract_best_thumbnail(val: &Value) -> Option<String> {
    let thumbs = val
        .get("thumbnails")
        .or_else(|| val.pointer("/musicThumbnailRenderer/thumbnail/thumbnails"))
        .or_else(|| val.pointer("/croppedSquareThumbnailRenderer/thumbnail/thumbnails"))
        .and_then(|v| v.as_array())?;
    thumbs
        .iter()
        .max_by_key(|t| t.get("width").and_then(|w| w.as_u64()).unwrap_or(0))
        .and_then(|t| t.get("url"))
        .and_then(|u| u.as_str())
        .map(|s| {
            // Upgrade googleusercontent thumbnails to crisp 544x544 square if small
            if s.contains("lh3.googleusercontent.com") && s.contains("=w") {
                if let Some(idx) = s.find("=w") {
                    return format!("{}=w544-h544-l90-rj", &s[..idx]);
                }
            }
            s.to_string()
        })
}

fn find_section_continuation_token(val: &Value) -> Option<String> {
    if let Some(token) = find_key(val, "continuationItemRenderer")
        .and_then(|c| c.pointer("/continuationEndpoint/continuationCommand/token"))
        .and_then(|v| v.as_str())
    {
        return Some(token.to_string());
    }
    find_key(val, "nextContinuationData")
        .and_then(|d| d.get("continuation"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

fn extract_continuation_token_from_node(node: &Value) -> Option<String> {
    if let Some(token) = node
        .get("continuationItemRenderer")
        .and_then(|c| c.pointer("/continuationEndpoint/continuationCommand/token"))
        .and_then(|v| v.as_str())
    {
        return Some(token.to_string());
    }
    node.get("nextContinuationData")
        .and_then(|d| d.get("continuation"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

/// Extracts a continuation token ONLY from the playlist shelf itself (`musicPlaylistShelfRenderer`
/// or `musicPlaylistShelfContinuation` or `appendContinuationItemsAction`).
/// Never falls back to the outer `sectionListRenderer`, whose continuation loads YouTube Music's
/// "Suggestions / Recommended songs" shelf instead of more tracks from the playlist.
fn find_playlist_continuation_token(val: &Value) -> Option<String> {
    // 1. Initial playlist browse response: look strictly inside `musicPlaylistShelfRenderer`
    if let Some(shelf) = find_key(val, "musicPlaylistShelfRenderer") {
        if let Some(contents) = shelf.get("contents").and_then(|c| c.as_array()) {
            for item in contents {
                if let Some(tok) = extract_continuation_token_from_node(item) {
                    return Some(tok);
                }
            }
        }
        if let Some(conts) = shelf.get("continuations").and_then(|c| c.as_array()) {
            for c in conts {
                if let Some(tok) = extract_continuation_token_from_node(c) {
                    return Some(tok);
                }
            }
        }
        return None;
    }

    // 2. Modern continuation response (`onResponseReceivedActions[].appendContinuationItemsAction`)
    if let Some(actions) = val.get("onResponseReceivedActions").and_then(|a| a.as_array()) {
        for action in actions {
            if let Some(items) = action
                .pointer("/appendContinuationItemsAction/continuationItems")
                .and_then(|c| c.as_array())
            {
                for item in items {
                    if let Some(tok) = extract_continuation_token_from_node(item) {
                        return Some(tok);
                    }
                }
            }
        }
    }

    // 3. Classic continuation response (`continuationContents.musicPlaylistShelfContinuation`)
    if let Some(cont) = val.pointer("/continuationContents/musicPlaylistShelfContinuation") {
        if let Some(contents) = cont.get("contents").and_then(|c| c.as_array()) {
            for item in contents {
                if let Some(tok) = extract_continuation_token_from_node(item) {
                    return Some(tok);
                }
            }
        }
        if let Some(conts) = cont.get("continuations").and_then(|c| c.as_array()) {
            for c in conts {
                if let Some(tok) = extract_continuation_token_from_node(c) {
                    return Some(tok);
                }
            }
        }
    }

    None
}

fn parse_playlist_continuation_response(
    resp: &Value,
    playlist_id: Option<&str>,
) -> (Vec<Track>, Option<String>) {
    let mut tracks = Vec::new();

    // 1. Modern playlist continuation (`appendContinuationItemsAction.continuationItems`)
    if let Some(actions) = resp.get("onResponseReceivedActions").and_then(|a| a.as_array()) {
        for action in actions {
            if let Some(items) = action
                .pointer("/appendContinuationItemsAction/continuationItems")
                .and_then(|c| c.as_array())
            {
                for entry in items {
                    if let Some(item) = entry.get("musicResponsiveListItemRenderer") {
                        if let Some(t) = parse_responsive_track(item, playlist_id) {
                            tracks.push(t);
                        }
                    }
                }
            }
        }
    }

    // 2. Classic playlist continuation (`continuationContents.musicPlaylistShelfContinuation.contents`)
    if tracks.is_empty() {
        if let Some(contents) = resp
            .pointer("/continuationContents/musicPlaylistShelfContinuation/contents")
            .and_then(|c| c.as_array())
        {
            for entry in contents {
                if let Some(item) = entry.get("musicResponsiveListItemRenderer") {
                    if let Some(t) = parse_responsive_track(item, playlist_id) {
                        tracks.push(t);
                    }
                }
            }
        }
    }

    let next = find_playlist_continuation_token(resp);
    (tracks, next)
}

fn find_key<'a>(val: &'a Value, key: &str) -> Option<&'a Value> {
    match val {
        Value::Object(map) => {
            if let Some(found) = map.get(key) {
                return Some(found);
            }
            for v in map.values() {
                if let Some(found) = find_key(v, key) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(arr) => {
            for v in arr {
                if let Some(found) = find_key(v, key) {
                    return Some(found);
                }
            }
            None
        }
        _ => None,
    }
}

fn collect_by_key<'a>(val: &'a Value, key: &str, out: &mut Vec<&'a Value>) {
    match val {
        Value::Object(map) => {
            if let Some(found) = map.get(key) {
                out.push(found);
            }
            for v in map.values() {
                collect_by_key(v, key, out);
            }
        }
        Value::Array(arr) => {
            for v in arr {
                collect_by_key(v, key, out);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_album_and_playlist_browse_ids() {
        assert_eq!(normalize_playlist_browse_id("PL123"), "VLPL123");
        assert_eq!(normalize_playlist_browse_id("OLAK5uy_abc"), "VLOLAK5uy_abc");
        assert_eq!(normalize_playlist_browse_id("VLLM"), "VLLM");
        assert_eq!(normalize_playlist_browse_id("MPREb_xyz"), "MPREb_xyz");
    }

    #[test]
    fn finds_modern_playlist_continuation_token() {
        let resp = json!({
            "contents": {
                "musicPlaylistShelfRenderer": {
                    "contents": [
                        {
                            "continuationItemRenderer": {
                                "continuationEndpoint": {
                                    "continuationCommand": {
                                        "token": "PLAYLIST_PAGE_2"
                                    }
                                }
                            }
                        }
                    ]
                }
            },
            "other": {
                "nextContinuationData": { "continuation": "UNRELATED_SHELF" }
            }
        });
        assert_eq!(
            find_playlist_continuation_token(&resp).as_deref(),
            Some("PLAYLIST_PAGE_2")
        );
    }

    #[test]
    fn ignores_section_list_suggestions_continuation_on_short_playlist() {
        let short_playlist_resp = json!({
            "contents": {
                "twoColumnBrowseResultsRenderer": {
                    "secondaryContents": {
                        "sectionListRenderer": {
                            "contents": [
                                {
                                    "musicPlaylistShelfRenderer": {
                                        "contents": [
                                            { "musicResponsiveListItemRenderer": {} }
                                        ]
                                    }
                                },
                                {
                                    "continuationItemRenderer": {
                                        "continuationEndpoint": {
                                            "continuationCommand": {
                                                "token": "SUGGESTIONS_SHELF_TOKEN"
                                            }
                                        }
                                    }
                                }
                            ],
                            "continuations": [
                                {
                                    "nextContinuationData": { "continuation": "SUGGESTIONS_LEGACY" }
                                }
                            ]
                        }
                    }
                }
            }
        });
        assert_eq!(find_playlist_continuation_token(&short_playlist_resp), None);
    }

    #[test]
    fn extracts_per_format_loudness_db() {
        let player = json!({
            "streamingData": {
                "adaptiveFormats": [
                    {
                        "url": "https://example.invalid/audio.m4a",
                        "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"",
                        "bitrate": 128000,
                        "loudnessDb": 2.35
                    }
                ]
            }
        });
        let info = select_best_audio_format("dQw4w9WgXcQ", &player, &AudioQuality::High, "test")
            .expect("should pick format");
        assert_eq!(info.loudness_db, Some(2.35));
    }

    #[test]
    fn filters_years_and_likes_out_of_artists() {
        let byline = json!({
            "runs": [
                { "text": "Pink Floyd" },
                { "text": " • " },
                { "text": "The Dark Side of the Moon" },
                { "text": " • " },
                { "text": "1973" }
            ]
        });
        let artists = parse_artists_from_runs(Some(&byline));
        assert_eq!(artists.len(), 1);
        assert_eq!(artists[0].name, "Pink Floyd");

        let views_likes = json!({
            "runs": [
                { "text": "Queen" },
                { "text": " • " },
                { "text": "2.1B views" },
                { "text": " • " },
                { "text": "14M likes" }
            ]
        });
        let artists2 = parse_artists_from_runs(Some(&views_likes));
        assert_eq!(artists2.len(), 1);
        assert_eq!(artists2[0].name, "Queen");
    }

    #[test]
    fn extract_panel_tracks_skips_music_video_counterparts() {
        let resp = json!({
            "contents": {
                "singleColumnMusicWatchNextResultsRenderer": {
                    "tabbedRenderer": {
                        "watchNextTabbedResultsRenderer": {
                            "tabs": [{
                                "tabRenderer": {
                                    "content": {
                                        "musicQueueRenderer": {
                                            "content": {
                                                "playlistPanelRenderer": {
                                                    "contents": [
                                                        {
                                                            "playlistPanelVideoWrapperRenderer": {
                                                                "primaryRenderer": {
                                                                    "playlistPanelVideoRenderer": {
                                                                        "videoId": "song_audio_1",
                                                                        "title": { "runs": [{ "text": "Starburster" }] },
                                                                        "lengthText": { "runs": [{ "text": "3:42" }] }
                                                                    }
                                                                },
                                                                "counterpart": [{
                                                                    "counterpartRenderer": {
                                                                        "playlistPanelVideoRenderer": {
                                                                            "videoId": "song_video_1",
                                                                            "title": { "runs": [{ "text": "Starburster" }] },
                                                                            "lengthText": { "runs": [{ "text": "4:25" }] }
                                                                        }
                                                                    }
                                                                }]
                                                            }
                                                        },
                                                        {
                                                            "playlistPanelVideoRenderer": {
                                                                "videoId": "song_audio_2",
                                                                "title": { "runs": [{ "text": "ZEZE" }] },
                                                                "lengthText": { "runs": [{ "text": "3:49" }] }
                                                            }
                                                        }
                                                    ]
                                                }
                                            }
                                        }
                                    }
                                }
                            }]
                        }
                    }
                }
            }
        });

        let tracks = extract_panel_tracks(&resp);
        let ids: Vec<&str> = tracks.iter().map(|t| t.video_id.as_str()).collect();
        assert_eq!(ids, vec!["song_audio_1", "song_audio_2"]);
    }
}
