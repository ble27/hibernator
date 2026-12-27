//! One poll for both the one-shot command and the background monitor.

use std::process::ExitCode;
use std::time::Duration;

use hib_core::{Config, Engine, StatusReport, status_text};

#[cfg(any(target_os = "macos", test))]
use hib_core::{
    AppConfig, AppReading, AppWorkTarget, MediaSnapshot, RuleId, RuleResult, SAFARI_BUNDLE_ID,
    UploadTracker, WorkSnapshot, canonical_bundle_id, media_rules, work_rules,
};

pub(crate) fn observe() -> ExitCode {
    match observe_once() {
        Ok(text) => {
            print!("{text}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn observe_once() -> Result<String, String> {
    if !cfg!(target_os = "macos") {
        return Err("observe needs macOS".into());
    }
    let config = load_config()?;
    let reading = Sampler::new().read(&config)?;
    let output = Engine::new(config).observe(Duration::ZERO, reading);
    Ok(status_text(&output.snapshot, StatusReport::default()))
}

pub(crate) fn load_config() -> Result<Config, String> {
    let home = std::env::var_os("HOME").ok_or("HOME is unset")?;
    let path = std::path::PathBuf::from(home).join(".config/hibernator/config.toml");
    let source = std::fs::read_to_string(path).map_err(|_| "can't read settings")?;
    Config::parse(&source).map_err(|_| "invalid settings, run check-config".into())
}

#[derive(Default)]
pub(crate) struct Sampler {
    #[cfg(any(target_os = "macos", test))]
    uploads: UploadTracker,
}

impl Sampler {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    #[cfg(not(target_os = "macos"))]
    pub(crate) fn read(&mut self, _config: &Config) -> Result<hib_core::SystemReading, String> {
        Err("observation needs macOS".into())
    }
}

#[cfg(any(target_os = "macos", test))]
pub(crate) fn front_name(config: &Config, id: &str) -> Option<String> {
    config
        .apps
        .iter()
        .find(|app| app.id == canonical_bundle_id(id))
        .map(|app| app.name.clone())
}

#[cfg(any(target_os = "macos", test))]
struct Running {
    ram_bytes: u64,
    partial: bool,
    visible: Option<bool>,
    work: WorkSnapshot,
}

#[cfg(any(target_os = "macos", test))]
impl Sampler {
    fn app(
        &mut self,
        listed: &AppConfig,
        media: &MediaSnapshot,
        inspect: impl FnOnce(&AppWorkTarget) -> Running,
    ) -> AppReading {
        let mut reading = AppReading::new(&listed.name, &listed.id);
        let Some(target) = media.apps.iter().find(|app| app.id == listed.id) else {
            self.uploads
                .observe(&listed.id, &hib_core::SocketInspect::Idle);
            reading.running = false;
            return reading;
        };

        let mut work_target = AppWorkTarget {
            id: listed.id.clone(),
            pids: target.pids.clone(),
            webkit_pids: Vec::new(),
            idle_terminal: listed.idle_terminal,
            ignore_programs: listed.ignore_programs.clone(),
        };
        if listed.id == SAFARI_BUNDLE_ID {
            work_target.webkit_pids.clone_from(&media.webkit_pids);
            work_target.pids.extend(&media.webkit_pids);
            work_target.pids.sort_unstable();
            work_target.pids.dedup();
        }

        let mut input = inspect(&work_target);
        reading.ram_bytes = Some(input.ram_bytes);
        reading.partial = input.partial;
        let mut rules = media_rules(target, media);
        let visibility = match input.visible {
            Some(true) => RuleResult::Active("a window is visible".into()),
            Some(false) => RuleResult::Clear,
            None => {
                // The media API has no "unreadable" PiP variant. Preserve positive
                // evidence of playback but don't infer inactivity from missing windows.
                if rules.get(RuleId::K2) == &RuleResult::Clear {
                    rules.set(
                        RuleId::K2,
                        RuleResult::Unknown("windows unavailable".into()),
                    );
                }
                RuleResult::Unknown("windows unavailable".into())
            }
        };
        rules.set(RuleId::K3, visibility);

        input.work.queued_checks = self.uploads.observe(&listed.id, &input.work.sockets);
        let work = work_rules(&work_target, &input.work);
        for id in [RuleId::K7, RuleId::K8, RuleId::K9, RuleId::K10, RuleId::K11] {
            rules.set(id, work.get(id).clone());
        }
        reading.rules = rules;
        reading
    }
}

#[cfg(target_os = "macos")]
mod native;

#[cfg(test)]
mod tests {
    use super::*;
    use hib_core::{
        AppMediaTarget, AudioProcessReading, AudioReading, CameraReading, FileInspect,
        K8_QUEUE_CHECKS, PipReading, PowerReading, SocketInspect, VSCODE_BUNDLE_ID,
    };

    fn config() -> Config {
        Config::parse(
            r#"
            [[app]]
            id = "com.microsoft.VSCode"
            name = "editor"
            [[app]]
            id = "com.apple.Safari"
            name = "browser"
            [[app]]
            id = "com.google.Chrome"
            name = "other"
        "#,
        )
        .unwrap()
    }

    fn media(id: &str) -> MediaSnapshot {
        MediaSnapshot {
            audio: AudioReading::Available(vec![]),
            camera: CameraReading::Off,
            power: PowerReading::Available(vec![]),
            pip: PipReading::hidden(),
            apps: vec![AppMediaTarget {
                id: id.into(),
                pids: vec![1],
            }],
            webkit_pids: vec![2],
        }
    }

    fn running() -> Running {
        Running {
            ram_bytes: 123,
            partial: false,
            visible: Some(false),
            work: WorkSnapshot {
                files: FileInspect::Clear,
                sockets: SocketInspect::Idle,
                power: PowerReading::Available(vec![]),
                processes: Ok(vec![]),
                queued_checks: 0,
            },
        }
    }

    #[test]
    fn bundle_ids_map_to_configured_names_and_missing_apps_skip_inspection() {
        let config = config();
        assert_eq!(
            front_name(&config, VSCODE_BUNDLE_ID).as_deref(),
            Some("editor")
        );
        assert_eq!(
            front_name(&config, "com.google.Chrome.app.example").as_deref(),
            Some("other")
        );
        assert_eq!(front_name(&config, "editor"), None);
        let mut sampler = Sampler::new();
        let media = media(VSCODE_BUNDLE_ID);
        let editor = sampler.app(&config.apps[0], &media, |_| running());
        assert!(editor.running && editor.rules.all_rules_clear());
        assert_eq!(editor.name, "editor");
        assert_eq!(editor.ram_bytes, Some(123));
        let missing = sampler.app(&config.apps[1], &media, |_| panic!("missing app"));
        assert!(!missing.running);
        assert_eq!(missing.ram_bytes, None);
    }

    #[test]
    fn partial_safari_combines_webkit_audio_visibility_and_downloads() {
        let mut media = media(SAFARI_BUNDLE_ID);
        media.audio = AudioReading::Available(vec![AudioProcessReading {
            pid: 2,
            output_running: true,
            input_running: false,
        }]);
        let reading = Sampler::new().app(&config().apps[1], &media, |target| {
            assert_eq!(target.pids, vec![1, 2]);
            let mut input = running();
            input.partial = true;
            input.visible = Some(true);
            input.work.files = FileInspect::DownloadOpen { pid: 2 };
            input
        });
        assert!(reading.partial);
        for rule in [RuleId::K1, RuleId::K2, RuleId::K3, RuleId::K7] {
            assert!(matches!(reading.rules.get(rule), RuleResult::Active(_)));
        }
    }

    #[test]
    fn unavailable_windows_do_not_clear_video() {
        let reading =
            Sampler::new().app(&config().apps[0], &media(VSCODE_BUNDLE_ID), |_| Running {
                visible: None,
                ..running()
            });
        for rule in [RuleId::K2, RuleId::K3] {
            assert!(matches!(reading.rules.get(rule), RuleResult::Unknown(_)));
        }
        assert_eq!(reading.rules.get(RuleId::K1), &RuleResult::Clear);
    }

    #[test]
    fn failed_inputs_block_without_exposing_errors() {
        let mut media = media(VSCODE_BUNDLE_ID);
        media.audio = AudioReading::Failed;
        media.camera = CameraReading::Failed;
        media.power = PowerReading::Failed;
        let reading = Sampler::new().app(&config().apps[0], &media, |_| {
            let mut input = running();
            input.visible = None;
            input.work.files = FileInspect::Failed;
            input.work.sockets = SocketInspect::Failed;
            input.work.processes = Err("private".into());
            input
        });
        for id in RuleId::ALL {
            let result = reading.rules.get(id);
            assert!(matches!(result, RuleResult::Unknown(_)), "{id}");
            assert!(!result.reason().contains("private"));
        }
    }

    #[test]
    fn uploads_accumulate_across_polls_and_reset_on_exit() {
        let mut sampler = Sampler::new();
        let config = config();
        let editor = &config.apps[0];
        let media = media(VSCODE_BUNDLE_ID);
        let queued = |_: &AppWorkTarget| {
            let mut input = running();
            input.work.sockets = SocketInspect::Queued { pid: 1 };
            input
        };
        for check in 1..=K8_QUEUE_CHECKS {
            let reading = sampler.app(editor, &media, queued);
            assert_eq!(
                reading.rules.get(RuleId::K8).blocks(),
                check == K8_QUEUE_CHECKS
            );
        }
        let mut gone = media.clone();
        gone.apps.clear();
        sampler.app(editor, &gone, queued);
        let restarted = sampler.app(editor, &media, queued);
        assert_eq!(restarted.rules.get(RuleId::K8), &RuleResult::Clear);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn observe_finder_in_a_gui_session() {
        // Finder is deliberately forbidden in real settings. Exercise the native
        // readers with an in-memory fixture only, leaving validation intact.
        let mut config = config();
        config.apps.truncate(1);
        config.apps[0].id = "com.apple.finder".into();
        config.apps[0].name = "finder".into();
        let reading = Sampler::new().read(&config).unwrap();
        assert!(reading.apps[0].running);
        assert!(reading.apps[0].ram_bytes.is_some());
        let output = Engine::new(config).observe(Duration::ZERO, reading);
        assert!(status_text(&output.snapshot, StatusReport::default()).contains("finder"));
    }
}
