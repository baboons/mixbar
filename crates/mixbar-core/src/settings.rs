//! Persistent settings: per-app volume/mute/pan (keyed by bundle id) and auto-pause config.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AppSetting {
    /// Display name, remembered so settings for apps that are not running can still be shown.
    pub name: String,
    #[serde(default = "default_volume")]
    pub volume: u16,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub pan: i16,
}

fn default_volume() -> u16 {
    100
}

impl AppSetting {
    pub fn new(name: impl Into<String>) -> Self {
        AppSetting { name: name.into(), volume: 100, muted: false, pan: 0 }
    }

    /// Default settings need no processing at all: the app plays untouched.
    pub fn is_default(&self) -> bool {
        self.volume == 100 && !self.muted && self.pan == 0
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AutoPauseSettings {
    #[serde(default)]
    pub enabled: bool,
    /// Bundle id of the music player to pause.
    #[serde(default)]
    pub player: Option<String>,
    /// How long other audio must play before the player is paused (so notification sounds
    /// don't pause your music).
    #[serde(default = "default_pause_delay")]
    pub pause_delay_ms: u64,
    /// Upper bound on the wait before resuming once the other audio stops.
    #[serde(default = "default_max_unpause")]
    pub max_unpause_delay_ms: u64,
}

fn default_pause_delay() -> u64 {
    1500
}

fn default_max_unpause() -> u64 {
    3500
}

impl Default for AutoPauseSettings {
    fn default() -> Self {
        AutoPauseSettings { enabled: false, player: None, pause_delay_ms: default_pause_delay(), max_unpause_delay_ms: default_max_unpause() }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Settings {
    #[serde(default)]
    pub apps: BTreeMap<String, AppSetting>,
    #[serde(default)]
    pub auto_pause: AutoPauseSettings,
}

impl Settings {
    pub fn load(path: &Path) -> Settings {
        let Ok(text) = fs::read_to_string(path) else {
            return Settings::default();
        };
        match serde_json::from_str(&text) {
            Ok(s) => s,
            Err(err) => {
                let backup = path.with_extension("json.bad");
                log::error!("could not parse {}: {err}; moving it to {}", path.display(), backup.display());
                let _ = fs::rename(path, backup);
                Settings::default()
            }
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(self)?).with_context(|| format!("writing {}", tmp.display()))?;
        fs::rename(&tmp, path).with_context(|| format!("replacing {}", path.display()))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_defaults() {
        let dir = std::env::temp_dir().join(format!("mixbar-test-{}", std::process::id()));
        let path = dir.join("settings.json");
        let mut s = Settings::default();
        s.apps.insert("com.spotify.client".into(), AppSetting { name: "Spotify".into(), volume: 40, muted: false, pan: -20 });
        s.auto_pause.enabled = true;
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path), s);
        let partial: Settings = serde_json::from_str(r#"{"apps":{"x":{"name":"X"}}}"#).unwrap();
        assert!(partial.apps["x"].is_default());
        assert_eq!(partial.auto_pause.max_unpause_delay_ms, 3500);
        assert_eq!(partial.auto_pause.pause_delay_ms, 1500);
        let _ = fs::remove_dir_all(dir);
    }
}
