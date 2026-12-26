//! Core logic for hibernator: settings, memory levels, decisions and wording.
//!
//! This crate makes no macOS calls. Time and readings are inputs.

#![forbid(unsafe_code)]

pub mod config;
pub mod idle;
pub mod limits;
pub mod memory;

pub use config::{AppConfig, Config, ConfigError, IdleMinutes, IdleTerminal, Mode};
pub use idle::{IdleTracker, idle_needed};
pub use memory::{Level, MemoryReading, MemoryTracker};
