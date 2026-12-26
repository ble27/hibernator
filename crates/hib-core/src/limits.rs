//! Named constants for provisional (P) numbers and related defaults.
//!
//! Later slices add more values here. Keep every (P) number in this file.

use std::time::Duration;

/// Default idle minutes at memory level Tight. User decision, not provisional.
pub const DEFAULT_IDLE_MINUTES_TIGHT: u32 = 10;

/// Default idle minutes at memory level High. Provisional (P).
pub const DEFAULT_IDLE_MINUTES_HIGH: u32 = 5;

/// Default idle minutes at memory level Critical. Provisional (P).
pub const DEFAULT_IDLE_MINUTES_CRITICAL: u32 = 2;

/// Idle minutes must be at least this large.
pub const MIN_IDLE_MINUTES: u32 = 1;

/// Bytes in one mebibyte, used for swap-traffic rates.
pub const BYTES_PER_MIB: u64 = 1024 * 1024;

/// Calm requires swap traffic under this rate. Provisional (P).
pub const SWAP_TRAFFIC_CALM_BYTES_PER_SEC: u64 = 5 * BYTES_PER_MIB;

/// High requires swap traffic over this rate. Provisional (P).
pub const SWAP_TRAFFIC_HIGH_BYTES_PER_SEC: u64 = 20 * BYTES_PER_MIB;

/// Warning pressure must last this long before Tight. Provisional (P).
pub const TIGHT_WARNING_HOLD: Duration = Duration::from_secs(10);

/// Swap traffic over the Calm rate must average this long before Tight. Provisional (P).
pub const TIGHT_SWAP_HOLD: Duration = Duration::from_secs(60);

/// Warning plus high swap must last this long before High. Provisional (P).
pub const HIGH_HOLD: Duration = Duration::from_secs(15);

/// Critical pressure must last this long before Critical. Provisional (P).
pub const CRITICAL_HOLD: Duration = Duration::from_secs(5);

/// A level falls only after its condition has been unmet this long. Provisional (P).
pub const LEVEL_FALL_HOLD: Duration = Duration::from_secs(120);

/// Check interval when memory is Calm. Provisional (P).
pub const CALM_CHECK_INTERVAL: Duration = Duration::from_secs(5);

/// Check interval when memory is Tight or worse. Provisional (P).
pub const ACTIVE_CHECK_INTERVAL: Duration = Duration::from_secs(2);

/// Apps using less than this much RAM are not chosen. Provisional (P).
pub const MIN_APP_RAM_BYTES: u64 = 300 * BYTES_PER_MIB;

/// Wait this long after marking one app before choosing another. Provisional (P).
pub const ACTION_INTERVAL: Duration = Duration::from_secs(30);

/// Memory must stay Calm this long before marks start to clear. Provisional (P).
pub const CALM_CLEAR_AFTER: Duration = Duration::from_secs(5 * 60);

/// After Calm clearing starts, marks clear one at a time this far apart. Provisional (P).
pub const CALM_CLEAR_STAGGER: Duration = Duration::from_secs(10);

/// After a Calm clear, leave that app unmarked this long. Provisional (P).
pub const CALM_CLEAR_QUIET: Duration = Duration::from_secs(10 * 60);

/// K1 stays active this long after sound stops. Provisional (P).
pub const K1_HOLD: Duration = Duration::from_secs(60);

/// K4 stays active this long after microphone input stops. Provisional (P).
pub const K4_HOLD: Duration = Duration::from_secs(2 * 60);

/// Bundle ID treated as Safari: partial RAM, size limit skipped, considered last.
pub const SAFARI_BUNDLE_ID: &str = "com.apple.Safari";

/// Bundle ID for VS Code. Extension programs under `~/.vscode/extensions` count as the app.
pub const VSCODE_BUNDLE_ID: &str = "com.microsoft.VSCode";

/// Bundle ID for Google Chrome. Chrome web apps count as Chrome when in front or visible.
pub const CHROME_BUNDLE_ID: &str = "com.google.Chrome";

/// Prefix of a Chrome web app bundle ID, such as `com.google.Chrome.app.<id>`.
pub const CHROME_WEB_APP_PREFIX: &str = "com.google.Chrome.app.";

/// Bundle ID of the system Picture-in-Picture agent.
pub const PIP_AGENT_BUNDLE_ID: &str = "com.apple.PIPAgent";

/// Prefix of WebKit helper bundle IDs and program paths, such as `com.apple.WebKit.WebContent`.
pub const WEBKIT_ID_PREFIX: &str = "com.apple.WebKit";

/// Assertion type that keeps the display on. Used by K2.
pub const DISPLAY_SLEEP_ASSERTION: &str = "PreventUserIdleDisplaySleep";

/// Older name for an assertion that keeps the display on.
pub const LEGACY_DISPLAY_SLEEP_ASSERTION: &str = "NoDisplaySleepAssertion";

/// A window is visible when more than this fraction of it is uncovered. Provisional (P).
pub const VISIBLE_UNCOVERED_FRACTION: f64 = 0.05;

/// Backup poll of the front app when an activation event is missed. Provisional (P).
pub const FRONT_POLL_INTERVAL: Duration = Duration::from_secs(2);

/// K8 needs unsent data queued in this many checks. Provisional (P).
pub const K8_QUEUE_CHECKS: u32 = 3;

/// Gap between K8 socket checks. Provisional (P).
pub const K8_CHECK_INTERVAL: Duration = Duration::from_secs(2);

/// Unfinished download suffixes. Chrome uses `.crdownload`; Safari uses `.download`.
pub const DOWNLOAD_FILE_SUFFIXES: &[&str] = &[".crdownload", ".download"];

/// Known debugger program names for K11.
pub const KNOWN_DEBUGGERS: &[&str] = &[
    "lldb-dap",
    "debugserver",
    "dlv",
    "debugpy",
    "codelldb",
    "gdb",
];

/// Shell program names used when `idle_terminal = "allow"`.
pub const SHELL_PROGRAMS: &[&str] = &["zsh", "bash", "sh", "fish", "dash", "ksh", "tcsh", "csh"];

/// Assertion name Chrome uses while a download is in progress.
pub const DOWNLOAD_ASSERTION_NAME: &str = "download";
