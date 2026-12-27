//! Dry-run decisions: when the program would act, and why not otherwise.
//!
//! Time is a [`Duration`] since the program started. The core never reads a clock.

use std::collections::HashMap;
use std::time::Duration;

use crate::config::Config;
use crate::idle::{IdleTracker, idle_needed};
use crate::limits::{
    ACTION_INTERVAL, CALM_CLEAR_AFTER, CALM_CLEAR_QUIET, CALM_CLEAR_STAGGER, MIN_APP_RAM_BYTES,
    SAFARI_BUNDLE_ID,
};
use crate::memory::{Level, MemoryReading, MemoryTracker};
use crate::rules::{RuleHolds, RuleId, RuleSet};
use crate::snapshot::{AppSnapshot, AppState, ClearReason, EngineOutput, Event, Snapshot};

/// One app's processes, RAM and rule results at one moment.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppReading {
    /// Settings name, such as `chrome`.
    pub name: String,
    /// Bundle ID, such as `com.google.Chrome`.
    pub id: String,
    pub running: bool,
    /// Resident RAM in bytes. `None` when it could not be read.
    pub ram_bytes: Option<u64>,
    /// Safari and any other partial reading.
    pub partial: bool,
    pub rules: RuleSet,
}

impl AppReading {
    /// A running app with unread rules and unread RAM.
    pub fn new(name: impl Into<String>, id: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            id: id.into(),
            running: true,
            ram_bytes: None,
            partial: false,
            rules: RuleSet::unknown("not read"),
        }
    }
}

/// One poll of memory, the front app and listed apps.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SystemReading {
    pub memory: MemoryReading,
    /// Settings name of the front app, or `None` when unknown.
    pub front: Option<String>,
    pub sleeping: bool,
    pub apps: Vec<AppReading>,
}

/// Takes readings and a time, returns events and a [`Snapshot`].
#[derive(Clone, Debug)]
pub struct Engine {
    config: Config,
    memory: MemoryTracker,
    idle: IdleTracker,
    holds: RuleHolds,
    apps: HashMap<String, AppRuntime>,
    paused: bool,
    pause_until: Option<Duration>,
    last_now: Duration,
    last_front: Option<String>,
    last_sleeping: bool,
    last_swap_used: Option<u64>,
    last_level: Level,
    level_since: Duration,
    calm_since: Option<Duration>,
    last_mark_at: Option<Duration>,
    next_calm_clear_at: Option<Duration>,
    last_blocked: HashMap<String, RuleId>,
    last_snapshot: Snapshot,
}

#[derive(Clone, Debug)]
struct AppRuntime {
    state: AppState,
    ram_bytes: Option<u64>,
    partial: bool,
    rules: RuleSet,
    marked_at: Option<Duration>,
    quiet_until: Option<Duration>,
}

impl Engine {
    /// Start with `config`, Calm memory and every listed app not running.
    pub fn new(config: Config) -> Self {
        Self::new_at(config, Duration::ZERO)
    }

    /// Start tracking newly loaded settings without counting past uptime as idle.
    pub fn new_at(config: Config, now: Duration) -> Self {
        let mut idle = IdleTracker::new();
        let mut apps = HashMap::new();
        for app in &config.apps {
            idle.watch(now, &app.name);
            apps.insert(
                app.name.clone(),
                AppRuntime {
                    state: AppState::NotRunning,
                    ram_bytes: None,
                    partial: app.id == SAFARI_BUNDLE_ID,
                    rules: RuleSet::unknown("not read"),
                    marked_at: None,
                    quiet_until: None,
                },
            );
        }
        let snapshot = empty_snapshot(&config);
        Self {
            config,
            memory: MemoryTracker::new(),
            idle,
            holds: RuleHolds::new(),
            apps,
            paused: false,
            pause_until: None,
            last_now: now,
            last_front: None,
            last_sleeping: false,
            last_swap_used: None,
            last_level: Level::Calm,
            level_since: now,
            calm_since: Some(now),
            last_mark_at: None,
            next_calm_clear_at: None,
            last_blocked: HashMap::new(),
            last_snapshot: snapshot,
        }
    }

    /// Monotonic deadline when a timed pause needs a fresh poll.
    pub fn pause_until(&self) -> Option<Duration> {
        self.pause_until
    }

    /// Apply one reading at `now`.
    pub fn observe(&mut self, now: Duration, reading: SystemReading) -> EngineOutput {
        self.expire_pause(now);
        self.last_now = now;
        if self.paused {
            return self.workspace_changed(now, reading.front.as_deref(), reading.sleeping);
        }

        let mut events = Vec::new();
        let previous_level = self.memory.level();
        self.memory.observe(now, reading.memory.clone());
        let level = self.memory.level();
        if level != previous_level {
            events.push(Event::LevelChanged {
                from: previous_level,
                to: level,
            });
            self.level_since = now;
        }
        self.last_level = level;
        self.last_swap_used = Some(reading.memory.swap_used);
        self.update_calm_timer(now, level);

        self.idle
            .observe(now, reading.front.as_deref(), reading.sleeping);
        self.last_front = reading.front.clone();
        self.last_sleeping = reading.sleeping;

        self.apply_app_readings(now, &reading, &mut events);
        self.clear_marks_for_rules_and_switches(&mut events);
        self.clear_marks_for_calm(now, &mut events);
        self.maybe_mark(now, &mut events);
        self.emit_blocked(level, &mut events);
        self.output(events)
    }

    /// Pause until [`Engine::resume`], or for `duration` when given.
    ///
    /// Clears every "would act" mark. Still notes later app switches.
    pub fn pause(&mut self, now: Duration, duration: Option<Duration>) -> EngineOutput {
        self.expire_pause(now);
        self.last_now = now;
        self.paused = true;
        self.pause_until = duration.map(|wait| now.saturating_add(wait));
        let mut events = Vec::new();
        self.clear_all_marks(ClearReason::Pause, &mut events);
        self.output(events)
    }

    /// Leave pause. Idle time keeps counting; memory level starts again from Calm.
    pub fn resume(&mut self, now: Duration) -> EngineOutput {
        self.last_now = now;
        self.finish_resume(now);
        self.output(Vec::new())
    }

    /// Stop deciding. Clears every mark, as when the program exits.
    pub fn stop(&mut self, now: Duration) -> EngineOutput {
        self.last_now = now;
        let mut events = Vec::new();
        self.clear_all_marks(ClearReason::Stop, &mut events);
        self.output(events)
    }

    /// Latest snapshot, without a new reading.
    pub fn snapshot(&self) -> &Snapshot {
        &self.last_snapshot
    }

    fn expire_pause(&mut self, now: Duration) {
        if self.paused
            && let Some(until) = self.pause_until
            && now >= until
        {
            self.finish_resume(now);
        }
    }

    fn finish_resume(&mut self, now: Duration) {
        if !self.paused {
            return;
        }
        self.paused = false;
        self.pause_until = None;
        self.memory = MemoryTracker::new();
        self.last_level = Level::Calm;
        self.level_since = now;
        self.calm_since = Some(now);
        self.last_mark_at = None;
        self.next_calm_clear_at = None;
    }

    /// Apply a switch or sleep notification without reusing stale memory or rule
    /// readings. A brief activation between polls must also clear a mark.
    pub fn workspace_changed(
        &mut self,
        now: Duration,
        front: Option<&str>,
        sleeping: bool,
    ) -> EngineOutput {
        self.last_now = now;
        let mut events = Vec::new();
        self.idle.observe(now, front, sleeping);
        self.last_sleeping = sleeping;
        if sleeping {
            return self.output(events);
        }
        self.last_front = front.map(str::to_string);
        for app in &self.config.apps {
            let Some(runtime) = self.apps.get_mut(&app.name) else {
                continue;
            };
            if runtime.state == AppState::NotRunning {
                continue;
            }
            if front == Some(app.name.as_str()) {
                if runtime.state == AppState::WouldAct {
                    runtime.marked_at = None;
                    events.push(Event::Cleared {
                        app: app.name.clone(),
                        reason: ClearReason::Switch,
                    });
                }
                runtime.state = AppState::Active;
            } else if runtime.state == AppState::Active {
                runtime.state = AppState::Idle;
            }
        }
        self.output(events)
    }

    fn update_calm_timer(&mut self, now: Duration, level: Level) {
        if level == Level::Calm {
            self.calm_since.get_or_insert(now);
        } else {
            self.calm_since = None;
            self.next_calm_clear_at = None;
        }
    }

    fn apply_app_readings(
        &mut self,
        now: Duration,
        reading: &SystemReading,
        events: &mut Vec<Event>,
    ) {
        let front = reading.front.as_deref();
        for app in &self.config.apps {
            let incoming = reading.apps.iter().find(|item| item.name == app.name);
            let runtime = self.apps.get_mut(&app.name).expect("listed app");
            let running = incoming.is_some_and(|item| item.running);
            if !running {
                if runtime.state == AppState::WouldAct {
                    events.push(Event::Cleared {
                        app: app.name.clone(),
                        reason: ClearReason::NotRunning,
                    });
                }
                runtime.state = AppState::NotRunning;
                runtime.ram_bytes = None;
                runtime.marked_at = None;
                runtime.rules = RuleSet::unknown("not running");
                self.last_blocked.remove(&app.name);
                continue;
            }

            let incoming = incoming.expect("running app has a reading");
            runtime.ram_bytes = incoming.ram_bytes;
            runtime.partial = incoming.partial || app.id == SAFARI_BUNDLE_ID;
            runtime.rules = self.holds.apply(now, &app.name, &incoming.rules);

            let in_front = front == Some(app.name.as_str());
            match runtime.state {
                AppState::NotRunning => {
                    runtime.state = if in_front {
                        AppState::Active
                    } else {
                        AppState::Idle
                    };
                }
                AppState::Active if !in_front => runtime.state = AppState::Idle,
                AppState::WouldAct if in_front => {
                    runtime.state = AppState::Active;
                    runtime.marked_at = None;
                    events.push(Event::Cleared {
                        app: app.name.clone(),
                        reason: ClearReason::Switch,
                    });
                }
                AppState::Idle if in_front => runtime.state = AppState::Active,
                _ => {}
            }
        }
    }

    fn clear_marks_for_rules_and_switches(&mut self, events: &mut Vec<Event>) {
        for app in &self.config.apps {
            let runtime = self.apps.get_mut(&app.name).expect("listed app");
            if runtime.state != AppState::WouldAct {
                continue;
            }
            if !runtime.rules.all_rules_clear() {
                runtime.state = AppState::Idle;
                runtime.marked_at = None;
                events.push(Event::Cleared {
                    app: app.name.clone(),
                    reason: ClearReason::Rule,
                });
            }
        }
    }

    fn clear_marks_for_calm(&mut self, now: Duration, events: &mut Vec<Event>) {
        let Some(calm_since) = self.calm_since else {
            return;
        };
        if now.saturating_sub(calm_since) < CALM_CLEAR_AFTER {
            return;
        }
        if let Some(next) = self.next_calm_clear_at
            && now < next
        {
            return;
        }

        let mut marked: Vec<(String, u64)> = self
            .config
            .apps
            .iter()
            .filter_map(|app| {
                let runtime = self.apps.get(&app.name)?;
                (runtime.state == AppState::WouldAct)
                    .then_some((app.name.clone(), runtime.ram_bytes.unwrap_or(0)))
            })
            .collect();
        if marked.is_empty() {
            self.next_calm_clear_at = None;
            return;
        }
        marked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let name = marked[0].0.clone();
        if let Some(runtime) = self.apps.get_mut(&name) {
            runtime.state = AppState::Idle;
            runtime.marked_at = None;
            runtime.quiet_until = Some(now.saturating_add(CALM_CLEAR_QUIET));
        }
        events.push(Event::Cleared {
            app: name,
            reason: ClearReason::Calm,
        });
        self.next_calm_clear_at = Some(now.saturating_add(CALM_CLEAR_STAGGER));
    }

    fn maybe_mark(&mut self, now: Duration, events: &mut Vec<Event>) {
        let level = self.memory.level();
        if level == Level::Calm {
            return;
        }
        if let Some(last) = self.last_mark_at
            && now.saturating_sub(last) < ACTION_INTERVAL
        {
            return;
        }

        let Some(choice) = self.choose_app(now, level) else {
            return;
        };
        let idle = self.idle.idle_time(&choice);
        if let Some(runtime) = self.apps.get_mut(&choice) {
            runtime.state = AppState::WouldAct;
            runtime.marked_at = Some(now);
        }
        self.last_mark_at = Some(now);
        self.last_blocked.remove(&choice);
        events.push(Event::Marked {
            app: choice,
            level,
            idle,
        });
    }

    fn choose_app(&self, now: Duration, level: Level) -> Option<String> {
        let mut best_full: Option<(String, u64, usize)> = None;
        let mut best_partial: Option<(String, u64, usize)> = None;

        for (index, app) in self.config.apps.iter().enumerate() {
            let runtime = self.apps.get(&app.name)?;
            if runtime.state != AppState::Idle {
                continue;
            }
            if self.last_front.as_deref() == Some(app.name.as_str()) {
                continue;
            }
            if let Some(until) = runtime.quiet_until
                && now < until
            {
                continue;
            }
            let Some(needed) = idle_needed(level, app.idle_minutes) else {
                continue;
            };
            if self.idle.idle_time(&app.name) < needed {
                continue;
            }
            if !runtime.rules.all_rules_clear() {
                continue;
            }
            let ram = runtime.ram_bytes.unwrap_or(0);
            if !runtime.partial && ram < MIN_APP_RAM_BYTES {
                continue;
            }
            let candidate = (app.name.clone(), ram, index);
            if runtime.partial {
                best_partial = pick_larger(best_partial, candidate);
            } else {
                best_full = pick_larger(best_full, candidate);
            }
        }

        best_full.or(best_partial).map(|(name, _, _)| name)
    }

    fn emit_blocked(&mut self, level: Level, events: &mut Vec<Event>) {
        if level == Level::Calm {
            self.last_blocked.clear();
            return;
        }
        for app in &self.config.apps {
            let Some(runtime) = self.apps.get(&app.name) else {
                continue;
            };
            if runtime.state != AppState::Idle {
                self.last_blocked.remove(&app.name);
                continue;
            }
            if self.last_front.as_deref() == Some(app.name.as_str()) {
                self.last_blocked.remove(&app.name);
                continue;
            }
            let Some(needed) = idle_needed(level, app.idle_minutes) else {
                continue;
            };
            if self.idle.idle_time(&app.name) < needed {
                self.last_blocked.remove(&app.name);
                continue;
            }
            let Some((rule, result)) = runtime.rules.first_blocking() else {
                self.last_blocked.remove(&app.name);
                continue;
            };
            if self.last_blocked.get(&app.name) == Some(&rule) {
                continue;
            }
            self.last_blocked.insert(app.name.clone(), rule);
            events.push(Event::Blocked {
                app: app.name.clone(),
                rule,
                result: result.clone(),
            });
        }
    }

    fn clear_all_marks(&mut self, reason: ClearReason, events: &mut Vec<Event>) {
        for app in &self.config.apps {
            let Some(runtime) = self.apps.get_mut(&app.name) else {
                continue;
            };
            if runtime.state == AppState::WouldAct {
                runtime.state = AppState::Idle;
                runtime.marked_at = None;
                events.push(Event::Cleared {
                    app: app.name.clone(),
                    reason,
                });
            }
        }
    }

    fn output(&mut self, events: Vec<Event>) -> EngineOutput {
        let snapshot = self.build_snapshot();
        self.last_snapshot = snapshot.clone();
        EngineOutput { events, snapshot }
    }

    fn build_snapshot(&self) -> Snapshot {
        let now = self.last_now;
        let level = if self.paused {
            self.last_level
        } else {
            self.memory.level()
        };
        let pause_remaining = self.pause_until.map(|until| until.saturating_sub(now));
        let apps = self
            .config
            .apps
            .iter()
            .map(|app| {
                let runtime = self.apps.get(&app.name);
                let state = runtime
                    .map(|item| item.state)
                    .unwrap_or(AppState::NotRunning);
                let idle = self.idle.idle_time(&app.name);
                let needed = idle_needed(level, app.idle_minutes);
                let rules = runtime
                    .map(|item| item.rules.clone())
                    .unwrap_or_else(|| RuleSet::unknown("not read"));
                let blocked_by = rules.first_blocking().map(|(id, _)| id);
                let kept_awake = state == AppState::Idle
                    && needed.is_some_and(|need| idle >= need)
                    && blocked_by.is_some();
                let marked_for = runtime
                    .and_then(|item| item.marked_at.map(|started| now.saturating_sub(started)));
                AppSnapshot {
                    name: app.name.clone(),
                    id: app.id.clone(),
                    state,
                    ram_bytes: runtime.and_then(|item| item.ram_bytes),
                    idle,
                    idle_needed: needed,
                    partial: runtime
                        .map(|item| item.partial)
                        .unwrap_or(app.id == SAFARI_BUNDLE_ID),
                    rules,
                    marked_for,
                    kept_awake,
                    blocked_by,
                }
            })
            .collect();

        Snapshot {
            paused: self.paused,
            pause_remaining,
            level,
            level_for: now.saturating_sub(self.level_since),
            swap_used: self.last_swap_used,
            apps,
        }
    }
}

fn pick_larger(
    current: Option<(String, u64, usize)>,
    candidate: (String, u64, usize),
) -> Option<(String, u64, usize)> {
    match current {
        None => Some(candidate),
        Some(best) => {
            if candidate.1 > best.1 || (candidate.1 == best.1 && candidate.2 < best.2) {
                Some(candidate)
            } else {
                Some(best)
            }
        }
    }
}

fn empty_snapshot(config: &Config) -> Snapshot {
    Snapshot {
        paused: false,
        pause_remaining: None,
        level: Level::Calm,
        level_for: Duration::ZERO,
        swap_used: None,
        apps: config
            .apps
            .iter()
            .map(|app| AppSnapshot {
                name: app.name.clone(),
                id: app.id.clone(),
                state: AppState::NotRunning,
                ram_bytes: None,
                idle: Duration::ZERO,
                idle_needed: None,
                partial: app.id == SAFARI_BUNDLE_ID,
                rules: RuleSet::unknown("not read"),
                marked_for: None,
                kept_awake: false,
                blocked_by: None,
            })
            .collect(),
    }
}
