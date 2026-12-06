//! Core Audio process taps (macOS 14.2+), the private aggregate devices that read them, and the
//! IOProcs that move audio from a tap to an output device.
//!
//! The shape of every tap-based pipeline in Mixbar is the same:
//!
//! ```text
//!   app process(es) ──► ProcessTap ──► AggregateDevice [ output device + tap ] ──► IoProc(handler)
//! ```
//!
//! The aggregate's *input* side carries the tap's stereo mix; its *output* side is the real
//! output device. The handler decides what to do with the audio: play it back with a new gain
//! (per-app volume), measure it (auto-pause), or hand it to a writer thread (recording).

use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicU32, Ordering};

use anyhow::{Context, Result, bail};
use core_foundation::array::CFArray;
use core_foundation::base::{CFType, TCFType};
use core_foundation::dictionary::CFDictionary;
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use objc2::msg_send;
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject};
use objc2_foundation::{NSArray, NSNumber, NSString};

use crate::hal::{self, Device};
use crate::sys::*;

/// UID prefix for every aggregate device Mixbar creates, so we can hide them from device lists.
pub const AGGREGATE_UID_PREFIX: &str = "mixbar.aggregate.";

static NEXT_AGGREGATE: AtomicU32 = AtomicU32::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TapTarget {
    /// Tap only these process objects (a stereo mixdown of them).
    Include,
    /// Tap everything *except* these process objects.
    ExcludeGlobal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mute {
    /// The app keeps playing normally; we only listen.
    No,
    /// The app is silenced for as long as the tap exists, whether or not anyone reads it.
    Always,
}

pub struct ProcessTap {
    pub id: AudioObjectID,
    pub uid: String,
    pub format: AudioStreamBasicDescription,
}

// The tap is just an AudioObjectID; it can be dropped from any thread.
unsafe impl Send for ProcessTap {}

impl ProcessTap {
    pub fn new(name: &str, processes: &[AudioObjectID], target: TapTarget, mute: Mute) -> Result<Self> {
        let class = AnyClass::get(c"CATapDescription").context("process taps need macOS 14.2 or later")?;
        let numbers: Vec<Retained<NSNumber>> = processes.iter().map(|&p| NSNumber::new_u32(p)).collect();
        let array = NSArray::from_retained_slice(&numbers);
        let description: Retained<AnyObject> = unsafe {
            let alloc: Allocated<AnyObject> = msg_send![class, alloc];
            let desc: Option<Retained<AnyObject>> = match target {
                TapTarget::Include => msg_send![alloc, initStereoMixdownOfProcesses: &*array],
                TapTarget::ExcludeGlobal => msg_send![alloc, initStereoGlobalTapButExcludeProcesses: &*array],
            };
            desc.context("CATapDescription init returned nil")?
        };
        let mute_behavior = match mute {
            Mute::No => CATapUnmuted,
            Mute::Always => CATapMuted,
        };
        unsafe {
            let ns_name = NSString::from_str(name);
            let _: () = msg_send![&*description, setName: &*ns_name];
            let _: () = msg_send![&*description, setPrivate: true];
            let _: () = msg_send![&*description, setMuteBehavior: mute_behavior];
        }

        let mut id: AudioObjectID = kAudioObjectUnknown;
        let status = unsafe { AudioHardwareCreateProcessTap(Retained::as_ptr(&description) as *mut c_void, &mut id) };
        hal::check(status, "AudioHardwareCreateProcessTap")?;
        if id == kAudioObjectUnknown {
            bail!("AudioHardwareCreateProcessTap returned no tap");
        }
        // From here on Drop cleans up if anything else fails.
        let mut tap = ProcessTap { id, uid: String::new(), format: Default::default() };
        tap.uid = hal::get_string(id, hal::global(kAudioTapPropertyUID)).context("reading tap UID")?;
        tap.format = hal::get(id, hal::global(kAudioTapPropertyFormat)).context("reading tap format")?;
        if tap.format.mFormatID != kAudioFormatLinearPCM || tap.format.mFormatFlags & kAudioFormatFlagIsFloat == 0 {
            bail!("unexpected tap format {:?}", tap.format);
        }
        Ok(tap)
    }
}

impl Drop for ProcessTap {
    fn drop(&mut self) {
        let status = unsafe { AudioHardwareDestroyProcessTap(self.id) };
        if status != 0 {
            log::warn!("AudioHardwareDestroyProcessTap({}) failed: {}", self.id, hal::status_string(status));
        }
    }
}

pub struct AggregateDevice {
    pub id: AudioObjectID,
}

unsafe impl Send for AggregateDevice {}

impl AggregateDevice {
    /// A private aggregate whose clock and output is `output`, with `tap` as its input.
    pub fn new(name: &str, output: &Device, tap: &ProcessTap) -> Result<Self> {
        let uid = format!(
            "{AGGREGATE_UID_PREFIX}{}.{}",
            std::process::id(),
            NEXT_AGGREGATE.fetch_add(1, Ordering::Relaxed)
        );
        let key = CFString::new;
        let string = |s: &str| CFString::new(s).as_CFType();
        let number = |n: i32| CFNumber::from(n).as_CFType();

        let sub_device: CFDictionary<CFString, CFType> =
            CFDictionary::from_CFType_pairs(&[(key(kAudioSubDeviceUIDKey), string(&output.uid))]);
        let sub_tap: CFDictionary<CFString, CFType> = CFDictionary::from_CFType_pairs(&[
            (key(kAudioSubTapUIDKey), string(&tap.uid)),
            (key(kAudioSubTapDriftCompensationKey), number(1)),
        ]);
        let description: CFDictionary<CFString, CFType> = CFDictionary::from_CFType_pairs(&[
            (key(kAudioAggregateDeviceNameKey), string(name)),
            (key(kAudioAggregateDeviceUIDKey), string(&uid)),
            (key(kAudioAggregateDeviceMainSubDeviceKey), string(&output.uid)),
            (key(kAudioAggregateDeviceIsPrivateKey), number(1)),
            (key(kAudioAggregateDeviceIsStackedKey), number(0)),
            (key(kAudioAggregateDeviceTapAutoStartKey), number(0)),
            (key(kAudioAggregateDeviceSubDeviceListKey), CFArray::from_CFTypes(&[sub_device]).as_CFType()),
            (key(kAudioAggregateDeviceTapListKey), CFArray::from_CFTypes(&[sub_tap]).as_CFType()),
        ]);

        let mut id: AudioObjectID = kAudioObjectUnknown;
        let status = unsafe { AudioHardwareCreateAggregateDevice(description.as_concrete_TypeRef(), &mut id) };
        hal::check(status, "AudioHardwareCreateAggregateDevice")?;
        if id == kAudioObjectUnknown {
            bail!("AudioHardwareCreateAggregateDevice returned no device");
        }
        Ok(AggregateDevice { id })
    }
}

impl Drop for AggregateDevice {
    fn drop(&mut self) {
        let status = unsafe { AudioHardwareDestroyAggregateDevice(self.id) };
        if status != 0 {
            log::warn!("AudioHardwareDestroyAggregateDevice({}) failed: {}", self.id, hal::status_string(status));
        }
    }
}

/// Real-time audio callback. Called on the HAL's IO thread: must not block, allocate or lock.
pub trait IoHandler: Send + 'static {
    fn process(&mut self, input: &[AudioBuffer], output: &mut [AudioBuffer]);
}

pub struct IoProc {
    device: AudioObjectID,
    id: AudioDeviceIOProcID,
    context: *mut c_void,
    drop_context: unsafe fn(*mut c_void),
    running: bool,
}

// The context is only touched by the IO thread while running, and by Drop after stopping.
unsafe impl Send for IoProc {}

unsafe extern "C" fn trampoline<H: IoHandler>(
    _device: AudioObjectID,
    _now: *const AudioTimeStamp,
    input: *const AudioBufferList,
    _input_time: *const AudioTimeStamp,
    output: *mut AudioBufferList,
    _output_time: *const AudioTimeStamp,
    context: *mut c_void,
) -> OSStatus {
    unsafe {
        let handler = &mut *(context as *mut H);
        handler.process(AudioBufferList::buffers(input), AudioBufferList::buffers_mut(output));
    }
    0
}

unsafe fn drop_boxed<H>(p: *mut c_void) {
    drop(unsafe { Box::from_raw(p as *mut H) });
}

impl IoProc {
    pub fn new<H: IoHandler>(device: AudioObjectID, handler: H) -> Result<Self> {
        let context = Box::into_raw(Box::new(handler)) as *mut c_void;
        let mut id: AudioDeviceIOProcID = None;
        let status = unsafe { AudioDeviceCreateIOProcID(device, trampoline::<H>, context, &mut id) };
        if status != 0 || id.is_none() {
            unsafe { drop_boxed::<H>(context) };
            hal::check(status, "AudioDeviceCreateIOProcID")?;
            bail!("AudioDeviceCreateIOProcID returned no proc");
        }
        Ok(IoProc { device, id, context, drop_context: drop_boxed::<H>, running: false })
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    pub fn start(&mut self) -> Result<()> {
        if !self.running {
            hal::check(unsafe { AudioDeviceStart(self.device, self.id) }, "AudioDeviceStart")?;
            self.running = true;
        }
        Ok(())
    }

    pub fn stop(&mut self) {
        if self.running {
            let status = unsafe { AudioDeviceStop(self.device, self.id) };
            if status != 0 {
                log::warn!("AudioDeviceStop failed: {}", hal::status_string(status));
            }
            self.running = false;
        }
    }

    /// Tell the HAL which of the device's input streams this IOProc actually reads. Streams that
    /// are off are not started, so e.g. AirPods are not flipped into headset (mic) mode just
    /// because they are part of our aggregate.
    pub fn set_input_stream_usage(&self, enabled: &[bool]) -> Result<()> {
        // struct AudioHardwareIOProcStreamUsage { void *mIOProc; UInt32 mNumberStreams; UInt32 mStreamIsOn[]; }
        let mut bytes = Vec::with_capacity(size_of::<usize>() + 4 + enabled.len() * 4 + 8);
        let proc_ptr = self.id.map(|f| f as usize).unwrap_or(0);
        bytes.extend_from_slice(&proc_ptr.to_ne_bytes());
        bytes.extend_from_slice(&(enabled.len() as u32).to_ne_bytes());
        for &on in enabled {
            bytes.extend_from_slice(&(on as u32).to_ne_bytes());
        }
        while bytes.len() % 8 != 0 {
            bytes.push(0);
        }
        let addr = hal::address(kAudioDevicePropertyIOProcStreamUsage, kAudioObjectPropertyScopeInput);
        let status = unsafe {
            AudioObjectSetPropertyData(self.device, &addr, 0, std::ptr::null(), bytes.len() as u32, bytes.as_ptr() as *const c_void)
        };
        hal::check(status, "set IOProc stream usage")
    }
}

impl Drop for IoProc {
    fn drop(&mut self) {
        self.stop();
        unsafe {
            let status = AudioDeviceDestroyIOProcID(self.device, self.id);
            if status != 0 {
                log::warn!("AudioDeviceDestroyIOProcID failed: {}", hal::status_string(status));
            }
            // AudioDeviceStop from a non-IO thread guarantees the proc is no longer running.
            (self.drop_context)(self.context);
        }
    }
}

/// Where the tap's audio shows up in the aggregate's input buffer list.
#[derive(Clone, Copy, Debug)]
pub struct TapLayout {
    /// Index of the tap's buffer in the IOProc's input list. Sub-device streams come first.
    pub tap_buffer: usize,
    pub tap_channels: u32,
    pub sample_rate: f64,
}

/// A tap wired to an output device through a private aggregate, with an IOProc attached.
/// Field order matters: the IOProc must stop before the aggregate and tap go away.
pub struct TapSession {
    pub io: IoProc,
    pub aggregate: AggregateDevice,
    pub tap: ProcessTap,
    pub layout: TapLayout,
    pub output_uid: String,
}

impl TapSession {
    pub fn new<H: IoHandler>(name: &str, tap: ProcessTap, output: &Device, handler: impl FnOnce(TapLayout) -> H) -> Result<Self> {
        let aggregate = AggregateDevice::new(name, output, &tap)?;
        let device_inputs = hal::stream_count(output.id, kAudioObjectPropertyScopeInput);
        let aggregate_inputs = hal::stream_count(aggregate.id, kAudioObjectPropertyScopeInput);
        let layout = TapLayout {
            tap_buffer: device_inputs,
            tap_channels: tap.format.mChannelsPerFrame.max(1),
            sample_rate: if tap.format.mSampleRate > 0.0 {
                tap.format.mSampleRate
            } else {
                hal::nominal_sample_rate(aggregate.id).unwrap_or(48_000.0)
            },
        };
        log::debug!(
            "tap session '{name}': output '{}' ({} input streams), aggregate {} has {aggregate_inputs} input streams, tap fmt {:?}",
            output.name,
            device_inputs,
            aggregate.id,
            tap.format
        );
        let io = IoProc::new(aggregate.id, handler(layout))?;
        if device_inputs > 0 {
            let total = aggregate_inputs.max(device_inputs + 1);
            let usage: Vec<bool> = (0..total).map(|i| i >= device_inputs).collect();
            if let Err(err) = io.set_input_stream_usage(&usage) {
                log::debug!("could not disable sub-device inputs: {err}");
            }
        }
        Ok(TapSession { io, aggregate, tap, layout, output_uid: output.uid.clone() })
    }
}

/// Finds the tap's samples in an IOProc input list: the expected index if present, else the
/// last non-empty buffer (taps are appended after sub-device streams).
#[inline]
pub fn tap_buffer<'a>(input: &'a [AudioBuffer], layout: &TapLayout) -> Option<&'a AudioBuffer> {
    match input.get(layout.tap_buffer) {
        Some(b) if !b.mData.is_null() && b.mDataByteSize > 0 => Some(b),
        _ => input.iter().rev().find(|b| !b.mData.is_null() && b.mDataByteSize > 0),
    }
}

/// View an AudioBuffer as interleaved f32 samples.
///
/// # Safety
/// The buffer must hold `mDataByteSize` bytes of f32 samples.
#[inline]
pub unsafe fn samples(buffer: &AudioBuffer) -> &[f32] {
    if buffer.mData.is_null() {
        return &[];
    }
    unsafe { std::slice::from_raw_parts(buffer.mData as *const f32, buffer.mDataByteSize as usize / size_of::<f32>()) }
}

/// # Safety
/// As [`samples`], and the buffer must be writable.
#[inline]
pub unsafe fn samples_mut(buffer: &mut AudioBuffer) -> &mut [f32] {
    if buffer.mData.is_null() {
        return &mut [];
    }
    unsafe { std::slice::from_raw_parts_mut(buffer.mData as *mut f32, buffer.mDataByteSize as usize / size_of::<f32>()) }
}
