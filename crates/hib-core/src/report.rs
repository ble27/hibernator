//! Wording for `status` and `why`.
//!
//! A [`Snapshot`] turns into the text and JSON the spec promises. RAM is
//! rounded to two significant figures. A missing reading is `not available`.

use std::time::Duration;

use serde::Serialize;

use crate::memory::Level;
use crate::rules::{RuleId, RuleResult};
use crate::snapshot::{AppSnapshot, AppState, Snapshot};

/// JSON schema version for `status --json`.
pub const STATUS_JSON_VERSION: u32 = 1;

const HEADER: &str = "Dry run: nothing is being changed.";
const SAVED_NONE: &str = "Estimated memory saved: none. Dry run changes nothing.";
const NOT_AVAILABLE: &str = "not available";
const NOT_RUNNING: &str = "hibernator isn't running. Start it with: hibernator install";
const VSCODE_BUNDLE_ID: &str = "com.microsoft.VSCode";

const KIB: f64 = 1024.0;
const MIB: f64 = 1024.0 * 1024.0;
const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

/// Extra context that is not always on a [`Snapshot`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct StatusReport<'a> {
    /// Shown when a bad settings edit kept the last good settings.
    pub settings_warning: Option<&'a str>,
}

/// Message when the background program is not running.
pub fn not_running_text() -> String {
    format!("{NOT_RUNNING}\n")
}

/// `status` text for a snapshot.
pub fn status_text(snapshot: &Snapshot, report: StatusReport<'_>) -> String {
    let mut out = String::new();
    out.push_str(HEADER);
    out.push('\n');
    if snapshot.paused {
        out.push_str(&pause_line(snapshot.pause_remaining));
        out.push('\n');
    }
    if let Some(warning) = report.settings_warning {
        out.push_str("Warning: ");
        out.push_str(warning);
        out.push('\n');
    }
    out.push_str(&memory_line(snapshot));
    out.push('\n');

    if snapshot.apps.is_empty() {
        out.push('\n');
        out.push_str("No apps listed.\n");
    } else {
        out.push('\n');
        let ram_width = ram_column_width(snapshot);
        out.push_str(&status_header(ram_width));
        out.push('\n');
        for app in &snapshot.apps {
            out.push_str(&status_row(app, snapshot.level, ram_width));
            out.push('\n');
        }
    }

    out.push('\n');
    out.push_str(SAVED_NONE);
    out.push('\n');
    out
}

/// `status --json` for a snapshot. Always includes a `version` field.
pub fn status_json(snapshot: &Snapshot, report: StatusReport<'_>) -> String {
    let payload = StatusJson::from_snapshot(snapshot, report);
    let mut json = serde_json::to_string_pretty(&payload)
        .unwrap_or_else(|_| format!("{{\"version\":{STATUS_JSON_VERSION},\"error\":\"json\"}}"));
    json.push('\n');
    json
}

/// `why` text for one listed app.
pub fn why_text(snapshot: &Snapshot, app_name: &str) -> String {
    let Some(app) = snapshot.apps.iter().find(|item| item.name == app_name) else {
        return format!("{app_name} is not listed.\n");
    };

    let mut out = String::new();
    out.push_str(&why_opening(app));
    out.push('\n');

    for row in why_rows(app) {
        out.push_str(&row);
        out.push('\n');
    }

    out.push_str(&why_closing(app, snapshot.level));
    out.push('\n');
    out
}

/// RAM in use, rounded to two significant figures, or `not available`.
pub fn format_ram(bytes: Option<u64>) -> String {
    match bytes {
        Some(value) => format_bytes(value),
        None => NOT_AVAILABLE.to_string(),
    }
}

fn pause_line(remaining: Option<Duration>) -> String {
    match remaining {
        Some(left) => format!("Paused. {} remaining.", format_minutes_long(left)),
        None => "Paused until resume.".to_string(),
    }
}

fn memory_line(snapshot: &Snapshot) -> String {
    format!(
        "Memory: {} for {}. Swap used: {}.",
        level_word(snapshot.level),
        format_minutes_long(snapshot.level_for),
        format_ram(snapshot.swap_used)
    )
}

fn status_header(ram_width: usize) -> String {
    format!("{:<9}{:<21}{:<ram_width$}WHY", "APP", "STATE", "RAM NOW")
}

fn status_row(app: &AppSnapshot, level: Level, ram_width: usize) -> String {
    format!(
        "{:<9}{:<21}{:<ram_width$}{}",
        app.name,
        state_text(app),
        format_ram(app.ram_bytes),
        why_summary(app, level)
    )
}

fn ram_column_width(snapshot: &Snapshot) -> usize {
    let mut width = "RAM NOW".len() + 3;
    for app in &snapshot.apps {
        width = width.max(format_ram(app.ram_bytes).len() + 2);
    }
    width
}

fn state_text(app: &AppSnapshot) -> String {
    let mut text = match app.state {
        AppState::WouldAct => match app.marked_for {
            Some(marked) => format!("would act for {}", format_minutes_long(marked)),
            None => "would act".to_string(),
        },
        AppState::Idle if app.kept_awake => "kept awake".to_string(),
        AppState::Idle => "idle".to_string(),
        AppState::Active => "active".to_string(),
        AppState::NotRunning => "not running".to_string(),
    };
    if app.partial && app.state != AppState::NotRunning {
        text.push_str(" (partial)");
    }
    text
}

fn why_summary(app: &AppSnapshot, level: Level) -> String {
    match app.state {
        AppState::NotRunning => "not running".to_string(),
        AppState::Active => "in front".to_string(),
        AppState::WouldAct => format!(
            "idle {}, memory {}",
            format_minutes_long(app.idle),
            level_word(level)
        ),
        AppState::Idle if app.kept_awake => kept_awake_summary(app),
        AppState::Idle if app.partial => "main process only".to_string(),
        AppState::Idle => format!("idle {}", format_minutes_long(app.idle)),
    }
}

fn kept_awake_summary(app: &AppSnapshot) -> String {
    let Some(rule) = app.blocked_by else {
        return "a check failed".to_string();
    };
    match app.rules.get(rule) {
        RuleResult::Unknown(_) => format!("{} check failed", rule_short_name(rule)),
        RuleResult::Active(_) | RuleResult::Clear => kept_awake_phrase(rule).to_string(),
    }
}

fn kept_awake_phrase(rule: RuleId) -> &'static str {
    match rule {
        RuleId::K1 => "audio is playing",
        RuleId::K2 => "video is playing",
        RuleId::K3 => "a window is visible",
        RuleId::K4 => "the microphone is in use",
        RuleId::K5 => "a camera is on",
        RuleId::K6 => "a call is in progress",
        RuleId::K7 => "a download is in progress",
        RuleId::K8 => "an upload is in progress",
        RuleId::K9 => "a terminal is open",
        RuleId::K10 => "a dev server is running",
        RuleId::K11 => "a debugger is attached",
    }
}

fn rule_short_name(rule: RuleId) -> &'static str {
    match rule {
        RuleId::K1 | RuleId::K2 | RuleId::K4 | RuleId::K5 | RuleId::K6 => "audio or call",
        RuleId::K3 => "window",
        RuleId::K7 => "download",
        RuleId::K8 => "upload",
        RuleId::K9 => "terminal",
        RuleId::K10 => "dev server",
        RuleId::K11 => "debugger",
    }
}

fn why_opening(app: &AppSnapshot) -> String {
    match app.state {
        AppState::NotRunning => format!("{} is not running.", app.name),
        AppState::Active => format!("{} is active.", app.name),
        AppState::WouldAct => format!("{}: would act.", app.name),
        AppState::Idle if app.kept_awake => format!("{} is kept awake.", app.name),
        AppState::Idle => format!("{} is idle.", app.name),
    }
}

fn why_rows(app: &AppSnapshot) -> Vec<String> {
    let mut rows = Vec::new();
    if is_vscode(app) {
        rows.push(rule_row("terminal", app.rules.get(RuleId::K9), None));
        rows.push(rule_row("dev server", app.rules.get(RuleId::K10), None));
        rows.push(rule_row("debugger", app.rules.get(RuleId::K11), None));
    }
    rows.push(rule_row(
        "window",
        app.rules.get(RuleId::K3),
        Some("fully covered"),
    ));
    rows.push(group_row(
        "audio, call",
        &[
            app.rules.get(RuleId::K1),
            app.rules.get(RuleId::K2),
            app.rules.get(RuleId::K4),
            app.rules.get(RuleId::K5),
            app.rules.get(RuleId::K6),
        ],
        Some("a silent call can't be detected"),
    ));
    rows.push(rule_row("download", app.rules.get(RuleId::K7), None));
    rows.push(rule_row(
        "upload",
        app.rules.get(RuleId::K8),
        Some("some uploads can't be detected"),
    ));
    rows
}

fn rule_row(label: &str, result: &RuleResult, clear_note: Option<&str>) -> String {
    match result {
        RuleResult::Clear => format_why_row(label, "clear", clear_note.unwrap_or("")),
        RuleResult::Active(reason) => format_why_row(label, "ACTIVE", reason),
        RuleResult::Unknown(reason) => format_why_row(label, "UNKNOWN", reason),
    }
}

fn group_row(label: &str, results: &[&RuleResult], clear_note: Option<&str>) -> String {
    if let Some(reason) = results.iter().find_map(|result| match result {
        RuleResult::Unknown(reason) => Some(reason.as_str()),
        _ => None,
    }) {
        return format_why_row(label, "UNKNOWN", reason);
    }
    if let Some(reason) = results.iter().find_map(|result| match result {
        RuleResult::Active(reason) => Some(reason.as_str()),
        _ => None,
    }) {
        return format_why_row(label, "ACTIVE", reason);
    }
    format_why_row(label, "clear", clear_note.unwrap_or(""))
}

fn format_why_row(label: &str, status: &str, detail: &str) -> String {
    if detail.is_empty() {
        format!("  {label:<13}{status}")
    } else {
        format!("  {label:<13}{status:<9}{detail}")
    }
}

fn why_closing(app: &AppSnapshot, level: Level) -> String {
    match app.state {
        AppState::NotRunning => "Not running.".to_string(),
        AppState::Active => "In front.".to_string(),
        AppState::WouldAct => idle_needs_line(app, "Would act."),
        AppState::Idle if app.kept_awake => {
            let mut line = idle_needs_line(app, "");
            if line.ends_with('.') {
                line.pop();
            }
            if !line.is_empty() {
                line.push_str(". ");
            }
            line.push_str("If the rules clear: would act.");
            line
        }
        AppState::Idle if level == Level::Calm => {
            format!(
                "Idle for {}. Memory is calm, so it would not act.",
                format_minutes_long(app.idle)
            )
        }
        AppState::Idle => idle_needs_line(app, "Not chosen yet."),
    }
}

fn idle_needs_line(app: &AppSnapshot, suffix: &str) -> String {
    let idle = format_minutes_long(app.idle);
    let mut line = match app.idle_needed {
        Some(needed) => format!("Idle for {idle} (needs {}).", needed.as_secs() / 60),
        None => format!("Idle for {idle}."),
    };
    if !suffix.is_empty() {
        line.push(' ');
        line.push_str(suffix);
    }
    line
}

fn is_vscode(app: &AppSnapshot) -> bool {
    app.id == VSCODE_BUNDLE_ID
}

fn level_word(level: Level) -> &'static str {
    match level {
        Level::Calm => "calm",
        Level::Tight => "tight",
        Level::High => "high",
        Level::Critical => "critical",
    }
}

fn format_minutes_long(duration: Duration) -> String {
    let minutes = duration.as_secs() / 60;
    if minutes == 1 {
        "1 min".to_string()
    } else {
        format!("{minutes} min")
    }
}

fn format_bytes(bytes: u64) -> String {
    let value = bytes as f64;
    if value >= GIB {
        format!("{} GB", format_two_sig(value / GIB))
    } else if value >= MIB {
        format!("{} MB", format_two_sig(value / MIB))
    } else if value >= KIB {
        format!("{} KB", format_two_sig(value / KIB))
    } else {
        format!("{bytes} B")
    }
}

fn format_two_sig(value: f64) -> String {
    if !value.is_finite() || value <= 0.0 {
        return "0".to_string();
    }
    let exp = value.log10().floor() as i32;
    let rounded = if exp >= 1 {
        let factor = 10f64.powi(exp - 1);
        (value / factor).round() * factor
    } else {
        let decimals = 1 - exp;
        let factor = 10f64.powi(decimals);
        (value * factor).round() / factor
    };
    if rounded >= 10.0 || exp >= 1 {
        format!("{rounded:.0}")
    } else if exp >= 0 {
        format!("{rounded:.1}")
    } else {
        let decimals = (1 - exp) as usize;
        format!("{rounded:.decimals$}")
    }
}

#[derive(Serialize)]
struct StatusJson {
    version: u32,
    paused: bool,
    pause_remaining_secs: Option<u64>,
    settings_warning: Option<String>,
    message: &'static str,
    memory: MemoryJson,
    apps: Vec<AppJson>,
    estimated_memory_saved: &'static str,
}

#[derive(Serialize)]
struct MemoryJson {
    level: &'static str,
    level_for_secs: u64,
    swap_used_bytes: Option<u64>,
    swap_used: String,
}

#[derive(Serialize)]
struct AppJson {
    name: String,
    id: String,
    state: &'static str,
    state_text: String,
    ram_bytes: Option<u64>,
    ram: String,
    idle_secs: u64,
    idle_needed_secs: Option<u64>,
    marked_for_secs: Option<u64>,
    partial: bool,
    kept_awake: bool,
    why: String,
}

impl StatusJson {
    fn from_snapshot(snapshot: &Snapshot, report: StatusReport<'_>) -> Self {
        Self {
            version: STATUS_JSON_VERSION,
            paused: snapshot.paused,
            pause_remaining_secs: snapshot.pause_remaining.map(|left| left.as_secs()),
            settings_warning: report.settings_warning.map(str::to_string),
            message: HEADER,
            memory: MemoryJson {
                level: level_word(snapshot.level),
                level_for_secs: snapshot.level_for.as_secs(),
                swap_used_bytes: snapshot.swap_used,
                swap_used: format_ram(snapshot.swap_used),
            },
            apps: snapshot
                .apps
                .iter()
                .map(|app| AppJson {
                    name: app.name.clone(),
                    id: app.id.clone(),
                    state: state_key(app),
                    state_text: state_text(app),
                    ram_bytes: app.ram_bytes,
                    ram: format_ram(app.ram_bytes),
                    idle_secs: app.idle.as_secs(),
                    idle_needed_secs: app.idle_needed.map(|needed| needed.as_secs()),
                    marked_for_secs: app.marked_for.map(|marked| marked.as_secs()),
                    partial: app.partial,
                    kept_awake: app.kept_awake,
                    why: why_summary(app, snapshot.level),
                })
                .collect(),
            estimated_memory_saved: "none",
        }
    }
}

fn state_key(app: &AppSnapshot) -> &'static str {
    match app.state {
        AppState::WouldAct => "would_act",
        AppState::Idle if app.kept_awake => "kept_awake",
        AppState::Idle => "idle",
        AppState::Active => "active",
        AppState::NotRunning => "not_running",
    }
}
