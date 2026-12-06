//! The "audio capture" privacy permission (System Settings › Privacy & Security › Screen &
//! System Audio Recording › System Audio Recording Only).
//!
//! Process taps silently deliver zeros when the permission is denied. Because Mixbar's taps
//! mute the app they tap, a denied permission would make every adjusted app go quiet, so the
//! engine checks first and refuses to create taps instead.
//!
//! There is no public API for this check; like other tap-based tools we ask TCC directly with
//! `TCCAccessPreflight`, loaded at runtime so a missing symbol only means "unknown".

use std::ffi::{CStr, c_char, c_void};
use std::sync::OnceLock;

use core_foundation::base::TCFType;
use core_foundation::string::{CFString, CFStringRef};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    Granted,
    Denied,
    /// Not asked yet (macOS prompts the first time a tap is used), or not determinable.
    Unknown,
}

/// Where the user can grant it.
pub const SETTINGS_URL: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy_AudioCapture";

type Preflight = unsafe extern "C" fn(CFStringRef, *const c_void) -> i64;

unsafe extern "C" {
    fn dlopen(path: *const c_char, mode: i32) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

const RTLD_NOW: i32 = 0x2;

fn preflight_fn() -> Option<Preflight> {
    static FN: OnceLock<Option<usize>> = OnceLock::new();
    let addr = FN.get_or_init(|| unsafe {
        let path: &CStr = c"/System/Library/PrivateFrameworks/TCC.framework/Versions/A/TCC";
        let handle = dlopen(path.as_ptr(), RTLD_NOW);
        if handle.is_null() {
            return None;
        }
        let sym = dlsym(handle, c"TCCAccessPreflight".as_ptr());
        (!sym.is_null()).then_some(sym as usize)
    });
    addr.map(|a| unsafe { std::mem::transmute::<usize, Preflight>(a) })
}

pub fn audio_capture() -> Permission {
    let Some(preflight) = preflight_fn() else { return Permission::Unknown };
    let service = CFString::from_static_string("kTCCServiceAudioCapture");
    match unsafe { preflight(service.as_concrete_TypeRef(), std::ptr::null()) } {
        0 => Permission::Granted,
        1 => Permission::Denied,
        _ => Permission::Unknown,
    }
}
