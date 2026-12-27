//! All macOS access for hibernator. The MVP only reads.
//!
//! On other platforms this crate is empty, so the rest of the workspace can
//! build and test on Linux.

#![cfg(target_os = "macos")]

pub mod apps;
pub mod audio;
pub mod camera;
pub mod devwork;
pub mod files;
pub mod frontmost;
pub mod memory;
pub mod power;
pub mod process;
pub mod sockets;
pub mod windows;

pub use apps::{AppError, AppSample, ProcessSample, read_apps};
pub use audio::{AudioError, AudioProcessSample, AudioSample, read_audio};
pub use camera::{CameraDeviceSample, CameraError, CameraSample, read_camera};
pub use devwork::{DevError, read_dev_processes, read_one as read_dev_process};
pub use files::{FileError, inspect_downloads};
pub use frontmost::{
    FrontApp, FrontError, prepare_activation_watch, pump_run_loop, read_front_app,
    watch_front_switches,
};
pub use memory::{MemoryError, MemorySample, read_memory};
pub use power::{PowerAssertionSample, PowerError, PowerSample, read_power};
pub use process::{ProcessError, list_processes, read_process};
pub use sockets::{ProcessSockets, SocketError, inspect_sockets, read_process_sockets};
pub use windows::{
    AppVisibility, PipSample, WindowError, WindowReading, WindowSample, read_windows,
    screen_is_locked,
};

/// Drain temporary AppKit objects after each daemon iteration.
pub fn with_autorelease_pool<T>(f: impl FnOnce() -> T) -> T {
    objc2::rc::autoreleasepool(|_| f())
}

/// Owner expected for a private per-user socket directory.
pub fn effective_uid() -> u32 {
    // SAFETY: geteuid takes no arguments and has no preconditions.
    unsafe { libc::geteuid() }
}
