//! Snapshot and log events produced by the engine.

use std::time::Duration;

use crate::memory::Level;
use crate::rules::{RuleId, RuleResult, RuleSet};

/// MVP state of one listed app.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppState {
    NotRunning,
    Active,
    Idle,
    WouldAct,
}

/// Why a "would act" mark was cleared.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ClearReason {
    Switch,
    Rule,
    Calm,
    Pause,
    Stop,
    NotRunning,
}

/// One change the log should record.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Event {
    LevelChanged {
        from: Level,
        to: Level,
    },
    Marked {
        app: String,
        level: Level,
        idle: Duration,
    },
    Cleared {
        app: String,
        reason: ClearReason,
    },
    Blocked {
        app: String,
        rule: RuleId,
        result: RuleResult,
    },
}

/// Everything `status` and `why` need at one moment.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Snapshot {
    pub paused: bool,
    pub pause_remaining: Option<Duration>,
    pub level: Level,
    pub level_for: Duration,
    pub swap_used: Option<u64>,
    pub apps: Vec<AppSnapshot>,
}

/// One listed app in a [`Snapshot`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppSnapshot {
    pub name: String,
    pub id: String,
    pub state: AppState,
    pub ram_bytes: Option<u64>,
    pub idle: Duration,
    pub idle_needed: Option<Duration>,
    pub partial: bool,
    pub rules: RuleSet,
    pub marked_for: Option<Duration>,
    pub kept_awake: bool,
    pub blocked_by: Option<RuleId>,
}

/// Events and snapshot from one engine step.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EngineOutput {
    pub events: Vec<Event>,
    pub snapshot: Snapshot,
}
