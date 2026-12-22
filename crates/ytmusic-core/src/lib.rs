pub mod audio_devices;
pub mod config;
pub mod db;
pub mod importer;
pub mod innertube;
pub mod ipc;
pub mod logging;
pub mod lyrics;
pub mod models;
pub mod scrobbler;
pub mod secrets;
pub mod ytdlp;

use directories::ProjectDirs;
use std::path::PathBuf;

pub fn data_dir() -> PathBuf {
    if let Some(dirs) = ProjectDirs::from("gg", "grav", "YTMDesktop") {
        let p = dirs.data_dir().to_path_buf();
        let _ = std::fs::create_dir_all(&p);
        p
    } else {
        let p = PathBuf::from(".ytmusicv2-data");
        let _ = std::fs::create_dir_all(&p);
        p
    }
}

pub fn cache_dir() -> PathBuf {
    let p = data_dir().join("cache");
    let _ = std::fs::create_dir_all(&p);
    p
}

pub fn artwork_cache_dir() -> PathBuf {
    let p = cache_dir().join("artwork");
    let _ = std::fs::create_dir_all(&p);
    p
}

pub fn audio_cache_dir() -> PathBuf {
    let p = cache_dir().join("audio");
    let _ = std::fs::create_dir_all(&p);
    p
}

pub fn bin_dir() -> PathBuf {
    let p = data_dir().join("bin");
    let _ = std::fs::create_dir_all(&p);
    p
}
