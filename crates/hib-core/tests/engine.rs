//! Dry-run engine: state arrows, keep-awake rules, holds, pause and the mark invariant.

use std::time::Duration;

use hib_core::limits::{
    ACTION_INTERVAL, CALM_CLEAR_AFTER, CALM_CLEAR_QUIET, CALM_CLEAR_STAGGER, K1_HOLD, K4_HOLD,
    MIN_APP_RAM_BYTES,
};
use hib_core::memory::{PRESSURE_NORMAL, PRESSURE_WARNING};
use hib_core::{
    AppReading, AppState, ClearReason, Config, Engine, Event, Level, MemoryReading, RuleId,
    RuleResult, RuleSet, SystemReading,
};

const PAGE: u64 = 16 * 1024;
const STEP: Duration = Duration::from_secs(5);
const LARGE_RAM: u64 = MIN_APP_RAM_BYTES + 50 * 1024 * 1024;
const SMALL_RAM: u64 = MIN_APP_RAM_BYTES - 1;

fn config() -> Config {
    Config::parse(
        r#"
mode = "dry-run"

[idle_minutes]
tight = 1
high = 1
critical = 1

[[app]]
id = "com.google.Chrome"
name = "chrome"

[[app]]
id = "com.microsoft.VSCode"
name = "vscode"

[[app]]
id = "com.apple.Safari"
name = "safari"
"#,
    )
    .expect("test config")
}

fn memory(pressure: u32) -> MemoryReading {
    MemoryReading {
        pressure_level: pressure,
        swap_ins: 0,
        swap_outs: 0,
        page_size: PAGE,
        swap_used: 0,
    }
}

fn clear_app(name: &str, id: &str, ram: u64) -> AppReading {
    AppReading {
        name: name.to_string(),
        id: id.to_string(),
        running: true,
        ram_bytes: Some(ram),
        partial: id == "com.apple.Safari",
        rules: RuleSet::all_clear(),
    }
}

fn listed_apps(chrome_ram: u64, vscode_ram: u64, safari_ram: u64) -> Vec<AppReading> {
    vec![
        clear_app("chrome", "com.google.Chrome", chrome_ram),
        clear_app("vscode", "com.microsoft.VSCode", vscode_ram),
        clear_app("safari", "com.apple.Safari", safari_ram),
    ]
}

fn reading(front: Option<&str>, pressure: u32, apps: Vec<AppReading>) -> SystemReading {
    SystemReading {
        memory: memory(pressure),
        front: front.map(str::to_string),
        sleeping: false,
        apps,
    }
}

fn state_of(engine_out: &hib_core::EngineOutput, name: &str) -> AppState {
    engine_out
        .snapshot
        .apps
        .iter()
        .find(|app| app.name == name)
        .map(|app| app.state)
        .unwrap_or(AppState::NotRunning)
}

struct Harness {
    engine: Engine,
    now: Duration,
}

impl Harness {
    fn new() -> Self {
        Self {
            engine: Engine::new(config()),
            now: Duration::ZERO,
        }
    }

    fn observe(
        &mut self,
        front: Option<&str>,
        pressure: u32,
        apps: Vec<AppReading>,
    ) -> hib_core::EngineOutput {
        self.engine
            .observe(self.now, reading(front, pressure, apps))
    }

    fn step(
        &mut self,
        front: Option<&str>,
        pressure: u32,
        apps: Vec<AppReading>,
    ) -> hib_core::EngineOutput {
        self.now += STEP;
        self.observe(front, pressure, apps)
    }

    fn launch_background(&mut self) -> hib_core::EngineOutput {
        self.observe(
            Some("vscode"),
            PRESSURE_NORMAL,
            listed_apps(LARGE_RAM, LARGE_RAM, SMALL_RAM),
        )
    }

    fn drive_until(
        &mut self,
        target: Duration,
        front: Option<&str>,
        pressure: u32,
        apps: Vec<AppReading>,
    ) {
        while self.now + STEP <= target {
            self.step(front, pressure, apps.clone());
        }
        if self.now < target {
            self.now = target;
            self.observe(front, pressure, apps);
        }
    }

    fn make_tight_and_idle(&mut self) -> hib_core::EngineOutput {
        self.launch_background();
        let apps = listed_apps(LARGE_RAM, LARGE_RAM / 2, SMALL_RAM);
        self.drive_until(
            Duration::from_secs(10),
            Some("vscode"),
            PRESSURE_WARNING,
            apps.clone(),
        );
        self.drive_until(
            Duration::from_secs(70),
            Some("vscode"),
            PRESSURE_WARNING,
            apps,
        );
        hib_core::EngineOutput {
            events: Vec::new(),
            snapshot: self.engine.snapshot().clone(),
        }
    }
}

fn marked(events: &[Event], name: &str) -> bool {
    events
        .iter()
        .any(|event| matches!(event, Event::Marked { app, .. } if app == name))
}

fn cleared(events: &[Event], name: &str, reason: ClearReason) -> bool {
    events.iter().any(|event| {
        matches!(
            event,
            Event::Cleared { app, reason: got } if app == name && *got == reason
        )
    })
}

#[test]
fn engine_not_running_to_active_when_launched_in_front() {
    let mut harness = Harness::new();
    let out = harness.observe(
        Some("chrome"),
        PRESSURE_NORMAL,
        listed_apps(LARGE_RAM, LARGE_RAM, SMALL_RAM),
    );
    assert_eq!(state_of(&out, "chrome"), AppState::Active);
}

#[test]
fn engine_not_running_to_idle_when_launched_in_background() {
    let mut harness = Harness::new();
    let out = harness.launch_background();
    assert_eq!(state_of(&out, "chrome"), AppState::Idle);
    assert_eq!(state_of(&out, "vscode"), AppState::Active);
}

#[test]
fn engine_active_to_idle_when_another_app_comes_to_front() {
    let mut harness = Harness::new();
    harness.observe(
        Some("chrome"),
        PRESSURE_NORMAL,
        listed_apps(LARGE_RAM, LARGE_RAM, SMALL_RAM),
    );
    let out = harness.step(
        Some("vscode"),
        PRESSURE_NORMAL,
        listed_apps(LARGE_RAM, LARGE_RAM, SMALL_RAM),
    );
    assert_eq!(state_of(&out, "chrome"), AppState::Idle);
    assert_eq!(state_of(&out, "vscode"), AppState::Active);
}

#[test]
fn engine_idle_to_active_when_user_switches_to_it() {
    let mut harness = Harness::new();
    harness.launch_background();
    let out = harness.step(
        Some("chrome"),
        PRESSURE_NORMAL,
        listed_apps(LARGE_RAM, LARGE_RAM, SMALL_RAM),
    );
    assert_eq!(state_of(&out, "chrome"), AppState::Active);
}

#[test]
fn engine_idle_to_would_act_when_chosen() {
    let mut harness = Harness::new();
    let out = harness.make_tight_and_idle();
    assert_eq!(out.snapshot.level, Level::Tight);
    assert_eq!(state_of(&out, "chrome"), AppState::WouldAct);
    assert!(marked(&out.events, "chrome") || state_of(&out, "chrome") == AppState::WouldAct);
}

#[test]
fn engine_would_act_to_active_when_user_switches_to_it() {
    let mut harness = Harness::new();
    harness.make_tight_and_idle();
    let out = harness.step(
        Some("chrome"),
        PRESSURE_WARNING,
        listed_apps(LARGE_RAM, LARGE_RAM / 2, SMALL_RAM),
    );
    assert_eq!(state_of(&out, "chrome"), AppState::Active);
    assert!(cleared(&out.events, "chrome", ClearReason::Switch));
}

#[test]
fn engine_would_act_to_idle_when_rule_applies() {
    let mut harness = Harness::new();
    harness.make_tight_and_idle();
    let mut apps = listed_apps(LARGE_RAM, LARGE_RAM / 2, SMALL_RAM);
    apps[0]
        .rules
        .set(RuleId::K1, RuleResult::Active("audio".into()));
    let out = harness.step(Some("vscode"), PRESSURE_WARNING, apps);
    assert_eq!(state_of(&out, "chrome"), AppState::Idle);
    assert!(cleared(&out.events, "chrome", ClearReason::Rule));
}

#[test]
fn engine_would_act_to_idle_when_paused() {
    let mut harness = Harness::new();
    harness.make_tight_and_idle();
    let out = harness.engine.pause(harness.now, None);
    assert_eq!(state_of(&out, "chrome"), AppState::Idle);
    assert!(cleared(&out.events, "chrome", ClearReason::Pause));
    assert!(out.snapshot.paused);
}

#[test]
fn engine_would_act_to_idle_after_calm() {
    let mut harness = Harness::new();
    harness.make_tight_and_idle();
    let apps = listed_apps(LARGE_RAM, LARGE_RAM / 2, SMALL_RAM);
    harness.drive_until(
        harness.now + Duration::from_secs(130),
        Some("vscode"),
        PRESSURE_NORMAL,
        apps.clone(),
    );
    assert_eq!(harness.engine.snapshot().level, Level::Calm);
    assert_eq!(
        harness
            .engine
            .snapshot()
            .apps
            .iter()
            .find(|app| app.name == "chrome")
            .unwrap()
            .state,
        AppState::WouldAct
    );
    let calm_ready = harness.now + CALM_CLEAR_AFTER;
    harness.drive_until(calm_ready, Some("vscode"), PRESSURE_NORMAL, apps);
    let chrome = harness
        .engine
        .snapshot()
        .apps
        .iter()
        .find(|app| app.name == "chrome")
        .unwrap();
    assert_eq!(chrome.state, AppState::Idle);
}

#[test]
fn engine_any_state_to_not_running_when_app_exits() {
    let mut harness = Harness::new();
    harness.observe(
        Some("chrome"),
        PRESSURE_NORMAL,
        listed_apps(LARGE_RAM, LARGE_RAM, SMALL_RAM),
    );
    let mut apps = listed_apps(LARGE_RAM, LARGE_RAM, SMALL_RAM);
    apps[0].running = false;
    let out = harness.step(Some("vscode"), PRESSURE_NORMAL, apps);
    assert_eq!(state_of(&out, "chrome"), AppState::NotRunning);

    let mut harness = Harness::new();
    harness.launch_background();
    let mut apps = listed_apps(LARGE_RAM, LARGE_RAM, SMALL_RAM);
    apps[0].running = false;
    let out = harness.step(Some("vscode"), PRESSURE_NORMAL, apps);
    assert_eq!(state_of(&out, "chrome"), AppState::NotRunning);

    let mut harness = Harness::new();
    harness.make_tight_and_idle();
    let mut apps = listed_apps(LARGE_RAM, LARGE_RAM / 2, SMALL_RAM);
    apps[0].running = false;
    let out = harness.step(Some("vscode"), PRESSURE_WARNING, apps);
    assert_eq!(state_of(&out, "chrome"), AppState::NotRunning);
    assert!(cleared(&out.events, "chrome", ClearReason::NotRunning));
}

#[test]
fn engine_each_rule_blocks_when_active_and_when_unknown() {
    for rule in RuleId::ALL {
        for result in [
            RuleResult::Active(format!("{rule} active")),
            RuleResult::Unknown(format!("{rule} unknown")),
        ] {
            let mut harness = Harness::new();
            harness.launch_background();
            let mut apps = listed_apps(LARGE_RAM, SMALL_RAM, SMALL_RAM);
            apps[0].rules.set(rule, result.clone());
            apps[1].rules = RuleSet::all_clear();
            apps[1].ram_bytes = Some(SMALL_RAM);
            harness.drive_until(
                Duration::from_secs(10),
                Some("vscode"),
                PRESSURE_WARNING,
                apps.clone(),
            );
            let out = {
                harness.drive_until(
                    Duration::from_secs(70),
                    Some("vscode"),
                    PRESSURE_WARNING,
                    apps,
                );
                harness.engine.snapshot().clone()
            };
            let chrome = out.apps.iter().find(|app| app.name == "chrome").unwrap();
            assert_ne!(
                chrome.state,
                AppState::WouldAct,
                "{rule} {result:?} must block marking"
            );
            assert!(
                chrome.kept_awake,
                "{rule} {result:?} should keep chrome awake"
            );
        }
    }
}

#[test]
fn engine_k1_hold_after_sound_stops() {
    let mut harness = Harness::new();
    harness.launch_background();
    let mut apps = listed_apps(LARGE_RAM, SMALL_RAM, SMALL_RAM);
    apps[2].running = false;
    apps[0]
        .rules
        .set(RuleId::K1, RuleResult::Active("audio".into()));
    harness.drive_until(
        Duration::from_secs(10),
        Some("vscode"),
        PRESSURE_WARNING,
        apps.clone(),
    );
    apps[0].rules.set(RuleId::K1, RuleResult::Clear);
    let stopped = harness.now;
    harness.drive_until(
        stopped + K1_HOLD - Duration::from_secs(1),
        Some("vscode"),
        PRESSURE_WARNING,
        apps.clone(),
    );
    let chrome = harness
        .engine
        .snapshot()
        .apps
        .iter()
        .find(|app| app.name == "chrome")
        .unwrap();
    assert_ne!(chrome.state, AppState::WouldAct);

    harness.drive_until(
        (stopped + K1_HOLD).max(harness.now + STEP),
        Some("vscode"),
        PRESSURE_WARNING,
        apps,
    );
    let chrome = harness
        .engine
        .snapshot()
        .apps
        .iter()
        .find(|app| app.name == "chrome")
        .unwrap();
    assert_eq!(chrome.state, AppState::WouldAct);
}

#[test]
fn engine_k4_hold_after_microphone_stops() {
    let mut harness = Harness::new();
    harness.launch_background();
    let mut apps = listed_apps(LARGE_RAM, SMALL_RAM, SMALL_RAM);
    apps[2].running = false;
    apps[0]
        .rules
        .set(RuleId::K4, RuleResult::Active("mic".into()));
    harness.drive_until(
        Duration::from_secs(10),
        Some("vscode"),
        PRESSURE_WARNING,
        apps.clone(),
    );
    apps[0].rules.set(RuleId::K4, RuleResult::Clear);
    let stopped = harness.now;
    harness.drive_until(
        stopped + K4_HOLD - Duration::from_secs(1),
        Some("vscode"),
        PRESSURE_WARNING,
        apps.clone(),
    );
    let chrome = harness
        .engine
        .snapshot()
        .apps
        .iter()
        .find(|app| app.name == "chrome")
        .unwrap();
    assert_ne!(chrome.state, AppState::WouldAct);

    harness.drive_until(stopped + K4_HOLD, Some("vscode"), PRESSURE_WARNING, apps);
    let chrome = harness
        .engine
        .snapshot()
        .apps
        .iter()
        .find(|app| app.name == "chrome")
        .unwrap();
    assert_eq!(chrome.state, AppState::WouldAct);
}

#[test]
fn engine_timed_pause_ends_and_clears_marks() {
    let mut harness = Harness::new();
    harness.make_tight_and_idle();
    let pause_for = Duration::from_secs(30);
    let out = harness.engine.pause(harness.now, Some(pause_for));
    assert!(out.snapshot.paused);
    assert_eq!(out.snapshot.pause_remaining, Some(pause_for));
    assert_eq!(state_of(&out, "chrome"), AppState::Idle);

    harness.now += Duration::from_secs(10);
    let still = harness.observe(
        Some("chrome"),
        PRESSURE_WARNING,
        listed_apps(LARGE_RAM, LARGE_RAM, SMALL_RAM),
    );
    assert!(still.snapshot.paused);
    assert_eq!(state_of(&still, "chrome"), AppState::Active);

    harness.now += pause_for;
    let resumed = harness.observe(
        Some("vscode"),
        PRESSURE_WARNING,
        listed_apps(LARGE_RAM, LARGE_RAM / 2, SMALL_RAM),
    );
    assert!(!resumed.snapshot.paused);
    assert_eq!(resumed.snapshot.level, Level::Calm);
}

#[test]
fn engine_chooses_largest_then_waits_and_skips_marked() {
    let mut harness = Harness::new();
    harness.launch_background();
    let apps = listed_apps(LARGE_RAM + 10, LARGE_RAM, SMALL_RAM);
    harness.drive_until(
        Duration::from_secs(10),
        Some("finder"),
        PRESSURE_WARNING,
        apps.clone(),
    );
    let first = {
        harness.drive_until(
            Duration::from_secs(70),
            Some("finder"),
            PRESSURE_WARNING,
            apps.clone(),
        );
        harness.engine.snapshot().clone()
    };
    assert_eq!(
        first
            .apps
            .iter()
            .find(|app| app.name == "chrome")
            .unwrap()
            .state,
        AppState::WouldAct
    );
    assert_ne!(
        first
            .apps
            .iter()
            .find(|app| app.name == "vscode")
            .unwrap()
            .state,
        AppState::WouldAct
    );

    let marked_at = harness.now
        - first
            .apps
            .iter()
            .find(|app| app.name == "chrome")
            .unwrap()
            .marked_for
            .unwrap();
    harness.drive_until(
        marked_at + ACTION_INTERVAL - Duration::from_secs(1),
        Some("finder"),
        PRESSURE_WARNING,
        apps.clone(),
    );
    assert_ne!(
        harness
            .engine
            .snapshot()
            .apps
            .iter()
            .find(|app| app.name == "vscode")
            .unwrap()
            .state,
        AppState::WouldAct
    );

    harness.drive_until(
        marked_at + ACTION_INTERVAL,
        Some("finder"),
        PRESSURE_WARNING,
        apps,
    );
    assert_eq!(
        harness
            .engine
            .snapshot()
            .apps
            .iter()
            .find(|app| app.name == "vscode")
            .unwrap()
            .state,
        AppState::WouldAct
    );
}

#[test]
fn engine_safari_is_partial_and_considered_last() {
    let mut harness = Harness::new();
    harness.observe(
        Some("vscode"),
        PRESSURE_NORMAL,
        listed_apps(LARGE_RAM, LARGE_RAM, LARGE_RAM * 2),
    );
    let apps = listed_apps(LARGE_RAM, SMALL_RAM, LARGE_RAM * 2);
    harness.drive_until(
        Duration::from_secs(10),
        Some("vscode"),
        PRESSURE_WARNING,
        apps.clone(),
    );
    harness.drive_until(
        Duration::from_secs(70),
        Some("vscode"),
        PRESSURE_WARNING,
        apps,
    );
    let snap = harness.engine.snapshot();
    let safari = snap.apps.iter().find(|app| app.name == "safari").unwrap();
    assert!(safari.partial);
    assert_eq!(
        snap.apps
            .iter()
            .find(|app| app.name == "chrome")
            .unwrap()
            .state,
        AppState::WouldAct
    );
    assert_ne!(safari.state, AppState::WouldAct);
}

#[test]
fn engine_skips_apps_under_ram_limit_except_safari() {
    let mut harness = Harness::new();
    harness.observe(
        Some("vscode"),
        PRESSURE_NORMAL,
        listed_apps(SMALL_RAM, SMALL_RAM, SMALL_RAM),
    );
    let apps = listed_apps(SMALL_RAM, SMALL_RAM, SMALL_RAM);
    harness.drive_until(
        Duration::from_secs(10),
        Some("vscode"),
        PRESSURE_WARNING,
        apps.clone(),
    );
    harness.drive_until(
        Duration::from_secs(70),
        Some("vscode"),
        PRESSURE_WARNING,
        apps,
    );
    let snap = harness.engine.snapshot();
    assert_ne!(
        snap.apps
            .iter()
            .find(|app| app.name == "chrome")
            .unwrap()
            .state,
        AppState::WouldAct
    );
    assert_eq!(
        snap.apps
            .iter()
            .find(|app| app.name == "safari")
            .unwrap()
            .state,
        AppState::WouldAct
    );
}

#[test]
fn engine_calm_clears_one_at_a_time_and_leaves_quiet() {
    let mut harness = Harness::new();
    harness.launch_background();
    let mut apps = listed_apps(LARGE_RAM + 10, LARGE_RAM, SMALL_RAM);
    apps[2].running = false;
    harness.drive_until(
        Duration::from_secs(10),
        Some("finder"),
        PRESSURE_WARNING,
        apps.clone(),
    );
    harness.drive_until(
        Duration::from_secs(70),
        Some("finder"),
        PRESSURE_WARNING,
        apps.clone(),
    );
    harness.drive_until(
        harness.now + ACTION_INTERVAL,
        Some("finder"),
        PRESSURE_WARNING,
        apps.clone(),
    );
    assert_eq!(
        harness
            .engine
            .snapshot()
            .apps
            .iter()
            .filter(|app| app.state == AppState::WouldAct)
            .count(),
        2
    );

    harness.drive_until(
        harness.now + Duration::from_secs(130),
        Some("finder"),
        PRESSURE_NORMAL,
        apps.clone(),
    );
    assert_eq!(harness.engine.snapshot().level, Level::Calm);
    let after_fall = harness.now;
    harness.drive_until(
        after_fall + CALM_CLEAR_AFTER,
        Some("finder"),
        PRESSURE_NORMAL,
        apps.clone(),
    );
    let marked_after_first = harness
        .engine
        .snapshot()
        .apps
        .iter()
        .filter(|app| app.state == AppState::WouldAct)
        .count();
    assert_eq!(marked_after_first, 1);

    harness.drive_until(
        harness.now + CALM_CLEAR_STAGGER,
        Some("finder"),
        PRESSURE_NORMAL,
        apps.clone(),
    );
    assert_eq!(
        harness
            .engine
            .snapshot()
            .apps
            .iter()
            .filter(|app| app.state == AppState::WouldAct)
            .count(),
        0
    );

    harness.drive_until(
        harness.now + Duration::from_secs(10),
        Some("finder"),
        PRESSURE_WARNING,
        apps.clone(),
    );
    harness.drive_until(
        harness.now + Duration::from_secs(10),
        Some("finder"),
        PRESSURE_WARNING,
        apps.clone(),
    );
    assert_eq!(
        harness
            .engine
            .snapshot()
            .apps
            .iter()
            .filter(|app| app.state == AppState::WouldAct)
            .count(),
        0,
        "quiet period must keep recently cleared apps unmarked"
    );

    harness.drive_until(
        harness.now + CALM_CLEAR_QUIET,
        Some("finder"),
        PRESSURE_WARNING,
        apps,
    );
}

#[test]
fn engine_blocked_event_when_rule_keeps_idle_app_awake() {
    let mut harness = Harness::new();
    harness.launch_background();
    let mut apps = listed_apps(LARGE_RAM, SMALL_RAM, SMALL_RAM);
    apps[0]
        .rules
        .set(RuleId::K9, RuleResult::Active("terminal".into()));
    harness.drive_until(
        Duration::from_secs(10),
        Some("vscode"),
        PRESSURE_WARNING,
        apps.clone(),
    );
    let mut saw_blocked = false;
    let target = Duration::from_secs(70);
    while harness.now < target {
        let out = harness.step(Some("vscode"), PRESSURE_WARNING, apps.clone());
        if out.events.iter().any(|event| {
            matches!(
                event,
                Event::Blocked {
                    app,
                    rule: RuleId::K9,
                    ..
                } if app == "chrome"
            )
        }) {
            saw_blocked = true;
        }
    }
    assert!(saw_blocked);
}

#[test]
fn engine_property_never_marks_front_unlisted_or_blocked_apps() {
    let mut rng = Rng::new(0xC0FFEE);
    for _case in 0..80 {
        let mut harness = Harness::new();
        let mut apps = listed_apps(LARGE_RAM, LARGE_RAM, SMALL_RAM);
        harness.observe(Some("vscode"), PRESSURE_NORMAL, apps.clone());
        for _step in 0..40 {
            let front = match rng.usize(5) {
                0 => Some("chrome"),
                1 => Some("vscode"),
                2 => Some("safari"),
                3 => Some("finder"),
                _ => None,
            };
            let pressure = if rng.bool() {
                PRESSURE_WARNING
            } else {
                PRESSURE_NORMAL
            };
            for app in &mut apps {
                app.running = rng.usize(8) != 0;
                app.ram_bytes = Some(if rng.bool() { LARGE_RAM } else { SMALL_RAM });
                app.rules = RuleSet::all_clear();
                if rng.usize(4) == 0 {
                    let rule = RuleId::ALL[rng.usize(11)];
                    let result = if rng.bool() {
                        RuleResult::Active("busy".into())
                    } else {
                        RuleResult::Unknown("unread".into())
                    };
                    app.rules.set(rule, result);
                }
            }
            let mut reading_apps = apps.clone();
            reading_apps.push(AppReading {
                name: "finder".into(),
                id: "com.apple.finder".into(),
                running: true,
                ram_bytes: Some(LARGE_RAM * 4),
                partial: false,
                rules: RuleSet::all_clear(),
            });
            if rng.usize(12) == 0 {
                harness
                    .engine
                    .pause(harness.now, Some(Duration::from_secs(15)));
            }
            if rng.usize(16) == 0 {
                harness.engine.resume(harness.now);
            }
            let out = harness.step(front, pressure, reading_apps);
            assert_invariant(&out, front);
        }
    }
}

fn assert_invariant(out: &hib_core::EngineOutput, front: Option<&str>) {
    for event in &out.events {
        if let Event::Marked { app, .. } = event {
            assert_ne!(app, "finder", "unlisted app must never be marked");
            assert_ne!(front, Some(app.as_str()), "front app must never be marked");
        }
    }
    for app in &out.snapshot.apps {
        if app.state == AppState::WouldAct {
            assert_ne!(
                front,
                Some(app.name.as_str()),
                "{} is in front and must not be marked",
                app.name
            );
            assert!(
                app.rules.all_rules_clear(),
                "{} has a blocking rule and must not be marked",
                app.name
            );
        }
    }
    assert!(
        out.snapshot.apps.iter().all(|app| app.name != "finder"),
        "unlisted apps stay out of the snapshot"
    );
}

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn usize(&mut self, max: usize) -> usize {
        (self.next() as usize) % max
    }

    fn bool(&mut self) -> bool {
        self.next() & 1 == 1
    }
}

#[test]
fn brief_switch_clears_mark_and_sleep_does_not_age_idle_time() {
    let mut h = Harness::new();
    assert_eq!(
        state_of(&h.make_tight_and_idle(), "chrome"),
        AppState::WouldAct
    );
    let out = h.engine.workspace_changed(h.now, Some("chrome"), false);
    assert!(cleared(&out.events, "chrome", ClearReason::Switch));
    assert_eq!(state_of(&out, "chrome"), AppState::Active);
    h.engine.workspace_changed(h.now, None, false);
    h.engine.workspace_changed(h.now + STEP, None, true);
    let out = h
        .engine
        .workspace_changed(h.now + Duration::from_secs(3600), None, false);
    assert_eq!(state_of(&out, "chrome"), AppState::Idle);
    assert_eq!(out.snapshot.apps[0].idle, STEP);
    assert!(out.events.is_empty());
}
