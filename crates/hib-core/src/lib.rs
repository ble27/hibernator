//! Core logic for hibernator: settings, memory levels, decisions and wording.
//!
//! This crate makes no macOS calls. Time and readings are inputs.

#![forbid(unsafe_code)]

pub mod config;
pub mod limits;

pub use config::{AppConfig, Config, ConfigError, IdleMinutes, IdleTerminal, Mode};
