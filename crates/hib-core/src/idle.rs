//! Idle time for each listed app.
//!
//! Time is a [`Duration`] since the program started. The core never reads a clock.

use std::collections::HashMap;
use std::time::Duration;

use crate::config::IdleMinutes;
use crate::memory::Level;

/// Tracks how long each app has been away from the front.
#[derive(Clone, Debug, Default)]
pub struct IdleTracker {
    awake: Duration,
    last_now: Option<Duration>,
    sleeping: bool,
    front: Option<String>,
    apps: HashMap<String, AppIdle>,
}

#[derive(Clone, Debug)]
struct AppIdle {
    idle_started_awake: Option<Duration>,
}

impl IdleTracker {
    /// Empty tracker. No app is idle yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Start tracking `app`. If it is not in front, idle time starts now.
    pub fn watch(&mut self, now: Duration, app: &str) {
        self.advance(now);
        let in_front = self.front.as_deref() == Some(app);
        self.apps.entry(app.to_string()).or_insert(AppIdle {
            idle_started_awake: if in_front { None } else { Some(self.awake) },
        });
    }

    /// Record the front app and whether the Mac is sleeping.
    pub fn observe(&mut self, now: Duration, front: Option<&str>, sleeping: bool) {
        self.advance(now);
        self.sleeping = sleeping;
        if sleeping {
            return;
        }

        let previous = self.front.clone();
        self.front = front.map(str::to_string);

        if let Some(app) = front {
            self.apps
                .entry(app.to_string())
                .and_modify(|state| state.idle_started_awake = None)
                .or_insert(AppIdle {
                    idle_started_awake: None,
                });
        }

        if previous.as_deref() != front
            && let Some(left) = previous
        {
            self.apps
                .entry(left)
                .and_modify(|state| state.idle_started_awake = Some(self.awake))
                .or_insert(AppIdle {
                    idle_started_awake: Some(self.awake),
                });
        }
    }

    /// Idle time for `app`. Zero while it is in front or still unknown.
    pub fn idle_time(&self, app: &str) -> Duration {
        let Some(state) = self.apps.get(app) else {
            return Duration::ZERO;
        };
        match state.idle_started_awake {
            Some(started) => self.awake.saturating_sub(started),
            None => Duration::ZERO,
        }
    }

    fn advance(&mut self, now: Duration) {
        if let Some(last) = self.last_now
            && now > last
            && !self.sleeping
        {
            self.awake += now.saturating_sub(last);
        }
        if self.last_now.is_none_or(|last| now >= last) {
            self.last_now = Some(now);
        }
    }
}

/// Idle time needed before acting at `level`, or `None` when Calm.
pub fn idle_needed(level: Level, minutes: IdleMinutes) -> Option<Duration> {
    let mins = match level {
        Level::Calm => return None,
        Level::Tight => minutes.tight,
        Level::High => minutes.high,
        Level::Critical => minutes.critical,
    };
    Some(Duration::from_secs(u64::from(mins) * 60))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::{
        DEFAULT_IDLE_MINUTES_CRITICAL, DEFAULT_IDLE_MINUTES_HIGH, DEFAULT_IDLE_MINUTES_TIGHT,
    };

    #[test]
    fn idle_starts_when_app_leaves_front() {
        let mut tracker = IdleTracker::new();
        tracker.observe(Duration::ZERO, Some("chrome"), false);
        tracker.watch(Duration::ZERO, "chrome");
        tracker.watch(Duration::ZERO, "vscode");
        assert_eq!(tracker.idle_time("chrome"), Duration::ZERO);
        assert_eq!(tracker.idle_time("vscode"), Duration::ZERO);

        tracker.observe(Duration::from_secs(10), Some("vscode"), false);
        assert_eq!(tracker.idle_time("chrome"), Duration::ZERO);
        tracker.observe(Duration::from_secs(40), Some("vscode"), false);
        assert_eq!(tracker.idle_time("chrome"), Duration::from_secs(30));
        assert_eq!(tracker.idle_time("vscode"), Duration::ZERO);
    }

    #[test]
    fn idle_resets_when_app_returns() {
        let mut tracker = IdleTracker::new();
        tracker.observe(Duration::ZERO, Some("chrome"), false);
        tracker.observe(Duration::from_secs(5), Some("vscode"), false);
        tracker.observe(Duration::from_secs(25), Some("vscode"), false);
        assert_eq!(tracker.idle_time("chrome"), Duration::from_secs(20));

        tracker.observe(Duration::from_secs(26), Some("chrome"), false);
        assert_eq!(tracker.idle_time("chrome"), Duration::ZERO);
        tracker.observe(Duration::from_secs(30), Some("vscode"), false);
        tracker.observe(Duration::from_secs(36), Some("vscode"), false);
        assert_eq!(tracker.idle_time("chrome"), Duration::from_secs(6));
    }

    #[test]
    fn idle_sleep_time_does_not_count() {
        let mut tracker = IdleTracker::new();
        tracker.observe(Duration::ZERO, Some("chrome"), false);
        tracker.observe(Duration::from_secs(1), Some("vscode"), false);
        tracker.observe(Duration::from_secs(11), Some("vscode"), false);
        assert_eq!(tracker.idle_time("chrome"), Duration::from_secs(10));

        tracker.observe(Duration::from_secs(11), Some("vscode"), true);
        tracker.observe(Duration::from_secs(111), Some("vscode"), true);
        tracker.observe(Duration::from_secs(111), Some("vscode"), false);
        tracker.observe(Duration::from_secs(121), Some("vscode"), false);
        assert_eq!(tracker.idle_time("chrome"), Duration::from_secs(20));
    }

    #[test]
    fn idle_before_memory_tight_counts() {
        let mut tracker = IdleTracker::new();
        tracker.observe(Duration::ZERO, Some("vscode"), false);
        tracker.watch(Duration::ZERO, "chrome");
        tracker.observe(Duration::from_secs(30 * 60), Some("vscode"), false);

        let idle = tracker.idle_time("chrome");
        assert_eq!(idle, Duration::from_secs(30 * 60));
        let needed = idle_needed(Level::Tight, IdleMinutes::default()).expect("tight needs idle");
        assert!(idle >= needed);
    }

    #[test]
    fn idle_needed_for_each_level_and_override() {
        let defaults = IdleMinutes::default();
        assert_eq!(idle_needed(Level::Calm, defaults), None);
        assert_eq!(
            idle_needed(Level::Tight, defaults),
            Some(Duration::from_secs(
                u64::from(DEFAULT_IDLE_MINUTES_TIGHT) * 60
            ))
        );
        assert_eq!(
            idle_needed(Level::High, defaults),
            Some(Duration::from_secs(
                u64::from(DEFAULT_IDLE_MINUTES_HIGH) * 60
            ))
        );
        assert_eq!(
            idle_needed(Level::Critical, defaults),
            Some(Duration::from_secs(
                u64::from(DEFAULT_IDLE_MINUTES_CRITICAL) * 60
            ))
        );

        let overridden = IdleMinutes {
            tight: 3,
            high: 2,
            critical: 1,
        };
        assert_eq!(
            idle_needed(Level::Tight, overridden),
            Some(Duration::from_secs(3 * 60))
        );
        assert_eq!(
            idle_needed(Level::High, overridden),
            Some(Duration::from_secs(2 * 60))
        );
        assert_eq!(
            idle_needed(Level::Critical, overridden),
            Some(Duration::from_secs(60))
        );
    }
}
