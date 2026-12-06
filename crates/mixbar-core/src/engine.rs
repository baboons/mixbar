//! The engine: keeps an up-to-date picture of which apps are making sound, maintains a tap
//! route for every app whose volume differs from 100%, runs auto-pause, and answers requests.
//!
//! Lifecycle of a route for an app with custom settings:
//!
//! 1. While the app has audio-server process objects, a tap with `CATapMuted` exists on them.
//!    The app is therefore silent unless Mixbar plays it back; muting costs nothing more.
//! 2. When the app starts producing output (`kAudioProcessPropertyIsRunningOutput`, which we
//!    listen to) the route's IOProc starts and plays the tap through the output device with the
//!    route's gain and pan.
//! 3. A few seconds after the app goes quiet the IOProc stops again, so Mixbar never keeps the
//!    output device (and the "audio is playing, don't sleep" assertion) alive on its own.
//! 4. Settings back to defaults, the app quitting, or the output device changing tears the route
//!    down (and, for the device change, rebuilds it on the new device).

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};

use crate::apps::{self, AppIdentity, Resolver};
use crate::autopause::{AUDIBLE_THRESHOLD, Action, AutoPause};
use crate::dsp::{Meter, PeakMeter, Playback, RouteControl, volume_to_gain};
use crate::hal::{self, Device};
use crate::permission::{self, Permission};
use crate::players::{self, PLAYERS, Player};
use crate::protocol::*;
use crate::record::{self, Recording};
use crate::settings::{AppSetting, Settings};
use crate::sys::*;
use crate::tap::{Mute, ProcessTap, TapSession, TapTarget};
use crate::{MAX_APP_VOLUME, VERSION};

const TICK: Duration = Duration::from_millis(150);
const FULL_RECONCILE: Duration = Duration::from_secs(1);
const IDLE_STOP: Duration = Duration::from_secs(3);
const ROUTE_RETRY: Duration = Duration::from_secs(10);
const SAVE_DEBOUNCE: Duration = Duration::from_millis(400);
/// An app counts as playing if it made a sound (above -80 dBFS) within this long. Bridges the
/// gaps between words and tracks so rows don't flicker.
const SOUND_HOLD: Duration = Duration::from_secs(3);
const SOUND_THRESHOLD: f32 = 0.0001;

const PERMISSION_DENIED: &str = "Mixbar isn't allowed to capture app audio. Turn it on in System Settings › Privacy & Security › Screen & System Audio Recording.";

enum Event {
    Changed,
    Shutdown,
}

enum PlayerJob {
    Pause(&'static Player),
    Resume(&'static Player),
}

enum PlayerResult {
    Paused(Result<bool>),
    Resumed(Result<bool>),
}

#[derive(Clone, Debug)]
struct AppEntry {
    identity: AppIdentity,
    pids: Vec<i32>,
    objects: Vec<AudioObjectID>,
    playing: bool,
    /// Every output device the app's playing processes use (normally just the default one).
    devices: Vec<AudioObjectID>,
}

struct Route {
    session: TapSession,
    control: Arc<RouteControl>,
    objects: Vec<AudioObjectID>,
    idle_since: Option<Instant>,
    level: f32,
}

/// A listen-only tap on one app that has an output stream open but isn't routed, so we know
/// whether it's actually making sound (games and call apps keep silent streams open).
struct AppMeter {
    _session: TapSession,
    peak: Arc<PeakMeter>,
    objects: Vec<AudioObjectID>,
    output_uid: String,
}

struct MeterSession {
    _session: TapSession,
    peak: Arc<PeakMeter>,
    excluded: Vec<AudioObjectID>,
    output_uid: String,
}

/// Identifies the app a request is about, whether or not it is running.
#[derive(Clone, Debug)]
struct Target {
    key: String,
    name: String,
}

struct State {
    settings: Settings,
    settings_path: PathBuf,
    dirty_since: Option<Instant>,
    resolver: Resolver,
    apps: Vec<AppEntry>,
    self_objects: Vec<AudioObjectID>,
    output: Option<Device>,
    routes: HashMap<String, Route>,
    route_errors: HashMap<String, (String, Instant)>,
    /// When each app was last seen playing (since Mixbar started), for sorting by activity.
    last_played: HashMap<String, Instant>,
    app_meters: HashMap<String, AppMeter>,
    app_meter_errors: HashMap<String, Instant>,
    /// When each app last made a sound, from its route or meter.
    last_sound: HashMap<String, Instant>,
    meter: Option<MeterSession>,
    meter_error: Option<(String, Instant)>,
    autopause: AutoPause,
    autopause_error: Option<String>,
    player_jobs: Sender<PlayerJob>,
    player_results: Receiver<PlayerResult>,
    recording: Option<Recording>,
    permission: Permission,
    listened: HashSet<AudioObjectID>,
    listener_context: usize,
}

pub struct Engine {
    state: Mutex<State>,
    events: Sender<Event>,
}

unsafe extern "C" fn on_property_changed(
    _object: AudioObjectID,
    _count: u32,
    _addresses: *const AudioObjectPropertyAddress,
    context: *mut c_void,
) -> OSStatus {
    let events = unsafe { &*(context as *const Sender<Event>) };
    let _ = events.send(Event::Changed);
    0
}

const SYSTEM_LISTENS: [u32; 3] =
    [kAudioHardwarePropertyDefaultOutputDevice, kAudioHardwarePropertyDevices, kAudioHardwarePropertyProcessObjectList];

impl Engine {
    /// Starts the engine and its background thread. Settings are loaded from `settings_path`.
    pub fn start(settings_path: &Path) -> Result<Arc<Engine>> {
        hal::use_private_notification_thread();
        let settings = Settings::load(settings_path);
        let (events, event_rx) = mpsc::channel();
        let (player_jobs, job_rx) = mpsc::channel();
        let (result_tx, player_results) = mpsc::channel();
        thread::Builder::new().name("mixbar-player".into()).spawn(move || player_worker(job_rx, result_tx))?;

        // Leaked on purpose: HAL listeners may fire until the process exits.
        let listener_context = Box::into_raw(Box::new(events.clone())) as usize;
        for selector in SYSTEM_LISTENS {
            // SAFETY: the context is a leaked `Sender`, valid for the life of the process.
            unsafe { hal::add_listener(kAudioObjectSystemObject, hal::global(selector), on_property_changed, listener_context as *mut c_void)? };
        }

        let engine = Arc::new(Engine {
            state: Mutex::new(State {
                settings,
                settings_path: settings_path.to_owned(),
                dirty_since: None,
                resolver: Resolver::default(),
                apps: Vec::new(),
                self_objects: Vec::new(),
                output: None,
                routes: HashMap::new(),
                route_errors: HashMap::new(),
                last_played: HashMap::new(),
                app_meters: HashMap::new(),
                app_meter_errors: HashMap::new(),
                last_sound: HashMap::new(),
                meter: None,
                meter_error: None,
                autopause: AutoPause::default(),
                autopause_error: None,
                player_jobs,
                player_results,
                recording: None,
                permission: permission::audio_capture(),
                listened: HashSet::new(),
                listener_context,
            }),
            events,
        });
        engine.lock().reconcile();
        let worker = engine.clone();
        thread::Builder::new().name("mixbar-engine".into()).spawn(move || worker.run(event_rx))?;
        log::info!("mixbar engine {VERSION} started");
        Ok(engine)
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn run(&self, events: Receiver<Event>) {
        let mut last_full = Instant::now();
        loop {
            let mut changed = match events.recv_timeout(TICK) {
                Ok(Event::Changed) => true,
                Ok(Event::Shutdown) | Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => false,
            };
            while let Ok(e) = events.try_recv() {
                match e {
                    Event::Changed => changed = true,
                    Event::Shutdown => return,
                }
            }
            let mut st = self.lock();
            if changed || last_full.elapsed() >= FULL_RECONCILE {
                st.reconcile();
                last_full = Instant::now();
            }
            st.tick();
        }
    }

    pub fn handle(&self, request: Request) -> Response {
        let mut st = self.lock();
        match st.handle(request) {
            Ok(v) => Response::ok(v),
            Err(e) => Response::err(format!("{e:#}")),
        }
    }

    pub fn handle_json(&self, line: &str) -> String {
        let response = match serde_json::from_str::<Request>(line) {
            Ok(req) => self.handle(req),
            Err(e) => Response::err(format!("invalid request: {e}")),
        };
        serde_json::to_string(&response).unwrap_or_else(|e| format!(r#"{{"ok":false,"error":"{e}"}}"#))
    }

    /// Tears down every tap (instantly restoring apps' own audio), finishes any recording and
    /// saves settings. The engine is unusable afterwards.
    pub fn shutdown(&self) {
        let _ = self.events.send(Event::Shutdown);
        let mut st = self.lock();
        st.routes.clear();
        st.app_meters.clear();
        st.meter = None;
        if let Some(rec) = st.recording.take() {
            let _ = rec.finish();
        }
        if st.autopause.paused_by_us
            && let Some(p) = st.selected_player() {
                let _ = p.resume_if_paused();
            }
        st.save_now();
        for selector in SYSTEM_LISTENS {
            // SAFETY: same listener and context as registered in `Engine::start`.
            unsafe { hal::remove_listener(kAudioObjectSystemObject, hal::global(selector), on_property_changed, st.listener_context as *mut c_void) };
        }
        log::info!("mixbar engine stopped");
    }
}

fn player_worker(jobs: Receiver<PlayerJob>, results: Sender<PlayerResult>) {
    for job in jobs {
        let result = match job {
            PlayerJob::Pause(p) => PlayerResult::Paused(p.pause_if_playing()),
            PlayerJob::Resume(p) => PlayerResult::Resumed(p.resume_if_paused()),
        };
        if results.send(result).is_err() {
            return;
        }
    }
}

impl State {
    // -----------------------------------------------------------------------------------------
    // Keeping up with the system
    // -----------------------------------------------------------------------------------------

    fn reconcile(&mut self) {
        let me = std::process::id() as i32;
        let mut by_key: HashMap<String, AppEntry> = HashMap::new();
        let mut seen_objects = HashSet::new();
        self.self_objects.clear();

        for p in hal::audio_processes() {
            seen_objects.insert(p.object);
            if p.pid == me {
                self.self_objects.push(p.object);
                continue;
            }
            self.listen_to_process(p.object);
            let Some(identity) = self.resolver.identity(p.pid) else { continue };
            let entry = by_key.entry(identity.key.clone()).or_insert_with(|| AppEntry {
                identity,
                pids: Vec::new(),
                objects: Vec::new(),
                playing: false,
                devices: Vec::new(),
            });
            entry.objects.push(p.object);
            if !entry.pids.contains(&p.pid) {
                entry.pids.push(p.pid);
            }
            entry.playing |= p.running_output;
            for d in p.output_devices {
                if !entry.devices.contains(&d) {
                    entry.devices.push(d);
                }
            }
        }
        for (pid, identity) in self.resolver.running_apps() {
            let entry = by_key.entry(identity.key.clone()).or_insert_with(|| AppEntry {
                identity,
                pids: Vec::new(),
                objects: Vec::new(),
                playing: false,
                devices: Vec::new(),
            });
            if !entry.pids.contains(&pid) {
                entry.pids.push(pid);
            }
        }

        // Process objects die with their process; forget their listeners.
        let context = self.listener_context as *mut c_void;
        self.listened.retain(|object| {
            let alive = seen_objects.contains(object);
            if !alive {
                // SAFETY: same listener and context as registered in `listen_to_process`.
                unsafe { hal::remove_listener(*object, hal::global(kAudioProcessPropertyIsRunningOutput), on_property_changed, context) };
            }
            alive
        });

        let mut apps: Vec<AppEntry> = by_key.into_values().collect();
        for a in &mut apps {
            a.objects.sort_unstable();
            a.pids.sort_unstable();
        }
        apps.sort_by(|a, b| b.playing.cmp(&a.playing).then_with(|| a.identity.name.to_lowercase().cmp(&b.identity.name.to_lowercase())));
        self.apps = apps;
        self.output = hal::default_output_device().and_then(hal::device).ok();
        self.permission = permission::audio_capture();

        self.sync_routes();

        self.sync_app_meters();
        self.sync_meter();
    }

    fn listen_to_process(&mut self, object: AudioObjectID) {
        if self.listened.insert(object) {
            let addr = hal::global(kAudioProcessPropertyIsRunningOutput);
            // SAFETY: the context is a leaked `Sender`, valid for the life of the process.
            let added = unsafe { hal::add_listener(object, addr, on_property_changed, self.listener_context as *mut c_void) };
            if added.is_err() {
                self.listened.remove(&object);
            }
        }
    }

    fn sync_routes(&mut self) {
        let Some(output) = self.output.clone() else {
            self.routes.clear();
            return;
        };
        if self.permission == Permission::Denied {
            // A tap would mute the app while delivering us only silence; leave apps alone.
            self.routes.clear();
            let now = Instant::now();
            for (key, setting) in &self.settings.apps {
                if !setting.is_default() {
                    self.route_errors.insert(key.clone(), (PERMISSION_DENIED.to_owned(), now));
                }
            }
            return;
        }
        self.route_errors.retain(|_, (e, _)| e != PERMISSION_DENIED);
        let desired: HashMap<&str, &AppEntry> = self
            .apps
            .iter()
            .filter(|a| !a.objects.is_empty())
            .filter(|a| self.settings.apps.get(&a.identity.key).is_some_and(|s| !s.is_default()))
            .map(|a| (a.identity.key.as_str(), a))
            .collect();
        // Play each app back on the device it chose itself, if it is using exactly one other
        // than the default (e.g. music on external speakers while calls use headphones).
        let targets: HashMap<&str, Device> = desired
            .iter()
            .map(|(key, entry)| {
                let own = match entry.devices.as_slice() {
                    [d] if *d != output.id => hal::device(*d)
                        .ok()
                        .filter(|d| d.output_channels > 0 && !d.uid.starts_with(crate::tap::AGGREGATE_UID_PREFIX)),
                    _ => None,
                };
                (*key, own.unwrap_or_else(|| output.clone()))
            })
            .collect();

        self.routes.retain(|key, route| {
            let keep = desired.get(key.as_str()).is_some_and(|a| a.objects == route.objects)
                && targets.get(key.as_str()).is_some_and(|d| d.uid == route.session.output_uid);
            if !keep {
                log::info!("removing route for {key}");
            }
            keep
        });

        let now = Instant::now();
        for (key, entry) in &desired {
            let setting = &self.settings.apps[*key];
            if !self.routes.contains_key(*key) {
                if self.route_errors.get(*key).is_some_and(|(_, at)| at.elapsed() < ROUTE_RETRY) {
                    continue;
                }
                let device = &targets[*key];
                match create_route(entry, setting, device) {
                    Ok(route) => {
                        log::info!("routing {} ({} processes) through {}", entry.identity.name, entry.objects.len(), device.name);
                        self.route_errors.remove(*key);
                        self.routes.insert(key.to_string(), route);
                    }
                    Err(err) => {
                        log::error!("could not route {}: {err:#}", entry.identity.name);
                        self.route_errors.insert(key.to_string(), (format!("{err:#}"), now));
                        continue;
                    }
                }
            }
            let route = self.routes.get_mut(*key).expect("route exists");
            let audible = !setting.muted && setting.volume > 0;
            route.control.gain.store(if audible { volume_to_gain(setting.volume) } else { 0.0 });
            route.control.pan.store(setting.pan as f32 / 100.0);
            // Keeps running while muted (at zero gain) so we can still tell the app is playing.
            if entry.playing {
                route.idle_since = None;
                if !route.session.io.is_running()
                    && let Err(err) = route.session.io.start() {
                        log::error!("could not start playback for {}: {err:#}", entry.identity.name);
                        self.route_errors.insert(key.to_string(), (format!("{err:#}"), now));
                    }
            } else if route.session.io.is_running() {
                match route.idle_since {
                    None => route.idle_since = Some(now),
                    Some(since) if since.elapsed() >= IDLE_STOP => {
                        route.session.io.stop();
                        route.idle_since = None;
                    }
                    Some(_) => {}
                }
            }
        }
    }

    /// Meters apps that have an output stream open but no route.
    fn sync_app_meters(&mut self) {
        let output = match &self.output {
            Some(o) if self.permission != Permission::Denied => o.clone(),
            _ => {
                self.app_meters.clear();
                return;
            }
        };
        // Clock each meter from the device the app plays to, so no idle device gets woken up.
        let desired: HashMap<&str, (&AppEntry, Device)> = self
            .apps
            .iter()
            .filter(|a| a.playing && !self.routes.contains_key(&a.identity.key))
            .map(|a| (a.identity.key.as_str(), (a, own_device(a).unwrap_or_else(|| output.clone()))))
            .collect();
        self.app_meters.retain(|key, m| {
            desired.get(key.as_str()).is_some_and(|(a, d)| a.objects == m.objects && d.uid == m.output_uid)
        });
        self.app_meter_errors.retain(|_, at| at.elapsed() < ROUTE_RETRY);
        for (key, (entry, device)) in desired {
            if self.app_meters.contains_key(key) || self.app_meter_errors.contains_key(key) {
                continue;
            }
            match create_app_meter(entry, &device) {
                Ok(m) => {
                    self.app_meters.insert(key.to_owned(), m);
                }
                Err(err) => {
                    log::warn!("could not meter {}: {err:#}", entry.identity.name);
                    self.app_meter_errors.insert(key.to_owned(), Instant::now());
                }
            }
        }
    }

    /// Whether an app is making sound right now. Measured where possible; otherwise an open
    /// output stream is the best we know.
    fn is_audible(&self, entry: &AppEntry) -> bool {
        if !entry.playing {
            return false;
        }
        let key = &entry.identity.key;
        let measured = self.routes.contains_key(key) || self.app_meters.contains_key(key);
        if !measured {
            return true;
        }
        self.last_sound.get(key).is_some_and(|t| t.elapsed() < SOUND_HOLD)
    }

    fn selected_player(&self) -> Option<&'static Player> {
        let cfg = &self.settings.auto_pause;
        if !cfg.enabled {
            return None;
        }
        cfg.player.as_deref().and_then(players::find)
    }

    fn app_by_bundle(&self, bundle_id: &str) -> Option<&AppEntry> {
        self.apps.iter().find(|a| a.identity.bundle_id.as_deref() == Some(bundle_id))
    }

    /// The auto-pause meter is a global tap of everything except Mixbar, the music player and
    /// muted apps. It only runs while the player is playing (or paused by us).
    fn sync_meter(&mut self) {
        if self.permission == Permission::Denied && self.selected_player().is_some() {
            self.meter = None;
            self.autopause_error = Some(PERMISSION_DENIED.to_owned());
            return;
        }
        let Some(player) = self.selected_player() else {
            self.meter = None;
            if self.autopause.paused_by_us || self.autopause.is_audible() {
                self.autopause.reset();
            }
            return;
        };
        let (player_running, player_playing, player_objects) = match self.app_by_bundle(player.bundle_id) {
            Some(e) => (!e.pids.is_empty(), e.playing, e.objects.clone()),
            None => (false, false, Vec::new()),
        };
        if !player_running && self.autopause.paused_by_us {
            self.autopause.reset();
        }
        let needed = player_playing || self.autopause.paused_by_us;
        let Some(output) = self.output.clone().filter(|_| needed) else {
            self.meter = None;
            return;
        };

        let mut excluded = self.self_objects.clone();
        excluded.extend(player_objects);
        for a in &self.apps {
            if self.settings.apps.get(&a.identity.key).is_some_and(|s| s.muted || s.volume == 0) {
                excluded.extend(&a.objects);
            }
        }
        excluded.sort_unstable();
        excluded.dedup();
        if let Some(m) = &self.meter
            && m.excluded == excluded && m.output_uid == output.uid {
                return;
            }
        if self.meter_error.as_ref().is_some_and(|(_, at)| at.elapsed() < ROUTE_RETRY) {
            return;
        }
        self.meter = None;
        match create_meter(&excluded, &output) {
            Ok(m) => {
                self.meter = Some(m);
                self.meter_error = None;
            }
            Err(err) => {
                log::error!("could not start auto-pause meter: {err:#}");
                self.autopause_error = Some(format!("{err:#}"));
                self.meter_error = Some((format!("{err:#}"), Instant::now()));
            }
        }
    }

    fn tick(&mut self) {
        while let Ok(result) = self.player_results.try_recv() {
            match result {
                PlayerResult::Paused(Ok(paused)) => {
                    if !paused {
                        // The player wasn't actually playing; nothing to resume later.
                        self.autopause.paused_by_us = false;
                    }
                    self.autopause_error = None;
                }
                PlayerResult::Resumed(Ok(_)) => self.autopause_error = None,
                PlayerResult::Paused(Err(e)) | PlayerResult::Resumed(Err(e)) => {
                    log::warn!("music player control failed: {e:#}");
                    self.autopause.paused_by_us = false;
                    self.autopause_error = Some(format!("{e:#}"));
                }
            }
        }

        let player_key = self.selected_player().map(|p| p.bundle_id);
        let mut other_peak: f32 = 0.0;
        let now = Instant::now();
        for (key, route) in &mut self.routes {
            let peak = route.control.peak.take();
            route.level = peak.max(route.level * 0.6);
            if Some(key.as_str()) != player_key {
                other_peak = other_peak.max(peak);
            }
            if route.control.source_peak.take() > SOUND_THRESHOLD {
                self.last_sound.insert(key.clone(), now);
            }
        }
        for (key, meter) in &self.app_meters {
            if meter.peak.take() > SOUND_THRESHOLD {
                self.last_sound.insert(key.clone(), now);
            }
        }
        let audible: Vec<String> =
            self.apps.iter().filter(|a| self.is_audible(a)).map(|a| a.identity.key.clone()).collect();
        for key in audible {
            self.last_played.insert(key, now);
        }
        if let Some(rec) = &mut self.recording {
            rec.update_level();
        }

        if let (Some(meter), Some(player)) = (&self.meter, self.selected_player()) {
            let level = meter.peak.take().max(other_peak);
            let cfg = self.settings.auto_pause.clone();
            match self.autopause.update(Instant::now(), level > AUDIBLE_THRESHOLD, &cfg) {
                Some(Action::Pause) => {
                    log::info!("other audio playing: pausing {}", player.name);
                    let _ = self.player_jobs.send(PlayerJob::Pause(player));
                }
                Some(Action::Resume) => {
                    log::info!("other audio stopped: resuming {}", player.name);
                    let _ = self.player_jobs.send(PlayerJob::Resume(player));
                }
                None => {}
            }
        } else if self.autopause.is_audible() && !self.autopause.paused_by_us {
            self.autopause.reset();
        }

        if self.dirty_since.is_some_and(|t| t.elapsed() >= SAVE_DEBOUNCE) {
            self.save_now();
        }
    }

    fn mark_dirty(&mut self) {
        self.dirty_since.get_or_insert_with(Instant::now);
    }

    fn save_now(&mut self) {
        if self.dirty_since.take().is_some()
            && let Err(err) = self.settings.save(&self.settings_path) {
                log::error!("saving settings: {err:#}");
            }
    }

    // -----------------------------------------------------------------------------------------
    // Requests
    // -----------------------------------------------------------------------------------------

    fn handle(&mut self, request: Request) -> Result<Value> {
        Ok(match request {
            Request::Ping => json!({ "pong": true, "version": VERSION }),
            Request::Status => serde_json::to_value(self.status())?,
            Request::Apps { all } => serde_json::to_value(self.apps_info(all))?,
            Request::GetApp { app } => {
                let t = self.resolve(&app)?;
                serde_json::to_value(self.target_info(&t))?
            }
            Request::SetVolume { app, volume } => {
                let t = self.resolve(&app)?;
                self.update_app(&t, |s| s.volume = volume.min(MAX_APP_VOLUME))?
            }
            Request::AdjustVolume { app, delta } => {
                let t = self.resolve(&app)?;
                self.update_app(&t, |s| {
                    s.volume = (s.volume as i32 + delta).clamp(0, MAX_APP_VOLUME as i32) as u16;
                    if delta > 0 {
                        s.muted = false;
                    }
                })?
            }
            Request::SetMute { app, muted } => {
                let t = self.resolve(&app)?;
                self.update_app(&t, |s| s.muted = muted.unwrap_or(!s.muted))?
            }
            Request::SetPan { app, pan } => {
                let t = self.resolve(&app)?;
                self.update_app(&t, |s| s.pan = pan.clamp(-100, 100))?
            }
            Request::Reset { app: Some(app) } => {
                let t = self.resolve(&app)?;
                self.update_app(&t, |s| *s = AppSetting::new(s.name.clone()))?
            }
            Request::Reset { app: None } => {
                self.settings.apps.clear();
                self.mark_dirty();
                self.sync_routes();
                self.sync_app_meters();
                self.sync_meter();
                serde_json::to_value(self.apps_info(false))?
            }
            Request::Devices => serde_json::to_value(self.devices())?,
            Request::SetOutput { device } => {
                let d = self.resolve_device(&device)?;
                hal::set_default_output_device(d.id)?;
                self.reconcile();
                serde_json::to_value(device_info(&d, true))?
            }
            Request::SetSystemVolume { volume } => self.set_system_volume(volume.min(100) as i32)?,
            Request::AdjustSystemVolume { delta } => {
                let current = self.output.as_ref().and_then(|d| hal::main_volume(d.id)).unwrap_or(0.0);
                self.set_system_volume((current * 100.0).round() as i32 + delta)?
            }
            Request::SetSystemMute { muted } => {
                let d = self.output.clone().context("there is no output device")?;
                let target = muted.unwrap_or_else(|| !hal::is_muted(d.id).unwrap_or(false));
                hal::set_muted(d.id, target)?;
                serde_json::to_value(device_info(&d, true))?
            }
            Request::AutoPause { enabled, player, pause_delay_ms, max_unpause_delay_ms } => {
                self.configure_auto_pause(enabled, player, pause_delay_ms, max_unpause_delay_ms)?;
                serde_json::to_value(self.auto_pause_info())?
            }
            Request::Players => serde_json::to_value(self.players())?,
            Request::RecordStart { path, app } => {
                if self.permission == Permission::Denied {
                    bail!(PERMISSION_DENIED);
                }
                if self.recording.is_some() {
                    bail!("already recording; stop the current recording first");
                }
                let output = self.output.clone().context("there is no output device to clock the recording")?;
                let source = match app {
                    Some(spec) => {
                        let t = self.resolve(&spec)?;
                        let entry = self.apps.iter().find(|a| a.identity.key == t.key);
                        let processes = entry.map(|e| e.objects.clone()).unwrap_or_default();
                        if processes.is_empty() {
                            bail!("{} has not played any audio yet, so there is nothing to record", t.name);
                        }
                        record::Source::App { name: t.name, processes }
                    }
                    None => {
                        let mut exclude = self.self_objects.clone();
                        for a in &self.apps {
                            if self.settings.apps.get(&a.identity.key).is_some_and(|s| s.muted || s.volume == 0) {
                                exclude.extend(&a.objects);
                            }
                        }
                        record::Source::System { exclude }
                    }
                };
                let rec = Recording::start(Path::new(&path), source, &output)?;
                let info = rec.info();
                self.recording = Some(rec);
                serde_json::to_value(info)?
            }
            Request::RecordStop => {
                let rec = self.recording.take().context("not recording")?;
                serde_json::to_value(rec.finish()?)?
            }
        })
    }

    fn update_app(&mut self, target: &Target, change: impl FnOnce(&mut AppSetting)) -> Result<Value> {
        let setting = self.settings.apps.entry(target.key.clone()).or_insert_with(|| AppSetting::new(&target.name));
        setting.name = target.name.clone();
        change(setting);
        if setting.is_default() {
            self.settings.apps.remove(&target.key);
        }
        self.route_errors.remove(&target.key);
        self.mark_dirty();
        self.sync_routes();
        self.sync_app_meters();
        self.sync_meter();
        Ok(serde_json::to_value(self.target_info(target))?)
    }

    fn set_system_volume(&mut self, percent: i32) -> Result<Value> {
        let d = self.output.clone().context("there is no output device")?;
        let percent = percent.clamp(0, 100);
        hal::set_main_volume(d.id, percent as f32 / 100.0)?;
        if percent > 0 && hal::is_muted(d.id) == Some(true) {
            let _ = hal::set_muted(d.id, false);
        }
        Ok(serde_json::to_value(device_info(&d, true))?)
    }

    fn configure_auto_pause(
        &mut self,
        enabled: Option<bool>,
        player: Option<String>,
        pause_delay_ms: Option<u64>,
        max_unpause_delay_ms: Option<u64>,
    ) -> Result<()> {
        let mut cfg = self.settings.auto_pause.clone();
        if let Some(p) = player {
            let found = players::find(&p).with_context(|| {
                let names: Vec<_> = PLAYERS.iter().map(|p| p.name).collect();
                format!("unsupported music player '{p}' (supported: {})", names.join(", "))
            })?;
            cfg.player = Some(found.bundle_id.to_owned());
        }
        if let Some(e) = enabled {
            cfg.enabled = e;
        }
        if cfg.enabled && cfg.player.is_none() {
            // Pick the first supported player that is installed, preferring a running one.
            let running = PLAYERS.iter().find(|p| self.app_by_bundle(p.bundle_id).is_some());
            let installed = || PLAYERS.iter().find(|p| self.resolver.find_installed(p.bundle_id).is_some());
            let chosen = running.or_else(installed).context("no supported music player is installed; pass a player")?;
            cfg.player = Some(chosen.bundle_id.to_owned());
        }
        if let Some(ms) = pause_delay_ms {
            cfg.pause_delay_ms = ms.min(10_000);
        }
        if let Some(ms) = max_unpause_delay_ms {
            cfg.max_unpause_delay_ms = ms.min(10_000);
        }
        if cfg != self.settings.auto_pause {
            if !cfg.enabled || cfg.player != self.settings.auto_pause.player {
                self.autopause.reset();
            }
            self.settings.auto_pause = cfg;
            self.autopause_error = None;
            self.mark_dirty();
            self.sync_meter();
        }
        Ok(())
    }

    // -----------------------------------------------------------------------------------------
    // Lookups
    // -----------------------------------------------------------------------------------------

    fn resolve(&mut self, spec: &str) -> Result<Target> {
        let spec = spec.trim();
        if spec.is_empty() {
            bail!("no app given");
        }
        let lower = spec.to_lowercase();
        if matches!(lower.as_str(), "frontmost" | "front" | "focused" | "@front") {
            let bundle = apps::frontmost_bundle_id().context("could not determine the frontmost app")?;
            return self.resolve(&bundle);
        }
        let target = |a: &AppEntry| Target { key: a.identity.key.clone(), name: a.identity.name.clone() };

        if let Some(a) = self.apps.iter().find(|a| {
            a.identity.key.eq_ignore_ascii_case(spec) || a.identity.bundle_id.as_deref().is_some_and(|b| b.eq_ignore_ascii_case(spec))
        }) {
            return Ok(target(a));
        }
        if let Some(a) = self.apps.iter().find(|a| a.identity.name.to_lowercase() == lower) {
            return Ok(target(a));
        }
        if let Ok(pid) = spec.parse::<i32>()
            && let Some(a) = self.apps.iter().find(|a| a.pids.contains(&pid)) {
                return Ok(target(a));
            }
        if let Some((key, s)) = self.settings.apps.iter().find(|(k, s)| k.eq_ignore_ascii_case(spec) || s.name.to_lowercase() == lower) {
            return Ok(Target { key: key.clone(), name: s.name.clone() });
        }
        let mut partial: Vec<&AppEntry> = self.apps.iter().filter(|a| a.identity.name.to_lowercase().contains(&lower)).collect();
        if partial.len() > 1 {
            let user_facing: Vec<&AppEntry> = partial.iter().copied().filter(|a| !a.identity.system).collect();
            if !user_facing.is_empty() {
                partial = user_facing;
            }
        }
        if partial.len() > 1 {
            let playing: Vec<&AppEntry> = partial.iter().copied().filter(|a| a.playing).collect();
            if playing.len() == 1 {
                partial = playing;
            }
        }
        match partial.len() {
            1 => return Ok(target(partial[0])),
            n if n > 1 => {
                let names: Vec<&str> = partial.iter().map(|a| a.identity.name.as_str()).take(8).collect();
                bail!("'{spec}' matches several apps: {}", names.join(", "));
            }
            _ => {}
        }
        if let Some(identity) = self.resolver.find_installed(spec) {
            return Ok(Target { key: identity.key, name: identity.name });
        }
        Err(anyhow!("no app matching '{spec}'"))
    }

    fn resolve_device(&self, spec: &str) -> Result<Device> {
        let devices = hal::output_devices();
        let lower = spec.trim().to_lowercase();
        if let Some(d) = devices.iter().find(|d| d.uid == spec || d.id.to_string() == spec || d.name.to_lowercase() == lower) {
            return Ok(d.clone());
        }
        let partial: Vec<&Device> = devices.iter().filter(|d| d.name.to_lowercase().contains(&lower)).collect();
        match partial.as_slice() {
            [one] => Ok((*one).clone()),
            [] => {
                let names: Vec<&str> = devices.iter().map(|d| d.name.as_str()).collect();
                bail!("no output device matching '{spec}' (available: {})", names.join(", "))
            }
            many => {
                let names: Vec<&str> = many.iter().map(|d| d.name.as_str()).collect();
                bail!("'{spec}' matches several devices: {}", names.join(", "))
            }
        }
    }

    // -----------------------------------------------------------------------------------------
    // Reports
    // -----------------------------------------------------------------------------------------

    fn app_info_from(&self, entry: Option<&AppEntry>, key: &str) -> AppInfo {
        let setting = self.settings.apps.get(key);
        let route = self.routes.get(key);
        let (name, bundle_id, path, system) = match entry {
            Some(e) => (e.identity.name.clone(), e.identity.bundle_id.clone(), e.identity.path.clone(), e.identity.system),
            None => (
                setting.map(|s| s.name.clone()).unwrap_or_else(|| key.to_owned()),
                (!key.contains(':')).then(|| key.to_owned()),
                None,
                false,
            ),
        };
        AppInfo {
            key: key.to_owned(),
            name,
            bundle_id,
            path,
            pids: entry.map(|e| e.pids.clone()).unwrap_or_default(),
            running: entry.is_some_and(|e| !e.pids.is_empty()),
            audio: entry.is_some_and(|e| !e.objects.is_empty()),
            playing: entry.is_some_and(|e| self.is_audible(e)),
            last_played_secs: if entry.is_some_and(|e| self.is_audible(e)) {
                Some(0)
            } else {
                self.last_played.get(key).map(|t| t.elapsed().as_secs())
            },
            volume: setting.map_or(100, |s| s.volume),
            muted: setting.is_some_and(|s| s.muted),
            pan: setting.map_or(0, |s| s.pan),
            routed: route.is_some_and(|r| r.session.io.is_running()),
            level: route.map_or(0.0, |r| r.level),
            system,
            error: self.route_errors.get(key).map(|(e, _)| e.clone()),
        }
    }

    /// Info for a resolved target, keeping its display name even if it is not running.
    fn target_info(&self, target: &Target) -> AppInfo {
        let entry = self.apps.iter().find(|a| a.identity.key == target.key);
        let mut info = self.app_info_from(entry, &target.key);
        if entry.is_none() && !self.settings.apps.contains_key(&target.key) {
            info.name = target.name.clone();
        }
        info
    }

    fn apps_info(&self, all: bool) -> Vec<AppInfo> {
        let mut out: Vec<AppInfo> = self
            .apps
            .iter()
            .filter(|a| {
                let configured = self.settings.apps.contains_key(&a.identity.key);
                let has_audio = !a.objects.is_empty();
                all || a.playing || configured || (!a.identity.system && (has_audio || !a.identity.background))
            })
            .map(|a| self.app_info_from(Some(a), &a.identity.key))
            .collect();
        // Remembered settings for apps that are not running.
        for key in self.settings.apps.keys() {
            if !self.apps.iter().any(|a| &a.identity.key == key) {
                out.push(self.app_info_from(None, key));
            }
        }
        sort_by_activity(&mut out);
        out
    }

    fn devices(&self) -> Vec<DeviceInfo> {
        let default = self.output.as_ref().map(|d| d.id);
        hal::output_devices().iter().map(|d| device_info(d, Some(d.id) == default)).collect()
    }

    fn auto_pause_info(&self) -> AutoPauseInfo {
        let cfg = &self.settings.auto_pause;
        let player = cfg.player.as_deref().and_then(players::find);
        AutoPauseInfo {
            enabled: cfg.enabled,
            player: cfg.player.clone(),
            player_name: player.map(|p| p.name.to_owned()),
            player_running: player.and_then(|p| self.app_by_bundle(p.bundle_id)).is_some_and(|e| !e.pids.is_empty()),
            pause_delay_ms: cfg.pause_delay_ms,
            max_unpause_delay_ms: cfg.max_unpause_delay_ms,
            paused_by_us: self.autopause.paused_by_us,
            other_audio: self.meter.is_some() && self.autopause.is_audible(),
            last_error: self.autopause_error.clone(),
        }
    }

    fn players(&mut self) -> Vec<PlayerInfo> {
        PLAYERS
            .iter()
            .map(|p| PlayerInfo {
                bundle_id: p.bundle_id.to_owned(),
                name: p.name.to_owned(),
                running: self.app_by_bundle(p.bundle_id).is_some_and(|e| !e.pids.is_empty()),
                installed: self.app_by_bundle(p.bundle_id).is_some() || self.resolver.find_installed(p.bundle_id).is_some(),
            })
            .collect()
    }

    fn status(&self) -> Status {
        Status {
            version: VERSION.to_owned(),
            output: self.output.as_ref().map(|d| device_info(d, true)),
            apps: self.apps_info(false),
            auto_pause: self.auto_pause_info(),
            recording: self.recording.as_ref().map(|r| r.info()),
            audio_capture: self.permission,
        }
    }
}

fn device_info(d: &Device, is_default: bool) -> DeviceInfo {
    DeviceInfo {
        id: d.id,
        uid: d.uid.clone(),
        name: d.name.clone(),
        transport: d.transport_name().to_owned(),
        default: is_default,
        volume: hal::main_volume(d.id).map(|v| (v * 100.0).round() as u8),
        muted: hal::is_muted(d.id),
        output_channels: d.output_channels,
    }
}

fn create_route(entry: &AppEntry, setting: &AppSetting, output: &Device) -> Result<Route> {
    let audible = !setting.muted && setting.volume > 0;
    let control = RouteControl::new(if audible { volume_to_gain(setting.volume) } else { 0.0 }, setting.pan as f32 / 100.0);
    let name = format!("Mixbar {}", entry.identity.name);
    let tap = ProcessTap::new(&name, &entry.objects, TapTarget::Include, Mute::Always)?;
    let c = control.clone();
    let session = TapSession::new(&name, tap, output, move |layout| Playback::new(c, layout))?;
    Ok(Route { session, control, objects: entry.objects.clone(), idle_since: None, level: 0.0 })
}

/// The single real output device an app is playing to, if that's what it does.
fn own_device(entry: &AppEntry) -> Option<Device> {
    match entry.devices.as_slice() {
        [d] => hal::device(*d)
            .ok()
            .filter(|d| d.output_channels > 0 && !d.uid.starts_with(crate::tap::AGGREGATE_UID_PREFIX)),
        _ => None,
    }
}

fn create_app_meter(entry: &AppEntry, output: &Device) -> Result<AppMeter> {
    let peak = Arc::new(PeakMeter::default());
    let name = format!("Mixbar meter {}", entry.identity.name);
    let tap = ProcessTap::new(&name, &entry.objects, TapTarget::Include, Mute::No)?;
    let p = peak.clone();
    let mut session = TapSession::new(&name, tap, output, move |layout| Meter::new(p, layout))?;
    session.io.start()?;
    Ok(AppMeter { _session: session, peak, objects: entry.objects.clone(), output_uid: output.uid.clone() })
}

fn create_meter(excluded: &[AudioObjectID], output: &Device) -> Result<MeterSession> {
    let peak = Arc::new(PeakMeter::default());
    let tap = ProcessTap::new("Mixbar auto-pause", excluded, TapTarget::ExcludeGlobal, Mute::No)?;
    let p = peak.clone();
    let mut session = TapSession::new("Mixbar auto-pause", tap, output, move |layout| Meter::new(p, layout))?;
    session.io.start()?;
    Ok(MeterSession { _session: session, peak, excluded: excluded.to_vec(), output_uid: output.uid.clone() })
}

/// Playing apps first (alphabetically, so they don't jump around), then the most recently
/// played, then the rest alphabetically.
fn sort_by_activity(apps: &mut [AppInfo]) {
    apps.sort_by_cached_key(|a| (!a.playing, a.last_played_secs.unwrap_or(u64::MAX), a.name.to_lowercase()));
}


#[cfg(test)]
mod activity_tests {
    use super::*;

    fn app(name: &str, playing: bool, last_played_secs: Option<u64>) -> AppInfo {
        AppInfo {
            key: name.to_lowercase(),
            name: name.to_owned(),
            bundle_id: None,
            path: None,
            pids: vec![],
            running: true,
            audio: true,
            playing,
            last_played_secs,
            volume: 100,
            muted: false,
            pan: 0,
            routed: false,
            level: 0.0,
            system: false,
            error: None,
        }
    }

    #[test]
    fn playing_then_most_recent_then_alphabetical() {
        let mut apps = vec![
            app("Zoom", false, None),
            app("chrome", false, Some(300)),
            app("Slack", true, Some(0)),
            app("Discord", false, Some(20)),
            app("Arc", false, None),
            app("Music", true, Some(0)),
        ];
        sort_by_activity(&mut apps);
        let names: Vec<&str> = apps.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Music", "Slack", "Discord", "chrome", "Arc", "Zoom"]);
    }
}
