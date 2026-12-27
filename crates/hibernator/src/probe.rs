//! `hibernator probe <reading>`: print one raw reading as JSON.

use std::process::ExitCode;

/// Print one reading as JSON. On Linux this command needs macOS.
pub fn run(reading: &str, app: Option<&str>) -> ExitCode {
    match reading {
        "memory" => probe_memory(),
        "apps" => probe_apps(),
        "front" => probe_front(),
        "windows" => probe_windows(),
        "audio" => probe_audio(),
        "camera" => probe_camera(),
        "power" => probe_power(),
        "rules" => match app.filter(|name| !name.is_empty()) {
            Some(name) => probe_rules(name),
            None => {
                eprintln!("probe rules needs an app name");
                ExitCode::from(2)
            }
        },
        other => {
            eprintln!("unknown reading: {other}");
            ExitCode::from(2)
        }
    }
}

#[cfg(target_os = "macos")]
fn probe_memory() -> ExitCode {
    match hib_macos::read_memory() {
        Ok(sample) => {
            let value = serde_json::json!({
                "pressure_level": sample.pressure_level,
                "swap_ins": sample.swap_ins,
                "swap_outs": sample.swap_outs,
                "page_size": sample.page_size,
                "swap_used": sample.swap_used,
                "swap_total": sample.swap_total,
            });
            println!("{value}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("can't read memory: {err}");
            ExitCode::from(1)
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn probe_memory() -> ExitCode {
    eprintln!("needs macOS");
    ExitCode::from(1)
}

#[cfg(target_os = "macos")]
fn probe_apps() -> ExitCode {
    match hib_macos::read_apps() {
        Ok(apps) => {
            let value = serde_json::json!({
                "apps": apps.iter().map(app_json).collect::<Vec<_>>(),
            });
            println!("{value}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("can't read apps: {err}");
            ExitCode::from(1)
        }
    }
}

#[cfg(target_os = "macos")]
fn app_json(app: &hib_macos::AppSample) -> serde_json::Value {
    serde_json::json!({
        "name": app.name,
        "id": app.id,
        "pid": app.pid,
        "start_sec": app.start_sec,
        "start_usec": app.start_usec,
        "partial": app.partial,
        "ram_bytes": app.ram_bytes,
        "process_count": app.processes.len(),
        "processes": app.processes.iter().map(process_json).collect::<Vec<_>>(),
        "outside_count": app.outside.len(),
        "outside": app.outside.iter().map(process_json).collect::<Vec<_>>(),
    })
}

#[cfg(target_os = "macos")]
fn process_json(process: &hib_macos::ProcessSample) -> serde_json::Value {
    serde_json::json!({
        "pid": process.pid,
        "ppid": process.ppid,
        "start_sec": process.start_sec,
        "start_usec": process.start_usec,
        "resident_bytes": process.resident_bytes,
    })
}

#[cfg(not(target_os = "macos"))]
fn probe_apps() -> ExitCode {
    eprintln!("needs macOS");
    ExitCode::from(1)
}

#[cfg(target_os = "macos")]
fn probe_front() -> ExitCode {
    use std::io::{self, Write};

    let result = hib_macos::watch_front_switches(|front| {
        let value = match front {
            Some(app) => serde_json::json!({
                "name": app.name,
                "id": app.id,
                "counts_as": app.counts_as,
                "pid": app.pid,
            }),
            None => serde_json::json!({
                "name": null,
                "id": null,
                "counts_as": null,
                "pid": null,
            }),
        };
        println!("{value}");
        let _ = io::stdout().flush();
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("can't watch front app: {err}");
            ExitCode::from(1)
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn probe_front() -> ExitCode {
    eprintln!("needs macOS");
    ExitCode::from(1)
}

#[cfg(target_os = "macos")]
fn probe_windows() -> ExitCode {
    match hib_macos::read_windows() {
        Ok(reading) => {
            let value = serde_json::json!({
                "screen_locked": reading.screen_locked,
                "pip": {
                    "showing": reading.pip.showing,
                    "owned_by_other_process": reading.pip.owned_by_other_process,
                    "owner_pid": reading.pip.owner_pid,
                    "owner_id": reading.pip.owner_id,
                },
                "apps": reading.apps.iter().map(|app| {
                    serde_json::json!({
                        "name": app.name,
                        "id": app.id,
                        "visible": app.visible,
                    })
                }).collect::<Vec<_>>(),
                "windows": reading.windows.iter().map(|window| {
                    serde_json::json!({
                        "owner_pid": window.owner_pid,
                        "owner_id": window.owner_id,
                        "owner_name": window.owner_name,
                        "x": window.x,
                        "y": window.y,
                        "width": window.width,
                        "height": window.height,
                        "layer": window.layer,
                        "alpha": window.alpha,
                        "uncovered": window.uncovered,
                        "visible": window.visible,
                        "pip": window.pip,
                    })
                }).collect::<Vec<_>>(),
            });
            println!("{value}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("can't read windows: {err}");
            ExitCode::from(1)
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn probe_windows() -> ExitCode {
    eprintln!("needs macOS");
    ExitCode::from(1)
}

#[cfg(target_os = "macos")]
fn probe_audio() -> ExitCode {
    match hib_macos::read_audio() {
        Ok(sample) => {
            let value = serde_json::json!({
                "processes": sample.processes.iter().map(|process| {
                    serde_json::json!({
                        "pid": process.pid,
                        "bundle_id": process.bundle_id,
                        "output_running": process.output_running,
                        "input_running": process.input_running,
                    })
                }).collect::<Vec<_>>(),
            });
            println!("{value}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("can't read audio: {err}");
            ExitCode::from(1)
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn probe_audio() -> ExitCode {
    eprintln!("needs macOS");
    ExitCode::from(1)
}

#[cfg(target_os = "macos")]
fn probe_camera() -> ExitCode {
    match hib_macos::read_camera() {
        Ok(sample) => {
            let value = serde_json::json!({
                "any_on": sample.any_on,
                "devices": sample.devices.iter().map(|device| {
                    serde_json::json!({
                        "device_id": device.device_id,
                        "running_somewhere": device.running_somewhere,
                    })
                }).collect::<Vec<_>>(),
            });
            println!("{value}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("can't read camera: {err}");
            ExitCode::from(1)
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn probe_camera() -> ExitCode {
    eprintln!("needs macOS");
    ExitCode::from(1)
}

#[cfg(target_os = "macos")]
fn probe_power() -> ExitCode {
    match hib_macos::read_power() {
        Ok(sample) => {
            let value = serde_json::json!({
                "assertions": sample.assertions.iter().map(|assertion| {
                    serde_json::json!({
                        "pid": assertion.pid,
                        "type": assertion.assertion_type,
                        "level": assertion.level,
                    })
                }).collect::<Vec<_>>(),
            });
            println!("{value}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("can't read power: {err}");
            ExitCode::from(1)
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn probe_power() -> ExitCode {
    eprintln!("needs macOS");
    ExitCode::from(1)
}

#[cfg(target_os = "macos")]
fn probe_rules(app_name: &str) -> ExitCode {
    match read_rules(app_name) {
        Ok(value) => {
            println!("{value}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("{err}");
            ExitCode::from(1)
        }
    }
}

#[cfg(target_os = "macos")]
fn read_rules(app_name: &str) -> Result<serde_json::Value, String> {
    use std::path::PathBuf;
    use std::thread;

    use hib_core::{
        AppGroup, AppWorkTarget, IdleTerminal, K8_CHECK_INTERVAL, K8_QUEUE_CHECKS, PowerReading,
        SAFARI_BUNDLE_ID, SocketInspect, UploadTracker, WorkSnapshot, extra_program_roots,
        group_app, is_webkit_identity, work_rules,
    };

    let config = load_probe_config()?;
    let listed = config.as_ref().and_then(|config| {
        config
            .apps
            .iter()
            .find(|app| app.name == app_name || app.id == app_name)
    });
    if config
        .as_ref()
        .is_some_and(|config| !config.apps.is_empty())
        && listed.is_none()
    {
        return Err(format!("{app_name} is not listed"));
    }

    let apps = hib_macos::read_apps().map_err(|err| format!("can't read apps: {err}"))?;
    let sample = apps
        .iter()
        .find(|app| match listed {
            Some(configured) => configured.id == app.id,
            None => app.name.eq_ignore_ascii_case(app_name) || app.id == app_name,
        })
        .ok_or_else(|| format!("{app_name} is not running"))?;

    let idle_terminal = listed
        .map(|app| app.idle_terminal)
        .unwrap_or(IdleTerminal::Keep);
    let ignore_programs = listed
        .map(|app| app.ignore_programs.clone())
        .unwrap_or_default();

    let processes =
        hib_macos::list_processes().map_err(|err| format!("can't list processes: {err}"))?;
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let bundle_path = processes
        .iter()
        .find(|process| process.pid == sample.pid)
        .map(|process| process.program.clone())
        .unwrap_or_default();
    let group = AppGroup {
        extra_roots: extra_program_roots(&sample.id, home.as_deref()),
        bundle_id: sample.id.clone(),
        bundle_path: bundle_root(&bundle_path),
        main_pid: sample.pid,
    };
    let grouped = group_app(&group, &processes);
    let webkit_pids: Vec<u32> = processes
        .iter()
        .filter(|process| is_webkit_identity(&process.program.to_string_lossy()))
        .map(|process| process.pid)
        .collect();

    let mut inspect_pids: Vec<u32> = sample.processes.iter().map(|process| process.pid).collect();
    if sample.id == SAFARI_BUNDLE_ID {
        inspect_pids.extend(webkit_pids.iter().copied());
        inspect_pids.sort_unstable();
        inspect_pids.dedup();
    }

    let files = hib_macos::inspect_downloads(&inspect_pids);
    let power = match hib_macos::read_power() {
        Ok(sample) => PowerReading::Available(sample.readings()),
        Err(_) => PowerReading::Failed,
    };

    let dev_processes = match grouped.as_ref() {
        Some(grouped) => {
            let mut rows = Vec::new();
            for process in grouped.processes.iter().chain(grouped.outside.iter()) {
                rows.push((
                    process.pid,
                    process.ppid,
                    process.program.as_path(),
                    grouped
                        .outside
                        .iter()
                        .any(|outside| outside.pid == process.pid),
                ));
            }
            hib_macos::read_dev_processes(&rows).map_err(|err| err.to_string())
        }
        None => Err("process tree unreadable".into()),
    };

    let target = AppWorkTarget {
        id: sample.id.clone(),
        pids: inspect_pids.clone(),
        webkit_pids,
        idle_terminal,
        ignore_programs,
    };

    let mut tracker = UploadTracker::new();
    let mut sockets = SocketInspect::Idle;
    let mut queued_checks = 0;
    for index in 0..K8_QUEUE_CHECKS {
        sockets = hib_macos::inspect_sockets(&inspect_pids);
        queued_checks = tracker.observe(app_name, &sockets);
        if index + 1 < K8_QUEUE_CHECKS {
            thread::sleep(K8_CHECK_INTERVAL);
        }
    }

    let snapshot = WorkSnapshot {
        files,
        sockets,
        power,
        processes: dev_processes,
        queued_checks,
    };
    let rules = work_rules(&target, &snapshot);
    Ok(serde_json::json!({
        "app": app_name,
        "id": sample.id,
        "K7": rule_json(rules.get(hib_core::RuleId::K7)),
        "K8": rule_json(rules.get(hib_core::RuleId::K8)),
        "K9": rule_json(rules.get(hib_core::RuleId::K9)),
        "K10": rule_json(rules.get(hib_core::RuleId::K10)),
        "K11": rule_json(rules.get(hib_core::RuleId::K11)),
    }))
}

#[cfg(target_os = "macos")]
fn rule_json(result: &hib_core::RuleResult) -> serde_json::Value {
    match result {
        hib_core::RuleResult::Clear => serde_json::json!({"state": "clear", "reason": ""}),
        hib_core::RuleResult::Active(reason) => {
            serde_json::json!({"state": "active", "reason": reason})
        }
        hib_core::RuleResult::Unknown(reason) => {
            serde_json::json!({"state": "unknown", "reason": reason})
        }
    }
}

#[cfg(target_os = "macos")]
fn load_probe_config() -> Result<Option<hib_core::Config>, String> {
    let Some(home) = std::env::var_os("HOME") else {
        return Ok(None);
    };
    let path = std::path::PathBuf::from(home).join(".config/hibernator/config.toml");
    match std::fs::read_to_string(path) {
        Ok(source) => hib_core::Config::parse(&source)
            .map(Some)
            .map_err(|_| "invalid settings, run check-config".into()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(format!("can't read settings: {err}")),
    }
}

#[cfg(target_os = "macos")]
fn bundle_root(program: &std::path::Path) -> std::path::PathBuf {
    for ancestor in program.ancestors() {
        if ancestor
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
        {
            return ancestor.to_path_buf();
        }
    }
    program.to_path_buf()
}

#[cfg(not(target_os = "macos"))]
fn probe_rules(_app: &str) -> ExitCode {
    eprintln!("needs macOS");
    ExitCode::from(1)
}
