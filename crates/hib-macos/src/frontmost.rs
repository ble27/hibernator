//! Front app, from activation events on the main run loop, with a poll as backup.
//!
//! Activation events need an AppKit run loop. The process uses the accessory
//! activation policy so it can receive them without becoming a regular app.
//! A Chrome web app in front counts as Chrome.

use std::cell::RefCell;
use std::fmt;
use std::sync::mpsc;
use std::time::Duration;

use hib_core::{FRONT_POLL_INTERVAL, canonical_bundle_id};
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSRunningApplication, NSWorkspace,
    NSWorkspaceApplicationKey, NSWorkspaceDidActivateApplicationNotification,
};
use objc2_foundation::{NSDate, NSNotification, NSObjectProtocol, NSRunLoop};

// NSDate and NSRunLoop drive the main run loop so activation events arrive.

/// The app currently in front.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FrontApp {
    pub name: String,
    /// Bundle ID of the app that is actually in front.
    pub id: String,
    /// Bundle ID used for idle time. Chrome web apps map to Chrome.
    pub counts_as: String,
    pub pid: u32,
}

/// A front-app reading that could not be taken.
#[derive(Debug)]
pub struct FrontError {
    message: String,
}

impl FrontError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for FrontError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for FrontError {}

/// Prepare AppKit so activation notifications are delivered.
pub fn prepare_activation_watch() -> Result<(), FrontError> {
    let mtm = MainThreadMarker::new()
        .ok_or_else(|| FrontError::new("activation watch needs the main thread"))?;
    let app = NSApplication::sharedApplication(mtm);
    if !app.setActivationPolicy(NSApplicationActivationPolicy::Accessory) {
        return Err(FrontError::new("can't set accessory activation policy"));
    }
    app.finishLaunching();
    Ok(())
}

/// Read the front app now. `None` when macOS reports none.
pub fn read_front_app() -> Option<FrontApp> {
    let workspace = NSWorkspace::sharedWorkspace();
    workspace
        .frontmostApplication()
        .as_deref()
        .and_then(front_from_running)
}

/// Watch activation events and poll as a backup. Calls `on_switch` for each change.
/// Returns only if the run loop stops.
pub fn watch_front_switches(
    mut on_switch: impl FnMut(Option<&FrontApp>),
) -> Result<(), FrontError> {
    prepare_activation_watch()?;
    let mut last = None::<FrontKey>;
    emit_if_changed(&mut last, read_front_app().as_ref(), &mut on_switch);

    let (tx, rx) = mpsc::channel::<Option<FrontApp>>();
    TX.with(|slot| {
        *slot.borrow_mut() = Some(tx);
    });

    let workspace = NSWorkspace::sharedWorkspace();
    let center = workspace.notificationCenter();
    let block = block2::RcBlock::new(move |notification: core::ptr::NonNull<NSNotification>| {
        // SAFETY: NotificationCenter passes a live NSNotification for this call.
        let notification = unsafe { notification.as_ref() };
        let app = notification.userInfo().and_then(|info| {
            // SAFETY: AppKit documents NSWorkspaceApplicationKey as this
            // notification's NSRunningApplication value.
            let key = unsafe { NSWorkspaceApplicationKey };
            info.objectForKey(key)
                .and_then(|obj| obj.downcast::<NSRunningApplication>().ok())
        });
        let front = app.as_deref().and_then(front_from_running);
        TX.with(|slot| {
            if let Some(tx) = slot.borrow().as_ref() {
                let _ = tx.send(front);
            }
        });
    });
    // SAFETY: the name is an AppKit constant, the block matches the API, and a
    // nil queue delivers on the posting thread, which is the main run loop.
    let _token: Retained<ProtocolObject<dyn NSObjectProtocol>> = unsafe {
        center.addObserverForName_object_queue_usingBlock(
            Some(NSWorkspaceDidActivateApplicationNotification),
            Some(&workspace),
            None,
            &block,
        )
    };

    loop {
        pump_run_loop(FRONT_POLL_INTERVAL);
        while let Ok(front) = rx.try_recv() {
            emit_if_changed(&mut last, front.as_ref(), &mut on_switch);
        }
        emit_if_changed(&mut last, read_front_app().as_ref(), &mut on_switch);
    }
}

/// Drive the main run loop for `duration` so pending activation events arrive.
pub fn pump_run_loop(duration: Duration) {
    let until = NSDate::dateWithTimeIntervalSinceNow(duration.as_secs_f64());
    NSRunLoop::mainRunLoop().runUntilDate(&until);
}

thread_local! {
    static TX: RefCell<Option<mpsc::Sender<Option<FrontApp>>>> = const { RefCell::new(None) };
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct FrontKey {
    id: String,
    pid: u32,
}

fn emit_if_changed(
    last: &mut Option<FrontKey>,
    front: Option<&FrontApp>,
    on_switch: &mut impl FnMut(Option<&FrontApp>),
) {
    let key = front.map(|app| FrontKey {
        id: app.id.clone(),
        pid: app.pid,
    });
    if *last != key {
        *last = key;
        on_switch(front);
    }
}

fn front_from_running(app: &NSRunningApplication) -> Option<FrontApp> {
    if app.isTerminated() {
        return None;
    }
    let pid = app.processIdentifier();
    if pid <= 0 {
        return None;
    }
    let pid = u32::try_from(pid).ok()?;
    let id = app
        .bundleIdentifier()
        .map(|value| value.to_string())
        .filter(|value| !value.is_empty())?;
    let name = app
        .localizedName()
        .map(|value| value.to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| id.clone());
    Some(FrontApp {
        counts_as: canonical_bundle_id(&id).to_string(),
        name,
        id,
        pid,
    })
}
