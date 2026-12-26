//! `hibernator probe <reading>`: print one raw reading as JSON.

use std::process::ExitCode;

/// Print one reading as JSON. On Linux this command needs macOS.
pub fn run(reading: &str) -> ExitCode {
    match reading {
        "memory" => probe_memory(),
        "apps" => probe_apps(),
        "front" => probe_front(),
        "windows" => probe_windows(),
        "audio" => probe_audio(),
        "camera" => probe_camera(),
        "power" => probe_power(),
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
