use crate::models::Track;
use crate::secrets::ScrobblerCredentials;
use anyhow::{anyhow, Result};
use std::collections::BTreeMap;

const LASTFM_API_URL: &str = "https://ws.audioscrobbler.com/2.0/";
const LISTENBRAINZ_API_URL: &str = "https://api.listenbrainz.org/1";

/// Pure-Rust RFC 1321 MD5 implementation (used strictly for Last.fm's legacy `api_sig`).
pub fn md5_hex(input: &[u8]) -> String {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22,
        5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20,
        4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23,
        6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501,
        0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
        0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8,
        0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
        0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70,
        0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
        0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
    ];

    let mut msg = input.to_vec();
    let bit_len = (input.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_le_bytes());

    let mut a0: u32 = 0x67452301;
    let mut b0: u32 = 0xefcdab89;
    let mut c0: u32 = 0x98badcfe;
    let mut d0: u32 = 0x10325476;

    for chunk in msg.as_chunks::<64>().0 {
        let mut m = [0u32; 16];
        for (i, w) in m.iter_mut().enumerate() {
            *w = u32::from_le_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }

        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | ((!b) & d), i),
                16..=31 => ((d & b) | ((!d) & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | (!d)), (7 * i) % 16),
            };
            let temp = d;
            d = c;
            c = b;
            let sum = a.wrapping_add(f).wrapping_add(K[i]).wrapping_add(m[g]);
            b = b.wrapping_add(sum.rotate_left(S[i]));
            a = temp;
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }

    let mut digest = [0u8; 16];
    digest[0..4].copy_from_slice(&a0.to_le_bytes());
    digest[4..8].copy_from_slice(&b0.to_le_bytes());
    digest[8..12].copy_from_slice(&c0.to_le_bytes());
    digest[12..16].copy_from_slice(&d0.to_le_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn sign_lastfm(params: &BTreeMap<String, String>, secret: &str) -> String {
    let mut raw = String::new();
    for (k, v) in params {
        if k == "format" || k == "callback" {
            continue;
        }
        raw.push_str(k);
        raw.push_str(v);
    }
    raw.push_str(secret);
    md5_hex(raw.as_bytes())
}

fn http_client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .user_agent(format!("YTMDesktop/{}", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(10))
        .build()?)
}

pub async fn lastfm_get_token(api_key: &str, api_secret: &str) -> Result<String> {
    let mut params = BTreeMap::new();
    params.insert("method".to_string(), "auth.getToken".to_string());
    params.insert("api_key".to_string(), api_key.trim().to_string());
    let sig = sign_lastfm(&params, api_secret.trim());
    params.insert("api_sig".to_string(), sig);
    params.insert("format".to_string(), "json".to_string());

    let resp = http_client()?
        .get(LASTFM_API_URL)
        .query(&params)
        .send()
        .await?;
    let val: serde_json::Value = resp.json().await?;
    if let Some(msg) = val.get("message").and_then(|v| v.as_str()) {
        return Err(anyhow!("Last.fm: {msg}"));
    }
    val.get("token")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| anyhow!("Last.fm did not return an auth token"))
}

pub async fn lastfm_get_session(
    api_key: &str,
    api_secret: &str,
    token: &str,
) -> Result<(String, String)> {
    let mut params = BTreeMap::new();
    params.insert("method".to_string(), "auth.getSession".to_string());
    params.insert("api_key".to_string(), api_key.trim().to_string());
    params.insert("token".to_string(), token.trim().to_string());
    let sig = sign_lastfm(&params, api_secret.trim());
    params.insert("api_sig".to_string(), sig);
    params.insert("format".to_string(), "json".to_string());

    let resp = http_client()?
        .get(LASTFM_API_URL)
        .query(&params)
        .send()
        .await?;
    let val: serde_json::Value = resp.json().await?;
    if let Some(msg) = val.get("message").and_then(|v| v.as_str()) {
        return Err(anyhow!("Last.fm: {msg}"));
    }
    let session = val
        .get("session")
        .ok_or_else(|| anyhow!("Last.fm did not return a session"))?;
    let key = session
        .get("key")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow!("Missing Last.fm session key"))?
        .to_string();
    let name = session
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("Last.fm User")
        .to_string();
    Ok((key, name))
}

pub async fn lastfm_update_now_playing(creds: &ScrobblerCredentials, track: &Track) -> Result<()> {
    let (Some(api_key), Some(api_secret), Some(sk)) = (
        creds.lastfm_api_key.as_deref(),
        creds.lastfm_api_secret.as_deref(),
        creds.lastfm_session_key.as_deref(),
    ) else {
        return Ok(());
    };
    let mut params = BTreeMap::new();
    params.insert("method".to_string(), "track.updateNowPlaying".to_string());
    params.insert("api_key".to_string(), api_key.to_string());
    params.insert("sk".to_string(), sk.to_string());
    params.insert("artist".to_string(), track.artist_display());
    params.insert("track".to_string(), track.title.clone());
    if let Some(ref album) = track.album {
        if !album.name.is_empty() {
            params.insert("album".to_string(), album.name.clone());
        }
    }
    if let Some(dur) = track.duration_secs {
        if dur > 0 {
            params.insert("duration".to_string(), dur.to_string());
        }
    }
    let sig = sign_lastfm(&params, api_secret);
    params.insert("api_sig".to_string(), sig);
    params.insert("format".to_string(), "json".to_string());

    let resp = http_client()?
        .post(LASTFM_API_URL)
        .form(&params)
        .send()
        .await?;
    if !resp.status().is_success() {
        return Err(anyhow!("Last.fm HTTP {}", resp.status()));
    }
    Ok(())
}

pub async fn lastfm_scrobble(
    creds: &ScrobblerCredentials,
    track: &Track,
    started_at: i64,
) -> Result<()> {
    let (Some(api_key), Some(api_secret), Some(sk)) = (
        creds.lastfm_api_key.as_deref(),
        creds.lastfm_api_secret.as_deref(),
        creds.lastfm_session_key.as_deref(),
    ) else {
        return Ok(());
    };
    let mut params = BTreeMap::new();
    params.insert("method".to_string(), "track.scrobble".to_string());
    params.insert("api_key".to_string(), api_key.to_string());
    params.insert("sk".to_string(), sk.to_string());
    params.insert("artist".to_string(), track.artist_display());
    params.insert("track".to_string(), track.title.clone());
    params.insert("timestamp".to_string(), started_at.to_string());
    if let Some(ref album) = track.album {
        if !album.name.is_empty() {
            params.insert("album".to_string(), album.name.clone());
        }
    }
    if let Some(dur) = track.duration_secs {
        if dur > 0 {
            params.insert("duration".to_string(), dur.to_string());
        }
    }
    let sig = sign_lastfm(&params, api_secret);
    params.insert("api_sig".to_string(), sig);
    params.insert("format".to_string(), "json".to_string());

    let resp = http_client()?
        .post(LASTFM_API_URL)
        .form(&params)
        .send()
        .await?;
    if !resp.status().is_success() {
        return Err(anyhow!("Last.fm scrobble HTTP {}", resp.status()));
    }
    Ok(())
}

pub async fn listenbrainz_validate_token(token: &str) -> Result<String> {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        return Err(anyhow!("Enter a ListenBrainz user token"));
    }
    let resp = http_client()?
        .get(format!("{LISTENBRAINZ_API_URL}/validate-token"))
        .header("Authorization", format!("Token {trimmed}"))
        .send()
        .await?;
    let val: serde_json::Value = resp.json().await?;
    let valid = val.get("valid").and_then(|v| v.as_bool()).unwrap_or(false);
    if !valid {
        return Err(anyhow!("ListenBrainz token is invalid"));
    }
    Ok(val
        .get("user_name")
        .and_then(|v| v.as_str())
        .unwrap_or("ListenBrainz User")
        .to_string())
}

pub async fn listenbrainz_submit_playing_now(
    creds: &ScrobblerCredentials,
    track: &Track,
) -> Result<()> {
    let Some(token) = creds.listenbrainz_token.as_deref() else {
        return Ok(());
    };
    let mut track_meta = serde_json::json!({
        "artist_name": track.artist_display(),
        "track_name": track.title,
    });
    if let Some(ref album) = track.album {
        if !album.name.is_empty() {
            track_meta["release_name"] = serde_json::json!(album.name);
        }
    }
    if let Some(dur) = track.duration_secs {
        if dur > 0 {
            track_meta["additional_info"] = serde_json::json!({
                "duration_ms": dur * 1000,
                "media_player": "YTM Desktop",
            });
        }
    }
    let body = serde_json::json!({
        "listen_type": "playing_now",
        "payload": [{
            "track_metadata": track_meta
        }]
    });
    let resp = http_client()?
        .post(format!("{LISTENBRAINZ_API_URL}/submit-listens"))
        .header("Authorization", format!("Token {token}"))
        .json(&body)
        .send()
        .await?;
    if !resp.status().is_success() {
        return Err(anyhow!("ListenBrainz HTTP {}", resp.status()));
    }
    Ok(())
}

pub async fn listenbrainz_submit_listen(
    creds: &ScrobblerCredentials,
    track: &Track,
    listened_at: i64,
) -> Result<()> {
    let Some(token) = creds.listenbrainz_token.as_deref() else {
        return Ok(());
    };
    let mut track_meta = serde_json::json!({
        "artist_name": track.artist_display(),
        "track_name": track.title,
    });
    if let Some(ref album) = track.album {
        if !album.name.is_empty() {
            track_meta["release_name"] = serde_json::json!(album.name);
        }
    }
    if let Some(dur) = track.duration_secs {
        if dur > 0 {
            track_meta["additional_info"] = serde_json::json!({
                "duration_ms": dur * 1000,
                "media_player": "YTM Desktop",
            });
        }
    }
    let body = serde_json::json!({
        "listen_type": "single",
        "payload": [{
            "listened_at": listened_at,
            "track_metadata": track_meta
        }]
    });
    let resp = http_client()?
        .post(format!("{LISTENBRAINZ_API_URL}/submit-listens"))
        .header("Authorization", format!("Token {token}"))
        .json(&body)
        .send()
        .await?;
    if !resp.status().is_success() {
        return Err(anyhow!("ListenBrainz scrobble HTTP {}", resp.status()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn md5_rfc1321_vectors() {
        assert_eq!(md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(md5_hex(b"a"), "0cc175b9c0f1b6a831c399e269772661");
        assert_eq!(md5_hex(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(
            md5_hex(b"message digest"),
            "f96b697d7cb7938d525a2f31aaf161d0"
        );
        assert_eq!(
            md5_hex(b"abcdefghijklmnopqrstuvwxyz"),
            "c3fcd3d76192e4007dfb496cca67e13b"
        );
    }
}
