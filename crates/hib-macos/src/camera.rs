//! Whether any camera is on.
//!
//! `kCMIODevicePropertyDeviceIsRunningSomewhere` reports that a camera is
//! running in at least one process. macOS does not say which app. Only
//! properties are read; opening a camera would cause a privacy prompt.

use std::ffi::c_void;
use std::fmt;
use std::ptr;

use hib_core::CameraReading;
use objc2_core_media_io::{
    CMIOObjectGetPropertyData, CMIOObjectGetPropertyDataSize, CMIOObjectID,
    CMIOObjectPropertyAddress, kCMIODevicePropertyDeviceIsRunningSomewhere, kCMIOHardwareNoError,
    kCMIOHardwarePropertyDevices, kCMIOObjectPropertyElementMain, kCMIOObjectPropertyScopeGlobal,
    kCMIOObjectSystemObject,
};

/// One camera device and whether it is running somewhere.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CameraDeviceSample {
    pub device_id: u32,
    pub running_somewhere: bool,
}

/// Camera devices and whether any is on.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CameraSample {
    pub any_on: bool,
    pub devices: Vec<CameraDeviceSample>,
}

/// A camera reading that could not be taken.
#[derive(Debug)]
pub struct CameraError {
    message: String,
}

impl CameraError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for CameraError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CameraError {}

impl CameraSample {
    /// Rule-facing camera state.
    pub fn reading(&self) -> CameraReading {
        if self.any_on {
            CameraReading::On
        } else {
            CameraReading::Off
        }
    }
}

/// List cameras and whether any is running somewhere.
pub fn read_camera() -> Result<CameraSample, CameraError> {
    let device_ids = camera_device_list()?;
    let mut devices = Vec::new();
    let mut any_on = false;
    for device_id in device_ids {
        if device_id == 0 {
            continue;
        }
        let running_somewhere = device_running_somewhere(device_id)?;
        any_on |= running_somewhere;
        devices.push(CameraDeviceSample {
            device_id,
            running_somewhere,
        });
    }
    Ok(CameraSample { any_on, devices })
}

fn camera_device_list() -> Result<Vec<CMIOObjectID>, CameraError> {
    let address = CMIOObjectPropertyAddress {
        mSelector: kCMIOHardwarePropertyDevices,
        mScope: kCMIOObjectPropertyScopeGlobal,
        mElement: kCMIOObjectPropertyElementMain,
    };
    let mut size = 0u32;
    // SAFETY: `address` and `size` stay valid for the call. The device list
    // needs no qualifier.
    let status = unsafe {
        CMIOObjectGetPropertyDataSize(kCMIOObjectSystemObject, &address, 0, ptr::null(), &mut size)
    };
    if status != kCMIOHardwareNoError as i32 {
        return Err(CameraError::new(format!(
            "camera device list size failed with {status}"
        )));
    }
    if size == 0 {
        return Ok(Vec::new());
    }
    let count = size as usize / std::mem::size_of::<CMIOObjectID>();
    if count * std::mem::size_of::<CMIOObjectID>() != size as usize {
        return Err(CameraError::new("camera device list size is not aligned"));
    }
    let mut ids = vec![0 as CMIOObjectID; count];
    let mut used = 0u32;
    // SAFETY: `ids` holds `count` CMIOObjectIDs, matching `size`.
    let status = unsafe {
        CMIOObjectGetPropertyData(
            kCMIOObjectSystemObject,
            &address,
            0,
            ptr::null(),
            size,
            &mut used,
            ids.as_mut_ptr().cast::<c_void>(),
        )
    };
    if status != kCMIOHardwareNoError as i32 {
        return Err(CameraError::new(format!(
            "camera device list failed with {status}"
        )));
    }
    let used_count = used as usize / std::mem::size_of::<CMIOObjectID>();
    ids.truncate(used_count);
    Ok(ids)
}

fn device_running_somewhere(device_id: CMIOObjectID) -> Result<bool, CameraError> {
    let address = CMIOObjectPropertyAddress {
        mSelector: kCMIODevicePropertyDeviceIsRunningSomewhere,
        mScope: kCMIOObjectPropertyScopeGlobal,
        mElement: kCMIOObjectPropertyElementMain,
    };
    let mut value = 0u32;
    let mut used = 0u32;
    let size = std::mem::size_of::<u32>() as u32;
    // SAFETY: `value` is a writable UInt32, which is the type of this property.
    let status = unsafe {
        CMIOObjectGetPropertyData(
            device_id,
            &address,
            0,
            ptr::null(),
            size,
            &mut used,
            (&mut value as *mut u32).cast::<c_void>(),
        )
    };
    if status != kCMIOHardwareNoError as i32 {
        return Err(CameraError::new(format!(
            "camera running state failed with {status}"
        )));
    }
    Ok(value != 0)
}
