//! Raw bindings to the parts of CoreAudio, AudioToolbox and libSystem that Mixbar uses.
//!
//! Hand-written instead of bindgen'd so the build needs no libclang, and so it is obvious
//! exactly which (few) C entry points the engine depends on.

#![allow(non_upper_case_globals, non_camel_case_types, non_snake_case, dead_code)]

use std::ffi::c_void;

use core_foundation::dictionary::CFDictionaryRef;

pub type OSStatus = i32;
pub type AudioObjectID = u32;
pub type Boolean = u8;

/// Builds a four-character code the way CoreAudio's headers spell them ('dOut' etc).
pub const fn fourcc(s: &[u8; 4]) -> u32 {
    ((s[0] as u32) << 24) | ((s[1] as u32) << 16) | ((s[2] as u32) << 8) | (s[3] as u32)
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AudioObjectPropertyAddress {
    pub mSelector: u32,
    pub mScope: u32,
    pub mElement: u32,
}

#[repr(C)]
#[derive(Debug)]
pub struct AudioBuffer {
    pub mNumberChannels: u32,
    pub mDataByteSize: u32,
    pub mData: *mut c_void,
}

/// Variable-length in C: `mBuffers` really has `mNumberBuffers` entries.
#[repr(C)]
#[derive(Debug)]
pub struct AudioBufferList {
    pub mNumberBuffers: u32,
    pub mBuffers: [AudioBuffer; 1],
}

impl AudioBufferList {
    /// # Safety
    /// `list` must be null or point at a valid buffer list whose `mNumberBuffers` entries are readable.
    pub unsafe fn buffers<'a>(list: *const AudioBufferList) -> &'a [AudioBuffer] {
        if list.is_null() {
            return &[];
        }
        unsafe {
            let n = (*list).mNumberBuffers as usize;
            std::slice::from_raw_parts((*list).mBuffers.as_ptr(), n)
        }
    }

    /// # Safety
    /// Same as [`AudioBufferList::buffers`], and the list must be writable.
    pub unsafe fn buffers_mut<'a>(list: *mut AudioBufferList) -> &'a mut [AudioBuffer] {
        if list.is_null() {
            return &mut [];
        }
        unsafe {
            let n = (*list).mNumberBuffers as usize;
            std::slice::from_raw_parts_mut((*list).mBuffers.as_mut_ptr(), n)
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct AudioStreamBasicDescription {
    pub mSampleRate: f64,
    pub mFormatID: u32,
    pub mFormatFlags: u32,
    pub mBytesPerPacket: u32,
    pub mFramesPerPacket: u32,
    pub mBytesPerFrame: u32,
    pub mChannelsPerFrame: u32,
    pub mBitsPerChannel: u32,
    pub mReserved: u32,
}

/// Opaque: Mixbar only ever passes these pointers through.
#[repr(C)]
pub struct AudioTimeStamp {
    _private: [u8; 0],
}

pub type AudioDeviceIOProc = unsafe extern "C" fn(
    inDevice: AudioObjectID,
    inNow: *const AudioTimeStamp,
    inInputData: *const AudioBufferList,
    inInputTime: *const AudioTimeStamp,
    outOutputData: *mut AudioBufferList,
    inOutputTime: *const AudioTimeStamp,
    inClientData: *mut c_void,
) -> OSStatus;

pub type AudioDeviceIOProcID = Option<AudioDeviceIOProc>;

pub type AudioObjectPropertyListenerProc = unsafe extern "C" fn(
    inObjectID: AudioObjectID,
    inNumberAddresses: u32,
    inAddresses: *const AudioObjectPropertyAddress,
    inClientData: *mut c_void,
) -> OSStatus;

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    pub fn AudioObjectHasProperty(id: AudioObjectID, address: *const AudioObjectPropertyAddress) -> Boolean;
    pub fn AudioObjectIsPropertySettable(
        id: AudioObjectID,
        address: *const AudioObjectPropertyAddress,
        out_settable: *mut Boolean,
    ) -> OSStatus;
    pub fn AudioObjectGetPropertyDataSize(
        id: AudioObjectID,
        address: *const AudioObjectPropertyAddress,
        qualifier_size: u32,
        qualifier: *const c_void,
        out_size: *mut u32,
    ) -> OSStatus;
    pub fn AudioObjectGetPropertyData(
        id: AudioObjectID,
        address: *const AudioObjectPropertyAddress,
        qualifier_size: u32,
        qualifier: *const c_void,
        io_size: *mut u32,
        out_data: *mut c_void,
    ) -> OSStatus;
    pub fn AudioObjectSetPropertyData(
        id: AudioObjectID,
        address: *const AudioObjectPropertyAddress,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: u32,
        data: *const c_void,
    ) -> OSStatus;
    pub fn AudioObjectAddPropertyListener(
        id: AudioObjectID,
        address: *const AudioObjectPropertyAddress,
        listener: AudioObjectPropertyListenerProc,
        client_data: *mut c_void,
    ) -> OSStatus;
    pub fn AudioObjectRemovePropertyListener(
        id: AudioObjectID,
        address: *const AudioObjectPropertyAddress,
        listener: AudioObjectPropertyListenerProc,
        client_data: *mut c_void,
    ) -> OSStatus;

    pub fn AudioHardwareCreateAggregateDevice(description: CFDictionaryRef, out_device: *mut AudioObjectID) -> OSStatus;
    pub fn AudioHardwareDestroyAggregateDevice(device: AudioObjectID) -> OSStatus;

    /// `description` is a `CATapDescription *`.
    pub fn AudioHardwareCreateProcessTap(description: *mut c_void, out_tap: *mut AudioObjectID) -> OSStatus;
    pub fn AudioHardwareDestroyProcessTap(tap: AudioObjectID) -> OSStatus;

    pub fn AudioDeviceCreateIOProcID(
        device: AudioObjectID,
        proc_: AudioDeviceIOProc,
        client_data: *mut c_void,
        out_proc_id: *mut AudioDeviceIOProcID,
    ) -> OSStatus;
    pub fn AudioDeviceDestroyIOProcID(device: AudioObjectID, proc_id: AudioDeviceIOProcID) -> OSStatus;
    pub fn AudioDeviceStart(device: AudioObjectID, proc_id: AudioDeviceIOProcID) -> OSStatus;
    pub fn AudioDeviceStop(device: AudioObjectID, proc_id: AudioDeviceIOProcID) -> OSStatus;
}

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {
    pub fn AudioHardwareServiceHasProperty(id: AudioObjectID, address: *const AudioObjectPropertyAddress) -> Boolean;
    pub fn AudioHardwareServiceIsPropertySettable(
        id: AudioObjectID,
        address: *const AudioObjectPropertyAddress,
        out_settable: *mut Boolean,
    ) -> OSStatus;
    pub fn AudioHardwareServiceGetPropertyData(
        id: AudioObjectID,
        address: *const AudioObjectPropertyAddress,
        qualifier_size: u32,
        qualifier: *const c_void,
        io_size: *mut u32,
        out_data: *mut c_void,
    ) -> OSStatus;
    pub fn AudioHardwareServiceSetPropertyData(
        id: AudioObjectID,
        address: *const AudioObjectPropertyAddress,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: u32,
        data: *const c_void,
    ) -> OSStatus;
}

// libSystem (libproc + libquarantine). `responsibility_get_pid_responsible_for_pid` is SPI, but it
// has shipped unchanged since 10.14 and is what Activity Monitor uses to attribute helpers to apps.
unsafe extern "C" {
    pub fn proc_pidpath(pid: i32, buffer: *mut c_void, buffersize: u32) -> i32;
    pub fn proc_listallpids(buffer: *mut c_void, buffersize: i32) -> i32;
    pub fn responsibility_get_pid_responsible_for_pid(pid: i32) -> i32;
}

pub const PROC_PIDPATHINFO_MAXSIZE: usize = 4096;

// --- Objects, scopes, elements ---------------------------------------------------------------
pub const kAudioObjectSystemObject: AudioObjectID = 1;
pub const kAudioObjectUnknown: AudioObjectID = 0;
pub const kAudioObjectPropertyScopeGlobal: u32 = fourcc(b"glob");
pub const kAudioObjectPropertyScopeInput: u32 = fourcc(b"inpt");
pub const kAudioObjectPropertyScopeOutput: u32 = fourcc(b"outp");
pub const kAudioObjectPropertyElementMain: u32 = 0;

// --- Generic object properties ------------------------------------------------------------------
pub const kAudioObjectPropertyName: u32 = fourcc(b"lnam");

// --- System object -------------------------------------------------------------------------------
pub const kAudioHardwarePropertyDevices: u32 = fourcc(b"dev#");
pub const kAudioHardwarePropertyDefaultOutputDevice: u32 = fourcc(b"dOut");
pub const kAudioHardwarePropertyDefaultSystemOutputDevice: u32 = fourcc(b"sOut");
pub const kAudioHardwarePropertyProcessObjectList: u32 = fourcc(b"prs#");
pub const kAudioHardwarePropertyTranslatePIDToProcessObject: u32 = fourcc(b"id2p");
pub const kAudioHardwarePropertyRunLoop: u32 = fourcc(b"rnlp");

// --- Devices -------------------------------------------------------------------------------------
pub const kAudioDevicePropertyDeviceUID: u32 = fourcc(b"uid ");
pub const kAudioDevicePropertyTransportType: u32 = fourcc(b"tran");
pub const kAudioDevicePropertyStreams: u32 = fourcc(b"stm#");
pub const kAudioDevicePropertyStreamConfiguration: u32 = fourcc(b"slay");
pub const kAudioDevicePropertyNominalSampleRate: u32 = fourcc(b"nsrt");
pub const kAudioDevicePropertyIOProcStreamUsage: u32 = fourcc(b"suse");
pub const kAudioDevicePropertyMute: u32 = fourcc(b"mute");
pub const kAudioDevicePropertyDeviceIsAlive: u32 = fourcc(b"livn");
pub const kAudioDevicePropertyDeviceIsRunningSomewhere: u32 = fourcc(b"gone");
pub const kAudioHardwareServiceDeviceProperty_VirtualMainVolume: u32 = fourcc(b"vmvc");
pub const kAudioHardwareServiceDeviceProperty_VirtualMainBalance: u32 = fourcc(b"vmbc");

pub const kAudioDeviceTransportTypeUnknown: u32 = 0;
pub const kAudioDeviceTransportTypeBuiltIn: u32 = fourcc(b"bltn");
pub const kAudioDeviceTransportTypeAggregate: u32 = fourcc(b"grup");
pub const kAudioDeviceTransportTypeVirtual: u32 = fourcc(b"virt");
pub const kAudioDeviceTransportTypePCI: u32 = fourcc(b"pci ");
pub const kAudioDeviceTransportTypeUSB: u32 = fourcc(b"usb ");
pub const kAudioDeviceTransportTypeFireWire: u32 = fourcc(b"1394");
pub const kAudioDeviceTransportTypeBluetooth: u32 = fourcc(b"blue");
pub const kAudioDeviceTransportTypeBluetoothLE: u32 = fourcc(b"blea");
pub const kAudioDeviceTransportTypeHDMI: u32 = fourcc(b"hdmi");
pub const kAudioDeviceTransportTypeDisplayPort: u32 = fourcc(b"dprt");
pub const kAudioDeviceTransportTypeAirPlay: u32 = fourcc(b"airp");
pub const kAudioDeviceTransportTypeAVB: u32 = fourcc(b"eavb");
pub const kAudioDeviceTransportTypeThunderbolt: u32 = fourcc(b"thun");
pub const kAudioDeviceTransportTypeContinuityCaptureWired: u32 = fourcc(b"ccwd");
pub const kAudioDeviceTransportTypeContinuityCaptureWireless: u32 = fourcc(b"ccwl");

// --- Process objects (macOS 14+) -----------------------------------------------------------------
pub const kAudioProcessPropertyPID: u32 = fourcc(b"ppid");
pub const kAudioProcessPropertyBundleID: u32 = fourcc(b"pbid");
pub const kAudioProcessPropertyDevices: u32 = fourcc(b"pdv#");
pub const kAudioProcessPropertyIsRunning: u32 = fourcc(b"pir?");
pub const kAudioProcessPropertyIsRunningInput: u32 = fourcc(b"piri");
pub const kAudioProcessPropertyIsRunningOutput: u32 = fourcc(b"piro");

// --- Taps (macOS 14.2+) --------------------------------------------------------------------------
pub const kAudioTapPropertyUID: u32 = fourcc(b"tuid");
pub const kAudioTapPropertyFormat: u32 = fourcc(b"tfmt");

/// `CATapMuteBehavior` (an NSInteger enum).
pub const CATapUnmuted: isize = 0;
pub const CATapMuted: isize = 1;
pub const CATapMutedWhenTapped: isize = 2;

// --- Aggregate device dictionary keys ------------------------------------------------------------
pub const kAudioAggregateDeviceUIDKey: &str = "uid";
pub const kAudioAggregateDeviceNameKey: &str = "name";
pub const kAudioAggregateDeviceSubDeviceListKey: &str = "subdevices";
pub const kAudioAggregateDeviceMainSubDeviceKey: &str = "master";
pub const kAudioAggregateDeviceIsPrivateKey: &str = "private";
pub const kAudioAggregateDeviceIsStackedKey: &str = "stacked";
pub const kAudioAggregateDeviceTapListKey: &str = "taps";
pub const kAudioAggregateDeviceTapAutoStartKey: &str = "tapautostart";
pub const kAudioSubDeviceUIDKey: &str = "uid";
pub const kAudioSubTapUIDKey: &str = "uid";
pub const kAudioSubTapDriftCompensationKey: &str = "drift";

// --- Formats -------------------------------------------------------------------------------------
pub const kAudioFormatLinearPCM: u32 = fourcc(b"lpcm");
pub const kAudioFormatFlagIsFloat: u32 = 1 << 0;
pub const kAudioFormatFlagIsNonInterleaved: u32 = 1 << 5;
