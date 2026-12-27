//! Find running apps by bundle ID and group their processes.

use std::fmt;
use std::path::{Path, PathBuf};

use hib_core::{AppGroup, ProcessRecord, extra_program_roots, group_app};
use objc2_app_kit::NSWorkspace;
use objc2_foundation::NSString;

use crate::process::{ProcessError, list_processes};

/// One process that belongs to an app, or sits outside it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProcessSample {
    pub pid: u32,
    pub ppid: u32,
    pub start_sec: u64,
    pub start_usec: u64,
    pub resident_bytes: u64,
}

/// One running app, with the processes and RAM that belong to it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppSample {
    pub name: String,
    pub id: String,
    pub pid: u32,
    pub start_sec: u64,
    pub start_usec: u64,
    pub partial: bool,
    pub ram_bytes: u64,
    pub processes: Vec<ProcessSample>,
    pub outside: Vec<ProcessSample>,
}

/// An app reading that could not be taken.
#[derive(Debug)]
pub struct AppError {
    message: String,
}

impl AppError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for AppError {}

impl From<ProcessError> for AppError {
    fn from(err: ProcessError) -> Self {
        Self::new(err.to_string())
    }
}

/// List running apps, each with its processes and resident RAM.
pub fn read_apps() -> Result<Vec<AppSample>, AppError> {
    read_apps_and_processes().map(|(apps, _)| apps)
}

/// Return the same process snapshot used to group apps for work and WebKit checks.
pub fn read_apps_and_processes() -> Result<(Vec<AppSample>, Vec<ProcessRecord>), AppError> {
    let processes = list_processes()?;
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let workspace = NSWorkspace::sharedWorkspace();
    let running = workspace.runningApplications();

    let resolved_processes: Vec<ProcessRecord> = processes
        .iter()
        .map(|process| ProcessRecord {
            program: resolve_path(&process.program),
            ..process.clone()
        })
        .collect();

    let mut apps = Vec::new();
    for app in running.to_vec() {
        if app.isTerminated() {
            continue;
        }
        let Some(bundle_id) = app.bundleIdentifier() else {
            continue;
        };
        let bundle_id = nsstring_to_string(&bundle_id);
        if bundle_id.is_empty() {
            continue;
        }
        let pid = app.processIdentifier();
        if pid <= 0 {
            continue;
        }
        let Ok(main_pid) = u32::try_from(pid) else {
            continue;
        };
        let Some(bundle_path) = app.bundleURL().and_then(|url| url.to_file_path()) else {
            continue;
        };
        let bundle_path = resolve_path(&bundle_path);
        let name = app
            .localizedName()
            .map(|name| nsstring_to_string(&name))
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| bundle_id.clone());

        let group = AppGroup {
            extra_roots: extra_program_roots(&bundle_id, home.as_deref())
                .into_iter()
                .map(|path| resolve_path(&path))
                .collect(),
            bundle_id: bundle_id.clone(),
            bundle_path,
            main_pid,
        };
        let Some(grouped) = group_app(&group, &resolved_processes) else {
            continue;
        };
        let Some(main) = grouped
            .processes
            .iter()
            .find(|process| process.pid == main_pid)
        else {
            continue;
        };

        apps.push(AppSample {
            name,
            id: bundle_id,
            pid: main.pid,
            start_sec: main.start_sec,
            start_usec: main.start_usec,
            partial: grouped.partial,
            ram_bytes: grouped.ram_bytes,
            processes: grouped.processes.iter().map(sample_from).collect(),
            outside: grouped.outside.iter().map(sample_from).collect(),
        });
    }

    apps.sort_by(|left, right| left.name.cmp(&right.name).then(left.pid.cmp(&right.pid)));
    Ok((apps, resolved_processes))
}

fn sample_from(process: &ProcessRecord) -> ProcessSample {
    ProcessSample {
        pid: process.pid,
        ppid: process.ppid,
        start_sec: process.start_sec,
        start_usec: process.start_usec,
        resident_bytes: process.resident_bytes,
    }
}

fn nsstring_to_string(value: &NSString) -> String {
    value.to_string()
}

fn resolve_path(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}
