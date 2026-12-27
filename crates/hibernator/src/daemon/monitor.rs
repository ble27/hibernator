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
            record,
        }
    }

    pub(super) fn due(&self, now: Duration) -> bool {
        !self.sleeping && now >= self.next
    }

    pub(super) fn sample(&mut self, now: Duration, reading: Result<SystemReading, String>) {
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

    pub(super) fn handle(&mut self, now: Duration, request: Request) -> Reply {
        let snapshot = self.engine.snapshot();
        match request {
            Request::Stop => {
                (self.record)(&self.engine.stop(now).events);
                Ok("Stopped.\n".into())
            }
            _ if self.failed => Err("latest observation unavailable, retrying".into()),
            Request::Status { json } => {
                let report = StatusReport::default();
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
