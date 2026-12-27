//! Command-line program for hibernator. This version only watches.

#![forbid(unsafe_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use hib_core::config::Config;

mod daemon;
mod install;
mod logs;
mod probe;
mod sample;

/// Watch listed apps and the memory they compete for. This version only watches.
#[derive(Parser, Debug)]
#[command(name = "hibernator", version, about, long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Start the monitor now and at login (macOS).
    Install,
    /// Remove the login agent and keep settings (macOS).
    Uninstall,
    /// Watch listed apps in the foreground (macOS).
    Daemon,
    /// Show the latest dry-run decisions.
    Status {
        /// Print a versioned JSON report.
        #[arg(long)]
        json: bool,
    },
    /// Show recent dry-run decisions, even after the monitor stops.
    Logs,
    /// Explain the decision for a listed app.
    Why { app: String },
    /// Clear dry-run marks and pause decisions until resume or for MINUTES.
    Pause {
        minutes: Option<std::num::NonZeroU32>,
    },
    /// Resume decisions now.
    Resume,
    /// Clear dry-run marks and stop the background monitor.
    Stop,
    /// Check a settings file and show each mistake.
    CheckConfig {
        /// Settings file to read.
        file: PathBuf,
    },
    /// Take one dry-run reading of the listed apps on macOS.
    Observe,
    /// Print JSON. The front probe streams changes until interrupted.
    Probe {
        /// Reading to print, such as `memory`, `apps`, `front`, `windows`, `audio`, `camera`, `power` or `rules`.
        reading: String,
        /// App name for `probe rules <app>`.
        app: Option<String>,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        None => ExitCode::SUCCESS,
        Some(Commands::Install) => install::run(true),
        Some(Commands::Uninstall) => install::run(false),
        Some(Commands::CheckConfig { file }) => check_config(&file),
        Some(Commands::Daemon) => daemon::run(None),
        Some(Commands::Status { json }) => daemon::run(Some(daemon::Request::Status { json })),
        Some(Commands::Why { app }) => daemon::run(Some(daemon::Request::Why(app))),
        Some(Commands::Pause { minutes }) => daemon::run(Some(daemon::Request::Pause(minutes))),
        Some(Commands::Resume) => daemon::run(Some(daemon::Request::Resume)),
        Some(Commands::Stop) => daemon::run(Some(daemon::Request::Stop)),
        Some(Commands::Logs) => logs::run(),
        Some(Commands::Observe) => sample::observe(),
        Some(Commands::Probe { reading, app }) => probe::run(&reading, app.as_deref()),
    }
}

fn check_config(path: &Path) -> ExitCode {
    let source = match fs::read_to_string(path) {
        Ok(source) => source,
        Err(err) => {
            eprintln!("can't read {}: {err}", path.display());
            return ExitCode::from(1);
        }
    };

    match Config::parse(&source) {
        Ok(_) => ExitCode::SUCCESS,
        Err(errors) => {
            for error in errors {
                eprintln!("{error}");
            }
            ExitCode::from(2)
        }
    }
}
