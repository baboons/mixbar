//! The JSON protocol spoken over the Unix socket (one JSON object per line, each way) and
//! through the in-process FFI. The CLI, the menu bar app and the Raycast extension all use it.
//!
//! ```text
//! → {"cmd":"set_volume","app":"Spotify","volume":40}
//! ← {"ok":true,"data":{"key":"com.spotify.client","name":"Spotify","volume":40,...}}
//! ```

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use crate::permission::Permission;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Request {
    Ping,
    /// Everything a UI needs in one round trip.
    Status,
    Apps {
        /// Include system processes and background helpers.
        #[serde(default)]
        all: bool,
    },
    GetApp {
        app: String,
    },
    /// `app` is a name, bundle id, PID, or `frontmost`. Volume is a percentage, 0..=200.
    SetVolume {
        app: String,
        volume: u16,
    },
    AdjustVolume {
        app: String,
        delta: i32,
    },
    /// Omit `muted` to toggle.
    SetMute {
        app: String,
        muted: Option<bool>,
    },
    /// -100 (left) ..= 100 (right).
    SetPan {
        app: String,
        pan: i16,
    },
    /// Reset one app, or every app when `app` is omitted.
    Reset {
        app: Option<String>,
    },
    Devices,
    /// Device name, UID or id.
    SetOutput {
        device: String,
    },
    SetSystemVolume {
        volume: u8,
    },
    AdjustSystemVolume {
        delta: i32,
    },
    SetSystemMute {
        muted: Option<bool>,
    },
    /// Read (all fields omitted) or change auto-pause settings.
    AutoPause {
        enabled: Option<bool>,
        player: Option<String>,
        pause_delay_ms: Option<u64>,
        max_unpause_delay_ms: Option<u64>,
    },
    Players,
    /// Record system audio (or one app) to a WAV file. `path` must be absolute.
    RecordStart {
        path: String,
        app: Option<String>,
    },
    RecordStop,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Response {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl Response {
    pub fn ok(data: impl Serialize) -> Self {
        match serde_json::to_value(data) {
            Ok(v) => Response { ok: true, data: Some(v), error: None },
            Err(e) => Response::err(format!("could not encode response: {e}")),
        }
    }
    pub fn err(message: impl Into<String>) -> Self {
        Response { ok: false, data: None, error: Some(message.into()) }
    }
    pub fn into_result(self) -> anyhow::Result<Value> {
        if self.ok {
            Ok(self.data.unwrap_or(Value::Null))
        } else {
            Err(anyhow::anyhow!(self.error.unwrap_or_else(|| "unknown error".into())))
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppInfo {
    pub key: String,
    pub name: String,
    pub bundle_id: Option<String>,
    /// `.app` bundle path, for icons.
    pub path: Option<String>,
    pub pids: Vec<i32>,
    /// The app is currently running.
    pub running: bool,
    /// Registered with the audio server (has played, or prepared to play, audio).
    pub audio: bool,
    /// Producing audio right now.
    pub playing: bool,
    /// Seconds since the app last played: 0 while playing, `None` if it hasn't played since
    /// Mixbar started.
    #[serde(default)]
    pub last_played_secs: Option<u64>,
    pub volume: u16,
    pub muted: bool,
    pub pan: i16,
    /// Mixbar is currently processing this app's audio.
    pub routed: bool,
    /// Recent output peak (0..1) after Mixbar's gain; only meaningful when routed.
    pub level: f32,
    pub system: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub id: u32,
    pub uid: String,
    pub name: String,
    pub transport: String,
    pub default: bool,
    /// 0..=100, if the device has a volume control.
    pub volume: Option<u8>,
    pub muted: Option<bool>,
    pub output_channels: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutoPauseInfo {
    pub enabled: bool,
    pub player: Option<String>,
    pub player_name: Option<String>,
    pub player_running: bool,
    pub pause_delay_ms: u64,
    pub max_unpause_delay_ms: u64,
    /// Mixbar paused the player and will resume it when the other audio stops.
    pub paused_by_us: bool,
    /// Another app is audible right now (only tracked while the player is playing).
    pub other_audio: bool,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerInfo {
    pub bundle_id: String,
    pub name: String,
    pub installed: bool,
    pub running: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecordingInfo {
    pub path: String,
    pub app: Option<String>,
    pub seconds: f64,
    pub sample_rate: f64,
    pub dropped_frames: u64,
    pub level: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Status {
    pub version: String,
    pub output: Option<DeviceInfo>,
    pub apps: Vec<AppInfo>,
    pub auto_pause: AutoPauseInfo,
    pub recording: Option<RecordingInfo>,
    /// Whether macOS lets Mixbar capture app audio (needed for everything but device control).
    pub audio_capture: Permission,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_wire_format() {
        let r: Request = serde_json::from_str(r#"{"cmd":"set_volume","app":"Spotify","volume":40}"#).unwrap();
        assert!(matches!(r, Request::SetVolume { ref app, volume: 40 } if app == "Spotify"));
        let r: Request = serde_json::from_str(r#"{"cmd":"set_mute","app":"Slack"}"#).unwrap();
        assert!(matches!(r, Request::SetMute { muted: None, .. }));
        let r: Request = serde_json::from_str(r#"{"cmd":"apps"}"#).unwrap();
        assert!(matches!(r, Request::Apps { all: false }));
        let r: Request = serde_json::from_str(r#"{"cmd":"reset"}"#).unwrap();
        assert!(matches!(r, Request::Reset { app: None }));
        assert_eq!(serde_json::to_string(&Request::Status).unwrap(), r#"{"cmd":"status"}"#);
    }
}
