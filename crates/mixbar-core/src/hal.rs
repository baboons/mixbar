//! Small safe layer over the CoreAudio HAL property API.

use std::ffi::c_void;
use std::mem::{MaybeUninit, size_of};
use std::ptr;

use anyhow::{Result, bail};
use core_foundation::base::TCFType;
use core_foundation::string::{CFString, CFStringRef};

use crate::sys::*;

/// Renders an OSStatus the way CoreAudio developers recognise it: `'!dev'` or a plain number.
pub fn status_string(status: OSStatus) -> String {
    let bytes = (status as u32).to_be_bytes();
    if bytes.iter().all(|b| b.is_ascii_graphic() || *b == b' ') {
        format!("'{}' ({status})", String::from_utf8_lossy(&bytes))
    } else {
        status.to_string()
    }
}

pub fn check(status: OSStatus, what: &str) -> Result<()> {
    if status == 0 {
        Ok(())
    } else {
        bail!("{what} failed: {}", status_string(status))
    }
}

pub const fn address(selector: u32, scope: u32) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress { mSelector: selector, mScope: scope, mElement: kAudioObjectPropertyElementMain }
}

pub const fn global(selector: u32) -> AudioObjectPropertyAddress {
    address(selector, kAudioObjectPropertyScopeGlobal)
}

pub fn has_property(object: AudioObjectID, addr: AudioObjectPropertyAddress) -> bool {
    unsafe { AudioObjectHasProperty(object, &addr) != 0 }
}

pub fn is_settable(object: AudioObjectID, addr: AudioObjectPropertyAddress) -> bool {
    let mut settable: Boolean = 0;
    let status = unsafe { AudioObjectIsPropertySettable(object, &addr, &mut settable) };
    status == 0 && settable != 0
}

/// Reads a fixed-size property. `T` must be plain old data matching the property's C type.
pub fn get<T: Copy>(object: AudioObjectID, addr: AudioObjectPropertyAddress) -> Result<T> {
    get_qualified(object, addr, &[] as &[u8])
}

pub fn get_qualified<T: Copy, Q: Copy>(object: AudioObjectID, addr: AudioObjectPropertyAddress, qualifier: &[Q]) -> Result<T> {
    let mut value = MaybeUninit::<T>::uninit();
    let mut size = size_of::<T>() as u32;
    let (qsize, qptr) = if qualifier.is_empty() {
        (0, ptr::null())
    } else {
        (size_of_val(qualifier) as u32, qualifier.as_ptr() as *const c_void)
    };
    let status = unsafe { AudioObjectGetPropertyData(object, &addr, qsize, qptr, &mut size, value.as_mut_ptr() as *mut c_void) };
    check(status, "AudioObjectGetPropertyData")?;
    if size as usize != size_of::<T>() {
        bail!("property {} returned {size} bytes, expected {}", fourcc_string(addr.mSelector), size_of::<T>());
    }
    Ok(unsafe { value.assume_init() })
}

/// Reads a variable-length array property (device lists, process lists, ...).
pub fn get_vec<T: Copy>(object: AudioObjectID, addr: AudioObjectPropertyAddress) -> Result<Vec<T>> {
    let bytes = get_bytes(object, addr)?;
    let n = bytes.len() / size_of::<T>();
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        out.push(unsafe { ptr::read_unaligned(bytes.as_ptr().add(i * size_of::<T>()) as *const T) });
    }
    Ok(out)
}

pub fn get_bytes(object: AudioObjectID, addr: AudioObjectPropertyAddress) -> Result<Vec<u8>> {
    let mut size: u32 = 0;
    let status = unsafe { AudioObjectGetPropertyDataSize(object, &addr, 0, ptr::null(), &mut size) };
    check(status, "AudioObjectGetPropertyDataSize")?;
    // Property sizes can change between the two calls; over-allocate a little.
    let mut buf = vec![0u8; size as usize + 64];
    let mut io = buf.len() as u32;
    let status = unsafe { AudioObjectGetPropertyData(object, &addr, 0, ptr::null(), &mut io, buf.as_mut_ptr() as *mut c_void) };
    check(status, "AudioObjectGetPropertyData")?;
    buf.truncate(io as usize);
    Ok(buf)
}

/// Reads a CFString property. The HAL hands these out retained, so we take ownership.
pub fn get_string(object: AudioObjectID, addr: AudioObjectPropertyAddress) -> Result<String> {
    let raw: CFStringRef = get(object, addr)?;
    if raw.is_null() {
        bail!("property {} is null", fourcc_string(addr.mSelector));
    }
    let s = unsafe { CFString::wrap_under_create_rule(raw) };
    Ok(s.to_string())
}

pub fn set<T: Copy>(object: AudioObjectID, addr: AudioObjectPropertyAddress, value: &T) -> Result<()> {
    let status = unsafe {
        AudioObjectSetPropertyData(object, &addr, 0, ptr::null(), size_of::<T>() as u32, value as *const T as *const c_void)
    };
    check(status, "AudioObjectSetPropertyData")
}

pub fn fourcc_string(code: u32) -> String {
    String::from_utf8_lossy(&code.to_be_bytes()).into_owned()
}

/// Tell the HAL to deliver notifications on its own thread instead of the main run loop.
/// The headless daemon has no run loop, and the app does not want audio callbacks on main.
pub fn use_private_notification_thread() {
    let null: *const c_void = ptr::null();
    if let Err(err) = set(kAudioObjectSystemObject, global(kAudioHardwarePropertyRunLoop), &null) {
        log::warn!("could not detach HAL notifications from the run loop: {err}");
    }
}

// ---------------------------------------------------------------------------------------------
// Devices
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Device {
    pub id: AudioObjectID,
    pub uid: String,
    pub name: String,
    pub transport: u32,
    pub output_channels: u32,
    pub input_channels: u32,
}

impl Device {
    pub fn transport_name(&self) -> &'static str {
        transport_name(self.transport)
    }
}

#[allow(non_upper_case_globals)]
pub fn transport_name(t: u32) -> &'static str {
    match t {
        kAudioDeviceTransportTypeBuiltIn => "built-in",
        kAudioDeviceTransportTypeAggregate => "aggregate",
        kAudioDeviceTransportTypeVirtual => "virtual",
        kAudioDeviceTransportTypePCI => "pci",
        kAudioDeviceTransportTypeUSB => "usb",
        kAudioDeviceTransportTypeFireWire => "firewire",
        kAudioDeviceTransportTypeBluetooth | kAudioDeviceTransportTypeBluetoothLE => "bluetooth",
        kAudioDeviceTransportTypeHDMI => "hdmi",
        kAudioDeviceTransportTypeDisplayPort => "displayport",
        kAudioDeviceTransportTypeAirPlay => "airplay",
        kAudioDeviceTransportTypeAVB => "avb",
        kAudioDeviceTransportTypeThunderbolt => "thunderbolt",
        kAudioDeviceTransportTypeContinuityCaptureWired | kAudioDeviceTransportTypeContinuityCaptureWireless => "continuity",
        _ => "unknown",
    }
}

pub fn device(id: AudioObjectID) -> Result<Device> {
    Ok(Device {
        id,
        uid: get_string(id, global(kAudioDevicePropertyDeviceUID))?,
        name: get_string(id, global(kAudioObjectPropertyName)).unwrap_or_else(|_| format!("Device {id}")),
        transport: get(id, global(kAudioDevicePropertyTransportType)).unwrap_or(0),
        output_channels: channel_count(id, kAudioObjectPropertyScopeOutput),
        input_channels: channel_count(id, kAudioObjectPropertyScopeInput),
    })
}

pub fn all_devices() -> Vec<Device> {
    let ids: Vec<AudioObjectID> = get_vec(kAudioObjectSystemObject, global(kAudioHardwarePropertyDevices)).unwrap_or_default();
    ids.into_iter().filter_map(|id| device(id).ok()).collect()
}

/// Real output devices a user would pick: has output channels and is not one of our private aggregates.
pub fn output_devices() -> Vec<Device> {
    all_devices()
        .into_iter()
        .filter(|d| d.output_channels > 0 && !d.uid.starts_with(crate::tap::AGGREGATE_UID_PREFIX))
        .collect()
}

pub fn default_output_device() -> Result<AudioObjectID> {
    let id: AudioObjectID = get(kAudioObjectSystemObject, global(kAudioHardwarePropertyDefaultOutputDevice))?;
    if id == kAudioObjectUnknown {
        bail!("there is no default output device");
    }
    Ok(id)
}

pub fn set_default_output_device(id: AudioObjectID) -> Result<()> {
    set(kAudioObjectSystemObject, global(kAudioHardwarePropertyDefaultOutputDevice), &id)?;
    // Keep alerts and UI sounds on the same device, like the Sound settings pane does.
    let _ = set(kAudioObjectSystemObject, global(kAudioHardwarePropertyDefaultSystemOutputDevice), &id);
    Ok(())
}

pub fn stream_count(id: AudioObjectID, scope: u32) -> usize {
    get_vec::<AudioObjectID>(id, address(kAudioDevicePropertyStreams, scope)).map(|v| v.len()).unwrap_or(0)
}

pub fn channel_count(id: AudioObjectID, scope: u32) -> u32 {
    let Ok(bytes) = get_bytes(id, address(kAudioDevicePropertyStreamConfiguration, scope)) else {
        return 0;
    };
    if bytes.len() < 4 {
        return 0;
    }
    // Parse the AudioBufferList by hand: u32 count, (pad), then {u32 channels, u32 size, ptr data}.
    let count = u32::from_ne_bytes(bytes[0..4].try_into().unwrap()) as usize;
    let first = std::mem::offset_of!(AudioBufferList, mBuffers);
    let stride = size_of::<AudioBuffer>();
    (0..count)
        .filter_map(|i| {
            let at = first + i * stride;
            bytes.get(at..at + 4).map(|b| u32::from_ne_bytes(b.try_into().unwrap()))
        })
        .sum()
}

pub fn nominal_sample_rate(id: AudioObjectID) -> Option<f64> {
    get::<f64>(id, global(kAudioDevicePropertyNominalSampleRate)).ok()
}

fn service_main_volume_address() -> AudioObjectPropertyAddress {
    address(kAudioHardwareServiceDeviceProperty_VirtualMainVolume, kAudioObjectPropertyScopeOutput)
}

/// The device's "main" volume as the menu bar volume slider sees it (0.0 ..= 1.0).
pub fn main_volume(id: AudioObjectID) -> Option<f32> {
    let addr = service_main_volume_address();
    unsafe {
        if AudioHardwareServiceHasProperty(id, &addr) == 0 {
            return None;
        }
        let mut v: f32 = 0.0;
        let mut size = size_of::<f32>() as u32;
        let status = AudioHardwareServiceGetPropertyData(id, &addr, 0, ptr::null(), &mut size, &mut v as *mut f32 as *mut c_void);
        (status == 0).then_some(v)
    }
}

pub fn set_main_volume(id: AudioObjectID, volume: f32) -> Result<()> {
    let addr = service_main_volume_address();
    let v = volume.clamp(0.0, 1.0);
    unsafe {
        let mut settable: Boolean = 0;
        if AudioHardwareServiceIsPropertySettable(id, &addr, &mut settable) != 0 || settable == 0 {
            bail!("this output device has no adjustable volume");
        }
        let status = AudioHardwareServiceSetPropertyData(id, &addr, 0, ptr::null(), size_of::<f32>() as u32, &v as *const f32 as *const c_void);
        check(status, "set device volume")
    }
}

fn mute_addresses(id: AudioObjectID) -> Vec<AudioObjectPropertyAddress> {
    let main = address(kAudioDevicePropertyMute, kAudioObjectPropertyScopeOutput);
    if has_property(id, main) {
        return vec![main];
    }
    // Some devices only expose per-channel mutes.
    (1..=2)
        .map(|ch| AudioObjectPropertyAddress { mSelector: kAudioDevicePropertyMute, mScope: kAudioObjectPropertyScopeOutput, mElement: ch })
        .filter(|a| has_property(id, *a))
        .collect()
}

pub fn is_muted(id: AudioObjectID) -> Option<bool> {
    let addrs = mute_addresses(id);
    let first = *addrs.first()?;
    get::<u32>(id, first).ok().map(|v| v != 0)
}

pub fn set_muted(id: AudioObjectID, muted: bool) -> Result<()> {
    let addrs = mute_addresses(id);
    if addrs.is_empty() {
        bail!("this output device cannot be muted");
    }
    let v: u32 = muted as u32;
    for a in addrs {
        set(id, a, &v)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Process objects
// ---------------------------------------------------------------------------------------------

/// A client process of the audio server, as the HAL sees it.
#[derive(Clone, Debug)]
pub struct AudioProcess {
    pub object: AudioObjectID,
    pub pid: i32,
    pub bundle_id: Option<String>,
    pub running_output: bool,
    /// Output devices the process is playing to (only filled in while it is playing).
    pub output_devices: Vec<AudioObjectID>,
}

pub fn audio_processes() -> Vec<AudioProcess> {
    let objects: Vec<AudioObjectID> =
        get_vec(kAudioObjectSystemObject, global(kAudioHardwarePropertyProcessObjectList)).unwrap_or_default();
    objects
        .into_iter()
        .filter_map(|object| {
            let pid: i32 = get(object, global(kAudioProcessPropertyPID)).ok()?;
            let bundle_id = get_string(object, global(kAudioProcessPropertyBundleID)).ok().filter(|s| !s.is_empty());
            let running_output = get::<u32>(object, global(kAudioProcessPropertyIsRunningOutput)).map(|v| v != 0).unwrap_or(false);
            let output_devices = if running_output {
                get_vec(object, address(kAudioProcessPropertyDevices, kAudioObjectPropertyScopeOutput)).unwrap_or_default()
            } else {
                Vec::new()
            };
            Some(AudioProcess { object, pid, bundle_id, running_output, output_devices })
        })
        .collect()
}

pub fn process_object_for_pid(pid: i32) -> Option<AudioObjectID> {
    let id: AudioObjectID =
        get_qualified(kAudioObjectSystemObject, global(kAudioHardwarePropertyTranslatePIDToProcessObject), &[pid]).ok()?;
    (id != kAudioObjectUnknown).then_some(id)
}

// ---------------------------------------------------------------------------------------------
// Listeners
// ---------------------------------------------------------------------------------------------

/// # Safety
/// `data` is handed to `listener` on HAL threads until the listener is removed, so it must stay
/// valid (and be safe to use from any thread) for that long.
pub unsafe fn add_listener(
    object: AudioObjectID,
    addr: AudioObjectPropertyAddress,
    listener: AudioObjectPropertyListenerProc,
    data: *mut c_void,
) -> Result<()> {
    check(unsafe { AudioObjectAddPropertyListener(object, &addr, listener, data) }, "AudioObjectAddPropertyListener")
}

/// # Safety
/// `listener` and `data` must match an earlier [`add_listener`] call.
pub unsafe fn remove_listener(
    object: AudioObjectID,
    addr: AudioObjectPropertyAddress,
    listener: AudioObjectPropertyListenerProc,
    data: *mut c_void,
) {
    unsafe {
        AudioObjectRemovePropertyListener(object, &addr, listener, data);
    }
}
