//! Keep-awake rule identifiers, results and hold times.
//!
//! A failed check is [`RuleResult::Unknown`], never [`RuleResult::Clear`].
//! Time is a [`Duration`] since the program started. The core never reads a clock.

use std::collections::HashMap;
use std::fmt;
use std::time::Duration;

use crate::limits::{K1_HOLD, K4_HOLD};

/// Keep-awake rules in the MVP.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub enum RuleId {
    K1,
    K2,
    K3,
    K4,
    K5,
    K6,
    K7,
    K8,
    K9,
    K10,
    K11,
}

impl RuleId {
    /// Every MVP rule, in ID order.
    pub const ALL: [RuleId; 11] = [
        RuleId::K1,
        RuleId::K2,
        RuleId::K3,
        RuleId::K4,
        RuleId::K5,
        RuleId::K6,
        RuleId::K7,
        RuleId::K8,
        RuleId::K9,
        RuleId::K10,
        RuleId::K11,
    ];

    /// How long this rule stays active after it would otherwise clear.
    pub fn hold(self) -> Option<Duration> {
        match self {
            RuleId::K1 => Some(K1_HOLD),
            RuleId::K4 => Some(K4_HOLD),
            _ => None,
        }
    }
}

impl fmt::Display for RuleId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            RuleId::K1 => "K1",
            RuleId::K2 => "K2",
            RuleId::K3 => "K3",
            RuleId::K4 => "K4",
            RuleId::K5 => "K5",
            RuleId::K6 => "K6",
            RuleId::K7 => "K7",
            RuleId::K8 => "K8",
            RuleId::K9 => "K9",
            RuleId::K10 => "K10",
            RuleId::K11 => "K11",
        };
        f.write_str(text)
    }
}

/// Outcome of one keep-awake check.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RuleResult {
    /// The rule does not apply.
    Clear,
    /// The rule applies. `reason` is safe to log.
    Active(String),
    /// The check failed. Never treated as clear.
    Unknown(String),
}

impl RuleResult {
    /// True when this result must keep the app awake.
    pub fn blocks(&self) -> bool {
        !matches!(self, RuleResult::Clear)
    }

    /// Short reason for logs and snapshots. Empty when clear.
    pub fn reason(&self) -> &str {
        match self {
            RuleResult::Clear => "",
            RuleResult::Active(reason) | RuleResult::Unknown(reason) => reason,
        }
    }
}

/// Results for K1 to K11 at one moment.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuleSet {
    results: [RuleResult; 11],
}

impl Default for RuleSet {
    fn default() -> Self {
        Self::unknown("not read")
    }
}

impl RuleSet {
    /// Every rule unknown, with the same reason.
    pub fn unknown(reason: impl Into<String>) -> Self {
        let reason = reason.into();
        Self {
            results: std::array::from_fn(|_| RuleResult::Unknown(reason.clone())),
        }
    }

    /// Every rule clear. Tests and later detectors fill this in.
    pub fn all_clear() -> Self {
        Self {
            results: std::array::from_fn(|_| RuleResult::Clear),
        }
    }

    /// Result for one rule.
    pub fn get(&self, id: RuleId) -> &RuleResult {
        &self.results[index(id)]
    }

    /// Replace one rule result.
    pub fn set(&mut self, id: RuleId, result: RuleResult) {
        self.results[index(id)] = result;
    }

    /// First blocking rule, if any.
    pub fn first_blocking(&self) -> Option<(RuleId, &RuleResult)> {
        RuleId::ALL.into_iter().find_map(|id| {
            let result = self.get(id);
            result.blocks().then_some((id, result))
        })
    }

    /// True when every rule is clear.
    pub fn all_rules_clear(&self) -> bool {
        self.results.iter().all(|result| !result.blocks())
    }
}

fn index(id: RuleId) -> usize {
    match id {
        RuleId::K1 => 0,
        RuleId::K2 => 1,
        RuleId::K3 => 2,
        RuleId::K4 => 3,
        RuleId::K5 => 4,
        RuleId::K6 => 5,
        RuleId::K7 => 6,
        RuleId::K8 => 7,
        RuleId::K9 => 8,
        RuleId::K10 => 9,
        RuleId::K11 => 10,
    }
}

/// Remembers when each rule was last active, so holds can be applied.
#[derive(Clone, Debug, Default)]
pub struct RuleHolds {
    last_active: HashMap<(String, RuleId), Duration>,
}

impl RuleHolds {
    /// Empty hold tracker.
    pub fn new() -> Self {
        Self::default()
    }

    /// Apply hold times to one app's raw results.
    pub fn apply(&mut self, now: Duration, app: &str, raw: &RuleSet) -> RuleSet {
        let mut held = raw.clone();
        for id in RuleId::ALL {
            let result = self.apply_one(now, app, id, raw.get(id).clone());
            held.set(id, result);
        }
        held
    }

    fn apply_one(&mut self, now: Duration, app: &str, id: RuleId, raw: RuleResult) -> RuleResult {
        let key = (app.to_string(), id);
        match raw {
            RuleResult::Active(reason) => {
                self.last_active.insert(key, now);
                RuleResult::Active(reason)
            }
            RuleResult::Unknown(reason) => RuleResult::Unknown(reason),
            RuleResult::Clear => {
                let Some(hold) = id.hold() else {
                    return RuleResult::Clear;
                };
                let Some(&last) = self.last_active.get(&key) else {
                    return RuleResult::Clear;
                };
                if now.saturating_sub(last) < hold {
                    RuleResult::Active(format!("hold after {id} ended"))
                } else {
                    self.last_active.remove(&key);
                    RuleResult::Clear
                }
            }
        }
    }
}
