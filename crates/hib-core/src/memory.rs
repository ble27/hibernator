//! Memory level from pressure and swap readings.
//!
//! Time is a [`Duration`] since the program started. The core never reads a clock.

use std::collections::VecDeque;
use std::time::Duration;

use crate::limits::{
    CALM_CHECK_INTERVAL, CRITICAL_HOLD, HIGH_HOLD, LEVEL_FALL_HOLD,
    SWAP_TRAFFIC_CALM_BYTES_PER_SEC, SWAP_TRAFFIC_HIGH_BYTES_PER_SEC, TIGHT_SWAP_HOLD,
    TIGHT_WARNING_HOLD,
};

/// macOS `kern.memorystatus_vm_pressure_level` value for normal.
pub const PRESSURE_NORMAL: u32 = 1;
/// macOS `kern.memorystatus_vm_pressure_level` value for warning.
pub const PRESSURE_WARNING: u32 = 2;
/// macOS `kern.memorystatus_vm_pressure_level` value for critical.
pub const PRESSURE_CRITICAL: u32 = 4;

/// Raw memory numbers from one poll.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemoryReading {
    /// Pressure level: 1 (normal), 2 (warning) or 4 (critical).
    pub pressure_level: u32,
    /// Cumulative pages swapped in.
    pub swap_ins: u64,
    /// Cumulative pages swapped out.
    pub swap_outs: u64,
    /// Page size in bytes.
    pub page_size: u64,
    /// Swap currently used, in bytes.
    pub swap_used: u64,
}

/// Memory level used to decide idle time and later actions.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    Eq,
    PartialEq,
    Ord,
    PartialOrd,
    serde::Serialize,
    serde::Deserialize,
)]
pub enum Level {
    #[default]
    Calm,
    Tight,
    High,
    Critical,
}

/// Tracks memory level across a series of readings.
#[derive(Clone, Debug)]
pub struct MemoryTracker {
    level: Level,
    last: Option<(Duration, MemoryReading)>,
    warning_since: Option<Duration>,
    critical_since: Option<Duration>,
    high_since: Option<Duration>,
    fall_since: Option<Duration>,
    swap_bytes: u64,
    swap_history: VecDeque<(Duration, u64)>,
    last_interval_rate: Option<u64>,
    started: bool,
}

impl Default for MemoryTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryTracker {
    /// Start at Calm, with no readings yet.
    pub fn new() -> Self {
        Self {
            level: Level::Calm,
            last: None,
            warning_since: None,
            critical_since: None,
            high_since: None,
            fall_since: None,
            swap_bytes: 0,
            swap_history: VecDeque::new(),
            last_interval_rate: None,
            started: false,
        }
    }

    /// Current memory level.
    pub fn level(&self) -> Level {
        self.level
    }

    /// Apply one reading taken at `now` and return the level after the update.
    pub fn observe(&mut self, now: Duration, reading: MemoryReading) -> Level {
        if !valid_reading(&reading) {
            self.note_unknown(now);
            return self.level;
        }

        let Some((last_at, last_reading)) = self.last.clone() else {
            let first = !self.started;
            self.begin_series(now, reading, first);
            return self.level;
        };

        if now < last_at {
            return self.level;
        }

        let gap = now.saturating_sub(last_at);
        if gap > max_reading_gap() {
            self.note_missed_reading(now, reading);
            return self.level;
        }

        if gap.is_zero() {
            self.update_pressure_timers(now, reading.pressure_level);
            self.last = Some((now, reading));
            self.apply_level(now);
            return self.level;
        }

        match swap_delta_bytes(&last_reading, &reading) {
            Some(delta) => {
                self.swap_bytes = self.swap_bytes.saturating_add(delta);
                self.swap_history.push_back((now, self.swap_bytes));
                self.trim_swap_history(now);
                self.last_interval_rate = bytes_per_sec(delta, gap);
            }
            None => {
                self.reset_swap_window(now);
            }
        }

        self.update_pressure_timers(now, reading.pressure_level);
        self.update_high_timer(last_at, reading.pressure_level);
        self.last = Some((now, reading));
        self.apply_level(now);
        self.level
    }

    fn begin_series(&mut self, now: Duration, reading: MemoryReading, first: bool) {
        self.update_pressure_timers(now, reading.pressure_level);
        self.reset_swap_window(now);
        self.last = Some((now, reading));
        self.started = true;
        if first {
            self.level = Level::Calm;
        }
        self.fall_since = None;
    }

    fn note_unknown(&mut self, _now: Duration) {
        self.reset_raise_timers();
        self.fall_since = None;
        self.last = None;
        self.last_interval_rate = None;
        self.high_since = None;
        self.swap_history.clear();
        self.swap_bytes = 0;
    }

    fn note_missed_reading(&mut self, now: Duration, reading: MemoryReading) {
        self.reset_raise_timers();
        self.update_pressure_timers(now, reading.pressure_level);
        self.reset_swap_window(now);
        self.fall_since = None;
        self.last = Some((now, reading));
    }

    fn reset_raise_timers(&mut self) {
        self.warning_since = None;
        self.critical_since = None;
        self.high_since = None;
    }

    fn reset_swap_window(&mut self, now: Duration) {
        self.swap_bytes = 0;
        self.swap_history.clear();
        self.swap_history.push_back((now, 0));
        self.last_interval_rate = None;
        self.high_since = None;
    }

    fn update_pressure_timers(&mut self, now: Duration, pressure: u32) {
        if pressure >= PRESSURE_WARNING {
            self.warning_since.get_or_insert(now);
        } else {
            self.warning_since = None;
        }
        if pressure == PRESSURE_CRITICAL {
            self.critical_since.get_or_insert(now);
        } else {
            self.critical_since = None;
        }
    }

    fn update_high_timer(&mut self, interval_start: Duration, pressure: u32) {
        let swap_high = self
            .last_interval_rate
            .is_some_and(|rate| rate > SWAP_TRAFFIC_HIGH_BYTES_PER_SEC);
        if pressure >= PRESSURE_WARNING && swap_high {
            self.high_since.get_or_insert(interval_start);
        } else {
            self.high_since = None;
        }
    }

    fn trim_swap_history(&mut self, now: Duration) {
        let window_start = now.saturating_sub(TIGHT_SWAP_HOLD);
        while self.swap_history.len() > 1 {
            let second = self.swap_history[1].0;
            if second <= window_start {
                self.swap_history.pop_front();
            } else {
                break;
            }
        }
    }

    fn apply_level(&mut self, now: Duration) {
        let desired = self.desired_level(now);
        if desired > self.level {
            self.level = desired;
            self.fall_since = None;
            return;
        }
        if desired < self.level {
            let started = *self.fall_since.get_or_insert(now);
            if now.saturating_sub(started) >= LEVEL_FALL_HOLD {
                self.level = desired;
                self.fall_since = None;
            }
            return;
        }
        self.fall_since = None;
    }

    fn desired_level(&self, now: Duration) -> Level {
        if held_for(self.critical_since, now, CRITICAL_HOLD) {
            Level::Critical
        } else if held_for(self.high_since, now, HIGH_HOLD) {
            Level::High
        } else if self.tight_met(now) {
            Level::Tight
        } else {
            Level::Calm
        }
    }

    fn tight_met(&self, now: Duration) -> bool {
        held_for(self.warning_since, now, TIGHT_WARNING_HOLD) || self.tight_swap_met(now)
    }

    fn tight_swap_met(&self, now: Duration) -> bool {
        let Some(&(start_at, start_bytes)) = self.swap_history.front() else {
            return false;
        };
        if now.saturating_sub(start_at) < TIGHT_SWAP_HOLD {
            return false;
        }
        let elapsed = now.saturating_sub(start_at);
        let bytes = self.swap_bytes.saturating_sub(start_bytes);
        bytes_per_sec(bytes, elapsed).is_some_and(|rate| rate > SWAP_TRAFFIC_CALM_BYTES_PER_SEC)
    }
}

fn valid_reading(reading: &MemoryReading) -> bool {
    matches!(
        reading.pressure_level,
        PRESSURE_NORMAL | PRESSURE_WARNING | PRESSURE_CRITICAL
    ) && reading.page_size > 0
}

fn max_reading_gap() -> Duration {
    // Two calm check intervals. Longer than that is a missed reading.
    CALM_CHECK_INTERVAL * 2
}

fn held_for(since: Option<Duration>, now: Duration, hold: Duration) -> bool {
    since.is_some_and(|started| now.saturating_sub(started) >= hold)
}

fn swap_delta_bytes(previous: &MemoryReading, current: &MemoryReading) -> Option<u64> {
    if current.swap_ins < previous.swap_ins || current.swap_outs < previous.swap_outs {
        return None;
    }
    if current.page_size == 0 {
        return None;
    }
    let pages = (current.swap_ins - previous.swap_ins) + (current.swap_outs - previous.swap_outs);
    pages.checked_mul(current.page_size)
}

fn bytes_per_sec(bytes: u64, elapsed: Duration) -> Option<u64> {
    let nanos = elapsed.as_nanos();
    if nanos == 0 {
        return None;
    }
    let rate = u128::from(bytes).saturating_mul(1_000_000_000) / nanos;
    u64::try_from(rate).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::BYTES_PER_MIB;

    const PAGE: u64 = 16 * 1024;

    fn reading(pressure: u32, swap_ins: u64, swap_outs: u64) -> MemoryReading {
        MemoryReading {
            pressure_level: pressure,
            swap_ins,
            swap_outs,
            page_size: PAGE,
            swap_used: 0,
        }
    }

    fn pages_for_rate(bytes_per_sec: u64, interval: Duration) -> u64 {
        let bytes = bytes_per_sec.saturating_mul(interval.as_secs());
        bytes / PAGE
    }

    fn observe_series(
        tracker: &mut MemoryTracker,
        start: Duration,
        step: Duration,
        count: u32,
        pressure: u32,
        bytes_per_sec: u64,
        counters: &mut (u64, u64),
    ) {
        let pages = pages_for_rate(bytes_per_sec, step);
        for i in 1..=count {
            counters.0 += pages;
            let now = start + step * i;
            tracker.observe(now, reading(pressure, counters.0, counters.1));
        }
    }

    #[test]
    fn memory_first_reading_stays_calm() {
        let mut tracker = MemoryTracker::new();
        let level = tracker.observe(Duration::ZERO, reading(PRESSURE_CRITICAL, 10, 10));
        assert_eq!(level, Level::Calm);
        assert_eq!(tracker.level(), Level::Calm);
    }

    #[test]
    fn memory_tight_warning_just_below_and_above_limit() {
        let mut tracker = MemoryTracker::new();
        tracker.observe(Duration::ZERO, reading(PRESSURE_WARNING, 0, 0));
        tracker.observe(
            TIGHT_WARNING_HOLD - Duration::from_secs(1),
            reading(PRESSURE_WARNING, 0, 0),
        );
        assert_eq!(tracker.level(), Level::Calm);

        let mut tracker = MemoryTracker::new();
        tracker.observe(Duration::ZERO, reading(PRESSURE_WARNING, 0, 0));
        tracker.observe(Duration::from_secs(5), reading(PRESSURE_WARNING, 0, 0));
        tracker.observe(TIGHT_WARNING_HOLD, reading(PRESSURE_WARNING, 0, 0));
        assert_eq!(tracker.level(), Level::Tight);
    }

    #[test]
    fn memory_tight_swap_just_below_and_above_limit() {
        let step = Duration::from_secs(5);
        let below = SWAP_TRAFFIC_CALM_BYTES_PER_SEC;
        let above = SWAP_TRAFFIC_CALM_BYTES_PER_SEC + PAGE;

        let mut tracker = MemoryTracker::new();
        let mut counters = (0, 0);
        tracker.observe(Duration::ZERO, reading(PRESSURE_NORMAL, 0, 0));
        observe_series(
            &mut tracker,
            Duration::ZERO,
            step,
            12,
            PRESSURE_NORMAL,
            below,
            &mut counters,
        );
        assert_eq!(tracker.level(), Level::Calm);

        let mut tracker = MemoryTracker::new();
        let mut counters = (0, 0);
        tracker.observe(Duration::ZERO, reading(PRESSURE_NORMAL, 0, 0));
        observe_series(
            &mut tracker,
            Duration::ZERO,
            step,
            11,
            PRESSURE_NORMAL,
            above,
            &mut counters,
        );
        assert_eq!(tracker.level(), Level::Calm);
        observe_series(
            &mut tracker,
            step * 11,
            step,
            1,
            PRESSURE_NORMAL,
            above,
            &mut counters,
        );
        assert_eq!(tracker.level(), Level::Tight);
    }

    #[test]
    fn memory_high_just_below_and_above_limit() {
        let step = Duration::from_secs(5);
        let below = SWAP_TRAFFIC_HIGH_BYTES_PER_SEC;
        let above = SWAP_TRAFFIC_HIGH_BYTES_PER_SEC + PAGE;

        let mut tracker = MemoryTracker::new();
        let mut counters = (0, 0);
        tracker.observe(Duration::ZERO, reading(PRESSURE_WARNING, 0, 0));
        observe_series(
            &mut tracker,
            Duration::ZERO,
            step,
            3,
            PRESSURE_WARNING,
            below,
            &mut counters,
        );
        assert_ne!(tracker.level(), Level::High);

        let mut tracker = MemoryTracker::new();
        let mut counters = (0, 0);
        tracker.observe(Duration::ZERO, reading(PRESSURE_WARNING, 0, 0));
        observe_series(
            &mut tracker,
            Duration::ZERO,
            step,
            2,
            PRESSURE_WARNING,
            above,
            &mut counters,
        );
        assert_ne!(tracker.level(), Level::High);
        observe_series(
            &mut tracker,
            step * 2,
            step,
            1,
            PRESSURE_WARNING,
            above,
            &mut counters,
        );
        assert_eq!(tracker.level(), Level::High);
    }

    #[test]
    fn memory_critical_just_below_and_above_limit() {
        let mut tracker = MemoryTracker::new();
        tracker.observe(Duration::ZERO, reading(PRESSURE_CRITICAL, 0, 0));
        tracker.observe(
            CRITICAL_HOLD - Duration::from_secs(1),
            reading(PRESSURE_CRITICAL, 0, 0),
        );
        assert_ne!(tracker.level(), Level::Critical);

        let mut tracker = MemoryTracker::new();
        tracker.observe(Duration::ZERO, reading(PRESSURE_CRITICAL, 0, 0));
        tracker.observe(Duration::from_secs(2), reading(PRESSURE_CRITICAL, 0, 0));
        tracker.observe(CRITICAL_HOLD, reading(PRESSURE_CRITICAL, 0, 0));
        assert_eq!(tracker.level(), Level::Critical);
    }

    #[test]
    fn memory_no_flapping_on_brief_warning() {
        let mut tracker = MemoryTracker::new();
        tracker.observe(Duration::ZERO, reading(PRESSURE_NORMAL, 0, 0));
        tracker.observe(Duration::from_secs(5), reading(PRESSURE_WARNING, 0, 0));
        tracker.observe(Duration::from_secs(10), reading(PRESSURE_NORMAL, 0, 0));
        tracker.observe(Duration::from_secs(15), reading(PRESSURE_WARNING, 0, 0));
        tracker.observe(Duration::from_secs(20), reading(PRESSURE_NORMAL, 0, 0));
        assert_eq!(tracker.level(), Level::Calm);
    }

    #[test]
    fn memory_falls_only_after_hold() {
        let mut tracker = MemoryTracker::new();
        tracker.observe(Duration::ZERO, reading(PRESSURE_WARNING, 0, 0));
        tracker.observe(Duration::from_secs(5), reading(PRESSURE_WARNING, 0, 0));
        tracker.observe(TIGHT_WARNING_HOLD, reading(PRESSURE_WARNING, 0, 0));
        assert_eq!(tracker.level(), Level::Tight);

        let calm_at = TIGHT_WARNING_HOLD + Duration::from_secs(5);
        tracker.observe(calm_at, reading(PRESSURE_NORMAL, 0, 0));
        let mut now = calm_at;
        let fall_deadline = calm_at + LEVEL_FALL_HOLD;
        while now + Duration::from_secs(5) < fall_deadline {
            now += Duration::from_secs(5);
            tracker.observe(now, reading(PRESSURE_NORMAL, 0, 0));
        }
        tracker.observe(
            fall_deadline - Duration::from_secs(1),
            reading(PRESSURE_NORMAL, 0, 0),
        );
        assert_eq!(tracker.level(), Level::Tight);

        tracker.observe(fall_deadline, reading(PRESSURE_NORMAL, 0, 0));
        assert_eq!(tracker.level(), Level::Calm);
    }

    #[test]
    fn memory_counter_going_backwards_does_not_spike() {
        let mut tracker = MemoryTracker::new();
        tracker.observe(Duration::ZERO, reading(PRESSURE_NORMAL, 100, 100));
        tracker.observe(Duration::from_secs(5), reading(PRESSURE_NORMAL, 50, 40));
        assert_eq!(tracker.level(), Level::Calm);

        let mut counters = (50, 40);
        observe_series(
            &mut tracker,
            Duration::from_secs(5),
            Duration::from_secs(5),
            12,
            PRESSURE_NORMAL,
            0,
            &mut counters,
        );
        assert_eq!(tracker.level(), Level::Calm);
    }

    #[test]
    fn memory_missed_reading_does_not_raise() {
        let mut tracker = MemoryTracker::new();
        tracker.observe(Duration::ZERO, reading(PRESSURE_WARNING, 0, 0));
        tracker.observe(Duration::from_secs(5), reading(PRESSURE_WARNING, 0, 0));
        // Gap longer than two calm intervals: the warning hold restarts.
        tracker.observe(Duration::from_secs(20), reading(PRESSURE_WARNING, 0, 0));
        tracker.observe(Duration::from_secs(25), reading(PRESSURE_WARNING, 0, 0));
        assert_eq!(tracker.level(), Level::Calm);

        tracker.observe(
            Duration::from_secs(20) + TIGHT_WARNING_HOLD,
            reading(PRESSURE_WARNING, 0, 0),
        );
        assert_eq!(tracker.level(), Level::Tight);
    }

    #[test]
    fn memory_swap_rate_uses_page_size() {
        let bytes = 6 * BYTES_PER_MIB;
        assert_eq!(pages_for_rate(bytes, Duration::from_secs(1)) * PAGE, bytes);
    }
}
