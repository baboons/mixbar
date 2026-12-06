//! `mixbar`: control Mixbar from the terminal (and from Raycast, scripts, Shortcuts, ...).

mod output;

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command as Process;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand, ValueEnum};
use mixbar_core::client::Client;
use mixbar_core::protocol::Request;
use mixbar_core::{Engine, paths, server::Server};
use serde_json::Value;

/// Bundle identifier of the menu bar app, used to launch it on demand.
const APP_BUNDLE_ID: &str = "com.baboons.mixbar";

#[derive(Parser)]
#[command(
    name = "mixbar",
    version,
    about = "Per-app volume, auto-pause and system audio recording for macOS",
    after_help = "Apps can be given by name (\"spotify\"), bundle id, PID, or `frontmost`.\nRun without a command to show the status."
)]
struct Cli {
    /// Print JSON instead of text
    #[arg(long, global = true)]
    json: bool,

    /// Engine socket [default: ~/Library/Application Support/Mixbar/mixbar.sock]
    #[arg(long, global = true, env = "MIXBAR_SOCKET", hide_env_values = true)]
    socket: Option<PathBuf>,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Output device, system volume, apps and auto-pause at a glance
    Status,
    /// List apps and their volumes
    #[command(visible_alias = "ls")]
    Apps {
        /// Include system processes and background helpers
        #[arg(short, long)]
        all: bool,
    },
    /// Show or set an app's volume: 0-200 (100 = untouched), or +N / -N to adjust
    #[command(visible_alias = "vol")]
    Volume {
        app: String,
        #[arg(allow_hyphen_values = true)]
        value: Option<String>,
    },
    /// Mute an app
    Mute { app: String },
    /// Unmute an app
    Unmute { app: String },
    /// Toggle an app's mute
    Toggle { app: String },
    /// Set an app's balance: -100 (left) to 100 (right)
    Pan {
        app: String,
        #[arg(allow_negative_numbers = true)]
        value: i16,
    },
    /// Reset an app to 100%, unmuted and centred (or every app with --all)
    Reset {
        app: Option<String>,
        #[arg(long, conflicts_with = "app")]
        all: bool,
    },
    /// List output devices
    Devices,
    /// Show or switch the output device (name, part of a name, or UID)
    Output { device: Option<String> },
    /// Show or set the output device's volume: 0-100, or +N / -N
    #[command(name = "system-volume", visible_alias = "sysvol")]
    SystemVolume {
        #[arg(allow_hyphen_values = true)]
        value: Option<String>,
    },
    /// Mute, unmute or toggle the output device
    #[command(name = "system-mute")]
    SystemMute { state: Option<Switch> },
    /// Show or configure auto-pause of your music player
    #[command(name = "autopause", visible_alias = "auto-pause")]
    AutoPause {
        state: Option<Switch>,
        /// Music player to control (see `mixbar players`)
        #[arg(long)]
        player: Option<String>,
        /// Milliseconds other audio must play before pausing
        #[arg(long, value_name = "MS")]
        pause_delay: Option<u64>,
        /// Longest wait (ms) before resuming after the other audio stops
        #[arg(long, value_name = "MS")]
        max_unpause_delay: Option<u64>,
    },
    /// List music players supported by auto-pause
    Players,
    /// Record system audio (or one app) to a WAV file until Ctrl-C or --duration
    Record {
        file: PathBuf,
        /// Record only this app
        #[arg(long)]
        app: Option<String>,
        /// Stop after this many seconds
        #[arg(short, long, value_name = "SECS")]
        duration: Option<f64>,
    },
    /// Run the audio engine headless, without the menu bar app
    Daemon {
        /// Log every route change
        #[arg(short, long)]
        verbose: bool,
    },
    /// Send a raw JSON request and print the reply
    Raw { request: String },
}

#[derive(Clone, Copy, ValueEnum)]
enum Switch {
    On,
    Off,
    Toggle,
}

fn main() {
    let cli = Cli::parse();
    if let Err(err) = run(cli) {
        eprintln!("mixbar: {err:#}");
        std::process::exit(1);
    }
}

fn run(cli: Cli) -> Result<()> {
    let socket = cli.socket.clone().unwrap_or_else(paths::socket_path);
    let command = cli.command.unwrap_or(Command::Status);
    if let Command::Daemon { verbose } = command {
        return daemon(&socket, verbose);
    }
    let mut ctx = Ctx { socket, json: cli.json, client: None };

    match command {
        Command::Status => {
            let status = ctx.call(Request::Status)?;
            ctx.print(&status, output::status);
        }
        Command::Apps { all } => {
            let apps = ctx.call(Request::Apps { all })?;
            ctx.print(&apps, |v| output::apps(v, all));
        }
        Command::Volume { app, value: None } => {
            let info = ctx.call(Request::GetApp { app })?;
            ctx.print(&info, output::app);
        }
        Command::Volume { app, value: Some(value) } => {
            let request = match parse_level(&value, 200)? {
                Level::Set(volume) => Request::SetVolume { app, volume },
                Level::Adjust(delta) => Request::AdjustVolume { app, delta },
            };
            let info = ctx.call(request)?;
            ctx.print(&info, output::app);
        }
        Command::Mute { app } => ctx.app_call(Request::SetMute { app, muted: Some(true) })?,
        Command::Unmute { app } => ctx.app_call(Request::SetMute { app, muted: Some(false) })?,
        Command::Toggle { app } => ctx.app_call(Request::SetMute { app, muted: None })?,
        Command::Pan { app, value } => ctx.app_call(Request::SetPan { app, pan: value })?,
        Command::Reset { app: None, all: false } => bail!("give an app to reset, or --all"),
        Command::Reset { app, .. } => {
            let single = app.is_some();
            let reply = ctx.call(Request::Reset { app })?;
            if single {
                ctx.print(&reply, output::app);
            } else {
                ctx.print(&reply, |_| println!("All apps reset to 100%."));
            }
        }
        Command::Devices => {
            let devices = ctx.call(Request::Devices)?;
            ctx.print(&devices, output::devices);
        }
        Command::Output { device: None } => {
            let status = ctx.call(Request::Status)?;
            ctx.print(&status["output"], output::device);
        }
        Command::Output { device: Some(device) } => {
            let d = ctx.call(Request::SetOutput { device })?;
            ctx.print(&d, output::device);
        }
        Command::SystemVolume { value: None } => {
            let status = ctx.call(Request::Status)?;
            ctx.print(&status["output"], output::device);
        }
        Command::SystemVolume { value: Some(value) } => {
            let request = match parse_level(&value, 100)? {
                Level::Set(v) => Request::SetSystemVolume { volume: v as u8 },
                Level::Adjust(delta) => Request::AdjustSystemVolume { delta },
            };
            let d = ctx.call(request)?;
            ctx.print(&d, output::device);
        }
        Command::SystemMute { state } => {
            let muted = match state {
                Some(Switch::On) => Some(true),
                Some(Switch::Off) => Some(false),
                Some(Switch::Toggle) | None => None,
            };
            let d = ctx.call(Request::SetSystemMute { muted })?;
            ctx.print(&d, output::device);
        }
        Command::AutoPause { state, player, pause_delay, max_unpause_delay } => {
            let enabled = match state {
                Some(Switch::On) => Some(true),
                Some(Switch::Off) => Some(false),
                Some(Switch::Toggle) => {
                    let current = ctx.call(Request::AutoPause { enabled: None, player: None, pause_delay_ms: None, max_unpause_delay_ms: None })?;
                    Some(!current["enabled"].as_bool().unwrap_or(false))
                }
                None => None,
            };
            let info = ctx.call(Request::AutoPause { enabled, player, pause_delay_ms: pause_delay, max_unpause_delay_ms: max_unpause_delay })?;
            ctx.print(&info, output::auto_pause);
        }
        Command::Players => {
            let players = ctx.call(Request::Players)?;
            ctx.print(&players, output::players);
        }
        Command::Record { file, app, duration } => record(&mut ctx, &file, app, duration)?,
        Command::Raw { request } => {
            let reply = ctx.client()?.send_line(&request)?;
            println!("{}", serde_json::to_string_pretty(&reply)?);
        }
        Command::Daemon { .. } => unreachable!(),
    }
    Ok(())
}

enum Level {
    Set(u16),
    Adjust(i32),
}

fn parse_level(text: &str, max: u16) -> Result<Level> {
    let t = text.trim().trim_end_matches('%');
    if let Some(rest) = t.strip_prefix('+') {
        return Ok(Level::Adjust(rest.parse().with_context(|| format!("not a number: {text}"))?));
    }
    if t.starts_with('-') {
        return Ok(Level::Adjust(t.parse().with_context(|| format!("not a number: {text}"))?));
    }
    let v: u16 = t.parse().with_context(|| format!("expected 0-{max}, +N or -N, got '{text}'"))?;
    if v > max {
        bail!("{v} is out of range (0-{max})");
    }
    Ok(Level::Set(v))
}

struct Ctx {
    socket: PathBuf,
    json: bool,
    client: Option<Client>,
}

impl Ctx {
    fn client(&mut self) -> Result<&mut Client> {
        if self.client.is_none() {
            self.client = Some(connect(&self.socket)?);
        }
        Ok(self.client.as_mut().unwrap())
    }

    fn call(&mut self, request: Request) -> Result<Value> {
        self.client()?.request(&request)?.into_result()
    }

    fn app_call(&mut self, request: Request) -> Result<()> {
        let info = self.call(request)?;
        self.print(&info, output::app);
        Ok(())
    }

    fn print(&self, value: &Value, human: impl FnOnce(&Value)) {
        if self.json {
            println!("{}", serde_json::to_string_pretty(value).unwrap_or_default());
        } else {
            human(value);
        }
    }
}

/// Connects to the engine, launching the menu bar app first if nothing is listening.
fn connect(socket: &Path) -> Result<Client> {
    match Client::connect(socket) {
        Ok(c) => return Ok(c),
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) => {}
        Err(e) => return Err(e).with_context(|| format!("connecting to {}", socket.display())),
    }
    let not_running = || {
        anyhow::anyhow!("Mixbar is not running. Open Mixbar.app, or run `mixbar daemon` in another terminal.")
    };
    if std::env::var_os("MIXBAR_NO_LAUNCH").is_some() || std::env::var_os("MIXBAR_SOCKET").is_some() {
        return Err(not_running());
    }
    let launched = Process::new("/usr/bin/open").args(["-g", "-b", APP_BUNDLE_ID]).output().is_ok_and(|o| o.status.success());
    if !launched {
        return Err(not_running());
    }
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        if let Ok(c) = Client::connect(socket) {
            return Ok(c);
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    Err(not_running())
}

fn record(ctx: &mut Ctx, file: &Path, app: Option<String>, duration: Option<f64>) -> Result<()> {
    let path = if file.is_absolute() { file.to_owned() } else { std::env::current_dir()?.join(file) };
    let info = ctx.call(Request::RecordStart { path: path.display().to_string(), app: app.clone() })?;
    let stop = Arc::new(AtomicBool::new(false));
    let s = stop.clone();
    ctrlc::set_handler(move || s.store(true, Ordering::SeqCst))?;
    if !ctx.json {
        let what = app.as_deref().unwrap_or("system audio");
        let until = duration.map(|d| format!("for {d}s")).unwrap_or_else(|| "until Ctrl-C".into());
        eprintln!("Recording {what} to {} {until}…", info["path"].as_str().unwrap_or_default());
    }
    let started = Instant::now();
    while !stop.load(Ordering::SeqCst) {
        if duration.is_some_and(|d| started.elapsed().as_secs_f64() >= d) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let info = ctx.call(Request::RecordStop)?;
    ctx.print(&info, output::recording);
    Ok(())
}

fn daemon(socket: &Path, verbose: bool) -> Result<()> {
    let level = if verbose { "debug" } else { "info" };
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or(format!("mixbar_core={level}"))).init();
    let engine = Engine::start(&paths::settings_path())?;
    let server = match Server::start(engine.clone(), socket) {
        Ok(s) => s,
        Err(e) => {
            engine.shutdown();
            return Err(e);
        }
    };
    let (tx, rx) = std::sync::mpsc::channel();
    ctrlc::set_handler(move || {
        let _ = tx.send(());
    })?;
    eprintln!("Mixbar engine running on {}. Press Ctrl-C to stop.", server.path().display());
    let _ = rx.recv();
    eprintln!("Stopping…");
    engine.shutdown();
    drop(server);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels() {
        assert!(matches!(parse_level("40", 200).unwrap(), Level::Set(40)));
        assert!(matches!(parse_level("40%", 200).unwrap(), Level::Set(40)));
        assert!(matches!(parse_level("+15", 200).unwrap(), Level::Adjust(15)));
        assert!(matches!(parse_level("-5", 200).unwrap(), Level::Adjust(-5)));
        assert!(parse_level("150", 100).is_err());
        assert!(parse_level("loud", 100).is_err());
    }

    #[test]
    fn cli_parses_negative_values() {
        let cli = Cli::try_parse_from(["mixbar", "volume", "spotify", "-10"]).unwrap();
        assert!(matches!(cli.command, Some(Command::Volume { value: Some(ref v), .. }) if v == "-10"));
        let cli = Cli::try_parse_from(["mixbar", "pan", "spotify", "-30"]).unwrap();
        assert!(matches!(cli.command, Some(Command::Pan { value: -30, .. })));
        Cli::try_parse_from(["mixbar", "--json", "apps", "--all"]).unwrap();
    }
}
