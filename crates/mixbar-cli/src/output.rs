//! Human-readable output. `--json` bypasses all of this.

use mixbar_core::protocol::{AppInfo, AutoPauseInfo, DeviceInfo, PlayerInfo, RecordingInfo, Status};
use serde::de::DeserializeOwned;
use serde_json::Value;

fn decode<T: DeserializeOwned>(v: &Value) -> Option<T> {
    match serde_json::from_value(v.clone()) {
        Ok(t) => Some(t),
        Err(e) => {
            eprintln!("mixbar: unexpected reply ({e}); use --json to see it");
            None
        }
    }
}

fn volume_text(a: &AppInfo) -> String {
    let mut s = if a.muted { "muted".to_string() } else { format!("{}%", a.volume) };
    if a.pan != 0 {
        s.push_str(&format!(" {}{}", if a.pan < 0 { "L" } else { "R" }, a.pan.abs()));
    }
    s
}

fn state_text(a: &AppInfo) -> String {
    let mut parts = Vec::new();
    if a.playing {
        parts.push("playing".to_owned());
    } else if let Some(secs) = a.last_played_secs {
        parts.push(format!("played {}", ago(secs)));
    }
    if !a.running {
        parts.push("not running".to_owned());
    }
    if a.error.is_some() {
        parts.push("error".to_owned());
    }
    parts.join(", ")
}

fn ago(secs: u64) -> String {
    match secs {
        0..60 => "just now".to_owned(),
        60..3600 => format!("{}m ago", secs / 60),
        3600..86400 => format!("{}h ago", secs / 3600),
        _ => format!("{}d ago", secs / 86400),
    }
}

fn app_rows(apps: &[AppInfo], show_key: bool) {
    let width = apps.iter().map(|a| a.name.chars().count()).max().unwrap_or(4).clamp(4, 32);
    for a in apps {
        let marker = if a.playing { "▶" } else { " " };
        let name: String = a.name.chars().take(width).collect();
        let key = if show_key { format!("  {}", a.key) } else { String::new() };
        println!("{marker} {name:<width$}  {:>9}  {:<16}{key}", volume_text(a), state_text(a));
        if let Some(e) = &a.error {
            println!("    ! {e}");
        }
    }
}

pub fn apps(v: &Value, all: bool) {
    let Some(apps) = decode::<Vec<AppInfo>>(v) else { return };
    if apps.is_empty() {
        println!("No apps.");
        return;
    }
    app_rows(&apps, all);
}

pub fn app(v: &Value) {
    let Some(a) = decode::<AppInfo>(v) else { return };
    let state = state_text(&a);
    let extra = if state.is_empty() { String::new() } else { format!(" ({state})") };
    println!("{}: {}{extra}", a.name, volume_text(&a));
    if let Some(e) = &a.error {
        println!("  ! {e}");
    }
}

fn device_line(d: &DeviceInfo) -> String {
    let volume = match (d.volume, d.muted) {
        (_, Some(true)) => "muted".to_string(),
        (Some(v), _) => format!("{v}%"),
        (None, _) => "fixed volume".to_string(),
    };
    format!("{} ({}) · {volume}", d.name, d.transport)
}

pub fn device(v: &Value) {
    if v.is_null() {
        println!("No output device.");
        return;
    }
    if let Some(d) = decode::<DeviceInfo>(v) {
        println!("{}", device_line(&d));
    }
}

pub fn devices(v: &Value) {
    let Some(devices) = decode::<Vec<DeviceInfo>>(v) else { return };
    for d in devices {
        println!("{} {}", if d.default { "●" } else { " " }, device_line(&d));
    }
}

fn auto_pause_line(a: &AutoPauseInfo) -> String {
    if !a.enabled {
        return "off".into();
    }
    let player = a.player_name.clone().or(a.player.clone()).unwrap_or_else(|| "no player".into());
    let mut s = format!("on · {player}");
    if a.paused_by_us {
        s.push_str(" (paused by Mixbar)");
    } else if !a.player_running {
        s.push_str(" (not running)");
    }
    if let Some(e) = &a.last_error {
        s.push_str(&format!("\n  ! {e}"));
    }
    s
}

pub fn auto_pause(v: &Value) {
    if let Some(a) = decode::<AutoPauseInfo>(v) {
        println!("Auto-pause: {}", auto_pause_line(&a));
        if a.enabled {
            println!("  pause after {} ms, resume within {} ms", a.pause_delay_ms, a.max_unpause_delay_ms);
        }
    }
}

pub fn players(v: &Value) {
    let Some(players) = decode::<Vec<PlayerInfo>>(v) else { return };
    for p in players {
        let state = if p.running { "running" } else if p.installed { "installed" } else { "" };
        println!("  {:<10} {:<24} {state}", p.name, p.bundle_id);
    }
}

pub fn recording(v: &Value) {
    if let Some(r) = decode::<RecordingInfo>(v) {
        let dropped = if r.dropped_frames > 0 { format!(" ({} frames dropped)", r.dropped_frames) } else { String::new() };
        println!("Saved {:.1}s to {}{dropped}", r.seconds, r.path);
    }
}

pub fn status(v: &Value) {
    let Some(s) = decode::<Status>(v) else { return };
    match &s.output {
        Some(d) => println!("Output      {}", device_line(d)),
        None => println!("Output      none"),
    }
    println!("Auto-pause  {}", auto_pause_line(&s.auto_pause));
    if s.audio_capture == mixbar_core::protocol::Permission::Denied {
        println!("Permission  denied: allow Mixbar under System Settings › Privacy & Security › Screen & System Audio Recording");
    }
    if let Some(r) = &s.recording {
        println!("Recording   {:.0}s → {}", r.seconds, r.path);
    }
    let interesting: Vec<AppInfo> =
        s.apps.into_iter().filter(|a| a.playing || a.volume != 100 || a.muted || a.pan != 0 || a.error.is_some()).collect();
    println!();
    if interesting.is_empty() {
        println!("Nothing is playing and every app is at 100%. (`mixbar apps` lists everything.)");
    } else {
        app_rows(&interesting, false);
    }
}
