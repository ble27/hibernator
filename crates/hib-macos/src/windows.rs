//! Window positions, owners and sizes, plus screen lock state.
//!
//! Never read window titles (`kCGWindowName`); that needs Screen Recording
//! permission. Owner names from the window list can also be missing without
//! that permission, so owners come from the PID and `NSRunningApplication`.
//! Fully transparent windows are ignored.
//!
//! The Dock and Notification Center report full-display windows above ordinary
//! apps. Those windows are in the list in front, but they do not hide the apps
//! behind them, so they are kept for owners and sizes and do not count as covering.
//!
//! Picture-in-picture: on macOS 15 and later, including this tree's hosted Mac
//! (macOS 26.6.2), the floating Picture-in-Picture window is owned by PIPAgent
//! (`/System/Library/CoreServices/PIPAgent.app`, bundle ID `com.apple.PIPAgent`),
//! not by Safari, Chrome or the app that started the video. That agent is a
//! different process, so a visible PIPAgent window means picture-in-picture
//! owned by another process. Some apps still keep a picture-in-picture window
//! of their own; those stay attributed to the owning app.

use std::collections::HashMap;
use std::fmt;

use hib_core::{
    PIP_AGENT_BUNDLE_ID, Rect, WindowGeom, app_is_visible, canonical_bundle_id,
    uncovered_fractions, window_is_visible,
};
use objc2_app_kit::{NSRunningApplication, NSWorkspace};
use objc2_core_foundation::{CFBoolean, CFDictionary, CFNumber, CFString, CFType, CGRect};
use objc2_core_graphics::{
    CGRectMakeWithDictionaryRepresentation, CGSessionCopyCurrentDictionary,
    CGWindowListCopyWindowInfo, CGWindowListOption, kCGNullWindowID, kCGWindowAlpha,
    kCGWindowBounds, kCGWindowLayer, kCGWindowOwnerPID,
};

use crate::process::read_process;

/// One on-screen window. Titles are never stored.
#[derive(Clone, Debug, PartialEq)]
pub struct WindowSample {
    pub owner_pid: u32,
    pub owner_id: String,
    pub owner_name: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub layer: i32,
    pub alpha: f64,
    pub uncovered: f64,
    pub visible: bool,
    pub pip: bool,
}

/// One app and whether any of its windows is visible.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppVisibility {
    pub id: String,
    pub name: String,
    pub visible: bool,
}

/// Picture-in-picture state at one moment.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PipSample {
    pub showing: bool,
    /// True when the picture-in-picture window belongs to another process, such as PIPAgent.
    pub owned_by_other_process: bool,
    pub owner_pid: Option<u32>,
    pub owner_id: Option<String>,
}

/// Window list, lock state and per-app visibility.
#[derive(Clone, Debug, PartialEq)]
pub struct WindowReading {
    /// False when visibility is a conservative fallback and PiP is unknown.
    pub list_available: bool,
    pub screen_locked: bool,
    pub windows: Vec<WindowSample>,
    pub apps: Vec<AppVisibility>,
    pub pip: PipSample,
}

/// A window reading that could not be taken.
#[derive(Debug)]
pub struct WindowError {
    message: String,
}

impl fmt::Display for WindowError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for WindowError {}

/// Read on-screen windows, lock state and which apps are visible.
///
/// If the window list is missing, every running app is treated as visible.
/// If lock state can't be read, the screen is assumed unlocked.
pub fn read_windows() -> Result<WindowReading, WindowError> {
    let screen_locked = screen_is_locked();
    let owners = owner_index();
    let raw = list_raw_windows();
    let Some(raw) = raw else {
        return Ok(missing_window_list(screen_locked, &owners));
    };

    let geoms: Vec<WindowGeom> = raw
        .iter()
        .map(|window| WindowGeom {
            owner: window.owner_id.clone(),
            bounds: Rect {
                x: window.x,
                y: window.y,
                width: window.width,
                height: window.height,
            },
            alpha: window.alpha,
            covers: window.covers,
        })
        .collect();
    let fractions = uncovered_fractions(&geoms);

    let mut windows = Vec::new();
    for (window, uncovered) in raw.into_iter().zip(fractions) {
        if window.alpha <= 0.0 {
            continue;
        }
        let visible = !screen_locked && window_is_visible(uncovered);
        windows.push(WindowSample {
            visible,
            uncovered,
            pip: is_pip_window(&window),
            owner_pid: window.owner_pid,
            owner_id: window.owner_id,
            owner_name: window.owner_name,
            x: window.x,
            y: window.y,
            width: window.width,
            height: window.height,
            layer: window.layer,
            alpha: window.alpha,
        });
    }

    let mut apps: Vec<AppVisibility> = owners
        .apps
        .iter()
        .map(|app| AppVisibility {
            visible: app_is_visible(&app.id, &geoms, screen_locked),
            id: app.id.clone(),
            name: app.name.clone(),
        })
        .collect();
    apps.sort_by(|left, right| left.name.cmp(&right.name).then(left.id.cmp(&right.id)));

    let pip = pip_from_windows(&windows);
    Ok(WindowReading {
        list_available: true,
        screen_locked,
        windows,
        apps,
        pip,
    })
}

/// Screen lock from `CGSessionCopyCurrentDictionary`. Unreadable means unlocked.
pub fn screen_is_locked() -> bool {
    let Some(session) = CGSessionCopyCurrentDictionary() else {
        return false;
    };
    let key = CFString::from_str("CGSSessionScreenIsLocked");
    // SAFETY: session dictionaries use CFString keys and CFType values.
    let dict = unsafe { session.cast_unchecked::<CFString, CFType>() };
    let Some(value) = dict.get(&*key) else {
        return false;
    };
    if let Ok(flag) = value.clone().downcast::<CFBoolean>() {
        return flag.value();
    }
    if let Ok(number) = value.downcast::<CFNumber>() {
        return number.as_i32().unwrap_or(0) != 0;
    }
    false
}

#[derive(Clone, Debug)]
struct RawWindow {
    owner_pid: u32,
    owner_id: String,
    owner_name: String,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    layer: i32,
    alpha: f64,
    covers: bool,
}

struct OwnerIndex {
    by_pid: HashMap<u32, Owner>,
    apps: Vec<Owner>,
}

#[derive(Clone, Debug)]
struct Owner {
    id: String,
    name: String,
}

fn owner_index() -> OwnerIndex {
    let mut by_pid = HashMap::new();
    let mut apps = Vec::new();
    let workspace = NSWorkspace::sharedWorkspace();
    for app in workspace.runningApplications().to_vec() {
        if app.isTerminated() {
            continue;
        }
        let pid = app.processIdentifier();
        if pid <= 0 {
            continue;
        }
        let Ok(pid) = u32::try_from(pid) else {
            continue;
        };
        let Some(id) = app
            .bundleIdentifier()
            .map(|value| value.to_string())
            .filter(|value| !value.is_empty())
        else {
            continue;
        };
        let name = app
            .localizedName()
            .map(|value| value.to_string())
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| id.clone());
        let owner = Owner {
            id: id.clone(),
            name,
        };
        by_pid.insert(pid, owner.clone());
        apps.push(owner);
    }
    OwnerIndex { by_pid, apps }
}

fn list_raw_windows() -> Option<Vec<RawWindow>> {
    let options =
        CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
    let array = CGWindowListCopyWindowInfo(options, kCGNullWindowID)?;
    // SAFETY: `CGWindowListCopyWindowInfo` returns an array of window dictionaries.
    let array = unsafe { array.cast_unchecked::<CFDictionary>() };
    let owners = owner_index();
    let mut windows = Vec::new();
    for index in 0..array.len() {
        let Some(dict) = array.get(index) else {
            continue;
        };
        if let Some(window) = parse_window(&dict, &owners) {
            windows.push(window);
        }
    }
    Some(windows)
}

fn parse_window(dict: &CFDictionary, owners: &OwnerIndex) -> Option<RawWindow> {
    // SAFETY: window dictionaries use CFString keys and CFType values.
    let dict = unsafe { dict.cast_unchecked::<CFString, CFType>() };
    let pid = dict_i32(dict, unsafe { kCGWindowOwnerPID })?;
    if pid <= 0 {
        return None;
    }
    let owner_pid = u32::try_from(pid).ok()?;
    let alpha = dict_f64(dict, unsafe { kCGWindowAlpha }).unwrap_or(1.0);
    if alpha <= 0.0 {
        return None;
    }
    let layer = dict_i32(dict, unsafe { kCGWindowLayer }).unwrap_or(0);
    let bounds = dict_rect(dict, unsafe { kCGWindowBounds })?;
    if bounds.size.width <= 0.0 || bounds.size.height <= 0.0 {
        return None;
    }
    let owner = resolve_owner(owner_pid, owners);
    let covers = !is_screen_overlay(&owner, bounds.size.width, bounds.size.height);
    Some(RawWindow {
        owner_pid,
        owner_id: owner.id,
        owner_name: owner.name,
        x: bounds.origin.x,
        y: bounds.origin.y,
        width: bounds.size.width,
        height: bounds.size.height,
        layer,
        alpha,
        covers,
    })
}

/// A Dock bar or a notification banner is thin in one direction; the overlay is not.
fn is_screen_overlay(owner: &Owner, width: f64, height: f64) -> bool {
    const OVERLAY_MIN_SIDE: f64 = 200.0;
    let overlay_owner = owner.id == "com.apple.dock"
        || owner.name == "Dock"
        || owner.id == "com.apple.notificationcenterui"
        || owner.name == "Notification Center";
    overlay_owner && width.min(height) > OVERLAY_MIN_SIDE
}

fn resolve_owner(pid: u32, owners: &OwnerIndex) -> Owner {
    if let Some(owner) = owners.by_pid.get(&pid) {
        return owner.clone();
    }
    if let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid as i32) {
        let id = app
            .bundleIdentifier()
            .map(|value| value.to_string())
            .unwrap_or_default();
        let name = app
            .localizedName()
            .map(|value| value.to_string())
            .unwrap_or_else(|| id.clone());
        if !id.is_empty() || !name.is_empty() {
            return Owner { id, name };
        }
    }
    if let Some(process) = read_process(pid) {
        let name = process
            .program
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| format!("pid {pid}"));
        let id = if name == "PIPAgent" {
            PIP_AGENT_BUNDLE_ID.to_string()
        } else {
            String::new()
        };
        return Owner { id, name };
    }
    Owner {
        id: String::new(),
        name: format!("pid {pid}"),
    }
}

fn is_pip_window(window: &RawWindow) -> bool {
    window.owner_id == PIP_AGENT_BUNDLE_ID || window.owner_name == "PIPAgent"
}

fn pip_from_windows(windows: &[WindowSample]) -> PipSample {
    let Some(window) = windows.iter().find(|window| window.pip && window.visible) else {
        return PipSample {
            showing: false,
            owned_by_other_process: false,
            owner_pid: None,
            owner_id: None,
        };
    };
    PipSample {
        showing: true,
        owned_by_other_process: window.owner_id == PIP_AGENT_BUNDLE_ID
            || window.owner_name == "PIPAgent",
        owner_pid: Some(window.owner_pid),
        owner_id: if window.owner_id.is_empty() {
            None
        } else {
            Some(window.owner_id.clone())
        },
    }
}

fn missing_window_list(screen_locked: bool, owners: &OwnerIndex) -> WindowReading {
    let apps = owners
        .apps
        .iter()
        .map(|app| AppVisibility {
            // Window list missing: treat as visible, unless the screen is locked.
            visible: !screen_locked,
            id: canonical_bundle_id(&app.id).to_string(),
            name: app.name.clone(),
        })
        .collect();
    WindowReading {
        list_available: false,
        screen_locked,
        windows: Vec::new(),
        apps,
        pip: PipSample {
            showing: false,
            owned_by_other_process: false,
            owner_pid: None,
            owner_id: None,
        },
    }
}

fn dict_i32(dict: &CFDictionary<CFString, CFType>, key: &CFString) -> Option<i32> {
    let value = dict.get(key)?;
    value.downcast::<CFNumber>().ok()?.as_i32()
}

fn dict_f64(dict: &CFDictionary<CFString, CFType>, key: &CFString) -> Option<f64> {
    let value = dict.get(key)?;
    let number = value.downcast::<CFNumber>().ok()?;
    number.as_f64().or_else(|| number.as_i32().map(f64::from))
}

fn dict_rect(dict: &CFDictionary<CFString, CFType>, key: &CFString) -> Option<CGRect> {
    let value = dict.get(key)?;
    let bounds = value.downcast::<CFDictionary>().ok()?;
    let mut rect = CGRect::default();
    // SAFETY: `kCGWindowBounds` is a CGRect dictionary, and `rect` is writable.
    let ok = unsafe { CGRectMakeWithDictionaryRepresentation(Some(&bounds), &mut rect) };
    ok.then_some(rect)
}
