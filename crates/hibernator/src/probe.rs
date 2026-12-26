//! `hibernator probe <reading>`: print one raw reading as JSON.

use std::process::ExitCode;

/// Print one reading as JSON. On Linux this command needs macOS.
pub fn run(reading: &str) -> ExitCode {
    match reading {
        "memory" => probe_memory(),
        "apps" => probe_apps(),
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
