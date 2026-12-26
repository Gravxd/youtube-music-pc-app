use crate::player::PlayerController;
use std::sync::Arc;
use tracing::debug;

/// Watches playback transitions and fires silent Windows 11 toast notifications
/// when `now_playing_notifications` is enabled (off by default).
pub fn spawn_notifications(controller: Arc<PlayerController>) {
    tokio::spawn(async move {
        let mut rx = controller.subscribe();
        let mut last_notified_vid: Option<String> = None;

        loop {
            let snap = match rx.recv().await {
                Ok(s) => s,
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => controller.snapshot(),
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            };
            let cfg = controller.config();
            if !cfg.now_playing_notifications {
                last_notified_vid = snap.current_track.map(|t| t.video_id);
                continue;
            }
            if !snap.is_playing || snap.is_buffering {
                continue;
            }
            let Some(track) = snap.current_track else {
                continue;
            };
            if last_notified_vid.as_deref() == Some(track.video_id.as_str()) {
                continue;
            }
            last_notified_vid = Some(track.video_id.clone());

            let title = track.title.clone();
            let artist = track.artist_display();
            let album = track.album.as_ref().map(|a| a.name.clone());
            let vid = track.video_id.clone();

            // Settle briefly so rapid skips don't spam toasts
            let ctrl = controller.clone();
            tokio::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(650)).await;
                let latest = ctrl.snapshot();
                if !latest.is_playing
                    || latest
                        .current_track
                        .as_ref()
                        .map(|t| t.video_id.as_str())
                        != Some(vid.as_str())
                {
                    return;
                }

                // Cache artwork locally for toast hero image if available
                let art_path = if let Some((bytes, ct)) = ctrl.get_current_artwork().await {
                    let ext = if ct.contains("png") { "png" } else { "jpg" };
                    let p = ytmusic_core::artwork_cache_dir().join(format!("toast_{vid}.{ext}"));
                    if std::fs::write(&p, &bytes).is_ok() {
                        Some(p)
                    } else {
                        None
                    }
                } else {
                    None
                };

                let _ = tokio::task::spawn_blocking(move || {
                    show_windows_toast(&title, &artist, album.as_deref(), art_path.as_deref());
                })
                .await;
            });
        }
    });
}

fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg(windows)]
fn show_windows_toast(
    title: &str,
    artist: &str,
    album: Option<&str>,
    artwork: Option<&std::path::Path>,
) {
    use windows::core::HSTRING;
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};

    let t = escape_xml(title);
    let sub = match album.filter(|a| !a.is_empty()) {
        Some(al) => format!("{} • {}", escape_xml(artist), escape_xml(al)),
        None => escape_xml(artist),
    };
    let img_xml = artwork
        .and_then(|p| p.to_str())
        .map(|s| {
            format!(
                r#"<image placement="appLogoOverride" src="file:///{}"/>"#,
                escape_xml(&s.replace('\\', "/"))
            )
        })
        .unwrap_or_default();

    let xml_str = format!(
        r#"<toast duration="short"><visual><binding template="ToastGeneric">{img_xml}<text>{t}</text><text>{sub}</text></binding></visual><audio silent="true"/></toast>"#
    );

    let Ok(doc) = XmlDocument::new() else {
        return;
    };
    if doc.LoadXml(&HSTRING::from(xml_str)).is_err() {
        return;
    }
    let Ok(toast) = ToastNotification::CreateToastNotification(&doc) else {
        return;
    };
    let _ = toast.SetTag(&HSTRING::from("now-playing"));
    let _ = toast.SetGroup(&HSTRING::from("ytm-desktop"));

    match ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from("Grav.YTMDesktop")) {
        Ok(notifier) => {
            if let Err(e) = notifier.Show(&toast) {
                debug!("Toast show failed: {e}");
            }
        }
        Err(e) => debug!("Toast notifier unavailable: {e}"),
    }
}

#[cfg(not(windows))]
fn show_windows_toast(
    _title: &str,
    _artist: &str,
    _album: Option<&str>,
    _artwork: Option<&std::path::Path>,
) {
}
