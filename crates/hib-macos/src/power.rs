//! Power assertions grouped by process.
//!
//! `IOPMCopyAssertionsByProcess` lists assertions without changing them.
//! Assertion names can describe user activity, so only the type is kept.

use std::fmt;
use std::ptr::{self, NonNull};

use hib_core::{PowerAssertion, is_download_assertion};
use objc2_core_foundation::{CFArray, CFDictionary, CFNumber, CFRetained, CFString, CFType};
use objc2_io_kit::{IOPMCopyAssertionsByProcess, kIOReturnSuccess};

/// Power assertions at one moment.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PowerSample {
    pub assertions: Vec<PowerAssertionSample>,
}

/// One assertion held by a process.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PowerAssertionSample {
    pub pid: u32,
    pub assertion_type: String,
    pub level: i32,
    /// True when the assertion name marks a download. The name is not stored.
    pub download: bool,
}

/// A power reading that could not be taken.
#[derive(Debug)]
pub struct PowerError {
    message: String,
}

impl PowerError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for PowerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for PowerError {}

impl PowerSample {
    /// Rule-facing assertions. Assertions that are off are dropped.
    pub fn readings(&self) -> Vec<PowerAssertion> {
        self.assertions
            .iter()
            .filter(|assertion| assertion.level != 0)
            .map(|assertion| PowerAssertion {
                pid: assertion.pid,
                assertion_type: assertion.assertion_type.clone(),
                download: assertion.download,
            })
            .collect()
    }
}

/// Read every process's power assertions.
pub fn read_power() -> Result<PowerSample, PowerError> {
    let mut raw: *const CFDictionary = ptr::null();
    // SAFETY: `raw` is a writable out-parameter. On success the dictionary is
    // retained and must be released by the caller.
    let status = unsafe { IOPMCopyAssertionsByProcess(&mut raw) };
    if status != kIOReturnSuccess {
        return Err(PowerError::new(format!(
            "IOPMCopyAssertionsByProcess failed with {status}"
        )));
    }
    let ptr = NonNull::new(raw.cast_mut())
        .ok_or_else(|| PowerError::new("IOPMCopyAssertionsByProcess returned nothing"))?;
    // SAFETY: the Copy function returned this dictionary with +1 retain count.
    let dict = unsafe { CFRetained::from_raw(ptr) };
    parse_assertions(&dict)
}

fn parse_assertions(dict: &CFDictionary) -> Result<PowerSample, PowerError> {
    // SAFETY: keys are CFNumbers (PIDs) and values are CFArrays of assertions.
    let dict = unsafe { dict.cast_unchecked::<CFNumber, CFArray>() };
    let (keys, values) = dict.to_vecs();
    let mut assertions = Vec::new();
    for (key, value) in keys.into_iter().zip(values) {
        let Some(pid) = key.as_i32().and_then(|pid| u32::try_from(pid).ok()) else {
            continue;
        };
        if pid == 0 {
            continue;
        }
        // SAFETY: each array entry is an assertion dictionary.
        let array = unsafe { value.cast_unchecked::<CFDictionary>() };
        for index in 0..array.len() {
            let Some(entry) = array.get(index) else {
                continue;
            };
            if let Some(assertion) = parse_assertion(pid, &entry) {
                assertions.push(assertion);
            }
        }
    }
    assertions.sort_by(|left, right| {
        left.pid
            .cmp(&right.pid)
            .then(left.assertion_type.cmp(&right.assertion_type))
    });
    Ok(PowerSample { assertions })
}

fn parse_assertion(pid: u32, dict: &CFDictionary) -> Option<PowerAssertionSample> {
    // SAFETY: assertion dictionaries use CFString keys and CFType values.
    let dict = unsafe { dict.cast_unchecked::<CFString, CFType>() };
    let type_key = CFString::from_str("AssertType");
    let level_key = CFString::from_str("AssertLevel");
    let name_key = CFString::from_str("AssertName");
    let assertion_type = dict
        .get(&*type_key)?
        .downcast::<CFString>()
        .ok()?
        .to_string();
    if assertion_type.is_empty() {
        return None;
    }
    let level = dict
        .get(&*level_key)
        .and_then(|value| value.downcast::<CFNumber>().ok())
        .and_then(|number| number.as_i32())
        .unwrap_or(255);
    let download = dict
        .get(&*name_key)
        .and_then(|value| value.downcast::<CFString>().ok())
        .is_some_and(|name| is_download_assertion(&name.to_string()));
    Some(PowerAssertionSample {
        pid,
        assertion_type,
        level,
        download,
    })
}
