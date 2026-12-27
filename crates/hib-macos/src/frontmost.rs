//! Front app, from activation events on the main run loop, with a poll as backup.
//!
//! Activation events need an AppKit run loop. The process uses the accessory
//! activation policy so it can receive them without becoming a regular app.
//! A Chrome web app in front counts as Chrome.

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
    NSWorkspaceDidWakeNotification, NSWorkspaceWillSleepNotification,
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

/// Workspace notifications between full readings.
pub enum WorkspaceEvent {
    Front(Option<FrontApp>),
    Sleep,
    Wake,
}

/// Main-thread subscriptions. Removing the observers on drop also releases
/// the notification blocks and their senders.
pub struct WorkspaceWatch {
    tokens: Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
    events: mpsc::Receiver<WorkspaceEvent>,
    _main: MainThreadMarker,
}

impl WorkspaceWatch {
    pub fn start() -> Result<Self, FrontError> {
        prepare_activation_watch()?;
        let workspace = NSWorkspace::sharedWorkspace();
        let center = workspace.notificationCenter();
        let (tx, events) = mpsc::channel();
        let mut tokens = Vec::new();
        // SAFETY: these are public notification names exported by AppKit.
        let names = unsafe {
            [
                (
                    NSWorkspaceDidActivateApplicationNotification,
                    activation as fn(&NSNotification) -> WorkspaceEvent,
                ),
                (NSWorkspaceWillSleepNotification, |_| WorkspaceEvent::Sleep),
                (NSWorkspaceDidWakeNotification, |_| WorkspaceEvent::Wake),
            ]
        };
        for (name, read) in names {
            let tx = tx.clone();
            let block =
                block2::RcBlock::new(move |notification: core::ptr::NonNull<NSNotification>| {
                    // SAFETY: NotificationCenter passes a live notification during this call.
                    let notification = unsafe { notification.as_ref() };
                    let _ = tx.send(read(notification));
                });
            // SAFETY: the block matches the API and captures only an owned
            // sender, usable from any notification posting thread.
            tokens.push(unsafe {
                center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &block)
            });
        }
        Ok(Self {
            tokens,
            events,
            _main: MainThreadMarker::new().expect("prepared on main thread"),
        })
    }

    pub fn pending(&self) -> impl Iterator<Item = WorkspaceEvent> + '_ {
        self.events.try_iter()
    }
}

fn activation(notification: &NSNotification) -> WorkspaceEvent {
    let app = notification.userInfo().and_then(|info| {
        // SAFETY: AppKit documents this as the key for NSRunningApplication.
        let key = unsafe { NSWorkspaceApplicationKey };
        info.objectForKey(key)
            .and_then(|obj| obj.downcast::<NSRunningApplication>().ok())
    });
    WorkspaceEvent::Front(app.as_deref().and_then(front_from_running))
}

impl Drop for WorkspaceWatch {
    fn drop(&mut self) {
        let center = NSWorkspace::sharedWorkspace().notificationCenter();
        for token in &self.tokens {
            // SAFETY: each token came from this center and is still registered.
            unsafe { center.removeObserver(token.as_ref()) };
        }
    }
}

/// Watch activation events and poll as a backup. Calls `on_switch` for each change.
pub fn watch_front_switches(
    mut on_switch: impl FnMut(Option<&FrontApp>),
) -> Result<(), FrontError> {
    let watch = WorkspaceWatch::start()?;
    let mut last = None::<FrontKey>;
    emit_if_changed(&mut last, read_front_app().as_ref(), &mut on_switch);
    loop {
        objc2::rc::autoreleasepool(|_| {
            pump_run_loop(FRONT_POLL_INTERVAL);
            for event in watch.pending() {
                if let WorkspaceEvent::Front(front) = event {
                    emit_if_changed(&mut last, front.as_ref(), &mut on_switch);
                }
            }
            emit_if_changed(&mut last, read_front_app().as_ref(), &mut on_switch);
        });
    }
}

/// Drive the main run loop for `duration` so pending activation events arrive.
pub fn pump_run_loop(duration: Duration) {
    let until = NSDate::dateWithTimeIntervalSinceNow(duration.as_secs_f64());
    NSRunLoop::mainRunLoop().runUntilDate(&until);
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
