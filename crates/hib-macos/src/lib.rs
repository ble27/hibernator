//! All macOS access for hibernator. The MVP only reads.
//!
//! On other platforms this crate is empty, so the rest of the workspace can
//! build and test on Linux.

#![cfg(target_os = "macos")]

pub mod memory;

pub use memory::{MemoryError, MemorySample, read_memory};
