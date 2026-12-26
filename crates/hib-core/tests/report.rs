//! `status` and `why` wording against saved expected files.

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use hib_core::{
    AppSnapshot, AppState, Level, RuleId, RuleResult, RuleSet, Snapshot, StatusReport, format_ram,
    not_running_text, status_json, status_text, why_text,
};

const GIB: u64 = 1024 * 1024 * 1024;
const MIB: u64 = 1024 * 1024;

fn expected(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/expected")
        .join(name);
    fs::read_to_string(&path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()))
}

fn assert_expected(name: &str, actual: &str) {
    let want = expected(name);
    assert_eq!(actual, want, "output differed from tests/expected/{name}");
}

fn minutes(n: u64) -> Duration {
    Duration::from_secs(n * 60)
}

fn gib(tenths: u64) -> u64 {
    // tenths of a GiB, so 13 means 1.3 GiB.
    tenths * GIB / 10
}

fn clear_rules() -> RuleSet {
    RuleSet::all_clear()
}

fn vscode_kept_awake_rules() -> RuleSet {
    let mut rules = RuleSet::all_clear();
    rules.set(RuleId::K9, RuleResult::Active("zsh (pid 4121)".to_string()));
    rules.set(
        RuleId::K10,
        RuleResult::Active("node (pid 4188), listening on port 5173".to_string()),
    );
    rules
}

struct AppSpec<'a> {
    name: &'a str,
    id: &'a str,
    state: AppState,
    ram_bytes: Option<u64>,
    idle_min: u64,
    idle_needed_min: Option<u64>,
    partial: bool,
    rules: RuleSet,
    marked_for_min: Option<u64>,
    kept_awake: bool,
    blocked_by: Option<RuleId>,
}

fn app(spec: AppSpec<'_>) -> AppSnapshot {
    AppSnapshot {
        name: spec.name.to_string(),
        id: spec.id.to_string(),
        state: spec.state,
        ram_bytes: spec.ram_bytes,
        idle: minutes(spec.idle_min),
        idle_needed: spec.idle_needed_min.map(minutes),
        partial: spec.partial,
        rules: spec.rules,
        marked_for: spec.marked_for_min.map(minutes),
        kept_awake: spec.kept_awake,
        blocked_by: spec.blocked_by,
    }
}

fn spec_status_snapshot() -> Snapshot {
    Snapshot {
        paused: false,
        pause_remaining: None,
        level: Level::Tight,
        level_for: minutes(6),
        swap_used: Some(gib(23)),
        apps: vec![
            app(AppSpec {
                name: "chrome",
                id: "com.google.Chrome",
                state: AppState::WouldAct,
                ram_bytes: Some(gib(13)),
                idle_min: 14,
                idle_needed_min: Some(10),
                partial: false,
                rules: clear_rules(),
                marked_for_min: Some(4),
                kept_awake: false,
                blocked_by: None,
            }),
            app(AppSpec {
                name: "vscode",
                id: "com.microsoft.VSCode",
                state: AppState::Idle,
                ram_bytes: Some(gib(11)),
                idle_min: 22,
                idle_needed_min: Some(10),
                partial: false,
                rules: vscode_kept_awake_rules(),
                marked_for_min: None,
                kept_awake: true,
                blocked_by: Some(RuleId::K9),
            }),
            app(AppSpec {
                name: "safari",
                id: "com.apple.Safari",
                state: AppState::Idle,
                ram_bytes: Some(210 * MIB),
                idle_min: 8,
                idle_needed_min: Some(10),
                partial: true,
                rules: clear_rules(),
                marked_for_min: None,
                kept_awake: false,
                blocked_by: None,
            }),
        ],
    }
}

fn spec_why_snapshot() -> Snapshot {
    Snapshot {
        paused: false,
        pause_remaining: None,
        level: Level::Tight,
        level_for: minutes(6),
        swap_used: Some(gib(23)),
        apps: vec![app(AppSpec {
            name: "vscode",
            id: "com.microsoft.VSCode",
            state: AppState::Idle,
            ram_bytes: Some(gib(11)),
            idle_min: 22,
            idle_needed_min: Some(10),
            partial: false,
            rules: vscode_kept_awake_rules(),
            marked_for_min: None,
            kept_awake: true,
            blocked_by: Some(RuleId::K9),
        })],
    }
}

fn all_outputs() -> Vec<String> {
    let spec = spec_status_snapshot();
    let report = StatusReport::default();
    vec![
        status_text(&spec, report),
        status_json(&spec, report),
        why_text(&spec_why_snapshot(), "vscode"),
        not_running_text(),
        status_text(&no_apps_snapshot(), report),
        status_json(&no_apps_snapshot(), report),
        status_text(&paused_snapshot(), report),
        status_json(&paused_snapshot(), report),
        status_text(
            &spec,
            StatusReport {
                settings_warning: Some("settings file is invalid; keeping the last good settings."),
            },
        ),
        status_json(
            &spec,
            StatusReport {
                settings_warning: Some("settings file is invalid; keeping the last good settings."),
            },
        ),
        status_text(&unreadable_snapshot(), report),
        status_json(&unreadable_snapshot(), report),
        why_text(&unreadable_snapshot(), "chrome"),
    ]
}

fn no_apps_snapshot() -> Snapshot {
    Snapshot {
        paused: false,
        pause_remaining: None,
        level: Level::Calm,
        level_for: minutes(3),
        swap_used: Some(0),
        apps: Vec::new(),
    }
}

fn paused_snapshot() -> Snapshot {
    let mut snapshot = spec_status_snapshot();
    snapshot.paused = true;
    snapshot.pause_remaining = Some(minutes(24));
    snapshot.apps[0].state = AppState::Idle;
    snapshot.apps[0].marked_for = None;
    snapshot
}

fn unreadable_snapshot() -> Snapshot {
    Snapshot {
        paused: false,
        pause_remaining: None,
        level: Level::Tight,
        level_for: minutes(6),
        swap_used: None,
        apps: vec![app(AppSpec {
            name: "chrome",
            id: "com.google.Chrome",
            state: AppState::Idle,
            ram_bytes: None,
            idle_min: 14,
            idle_needed_min: Some(10),
            partial: false,
            rules: {
                let mut rules = RuleSet::all_clear();
                rules.set(
                    RuleId::K3,
                    RuleResult::Unknown("window list missing".to_string()),
                );
                rules
            },
            marked_for_min: None,
            kept_awake: true,
            blocked_by: Some(RuleId::K3),
        })],
    }
}

#[test]
fn report_status_matches_spec_example() {
    assert_expected(
        "status-example.txt",
        &status_text(&spec_status_snapshot(), StatusReport::default()),
    );
}

#[test]
fn report_status_json_matches_spec_example() {
    let json = status_json(&spec_status_snapshot(), StatusReport::default());
    assert!(
        json.contains("\"version\": 1"),
        "status JSON must include a version field, got {json}"
    );
    assert_expected("status-example.json", &json);
}

#[test]
fn report_why_matches_spec_example() {
    assert_expected("why-vscode.txt", &why_text(&spec_why_snapshot(), "vscode"));
}

#[test]
fn report_status_not_running_matches_spec_example() {
    assert_expected("status-not-running.txt", &not_running_text());
}

#[test]
fn report_status_no_apps_listed() {
    let snapshot = no_apps_snapshot();
    assert_expected(
        "status-no-apps.txt",
        &status_text(&snapshot, StatusReport::default()),
    );
    assert_expected(
        "status-no-apps.json",
        &status_json(&snapshot, StatusReport::default()),
    );
}

#[test]
fn report_status_paused() {
    let snapshot = paused_snapshot();
    assert_expected(
        "status-paused.txt",
        &status_text(&snapshot, StatusReport::default()),
    );
    assert_expected(
        "status-paused.json",
        &status_json(&snapshot, StatusReport::default()),
    );
}

#[test]
fn report_status_bad_settings() {
    let report = StatusReport {
        settings_warning: Some("settings file is invalid; keeping the last good settings."),
    };
    let snapshot = spec_status_snapshot();
    assert_expected("status-bad-settings.txt", &status_text(&snapshot, report));
    assert_expected("status-bad-settings.json", &status_json(&snapshot, report));
}

#[test]
fn report_unreadable_value() {
    let snapshot = unreadable_snapshot();
    let text = status_text(&snapshot, StatusReport::default());
    assert!(
        text.contains("not available"),
        "unreadable RAM or swap must say not available, got {text}"
    );
    assert_eq!(format_ram(None), "not available");
    assert_expected("status-unreadable.txt", &text);
    assert_expected(
        "status-unreadable.json",
        &status_json(&snapshot, StatusReport::default()),
    );
    assert_expected("why-unreadable.txt", &why_text(&snapshot, "chrome"));
}

#[test]
fn report_never_uses_banned_words() {
    const BANNED: &[&str] = &[
        "freed",
        "cleaned",
        "boosted",
        "optimized",
        "slowed",
        "asleep",
    ];
    for output in all_outputs() {
        let lower = output.to_ascii_lowercase();
        for word in BANNED {
            assert!(
                !lower.contains(word),
                "output must not contain {word:?}: {output}"
            );
        }
    }
}
