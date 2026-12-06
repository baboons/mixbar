//! C ABI used by the Swift menu bar app to host the engine in-process.
//! The matching header is `apps/macos/Sources/CMixbar/mixbar.h`.
//!
//! The app is the engine's host process (so macOS attributes the audio-capture permission to
//! Mixbar.app), and it serves the same Unix socket the CLI and Raycast connect to.

use std::ffi::{CStr, CString, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex};

use mixbar_core::client::Client;
use mixbar_core::server::Server;
use mixbar_core::{Engine, VERSION, paths};

struct Host {
    engine: Arc<Engine>,
    _server: Server,
}

static HOST: Mutex<Option<Host>> = Mutex::new(None);

fn into_c(s: String) -> *mut c_char {
    CString::new(s.replace('\0', " ")).map(CString::into_raw).unwrap_or(std::ptr::null_mut())
}

fn init_logging() {
    let dir = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default().join("Library/Logs");
    let _ = std::fs::create_dir_all(&dir);
    let mut builder = env_logger::Builder::from_env(env_logger::Env::new().filter_or("MIXBAR_LOG", "mixbar_core=info"));
    if let Ok(file) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("Mixbar.log")) {
        builder.target(env_logger::Target::Pipe(Box::new(file)));
    }
    let _ = builder.try_init();
}

fn start() -> Result<(), String> {
    let mut host = HOST.lock().map_err(|_| "engine lock poisoned".to_string())?;
    if host.is_some() {
        return Ok(());
    }
    init_logging();
    let socket = paths::socket_path();
    if Client::connect(&socket).is_ok() {
        return Err(format!(
            "Another Mixbar engine is already running (probably `mixbar daemon`). Stop it and relaunch Mixbar. Socket: {}",
            socket.display()
        ));
    }
    let engine = Engine::start(&paths::settings_path()).map_err(|e| format!("{e:#}"))?;
    match Server::start(engine.clone(), &socket) {
        Ok(server) => {
            *host = Some(Host { engine, _server: server });
            Ok(())
        }
        Err(e) => {
            engine.shutdown();
            Err(format!("{e:#}"))
        }
    }
}

/// Starts the engine and socket server. Returns NULL on success, or an error message that the
/// caller must free with `mixbar_free_string`. Calling it again while running is a no-op.
#[unsafe(no_mangle)]
pub extern "C" fn mixbar_start() -> *mut c_char {
    match catch_unwind(start) {
        Ok(Ok(())) => std::ptr::null_mut(),
        Ok(Err(e)) => into_c(e),
        Err(_) => into_c("the engine panicked while starting".into()),
    }
}

/// Handles one JSON request and returns the JSON response (free with `mixbar_free_string`).
///
/// # Safety
/// `json` must be a valid NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mixbar_request(json: *const c_char) -> *mut c_char {
    if json.is_null() {
        return into_c(r#"{"ok":false,"error":"null request"}"#.into());
    }
    let line = unsafe { CStr::from_ptr(json) }.to_string_lossy().into_owned();
    let engine = HOST.lock().ok().and_then(|h| h.as_ref().map(|h| h.engine.clone()));
    let Some(engine) = engine else {
        return into_c(r#"{"ok":false,"error":"the engine is not running"}"#.into());
    };
    match catch_unwind(AssertUnwindSafe(|| engine.handle_json(&line))) {
        Ok(reply) => into_c(reply),
        Err(_) => into_c(r#"{"ok":false,"error":"the engine panicked handling this request"}"#.into()),
    }
}

/// Frees a string returned by this library.
///
/// # Safety
/// `s` must come from `mixbar_start` or `mixbar_request`, and be freed only once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mixbar_free_string(s: *mut c_char) {
    if !s.is_null() {
        drop(unsafe { CString::from_raw(s) });
    }
}

/// Stops the engine: removes every tap (restoring apps' own audio), finishes any recording,
/// resumes a player Mixbar paused, saves settings and closes the socket.
#[unsafe(no_mangle)]
pub extern "C" fn mixbar_stop() {
    let host = HOST.lock().ok().and_then(|mut h| h.take());
    if let Some(host) = host {
        let _ = catch_unwind(AssertUnwindSafe(|| host.engine.shutdown()));
    }
}

/// The engine version, as a static NUL-terminated string.
#[unsafe(no_mangle)]
pub extern "C" fn mixbar_version() -> *const c_char {
    static V: std::sync::OnceLock<CString> = std::sync::OnceLock::new();
    V.get_or_init(|| CString::new(VERSION).unwrap()).as_ptr()
}
