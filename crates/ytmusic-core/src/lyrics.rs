use crate::models::{LyricLine, LyricsResult};
use anyhow::Result;
use serde::Deserialize;
use std::sync::OnceLock;

fn lrclib_http() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent("YTMDesktop/0.1.0 (https://github.com/Gravxd/youtube-music-pc-app)")
            .timeout(std::time::Duration::from_secs(8))
            .build()
            .expect("failed to build lrclib http client")
    })
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrcLibEntry {
    #[serde(default)]
    synced_lyrics: Option<String>,
    #[serde(default)]
    plain_lyrics: Option<String>,
    #[serde(default)]
    duration: Option<f64>,
}

/// Strip noisy suffixes like "(Official Video)", "[Official Audio]", "(Lyrics)" so LRCLIB matches accurately.
pub fn clean_track_title(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    for (open, close) in [('(', ')'), ('[', ']')] {
        let mut cursor = 0;
        while let Some(rel_start) = s[cursor..].find(open) {
            let start = cursor + rel_start;
            let Some(rel_end) = s[start..].find(close) else {
                break;
            };
            let end = start + rel_end + 1;
            let inside = s[start + 1..end - 1].to_lowercase();
            let noisy = inside.contains("official")
                || inside.contains("lyric")
                || inside.contains("audio")
                || inside.contains("video")
                || inside.contains("visualizer")
                || inside.contains("hd")
                || inside.contains("4k")
                || inside.contains("remaster");
            if noisy {
                s.replace_range(start..end, "");
            } else {
                cursor = end;
            }
        }
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Parses standard LRC format (`[mm:ss.xx] line` or `[mm:ss.xxx] line`) into timed `LyricLine`s.
pub fn parse_lrc(lrc: &str) -> Vec<LyricLine> {
    let mut entries: Vec<(u64, String)> = Vec::new();

    for raw_line in lrc.lines() {
        let mut rest = raw_line.trim();
        if rest.is_empty() {
            continue;
        }
        let mut timestamps = Vec::new();
        while rest.starts_with('[') {
            let Some(close) = rest.find(']') else { break };
            let tag = &rest[1..close];
            if let Some(ms) = parse_lrc_timestamp(tag) {
                timestamps.push(ms);
                rest = rest[close + 1..].trim_start();
            } else {
                // Metadata tag like [ar:...] or [ti:...]
                timestamps.clear();
                break;
            }
        }
        if timestamps.is_empty() {
            continue;
        }
        let text = rest.trim().to_string();
        for ts in timestamps {
            entries.push((ts, text.clone()));
        }
    }

    entries.sort_by_key(|(ts, _)| *ts);

    let mut lines = Vec::with_capacity(entries.len());
    for i in 0..entries.len() {
        let (start_ms, ref text) = entries[i];
        let end_ms = entries
            .get(i + 1)
            .map(|(next_ms, _)| *next_ms)
            .unwrap_or(start_ms + 6000);
        lines.push(LyricLine {
            start_ms,
            end_ms: end_ms.max(start_ms + 300),
            text: text.clone(),
        });
    }
    lines
}

fn parse_lrc_timestamp(tag: &str) -> Option<u64> {
    let (min_str, sec_part) = tag.split_once(':')?;
    let mins: u64 = min_str.trim().parse().ok()?;
    let (sec_str, frac_str) = match sec_part.split_once('.') {
        Some((s, f)) => (s, f),
        None => (sec_part, "0"),
    };
    let secs: u64 = sec_str.trim().parse().ok()?;
    let frac_clean = frac_str.trim();
    if !frac_clean.is_ascii() {
        return None;
    }
    let ms: u64 = match frac_clean.len() {
        0 => 0,
        1 => frac_clean.parse::<u64>().ok()?.checked_mul(100)?,
        2 => frac_clean.parse::<u64>().ok()?.checked_mul(10)?,
        _ => frac_clean.get(..3)?.parse::<u64>().ok()?,
    };
    mins.checked_mul(60_000)?
        .checked_add(secs.checked_mul(1_000)?)?
        .checked_add(ms)
}

/// Fetches millisecond-synced lyrics from LRCLIB (exact match first, then duration-scored search).
pub async fn fetch_synced_lyrics(
    title: &str,
    artist: &str,
    album: Option<&str>,
    duration_secs: Option<u64>,
) -> Result<Option<LyricsResult>> {
    let clean_title = clean_track_title(title);
    let primary_artist = artist
        .split(&[',', '&'][..])
        .next()
        .unwrap_or(artist)
        .trim();

    if clean_title.is_empty() {
        return Ok(None);
    }

    // 1. Exact lookup via /api/get
    let mut params: Vec<(&str, String)> = vec![
        ("track_name", clean_title.clone()),
        ("artist_name", primary_artist.to_string()),
    ];
    if let Some(alb) = album.filter(|a| !a.trim().is_empty()) {
        params.push(("album_name", alb.trim().to_string()));
    }
    if let Some(dur) = duration_secs.filter(|d| *d > 0) {
        params.push(("duration", dur.to_string()));
    }

    if let Ok(resp) = lrclib_http()
        .get("https://lrclib.net/api/get")
        .query(&params)
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(entry) = resp.json::<LrcLibEntry>().await {
                if let Some(res) = entry_to_result(entry) {
                    return Ok(Some(res));
                }
            }
        }
    }

    // 2. Fallback to /api/search picking closest duration match that has synced lyrics
    let q = if primary_artist.is_empty() {
        clean_title
    } else {
        format!("{clean_title} {primary_artist}")
    };
    let resp = lrclib_http()
        .get("https://lrclib.net/api/search")
        .query(&[("q", q)])
        .send()
        .await?;

    if !resp.status().is_success() {
        return Ok(None);
    }
    let candidates: Vec<LrcLibEntry> = resp.json().await.unwrap_or_default();
    if candidates.is_empty() {
        return Ok(None);
    }

    let target_dur = duration_secs.map(|d| d as f64);
    let best = candidates
        .into_iter()
        .filter(|e| {
            e.synced_lyrics
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
                || e.plain_lyrics
                    .as_deref()
                    .is_some_and(|s| !s.trim().is_empty())
        })
        .min_by_key(|e| {
            let has_sync = e
                .synced_lyrics
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty());
            let sync_penalty: i64 = if has_sync { 0 } else { 10_000 };
            let dur_diff: i64 = match (target_dur, e.duration) {
                (Some(t), Some(d)) => (t - d).abs() as i64,
                _ => 5,
            };
            sync_penalty + dur_diff
        });

    Ok(best.and_then(entry_to_result))
}

fn entry_to_result(entry: LrcLibEntry) -> Option<LyricsResult> {
    if let Some(synced) = entry.synced_lyrics.filter(|s| !s.trim().is_empty()) {
        let lines = parse_lrc(&synced);
        if !lines.is_empty() {
            let plain = entry.plain_lyrics.or_else(|| {
                Some(
                    lines
                        .iter()
                        .map(|l| l.text.as_str())
                        .collect::<Vec<_>>()
                        .join("\n"),
                )
            });
            return Some(LyricsResult {
                lyrics: plain,
                source: Some("Synced lyrics via LRCLIB".to_string()),
                has_timestamps: true,
                lines,
            });
        }
    }
    if let Some(plain) = entry.plain_lyrics.filter(|s| !s.trim().is_empty()) {
        return Some(LyricsResult {
            lyrics: Some(plain),
            source: Some("Lyrics via LRCLIB".to_string()),
            has_timestamps: false,
            lines: Vec::new(),
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_lrc_timestamps() {
        let sample = "[00:12.50] First line\n[00:16.000] Second line\n[01:02.05] Third line\n";
        let lines = parse_lrc(sample);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].start_ms, 12_500);
        assert_eq!(lines[0].end_ms, 16_000);
        assert_eq!(lines[0].text, "First line");
        assert_eq!(lines[2].start_ms, 62_050);
    }

    #[test]
    fn strips_noisy_youtube_title_suffixes() {
        assert_eq!(
            clean_track_title("Looking For Me (Official Video) [HD]"),
            "Looking For Me"
        );
        assert_eq!(
            clean_track_title("Song Title (feat. Someone) (Official Audio)"),
            "Song Title (feat. Someone)"
        );
    }

    #[test]
    fn handles_malformed_multibyte_and_overflow_lrc_timestamps() {
        let sample = "[00:01.12é] Bad frac\n[999999999999999:00.00] Overflow\n[00:05.25] Valid\n";
        let lines = parse_lrc(sample);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].start_ms, 5_250);
        assert_eq!(lines[0].text, "Valid");
    }
}
