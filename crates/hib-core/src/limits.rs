//! Named constants for provisional (P) numbers and related defaults.
//!
//! Later slices add more values here. Keep every (P) number in this file.

/// Default idle minutes at memory level Tight. User decision, not provisional.
pub const DEFAULT_IDLE_MINUTES_TIGHT: u32 = 10;

/// Default idle minutes at memory level High. Provisional (P).
pub const DEFAULT_IDLE_MINUTES_HIGH: u32 = 5;

/// Default idle minutes at memory level Critical. Provisional (P).
pub const DEFAULT_IDLE_MINUTES_CRITICAL: u32 = 2;

/// Idle minutes must be at least this large.
pub const MIN_IDLE_MINUTES: u32 = 1;
