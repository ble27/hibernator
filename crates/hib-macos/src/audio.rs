//! Core Audio process objects: PID, output running and input running.
//!
//! Only properties are read. Creating an audio tap or opening a device would
//! cause a privacy prompt. A process that vanishes while it is read is skipped.

use std::ffi::c_void;
use std::fmt;
use std::ptr::{self, NonNull};

use hib_core::AudioProcessReading;
use objc2_core_audio::{
    AudioObjectGetPropertyData, AudioObjectGetPropertyDataSize, AudioObjectID,
    AudioObjectPropertyAddress, kAudioHardwareNoError, kAudioHardwarePropertyProcessObjectList,
    kAudioObjectPropertyElementMain, kAudioObjectPropertyScopeGlobal, kAudioObjectSystemObject,
    kAudioProcessPropertyBundleID, kAudioProcessPropertyIsRunningInput,
    kAudioProcessPropertyIsRunningOutput, kAudioProcessPropertyPID,
};
use objc2_core_foundation::{CFRetained, CFString};

/// One Core Audio client process.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AudioProcessSample {
    pub pid: u32,
    pub bundle_id: Option<String>,
    pub output_running: bool,
    pub input_running: bool,
}

/// Audio processes at one moment.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AudioSample {
    pub processes: Vec<AudioProcessSample>,
}

/// An audio reading that could not be taken.
#[derive(Debug)]
pub struct AudioError {
    message: String,
}

impl AudioError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for AudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for AudioError {}

impl AudioSample {
    /// Rule-facing process list, without bundle IDs.
    pub fn readings(&self) -> Vec<AudioProcessReading> {
        self.processes
            .iter()
            .map(|process| AudioProcessReading {
                pid: process.pid,
                output_running: process.output_running,
                input_running: process.input_running,
            })
            .collect()
    }
}

/// List Core Audio process objects and whether each is running output or input.
pub fn read_audio() -> Result<AudioSample, AudioError> {
    let object_ids = process_object_list()?;
    let mut processes = Vec::new();
    for object_id in object_ids {
        if object_id == 0 {
            continue;
        }
        let Some(pid) = read_pid(object_id) else {
            continue;
        };
        let output_running = read_flag(object_id, kAudioProcessPropertyIsRunningOutput)?;
        let input_running = read_flag(object_id, kAudioProcessPropertyIsRunningInput)?;
        processes.push(AudioProcessSample {
            pid,
            bundle_id: read_bundle_id(object_id),
            output_running,
            input_running,
        });
    }
    processes.sort_by_key(|process| process.pid);
    Ok(AudioSample { processes })
}

fn process_object_list() -> Result<Vec<AudioObjectID>, AudioError> {
    let mut address = AudioObjectPropertyAddress {
        mSelector: kAudioHardwarePropertyProcessObjectList,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain,
    };
    let system = system_object();
    let mut size = 0u32;
    // SAFETY: `address` and `size` stay valid for the call. The process list
    // needs no qualifier.
    let status = unsafe {
        AudioObjectGetPropertyDataSize(
            system,
            NonNull::from(&mut address),
            0,
            ptr::null(),
            NonNull::from(&mut size),
        )
    };
    if status != kAudioHardwareNoError {
        return Err(AudioError::new(format!(
            "Core Audio process list size failed with {status}"
        )));
    }
    if size == 0 {
        return Ok(Vec::new());
    }
    let count = size as usize / std::mem::size_of::<AudioObjectID>();
    if count * std::mem::size_of::<AudioObjectID>() != size as usize {
        return Err(AudioError::new(
            "Core Audio process list size is not aligned",
        ));
    }
    let mut ids = vec![0 as AudioObjectID; count];
    let mut io_size = size;
    let data = NonNull::new(ids.as_mut_ptr().cast::<c_void>())
        .ok_or_else(|| AudioError::new("Core Audio process list buffer is empty"))?;
    // SAFETY: `ids` holds `count` AudioObjectIDs, and `io_size` matches that buffer.
    let status = unsafe {
        AudioObjectGetPropertyData(
            system,
            NonNull::from(&mut address),
            0,
            ptr::null(),
            NonNull::from(&mut io_size),
            data,
        )
    };
    if status != kAudioHardwareNoError {
        return Err(AudioError::new(format!(
            "Core Audio process list failed with {status}"
        )));
    }
    let used = io_size as usize / std::mem::size_of::<AudioObjectID>();
    ids.truncate(used);
    Ok(ids)
}

fn read_pid(object_id: AudioObjectID) -> Option<u32> {
    let pid: i32 = read_copy(object_id, kAudioProcessPropertyPID).ok()?;
    u32::try_from(pid).ok().filter(|pid| *pid > 0)
}

fn read_flag(object_id: AudioObjectID, selector: u32) -> Result<bool, AudioError> {
    let value: u32 = read_copy(object_id, selector)?;
    Ok(value != 0)
}

fn read_bundle_id(object_id: AudioObjectID) -> Option<String> {
    let mut address = process_address(kAudioProcessPropertyBundleID);
    let mut value: *const CFString = ptr::null();
    let mut size = std::mem::size_of::<*const CFString>() as u32;
    let data = NonNull::from(&mut value).cast::<c_void>();
    // SAFETY: `value` is a writable CFString pointer slot. Core Audio returns a
    // retained CFString that the caller must release.
    let status = unsafe {
        AudioObjectGetPropertyData(
            object_id,
            NonNull::from(&mut address),
            0,
            ptr::null(),
            NonNull::from(&mut size),
            data,
        )
    };
    if status != kAudioHardwareNoError {
        return None;
    }
    let ptr = NonNull::new(value.cast_mut())?;
    // SAFETY: Core Audio created this CFString with +1 retain count.
    let string = unsafe { CFRetained::from_raw(ptr) };
    let text = string.to_string();
    if text.is_empty() { None } else { Some(text) }
}

fn read_copy<T: Copy>(object_id: AudioObjectID, selector: u32) -> Result<T, AudioError> {
    let mut address = process_address(selector);
    let mut value = std::mem::MaybeUninit::<T>::uninit();
    let mut size = std::mem::size_of::<T>() as u32;
    let data = NonNull::new(value.as_mut_ptr().cast::<c_void>())
        .ok_or_else(|| AudioError::new("Core Audio property buffer is empty"))?;
    // SAFETY: `value` is writable for `size` bytes of `T`.
    let status = unsafe {
        AudioObjectGetPropertyData(
            object_id,
            NonNull::from(&mut address),
            0,
            ptr::null(),
            NonNull::from(&mut size),
            data,
        )
    };
    if status != kAudioHardwareNoError {
        return Err(AudioError::new(format!(
            "Core Audio property {selector:#x} failed with {status}"
        )));
    }
    // SAFETY: the HAL wrote `size_of::<T>()` bytes into `value`.
    Ok(unsafe { value.assume_init() })
}

fn process_address(selector: u32) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress {
        mSelector: selector,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain,
    }
}

fn system_object() -> AudioObjectID {
    kAudioObjectSystemObject as AudioObjectID
}
