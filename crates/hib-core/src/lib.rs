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
    CHROME_BUNDLE_ID, CHROME_WEB_APP_PREFIX, DISPLAY_SLEEP_ASSERTION, DOWNLOAD_ASSERTION_NAME,
    DOWNLOAD_FILE_SUFFIXES, FRONT_POLL_INTERVAL, K8_CHECK_INTERVAL, K8_QUEUE_CHECKS,
    KNOWN_DEBUGGERS, LEGACY_DISPLAY_SLEEP_ASSERTION, PIP_AGENT_BUNDLE_ID, SAFARI_BUNDLE_ID,
    SHELL_PROGRAMS, VISIBLE_UNCOVERED_FRACTION, VSCODE_BUNDLE_ID, WEBKIT_ID_PREFIX,
};
pub use memory::{Level, MemoryReading, MemoryTracker};
pub use report::{
    STATUS_JSON_VERSION, StatusReport, format_ram, not_running_text, status_json, status_text,
    why_text,
};
pub use rules::{
    AppMediaTarget, AppWorkTarget, AudioProcessReading, AudioReading, CameraReading, FileInspect,
    MediaSnapshot, PipReading, PowerAssertion, PowerReading, ProcessDevReading, RuleHolds, RuleId,
    RuleResult, RuleSet, SocketInspect, UploadTracker, WorkSnapshot, is_download_assertion,
    is_listed_browser, is_unfinished_download_name, is_webkit_identity, media_rules, work_rules,
};
pub use snapshot::{AppSnapshot, AppState, ClearReason, EngineOutput, Event, Snapshot};
pub use visibility::{
    Rect, WindowGeom, app_is_visible, canonical_bundle_id, uncovered_fraction, uncovered_fractions,
    window_is_visible,
};
