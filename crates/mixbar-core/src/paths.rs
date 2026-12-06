//! Where Mixbar keeps its socket and settings.
//!
//! Override with `MIXBAR_HOME` (directory) or `MIXBAR_SOCKET` (socket path), e.g. to run a
//! development engine next to an installed one.

use std::path::PathBuf;

pub fn support_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("MIXBAR_HOME") {
        return PathBuf::from(dir);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"));
    home.join("Library/Application Support/Mixbar")
}

pub fn socket_path() -> PathBuf {
    if let Some(p) = std::env::var_os("MIXBAR_SOCKET") {
        return PathBuf::from(p);
    }
    support_dir().join("mixbar.sock")
}

pub fn settings_path() -> PathBuf {
    support_dir().join("settings.json")
}
