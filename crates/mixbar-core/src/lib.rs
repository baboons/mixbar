//! Mixbar's audio engine.
//!
//! Mixbar is a re-imagining of [Background Music](https://github.com/kyleneideck/BackgroundMusic)
//! for modern macOS. Instead of installing a virtual HAL driver and routing *all* audio through
//! it, Mixbar uses Core Audio process taps (macOS 14.2+) and only touches the apps you changed:
//!
//! * per-app volume (0–200%), mute and balance;
//! * auto-pause your music player while something else is playing;
//! * record system audio or a single app to WAV;
//! * output device and system volume control.
//!
//! The [`engine::Engine`] is driven through the JSON [`protocol`], either in-process (the menu
//! bar app via `mixbar-ffi`) or over the Unix socket [`server`] (the CLI and Raycast).

pub mod apps;
pub mod autopause;
pub mod client;
pub mod dsp;
pub mod engine;
pub mod hal;
pub mod paths;
pub mod permission;
pub mod players;
pub mod protocol;
pub mod record;
pub mod server;
pub mod settings;
pub mod sys;
pub mod tap;

pub use engine::Engine;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Highest per-app volume, in percent. 100 leaves the app untouched.
pub const MAX_APP_VOLUME: u16 = 200;
