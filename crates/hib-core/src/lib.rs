//! Core logic for hibernator: settings, memory levels, decisions and wording.
//!
//! This crate makes no macOS calls. Time and readings are inputs.

#![forbid(unsafe_code)]

pub mod config;
pub mod engine;
pub mod idle;
pub mod limits;
pub mod memory;
pub mod rules;
pub mod snapshot;

pub use config::{AppConfig, Config, ConfigError, IdleMinutes, IdleTerminal, Mode};
pub use engine::{AppReading, Engine, SystemReading};
pub use idle::{IdleTracker, idle_needed};
pub use memory::{Level, MemoryReading, MemoryTracker};
pub use rules::{RuleHolds, RuleId, RuleResult, RuleSet};
pub use snapshot::{AppSnapshot, AppState, ClearReason, EngineOutput, Event, Snapshot};
