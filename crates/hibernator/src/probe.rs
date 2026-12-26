//! `hibernator probe <reading>`: print one raw reading as JSON.

use std::process::ExitCode;

/// Print one reading as JSON. On Linux this command needs macOS.
pub fn run(reading: &str) -> ExitCode {
    match reading {
        "memory" => probe_memory(),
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
