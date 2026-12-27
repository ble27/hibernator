//! Offline decision history. Only the daemon writes it.

use std::process::ExitCode;

#[cfg(any(target_os = "macos", all(test, unix)))]
mod history;

#[cfg(target_os = "macos")]
fn history() -> Option<history::History> {
    std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .filter(|home| home.is_absolute())
        .map(|home| history::History::new(&home, hib_macos::effective_uid()))
}

#[cfg(target_os = "macos")]
pub(crate) fn record(events: &[hib_core::Event]) {
    if events.is_empty() {
        return;
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    if history().is_none_or(|log| log.append(now, events).is_err()) {
        use std::io::Write;
        let _ = writeln!(
            std::io::stderr(),
            "Couldn't save recent decisions. Monitoring continues."
        );
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn run() -> ExitCode {
    match history().and_then(|log| log.report().ok()) {
        Some(text) => {
            print!("{text}");
            ExitCode::SUCCESS
        }
        None => {
            eprintln!("Can't safely read decision history.");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn run() -> ExitCode {
    eprintln!("Decision history needs macOS.");
    ExitCode::FAILURE
}
