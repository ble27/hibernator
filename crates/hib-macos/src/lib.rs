//! All macOS access for hibernator. The MVP only reads.
//!
//! On other platforms this crate is empty, so the rest of the workspace can
//! build and test on Linux.

#![cfg(target_os = "macos")]

pub mod apps;
pub mod frontmost;
pub mod memory;
pub mod process;
pub mod windows;

pub use apps::{AppError, AppSample, ProcessSample, read_apps};
pub use frontmost::{
    FrontApp, FrontError, prepare_activation_watch, pump_run_loop, read_front_app,
    watch_front_switches,
};
pub use memory::{MemoryError, MemorySample, read_memory};
pub use process::{ProcessError, list_processes, read_process};
pub use windows::{
    AppVisibility, PipSample, WindowError, WindowReading, WindowSample, read_windows,
    screen_is_locked,
};
