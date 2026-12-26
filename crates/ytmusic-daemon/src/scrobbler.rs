use crate::player::PlayerController;
use chrono::Utc;
use std::sync::Arc;
use tokio::sync::Notify;
use tracing::{debug, warn};
use ytmusic_core::scrobbler::{
    lastfm_scrobble, lastfm_update_now_playing, listenbrainz_submit_listen,
    listenbrainz_submit_playing_now,
};
use ytmusic_core::secrets::{load_scrobbler_credentials, ScrobblerCredentials};

pub fn spawn_scrobbler(controller: Arc<PlayerController>, reload_notify: Arc<Notify>) {
    tokio::spawn(async move {
        let mut creds = load_scrobbler_credentials().unwrap_or_default();
        let mut active_vid: Option<String> = None;
        let mut started_at: i64 = 0;
        let mut listened_secs: f64 = 0.0;
        let mut scrobbled = false;
        let mut now_playing_sent = false;
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(2));

        loop {
            tokio::select! {
                _ = reload_notify.notified() => {
                    creds = load_scrobbler_credentials().unwrap_or_default();
                    debug!("Scrobbler reloaded credentials from DPAPI vault");
                }
                _ = interval.tick() => {
                    let cfg = controller.config();
                    let lfm_on = cfg.scrobble_lastfm_enabled && creds.has_lastfm();
                    let lb_on = cfg.scrobble_listenbrainz_enabled && creds.has_listenbrainz();
                    if !lfm_on && !lb_on {
                        continue;
                    }

                    let (is_playing, playback_speed, duration_secs, current_track) =
                        controller.scrobbler_state();
                    let Some(track) = current_track else {
                        active_vid = None;
                        listened_secs = 0.0;
                        scrobbled = false;
                        now_playing_sent = false;
                        continue;
                    };

                    if active_vid.as_deref() != Some(track.video_id.as_str()) {
                        active_vid = Some(track.video_id.clone());
                        started_at = Utc::now().timestamp();
                        listened_secs = 0.0;
                        scrobbled = false;
                        now_playing_sent = false;
                    }

                    if !is_playing {
                        continue;
                    }

                    if !now_playing_sent {
                        now_playing_sent = true;
                        send_now_playing(&creds, lfm_on, lb_on, &track).await;
                    }

                    listened_secs += 2.0 * (playback_speed.clamp(0.5, 2.0) as f64);

                    let dur = duration_secs.max(track.duration_secs.unwrap_or(0) as f64);
                    // Standard scrobble threshold: track >= 30s and listened for min(half, 4 min)
                    let threshold = (dur * 0.5).clamp(30.0, 240.0);
                    if !scrobbled && dur >= 30.0 && listened_secs >= threshold {
                        scrobbled = true;
                        send_scrobble(&creds, lfm_on, lb_on, &track, started_at).await;
                    }
                }
            }
        }
    });
}

async fn send_now_playing(
    creds: &ScrobblerCredentials,
    lfm_on: bool,
    lb_on: bool,
    track: &ytmusic_core::models::Track,
) {
    if lfm_on {
        if let Err(e) = lastfm_update_now_playing(creds, track).await {
            warn!("Last.fm now playing failed: {e}");
        }
    }
    if lb_on {
        if let Err(e) = listenbrainz_submit_playing_now(creds, track).await {
            warn!("ListenBrainz now playing failed: {e}");
        }
    }
}

async fn send_scrobble(
    creds: &ScrobblerCredentials,
    lfm_on: bool,
    lb_on: bool,
    track: &ytmusic_core::models::Track,
    started_at: i64,
) {
    if lfm_on {
        if let Err(e) = lastfm_scrobble(creds, track, started_at).await {
            warn!("Last.fm scrobble failed: {e}");
        }
    }
    if lb_on {
        if let Err(e) = listenbrainz_submit_listen(creds, track, started_at).await {
            warn!("ListenBrainz scrobble failed: {e}");
        }
    }
}
