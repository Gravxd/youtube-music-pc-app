use serde::Serialize;
use std::fs;
use std::path::PathBuf;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub const BUNDLED_PLUGIN_VERSION: &str = "0.1.4.0";
const PLUGIN_FOLDER_NAME: &str = "com.grav.ytmusicv2.sdPlugin";

const EMBEDDED_FILES: &[(&str, &[u8])] = &[
    (
        "manifest.json",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/manifest.json"),
    ),
    (
        "bin/plugin.js",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/bin/plugin.js"),
    ),
    (
        "pi/playlist.html",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/pi/playlist.html"),
    ),
    (
        "imgs/plugin-icon.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/plugin-icon.png"),
    ),
    (
        "imgs/plugin-icon@2x.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/plugin-icon@2x.png"),
    ),
    (
        "imgs/category-icon.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/category-icon.png"),
    ),
    (
        "imgs/category-icon@2x.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/category-icon@2x.png"),
    ),
    (
        "imgs/play-pause-action.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/play-pause-action.png"),
    ),
    (
        "imgs/play-pause-action@2x.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/play-pause-action@2x.png"),
    ),
    (
        "imgs/next-action.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/next-action.png"),
    ),
    (
        "imgs/next-action@2x.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/next-action@2x.png"),
    ),
    (
        "imgs/previous-action.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/previous-action.png"),
    ),
    (
        "imgs/previous-action@2x.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/previous-action@2x.png"),
    ),
    (
        "imgs/like-action.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/like-action.png"),
    ),
    (
        "imgs/like-action@2x.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/like-action@2x.png"),
    ),
    (
        "imgs/mute-action.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/mute-action.png"),
    ),
    (
        "imgs/mute-action@2x.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/mute-action@2x.png"),
    ),
    (
        "imgs/volume-action.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/volume-action.png"),
    ),
    (
        "imgs/volume-action@2x.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/volume-action@2x.png"),
    ),
    (
        "imgs/playlist-action.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/playlist-action.png"),
    ),
    (
        "imgs/playlist-action@2x.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/playlist-action@2x.png"),
    ),
    (
        "imgs/play.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/play.png"),
    ),
    (
        "imgs/play@2x.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/play@2x.png"),
    ),
    (
        "imgs/pause.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/pause.png"),
    ),
    (
        "imgs/pause@2x.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/pause@2x.png"),
    ),
    (
        "imgs/next.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/next.png"),
    ),
    (
        "imgs/next@2x.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/next@2x.png"),
    ),
    (
        "imgs/previous.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/previous.png"),
    ),
    (
        "imgs/previous@2x.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/previous@2x.png"),
    ),
    (
        "imgs/like.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/like.png"),
    ),
    (
        "imgs/like@2x.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/like@2x.png"),
    ),
    (
        "imgs/liked.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/liked.png"),
    ),
    (
        "imgs/liked@2x.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/liked@2x.png"),
    ),
    (
        "imgs/volume.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/volume.png"),
    ),
    (
        "imgs/volume@2x.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/volume@2x.png"),
    ),
    (
        "imgs/muted.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/muted.png"),
    ),
    (
        "imgs/muted@2x.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/muted@2x.png"),
    ),
    (
        "imgs/playlist.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/playlist.png"),
    ),
    (
        "imgs/playlist@2x.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/playlist@2x.png"),
    ),
    (
        "imgs/dial-volume.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/dial-volume.png"),
    ),
    (
        "imgs/dial-volume@2x.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/dial-volume@2x.png"),
    ),
    (
        "imgs/dial-muted.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/dial-muted.png"),
    ),
    (
        "imgs/dial-muted@2x.png",
        include_bytes!("../../../../plugins/stream-deck/com.grav.ytmusicv2.sdPlugin/imgs/dial-muted@2x.png"),
    ),
];

#[derive(Debug, Clone, Serialize)]
pub struct StreamDeckStatus {
    pub stream_deck_detected: bool,
    pub plugin_installed: bool,
    pub installed_version: Option<String>,
    pub bundled_version: String,
    pub update_available: bool,
    pub plugin_dir: String,
}

fn plugins_root() -> PathBuf {
    let appdata = std::env::var("APPDATA").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(appdata)
        .join("Elgato")
        .join("StreamDeck")
        .join("Plugins")
}

fn plugin_dir() -> PathBuf {
    plugins_root().join(PLUGIN_FOLDER_NAME)
}

fn read_installed_version() -> Option<String> {
    let manifest_path = plugin_dir().join("manifest.json");
    let raw = fs::read_to_string(manifest_path).ok()?;
    let json: serde_json::Value = serde_json::from_str(&raw).ok()?;
    json.get("Version")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

pub fn get_status() -> StreamDeckStatus {
    let root = plugins_root();
    let dir = plugin_dir();
    let detected = root.exists()
        || PathBuf::from(r"C:\Program Files\Elgato\StreamDeck\StreamDeck.exe").exists();
    let installed_version = read_installed_version();
    let installed = dir.exists() && installed_version.is_some();
    let update_available = installed
        && installed_version.as_deref() != Some(BUNDLED_PLUGIN_VERSION);

    StreamDeckStatus {
        stream_deck_detected: detected,
        plugin_installed: installed,
        installed_version,
        bundled_version: BUNDLED_PLUGIN_VERSION.to_string(),
        update_available,
        plugin_dir: dir.to_string_lossy().to_string(),
    }
}

pub fn install_or_update(restart_app: bool) -> anyhow::Result<StreamDeckStatus> {
    // Clean up legacy plugin folder if upgrading from an earlier dev build
    let legacy = plugins_root().join("com.grav.tempo.sdPlugin");
    if legacy.exists() {
        let _ = fs::remove_dir_all(&legacy);
    }
    let dir = plugin_dir();
    fs::create_dir_all(&dir)?;

    for (rel, bytes) in EMBEDDED_FILES {
        let dest = dir.join(rel);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&dest, bytes)?;
    }

    if restart_app {
        restart_stream_deck_if_running();
    }
    Ok(get_status())
}

pub fn uninstall() -> anyhow::Result<StreamDeckStatus> {
    let dir = plugin_dir();
    if dir.exists() {
        fs::remove_dir_all(&dir)?;
    }
    restart_stream_deck_if_running();
    Ok(get_status())
}

#[cfg(windows)]
fn resolve_stream_deck_exe() -> Option<PathBuf> {
    let probe = std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "(Get-Process -Name StreamDeck -ErrorAction SilentlyContinue | Select-Object -First 1 -ExpandProperty Path)",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_file());
    if probe.is_some() {
        return probe;
    }
    let fallback = PathBuf::from(r"C:\Program Files\Elgato\StreamDeck\StreamDeck.exe");
    fallback.is_file().then_some(fallback)
}

#[cfg(windows)]
fn restart_stream_deck_if_running() {
    let check = std::process::Command::new("tasklist")
        .args(["/FI", "IMAGENAME eq StreamDeck.exe"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    let running = check
        .map(|o| String::from_utf8_lossy(&o.stdout).contains("StreamDeck.exe"))
        .unwrap_or(false);
    if !running {
        return;
    }
    let Some(sd_exe) = resolve_stream_deck_exe() else {
        return;
    };
    let _ = std::process::Command::new("taskkill")
        .args(["/F", "/IM", "StreamDeck.exe"])
        .creation_flags(CREATE_NO_WINDOW)
        .status();
    std::thread::sleep(std::time::Duration::from_millis(600));
    let _ = std::process::Command::new(sd_exe)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

#[cfg(not(windows))]
fn restart_stream_deck_if_running() {}
