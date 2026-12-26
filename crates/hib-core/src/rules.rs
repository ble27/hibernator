//! Keep-awake rule identifiers, results and hold times.
//!
//! A failed check is [`RuleResult::Unknown`], never [`RuleResult::Clear`].
//! Time is a [`Duration`] since the program started. The core never reads a clock.

use std::collections::HashMap;
use std::fmt;
use std::time::Duration;

use crate::limits::{
    CHROME_BUNDLE_ID, CHROME_WEB_APP_PREFIX, DISPLAY_SLEEP_ASSERTION, K1_HOLD, K4_HOLD,
    LEGACY_DISPLAY_SLEEP_ASSERTION, SAFARI_BUNDLE_ID, WEBKIT_ID_PREFIX,
};
use crate::visibility::canonical_bundle_id;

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

/// One Core Audio process object: PID plus whether output or input is running.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AudioProcessReading {
    pub pid: u32,
    pub output_running: bool,
    pub input_running: bool,
}

/// Core Audio process list, or a failed reading.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AudioReading {
    Available(Vec<AudioProcessReading>),
    Failed,
}

/// Whether any camera is on. macOS does not say which app.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CameraReading {
    On,
    Off,
    Failed,
}

/// One power assertion held by a process.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PowerAssertion {
    pub pid: u32,
    pub assertion_type: String,
}

/// Power assertions by process, or a failed reading.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PowerReading {
    Available(Vec<PowerAssertion>),
    Failed,
}

/// Picture-in-picture state from the window list.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PipReading {
    pub showing: bool,
    pub owned_by_other_process: bool,
    pub owner_pid: Option<u32>,
}

impl PipReading {
    /// No picture-in-picture window.
    pub fn hidden() -> Self {
        Self {
            showing: false,
            owned_by_other_process: false,
            owner_pid: None,
        }
    }
}

/// One app the media rules can match against.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppMediaTarget {
    pub id: String,
    pub pids: Vec<u32>,
}

/// Raw audio, camera, power and picture-in-picture readings at one moment.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MediaSnapshot {
    pub audio: AudioReading,
    pub camera: CameraReading,
    pub power: PowerReading,
    pub pip: PipReading,
    /// Running apps used to match process IDs. Not only listed apps.
    pub apps: Vec<AppMediaTarget>,
    /// WebKit helper PIDs owned by this user. Safari's K1 and K4 check these.
    pub webkit_pids: Vec<u32>,
}

/// True when `id` is a listed browser. Chrome web apps count as Chrome.
pub fn is_listed_browser(id: &str) -> bool {
    let id = canonical_bundle_id(id);
    matches!(
        id,
        SAFARI_BUNDLE_ID
            | CHROME_BUNDLE_ID
            | "org.mozilla.firefox"
            | "org.mozilla.firefoxdeveloperedition"
            | "com.microsoft.edgemac"
            | "com.brave.Browser"
            | "com.operasoftware.Opera"
            | "company.thebrowser.Browser"
            | "com.vivaldi.Vivaldi"
    ) || id.starts_with(CHROME_WEB_APP_PREFIX)
}

/// True when a bundle ID or program path belongs to a WebKit helper.
pub fn is_webkit_identity(value: &str) -> bool {
    value.contains(WEBKIT_ID_PREFIX) || value.contains("/WebKit.framework/")
}

/// Turn raw audio, camera, power and picture-in-picture readings into K1, K2, K4, K5 and K6.
///
/// Other rules stay `Unknown("not read")`. A failed reading is `Unknown`, never `Clear`.
/// Hold times are applied later by [`RuleHolds`].
pub fn media_rules(app: &AppMediaTarget, snapshot: &MediaSnapshot) -> RuleSet {
    let mut rules = RuleSet::unknown("not read");
    let k1 = audio_rule(app, snapshot, AudioKind::Output);
    let k4 = audio_rule(app, snapshot, AudioKind::Input);
    rules.set(RuleId::K1, k1.clone());
    rules.set(RuleId::K4, k4);
    rules.set(RuleId::K2, video_rule(app, snapshot, &k1));
    rules.set(RuleId::K5, camera_rule(snapshot));
    rules.set(RuleId::K6, call_rule(app, snapshot));
    rules
}

#[derive(Clone, Copy)]
enum AudioKind {
    Output,
    Input,
}

fn audio_rule(app: &AppMediaTarget, snapshot: &MediaSnapshot, kind: AudioKind) -> RuleResult {
    let processes = match &snapshot.audio {
        AudioReading::Failed => {
            return RuleResult::Unknown("Core Audio unavailable".into());
        }
        AudioReading::Available(processes) => processes,
    };

    let mut unmatched = false;
    for process in processes {
        let running = match kind {
            AudioKind::Output => process.output_running,
            AudioKind::Input => process.input_running,
        };
        if !running {
            continue;
        }
        if process_belongs_to_app(process.pid, app, snapshot) {
            return RuleResult::Active(audio_reason(kind, process.pid));
        }
        if !process_matches_any_app(process.pid, snapshot) {
            unmatched = true;
        }
    }

    if unmatched && is_listed_browser(&app.id) {
        return RuleResult::Active(unmatched_reason(kind));
    }
    RuleResult::Clear
}

fn video_rule(app: &AppMediaTarget, snapshot: &MediaSnapshot, k1: &RuleResult) -> RuleResult {
    if matches!(k1, RuleResult::Active(_)) {
        return RuleResult::Active("audio is playing".into());
    }

    if snapshot.pip.showing {
        if snapshot.pip.owned_by_other_process && is_listed_browser(&app.id) {
            return RuleResult::Active("picture-in-picture owned by another process".into());
        }
        if snapshot
            .pip
            .owner_pid
            .is_some_and(|pid| process_belongs_to_app(pid, app, snapshot))
        {
            return RuleResult::Active("picture-in-picture is showing".into());
        }
    }

    match &snapshot.power {
        PowerReading::Failed => RuleResult::Unknown("power assertions unavailable".into()),
        PowerReading::Available(assertions) => {
            if app_holds_display_assertion(app, snapshot, assertions) {
                RuleResult::Active("display sleep assertion".into())
            } else if matches!(k1, RuleResult::Unknown(_)) {
                k1.clone()
            } else {
                RuleResult::Clear
            }
        }
    }
}

fn camera_rule(snapshot: &MediaSnapshot) -> RuleResult {
    match snapshot.camera {
        CameraReading::Failed => RuleResult::Unknown("camera state unavailable".into()),
        CameraReading::On => RuleResult::Active("a camera is on".into()),
        CameraReading::Off => RuleResult::Clear,
    }
}

fn call_rule(app: &AppMediaTarget, snapshot: &MediaSnapshot) -> RuleResult {
    match &snapshot.power {
        PowerReading::Failed => RuleResult::Unknown("power assertions unavailable".into()),
        PowerReading::Available(assertions) => {
            if app_holds_any_assertion(app, snapshot, assertions) {
                RuleResult::Active("power assertion".into())
            } else {
                RuleResult::Clear
            }
        }
    }
}

fn process_belongs_to_app(pid: u32, app: &AppMediaTarget, snapshot: &MediaSnapshot) -> bool {
    if app.pids.contains(&pid) {
        return true;
    }
    canonical_bundle_id(&app.id) == SAFARI_BUNDLE_ID && snapshot.webkit_pids.contains(&pid)
}

fn process_matches_any_app(pid: u32, snapshot: &MediaSnapshot) -> bool {
    snapshot
        .apps
        .iter()
        .any(|app| process_belongs_to_app(pid, app, snapshot))
}

fn app_holds_display_assertion(
    app: &AppMediaTarget,
    snapshot: &MediaSnapshot,
    assertions: &[PowerAssertion],
) -> bool {
    assertions.iter().any(|assertion| {
        process_belongs_to_app(assertion.pid, app, snapshot)
            && is_display_assertion(&assertion.assertion_type)
    })
}

fn app_holds_any_assertion(
    app: &AppMediaTarget,
    snapshot: &MediaSnapshot,
    assertions: &[PowerAssertion],
) -> bool {
    assertions
        .iter()
        .any(|assertion| process_belongs_to_app(assertion.pid, app, snapshot))
}

fn is_display_assertion(assertion_type: &str) -> bool {
    assertion_type == DISPLAY_SLEEP_ASSERTION || assertion_type == LEGACY_DISPLAY_SLEEP_ASSERTION
}

fn audio_reason(kind: AudioKind, pid: u32) -> String {
    match kind {
        AudioKind::Output => format!("audio output pid {pid}"),
        AudioKind::Input => format!("audio input pid {pid}"),
    }
}

fn unmatched_reason(kind: AudioKind) -> String {
    match kind {
        AudioKind::Output => "unmatched audio output".into(),
        AudioKind::Input => "unmatched audio input".into(),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn chrome() -> AppMediaTarget {
        AppMediaTarget {
            id: CHROME_BUNDLE_ID.into(),
            pids: vec![10, 11],
        }
    }

    fn safari() -> AppMediaTarget {
        AppMediaTarget {
            id: SAFARI_BUNDLE_ID.into(),
            pids: vec![20],
        }
    }

    fn vscode() -> AppMediaTarget {
        AppMediaTarget {
            id: "com.microsoft.VSCode".into(),
            pids: vec![30],
        }
    }

    fn quiet() -> MediaSnapshot {
        MediaSnapshot {
            audio: AudioReading::Available(Vec::new()),
            camera: CameraReading::Off,
            power: PowerReading::Available(Vec::new()),
            pip: PipReading::hidden(),
            apps: vec![chrome(), safari(), vscode()],
            webkit_pids: vec![21, 22],
        }
    }

    fn result(app: &AppMediaTarget, snapshot: &MediaSnapshot, id: RuleId) -> RuleResult {
        media_rules(app, snapshot).get(id).clone()
    }

    #[test]
    fn rules_matched_output_activates_k1_and_k2() {
        let mut snapshot = quiet();
        snapshot.audio = AudioReading::Available(vec![AudioProcessReading {
            pid: 11,
            output_running: true,
            input_running: false,
        }]);
        assert!(matches!(
            result(&chrome(), &snapshot, RuleId::K1),
            RuleResult::Active(_)
        ));
        assert!(matches!(
            result(&chrome(), &snapshot, RuleId::K2),
            RuleResult::Active(_)
        ));
        assert_eq!(result(&vscode(), &snapshot, RuleId::K1), RuleResult::Clear);
        assert_eq!(result(&safari(), &snapshot, RuleId::K1), RuleResult::Clear);
    }

    #[test]
    fn rules_matched_input_activates_k4() {
        let mut snapshot = quiet();
        snapshot.audio = AudioReading::Available(vec![AudioProcessReading {
            pid: 10,
            output_running: false,
            input_running: true,
        }]);
        assert!(matches!(
            result(&chrome(), &snapshot, RuleId::K4),
            RuleResult::Active(_)
        ));
        assert_eq!(result(&chrome(), &snapshot, RuleId::K1), RuleResult::Clear);
        assert_eq!(result(&vscode(), &snapshot, RuleId::K4), RuleResult::Clear);
    }

    #[test]
    fn rules_unmatched_audio_keeps_listed_browsers_awake() {
        let mut snapshot = quiet();
        snapshot.audio = AudioReading::Available(vec![AudioProcessReading {
            pid: 99,
            output_running: true,
            input_running: true,
        }]);
        assert!(matches!(
            result(&chrome(), &snapshot, RuleId::K1),
            RuleResult::Active(_)
        ));
        assert!(matches!(
            result(&safari(), &snapshot, RuleId::K1),
            RuleResult::Active(_)
        ));
        assert!(matches!(
            result(&chrome(), &snapshot, RuleId::K4),
            RuleResult::Active(_)
        ));
        assert_eq!(result(&vscode(), &snapshot, RuleId::K1), RuleResult::Clear);
        assert_eq!(result(&vscode(), &snapshot, RuleId::K4), RuleResult::Clear);
    }

    #[test]
    fn rules_safari_checks_every_webkit_process() {
        let mut snapshot = quiet();
        snapshot.audio = AudioReading::Available(vec![AudioProcessReading {
            pid: 21,
            output_running: true,
            input_running: true,
        }]);
        assert!(matches!(
            result(&safari(), &snapshot, RuleId::K1),
            RuleResult::Active(_)
        ));
        assert!(matches!(
            result(&safari(), &snapshot, RuleId::K4),
            RuleResult::Active(_)
        ));
        assert_eq!(result(&chrome(), &snapshot, RuleId::K1), RuleResult::Clear);
    }

    #[test]
    fn rules_failed_audio_is_unknown() {
        let mut snapshot = quiet();
        snapshot.audio = AudioReading::Failed;
        for app in [chrome(), safari(), vscode()] {
            assert!(matches!(
                result(&app, &snapshot, RuleId::K1),
                RuleResult::Unknown(_)
            ));
            assert!(matches!(
                result(&app, &snapshot, RuleId::K4),
                RuleResult::Unknown(_)
            ));
            assert!(matches!(
                result(&app, &snapshot, RuleId::K2),
                RuleResult::Unknown(_)
            ));
        }
    }

    #[test]
    fn rules_camera_on_keeps_every_listed_app_awake() {
        let mut snapshot = quiet();
        snapshot.camera = CameraReading::On;
        for app in [chrome(), safari(), vscode()] {
            assert!(matches!(
                result(&app, &snapshot, RuleId::K5),
                RuleResult::Active(_)
            ));
        }
    }

    #[test]
    fn rules_failed_camera_is_unknown() {
        let mut snapshot = quiet();
        snapshot.camera = CameraReading::Failed;
        assert!(matches!(
            result(&chrome(), &snapshot, RuleId::K5),
            RuleResult::Unknown(_)
        ));
    }

    #[test]
    fn rules_display_assertion_activates_k2() {
        let mut snapshot = quiet();
        snapshot.power = PowerReading::Available(vec![PowerAssertion {
            pid: 11,
            assertion_type: DISPLAY_SLEEP_ASSERTION.into(),
        }]);
        assert!(matches!(
            result(&chrome(), &snapshot, RuleId::K2),
            RuleResult::Active(_)
        ));
        assert!(matches!(
            result(&chrome(), &snapshot, RuleId::K6),
            RuleResult::Active(_)
        ));
        assert_eq!(result(&vscode(), &snapshot, RuleId::K2), RuleResult::Clear);
    }

    #[test]
    fn rules_any_assertion_activates_k6() {
        let mut snapshot = quiet();
        snapshot.power = PowerReading::Available(vec![PowerAssertion {
            pid: 30,
            assertion_type: "PreventUserIdleSystemSleep".into(),
        }]);
        assert!(matches!(
            result(&vscode(), &snapshot, RuleId::K6),
            RuleResult::Active(_)
        ));
        assert_eq!(result(&vscode(), &snapshot, RuleId::K2), RuleResult::Clear);
        assert_eq!(result(&chrome(), &snapshot, RuleId::K6), RuleResult::Clear);
    }

    #[test]
    fn rules_failed_power_is_unknown() {
        let mut snapshot = quiet();
        snapshot.power = PowerReading::Failed;
        assert!(matches!(
            result(&chrome(), &snapshot, RuleId::K2),
            RuleResult::Unknown(_)
        ));
        assert!(matches!(
            result(&chrome(), &snapshot, RuleId::K6),
            RuleResult::Unknown(_)
        ));
    }

    #[test]
    fn rules_pip_owned_by_another_process_keeps_browsers_awake() {
        let mut snapshot = quiet();
        snapshot.pip = PipReading {
            showing: true,
            owned_by_other_process: true,
            owner_pid: Some(40),
        };
        assert!(matches!(
            result(&chrome(), &snapshot, RuleId::K2),
            RuleResult::Active(_)
        ));
        assert!(matches!(
            result(&safari(), &snapshot, RuleId::K2),
            RuleResult::Active(_)
        ));
        assert_eq!(result(&vscode(), &snapshot, RuleId::K2), RuleResult::Clear);
    }

    #[test]
    fn rules_quiet_readings_are_clear() {
        let snapshot = quiet();
        let rules = media_rules(&chrome(), &snapshot);
        for id in [RuleId::K1, RuleId::K2, RuleId::K4, RuleId::K5, RuleId::K6] {
            assert_eq!(rules.get(id), &RuleResult::Clear, "{id}");
        }
        assert!(matches!(rules.get(RuleId::K3), RuleResult::Unknown(_)));
    }

    #[test]
    fn rules_webkit_identity_matches_bundle_and_path() {
        assert!(is_webkit_identity("com.apple.WebKit.WebContent"));
        assert!(is_webkit_identity(
            "/System/Library/Frameworks/WebKit.framework/Versions/A/XPCServices/com.apple.WebKit.GPU.xpc/Contents/MacOS/com.apple.WebKit.GPU"
        ));
        assert!(!is_webkit_identity("com.google.Chrome"));
        assert!(is_listed_browser("com.google.Chrome.app.example"));
        assert!(!is_listed_browser("com.microsoft.VSCode"));
    }
}
