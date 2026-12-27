use std::time::Duration;

use hib_core::{
    Config, Engine, Event, Level, StatusReport, SystemReading,
    limits::{ACTIVE_CHECK_INTERVAL, CALM_CHECK_INTERVAL},
    status_json, status_text, why_text,
};

use super::{Reply, Request};
use crate::sample::front_name;

pub(super) struct Monitor {
    pub(super) config: Config,
    engine: Engine,
    pub(super) sleeping: bool,
    next: Duration,
    failed: bool,
    settings_failed: bool,
    record: fn(&[Event]),
}

impl Monitor {
    pub(super) fn new(config: Config, record: fn(&[Event])) -> Self {
        Self {
            engine: Engine::new(config.clone()),
            config,
            sleeping: false,
            next: Duration::ZERO,
            failed: false,
            settings_failed: false,
            record,
        }
    }

    pub(super) fn due(&self, now: Duration) -> bool {
        !self.sleeping
            && (now >= self.next || self.engine.pause_until().is_some_and(|end| now >= end))
    }

    /// Return true when the sampler must discard its old per-app history.
    pub(super) fn reload(&mut self, now: Duration, settings: Result<Config, String>) -> bool {
        self.settings_failed = settings.is_err();
        let Ok(config) = settings else { return false };
        if config == self.config {
            return false;
        }

        // Retire the old watch list. Carry the original deadline across edits.
        let paused = self.engine.snapshot().paused;
        let deadline = self.engine.pause_until();
        let output = self.engine.stop(now);
        (self.record)(&output.events);
        self.config = config;
        self.engine = Engine::new_at(self.config.clone(), now);
        if paused && deadline.is_none_or(|end| end > now) {
            let output = self.engine.pause(now, deadline.map(|end| end - now));
            (self.record)(&output.events);
        }
        true
    }

    pub(super) fn sample(&mut self, now: Duration, reading: Result<SystemReading, String>) {
        if self.engine.pause_until().is_some_and(|end| now >= end) {
            self.resume(now);
        }
        self.failed = reading.is_err();
        if let Ok(reading) = reading {
            (self.record)(&self.engine.observe(now, reading).events);
        }
        self.next = now
            + if !self.failed && self.engine.snapshot().level == Level::Calm {
                CALM_CHECK_INTERVAL
            } else {
                ACTIVE_CHECK_INTERVAL
            };
    }

    pub(super) fn front(&mut self, now: Duration, id: Option<&str>) {
        if !self.sleeping {
            let front = id.and_then(|id| front_name(&self.config, id));
            (self.record)(
                &self
                    .engine
                    .workspace_changed(now, front.as_deref(), false)
                    .events,
            );
        }
    }

    pub(super) fn sleep(&mut self, now: Duration) {
        self.sleeping = true;
        (self.record)(&self.engine.workspace_changed(now, None, true).events);
    }

    pub(super) fn wake(&mut self) {
        self.sleeping = false;
        self.next = Duration::ZERO;
    }

    fn resume(&mut self, now: Duration) {
        let output = self.engine.resume(now);
        (self.record)(&output.events);
        self.next = now;
    }

    pub(super) fn handle(&mut self, now: Duration, request: Request) -> Reply {
        let snapshot = self.engine.snapshot();
        match request {
            Request::Pause(minutes) => {
                let duration = minutes.map(|m| Duration::from_secs(u64::from(m.get()) * 60));
                let output = self.engine.pause(now, duration);
                (self.record)(&output.events);
                Ok("Paused.\n".into())
            }
            Request::Resume => {
                self.resume(now);
                Ok("Resumed.\n".into())
            }
            Request::Stop => {
                (self.record)(&self.engine.stop(now).events);
                Ok("Stopped.\n".into())
            }
            _ if self.failed => Err("latest observation unavailable, retrying".into()),
            Request::Status { json } => {
                let report = StatusReport {
                    settings_warning: self.settings_failed.then_some(
                        "Could not load settings. Using last good settings. Run check-config.",
                    ),
                };
                Ok(if json {
                    status_json(snapshot, report)
                } else {
                    status_text(snapshot, report)
                })
            }
            Request::Why(name) => {
                if name.is_empty() || name.contains(char::is_control) {
                    return Err("invalid app name".into());
                }
                let text = why_text(snapshot, &name);
                if snapshot.apps.iter().any(|app| app.name == name) {
                    Ok(text)
                } else {
                    Err(text)
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hib_core::{
        AppReading, AppState, ClearReason, MemoryReading, RuleSet, memory::PRESSURE_WARNING,
    };
    use std::sync::atomic::{AtomicBool, Ordering};

    fn reading() -> SystemReading {
        let mut app = AppReading::new("browser", "com.google.Chrome");
        app.ram_bytes = Some(1 << 30);
        app.rules = RuleSet::all_clear();
        SystemReading {
            apps: vec![app],
            front: None,
            sleeping: false,
            memory: MemoryReading {
                pressure_level: PRESSURE_WARNING,
                swap_ins: 0,
                swap_outs: 0,
                page_size: 4096,
                swap_used: 0,
            },
        }
    }

    fn config() -> Config {
        Config::parse(
            r#"
            [idle_minutes]
            tight = 1
            high = 1
            critical = 1
            [[app]]
            id = "com.google.Chrome"
            name = "browser"
        "#,
        )
        .unwrap()
    }

    #[test]
    fn cadence_switches_with_pressure_and_wake_forces_a_poll() {
        let mut monitor = Monitor::new(config(), |_| {});
        assert!(monitor.due(Duration::ZERO));
        monitor.sample(Duration::ZERO, Ok(reading()));
        assert!(!monitor.due(ACTIVE_CHECK_INTERVAL));
        assert!(monitor.due(CALM_CHECK_INTERVAL));
        monitor.sample(CALM_CHECK_INTERVAL, Ok(reading()));
        let now = CALM_CHECK_INTERVAL * 2;
        monitor.sample(now, Ok(reading()));
        assert_eq!(monitor.engine.snapshot().level, Level::Tight);
        assert!(monitor.due(now + ACTIVE_CHECK_INTERVAL));
        monitor.front(now, Some("com.google.Chrome.app.example"));
        assert_eq!(monitor.engine.snapshot().apps[0].state, AppState::Active);
        monitor.sleep(now);
        assert!(!monitor.due(now + CALM_CHECK_INTERVAL));
        monitor.wake();
        assert!(monitor.due(now));
    }

    #[test]
    fn pause_clears_marks_and_resumes_after_a_reload() {
        static CLEARED: AtomicBool = AtomicBool::new(false);
        for minutes in [None, std::num::NonZeroU32::new(1)] {
            let mut monitor = Monitor::new(config(), |events| {
                if events.iter().any(|event| {
                    matches!(
                        event,
                        Event::Cleared {
                            reason: ClearReason::Pause,
                            ..
                        }
                    )
                }) {
                    CLEARED.store(true, Ordering::Relaxed);
                }
            });
            for step in 1..=35 {
                let now = ACTIVE_CHECK_INTERVAL * step;
                assert!(!monitor.reload(now, Ok(config())));
                monitor.sample(now, Ok(reading()));
            }
            let start = ACTIVE_CHECK_INTERVAL * 35;
            assert_eq!(monitor.engine.snapshot().apps[0].state, AppState::WouldAct);
            monitor.handle(start, Request::Pause(minutes)).unwrap();
            assert!(CLEARED.swap(false, Ordering::Relaxed));
            assert_eq!(monitor.engine.snapshot().apps[0].state, AppState::Idle);

            let edit = start + Duration::from_secs(59);
            let updated = Config::parse("[[app]]\nid='org.example.Mail'\nname='mail'").unwrap();
            assert!(monitor.reload(edit, Ok(updated)));
            let mut fresh = reading();
            fresh.apps = vec![AppReading::new("mail", "org.example.Mail")];
            monitor.sample(edit, Ok(fresh.clone()));
            let snapshot = monitor.engine.snapshot();
            assert!(snapshot.paused);
            assert_eq!(snapshot.apps[0].name, "mail");
            assert_eq!(snapshot.apps[0].idle, Duration::ZERO);
            assert_eq!(
                snapshot.pause_remaining,
                minutes.map(|_| Duration::from_secs(1))
            );
            let end = start + Duration::from_secs(60);
            if minutes.is_none() {
                assert!(!monitor.due(end));
                monitor.handle(end, Request::Resume).unwrap();
            }
            assert!(monitor.due(end));
            monitor.sample(end, Ok(fresh));
            assert!(!monitor.engine.snapshot().paused);
            assert_eq!(monitor.engine.snapshot().apps[0].state, AppState::Idle);
        }
    }

    #[test]
    fn failed_edits_keep_settings_and_warn_without_showing_input() {
        let mut monitor = Monitor::new(config(), |_| {});
        let now = Duration::ZERO;
        monitor.handle(now, Request::Pause(None)).unwrap();
        for failure in [
            Config::parse("private = [").map_err(|errors| errors[0].to_string()),
            Err("private read failure".into()),
        ] {
            assert!(!monitor.reload(now, failure));
            assert_eq!(monitor.config, config());
            let text = monitor
                .handle(now, Request::Status { json: false })
                .unwrap();
            assert!(text.contains("Warning:"));
            assert!(!text.contains("private"));
            let json = monitor.handle(now, Request::Status { json: true }).unwrap();
            let doc: serde_json::Value = serde_json::from_str(&json).unwrap();
            assert!(doc["settings_warning"].is_string());
            assert!(!json.contains("private"));
        }
        monitor.reload(
            now,
            Config::parse("[[app]]\nid='org.example.Mail'\nname='mail'")
                .map_err(|_| "invalid".into()),
        );
        let json = monitor.handle(now, Request::Status { json: true }).unwrap();
        let doc: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(doc["settings_warning"].is_null());
        assert_eq!(doc["paused"], true);
        assert!(monitor.handle(now, Request::Why("mail".into())).is_ok());
        assert!(monitor.handle(now, Request::Why("browser".into())).is_err());
    }

    #[test]
    fn controls_work_when_sampling_fails_even_at_expiry() {
        let mut monitor = Monitor::new(config(), |_| {});
        monitor.sample(Duration::ZERO, Err("failed".into()));
        monitor
            .handle(Duration::ZERO, Request::Pause(std::num::NonZeroU32::new(1)))
            .unwrap();
        let end = Duration::from_secs(60);
        monitor.sample(end, Err("failed".into()));
        assert!(!monitor.engine.snapshot().paused);
        assert!(!monitor.due(end));
        monitor.handle(end, Request::Pause(None)).unwrap();
        monitor.handle(end, Request::Resume).unwrap();
        assert!(monitor.due(end));
    }

    #[test]
    fn failures_hide_stale_reports_until_recovery_and_stop_records_clears() {
        static CLEARED: AtomicBool = AtomicBool::new(false);
        let mut monitor = Monitor::new(config(), |events| {
            for event in events {
                if matches!(
                    event,
                    Event::Cleared {
                        reason: ClearReason::Stop,
                        ..
                    }
                ) {
                    CLEARED.store(true, Ordering::Relaxed);
                }
            }
        });
        let now = Duration::ZERO;
        monitor.sample(now, Err("private error".into()));
        let err = monitor
            .handle(now, Request::Status { json: false })
            .unwrap_err();
        assert!(!err.contains("private"));
        assert!(monitor.due(ACTIVE_CHECK_INTERVAL));
        for step in 1..=35 {
            monitor.sample(ACTIVE_CHECK_INTERVAL * step, Ok(reading()));
        }
        let now = ACTIVE_CHECK_INTERVAL * 35;
        assert_eq!(monitor.engine.snapshot().apps[0].state, AppState::WouldAct);
        assert!(monitor.handle(now, Request::Why("browser".into())).is_ok());
        monitor.handle(now, Request::Stop).unwrap();
        assert!(CLEARED.load(Ordering::Relaxed));
        assert_eq!(monitor.engine.snapshot().apps[0].state, AppState::Idle);
    }
}
