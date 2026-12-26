//! Read running processes: parent, start time, program path and resident memory.
//!
//! Resident memory comes from `ri_resident_size` in `proc_pid_rusage`, not
//! `ri_phys_footprint`, which includes compressed memory. A process that
//! vanishes while it is read is skipped. Start time is kept because a PID can
//! be reused.

use std::fmt;
use std::path::PathBuf;

use hib_core::ProcessRecord;
use libproc::bsd_info::BSDInfo;
use libproc::pid_rusage::{RUsageInfoV2, pidrusage};
use libproc::proc_pid::{pidinfo, pidpath};
use libproc::processes::{self, ProcFilter};

/// A process reading that could not be taken.
#[derive(Debug)]
pub struct ProcessError {
    message: String,
}

impl ProcessError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for ProcessError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ProcessError {}

/// List every process that can be read. Vanished processes are skipped.
pub fn list_processes() -> Result<Vec<ProcessRecord>, ProcessError> {
    let pids = processes::pids_by_type(ProcFilter::All)
        .map_err(|err| ProcessError::new(format!("can't list processes: {err}")))?;
    let mut processes = Vec::with_capacity(pids.len());
    for pid in pids {
        if pid == 0 {
            continue;
        }
        if let Some(process) = read_process(pid) {
            processes.push(process);
        }
    }
    Ok(processes)
}

/// Read one process. Returns `None` when it has vanished or cannot be read.
pub fn read_process(pid: u32) -> Option<ProcessRecord> {
    let pid_i32 = i32::try_from(pid).ok()?;
    let info = pidinfo::<BSDInfo>(pid_i32, 0).ok()?;
    let program = pidpath(pid_i32).ok()?;
    if program.is_empty() {
        return None;
    }
    let usage = pidrusage::<RUsageInfoV2>(pid_i32).ok()?;
    Some(ProcessRecord {
        pid: info.pbi_pid,
        ppid: info.pbi_ppid,
        start_sec: info.pbi_start_tvsec,
        start_usec: info.pbi_start_tvusec,
        program: PathBuf::from(program),
        // Resident size, not phys_footprint, which includes compressed memory.
        resident_bytes: usage.ri_resident_size,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    #[test]
    fn process_list_includes_this_process() {
        let pid = std::process::id();
        let listed = list_processes().expect("process list");
        let this = listed
            .iter()
            .find(|process| process.pid == pid)
            .expect("this process");
        assert!(this.start_sec > 0, "start time {}", this.start_sec);
        assert!(
            this.resident_bytes > 0,
            "resident bytes {}",
            this.resident_bytes
        );
        let again = read_process(pid).expect("read this process");
        assert_eq!(again.start_sec, this.start_sec);
        assert_eq!(again.start_usec, this.start_usec);
    }

    #[test]
    fn process_child_started_by_the_test_is_found_under_the_test_process() {
        let mut child = Command::new("/bin/cat")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("start helper");
        let child_pid = child.id();
        let parent_pid = std::process::id();

        let listed = list_processes().expect("process list");
        let found = listed.iter().find(|process| process.pid == child_pid);
        let found = found.expect("child process");
        assert_eq!(found.ppid, parent_pid);
        assert!(found.start_sec > 0);

        drop(child.stdin.take());
        let status = child.wait().expect("helper exit");
        assert!(status.success(), "helper exited {status}");
    }
}
