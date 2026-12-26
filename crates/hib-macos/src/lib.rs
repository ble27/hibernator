//! All macOS access for hibernator. The MVP only reads.
//!
//! On other platforms this crate is empty, so the rest of the workspace can
//! build and test on Linux.

#![cfg(target_os = "macos")]

pub mod apps;
pub mod memory;
pub mod process;

pub use apps::{AppError, AppSample, ProcessSample, read_apps};
pub use memory::{MemoryError, MemorySample, read_memory};
pub use process::{ProcessError, list_processes, read_process};
