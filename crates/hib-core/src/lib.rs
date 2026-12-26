//! Core logic for hibernator: settings, memory levels, decisions and wording.
//!
//! This crate makes no macOS calls. Time and readings are inputs.

#![forbid(unsafe_code)]

pub mod config;
pub mod engine;
pub mod grouping;
pub mod idle;
pub mod limits;
pub mod memory;
pub mod report;
pub mod rules;
pub mod snapshot;
pub mod visibility;

pub use config::{AppConfig, Config, ConfigError, IdleMinutes, IdleTerminal, Mode};
pub use engine::{AppReading, Engine, SystemReading};
pub use grouping::{AppGroup, GroupedApp, ProcessRecord, extra_program_roots, group_app};
pub use idle::{IdleTracker, idle_needed};
pub use limits::{
    CHROME_BUNDLE_ID, CHROME_WEB_APP_PREFIX, DISPLAY_SLEEP_ASSERTION, FRONT_POLL_INTERVAL,
    LEGACY_DISPLAY_SLEEP_ASSERTION, PIP_AGENT_BUNDLE_ID, SAFARI_BUNDLE_ID,
    VISIBLE_UNCOVERED_FRACTION, WEBKIT_ID_PREFIX,
};
pub use memory::{Level, MemoryReading, MemoryTracker};
pub use report::{
    STATUS_JSON_VERSION, StatusReport, format_ram, not_running_text, status_json, status_text,
    why_text,
};
pub use rules::{
    AppMediaTarget, AudioProcessReading, AudioReading, CameraReading, MediaSnapshot, PipReading,
    PowerAssertion, PowerReading, RuleHolds, RuleId, RuleResult, RuleSet, is_listed_browser,
    is_webkit_identity, media_rules,
};
pub use snapshot::{AppSnapshot, AppState, ClearReason, EngineOutput, Event, Snapshot};
pub use visibility::{
    Rect, WindowGeom, app_is_visible, canonical_bundle_id, uncovered_fraction, uncovered_fractions,
    window_is_visible,
};
