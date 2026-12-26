//! Controlling terminals, traced processes and known debuggers.
//!
//! Program names are command names such as `zsh`, never user file paths.

use std::fmt;
use std::path::Path;

use hib_core::ProcessDevReading;
use libproc::bsd_info::BSDInfo;
use libproc::proc_pid::{pidinfo, pidpath};

use crate::sockets::read_process_sockets;

const PROC_FLAG_TRACED: u32 = 2;
const PROC_FLAG_CONTROLT: u32 = 0x80;
const NODEV: u32 = u32::MAX;

/// A developer-work reading that could not be taken.
#[derive(Debug)]
pub struct DevError {
    message: String,
}

impl DevError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for DevError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for DevError {}

/// Read terminal, trace and listen state for processes below an app.
pub fn read_dev_processes(
    processes: &[(u32, u32, &Path, bool)],
) -> Result<Vec<ProcessDevReading>, DevError> {
    let mut readings = Vec::with_capacity(processes.len());
    for &(pid, ppid, program, outside) in processes {
        readings.push(read_one(pid, ppid, program, outside)?);
    }
    Ok(readings)
}

/// Read one process. Fails when BSD info cannot be read.
pub fn read_one(
    pid: u32,
    ppid: u32,
    program: &Path,
    outside: bool,
) -> Result<ProcessDevReading, DevError> {
    let pid_i32 = i32::try_from(pid).map_err(|_| DevError::new("bad pid"))?;
    let info = pidinfo::<BSDInfo>(pid_i32, 0).map_err(DevError::new)?;
    let program_name = program_name(program, pid_i32);
    let listen_port = read_process_sockets(pid)
        .ok()
        .and_then(|sample| sample.listen_port);
    Ok(ProcessDevReading {
        pid,
        ppid,
        program_name,
        has_controlling_terminal: has_controlling_terminal(&info),
        traced: info.pbi_flags & PROC_FLAG_TRACED != 0,
        outside,
        listen_port,
    })
}

fn has_controlling_terminal(info: &BSDInfo) -> bool {
    info.pbi_flags & PROC_FLAG_CONTROLT != 0 || (info.e_tdev != 0 && info.e_tdev != NODEV)
}

fn program_name(program: &Path, pid: i32) -> String {
    program
        .file_name()
        .and_then(|name| name.to_str())
        .map(ToOwned::to_owned)
        .or_else(|| {
            pidpath(pid).ok().and_then(|path| {
                Path::new(&path)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .map(ToOwned::to_owned)
            })
        })
        .unwrap_or_else(|| "process".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, Stdio};

    const HELPER_ENV: &str = "HIBERNATOR_TEST_HELPER";

    #[test]
    fn devwork_helper_holds_pty() {
        if std::env::var_os(HELPER_ENV).as_deref() != Some(std::ffi::OsStr::new("pty")) {
            return;
        }
        run_pty_helper();
    }

    #[test]
    fn devwork_detects_helper_with_pseudo_terminal() {
        let mut child = Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "devwork::tests::devwork_helper_holds_pty",
                "--nocapture",
            ])
            .env(HELPER_ENV, "pty")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("start helper");
        let stdout = child.stdout.take().expect("helper stdout");
        let mut reader = BufReader::new(stdout);
        let line = read_helper_line(&mut reader);
        assert_eq!(line, "ready");
        let reading = read_one(child.id(), std::process::id(), Path::new("helper"), true)
            .expect("dev reading");
        drop(child.stdin.take());
        let status = child.wait().expect("helper exit");
        assert!(status.success(), "helper exited {status}");
        assert!(
            reading.has_controlling_terminal,
            "helper should have a controlling terminal"
        );
    }

    #[test]
    fn devwork_this_process_is_readable() {
        let reading = read_one(std::process::id(), 1, Path::new("hibernator-test"), false)
            .expect("this process");
        assert_eq!(reading.pid, std::process::id());
        assert!(!reading.program_name.is_empty());
    }

    fn read_helper_line(reader: &mut BufReader<std::process::ChildStdout>) -> String {
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).expect("helper output");
            let trimmed = line.trim();
            if !trimmed.is_empty() && trimmed != "running 1 test" && !trimmed.starts_with("test ") {
                return trimmed.to_string();
            }
        }
    }

    fn run_pty_helper() {
        // SAFETY: ignore SIGHUP so closing the pty master does not kill the helper.
        unsafe {
            libc::signal(libc::SIGHUP, libc::SIG_IGN);
        }
        let mut master = 0;
        let mut slave = 0;
        // SAFETY: openpty writes the master and slave descriptors on success.
        let opened = unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        assert_eq!(opened, 0, "openpty");
        attach_controlling_terminal(slave);
        let mut stdout = std::io::stdout();
        writeln!(stdout, "ready").expect("ready");
        stdout.flush().expect("flush");
        let mut stdin = std::io::stdin();
        let mut buf = Vec::new();
        let _ = std::io::Read::read_to_end(&mut stdin, &mut buf);
        // SAFETY: master was opened by openpty in this helper.
        unsafe {
            libc::close(master);
        }
        std::process::exit(0);
    }

    fn attach_controlling_terminal(slave: i32) {
        // Darwin TIOCSCTTY: set the controlling terminal without replacing stdin.
        const TIOCSCTTY: libc::c_ulong = 0x2000_7461;
        // SAFETY: setsid and ioctl run in the helper so it can acquire the pty.
        unsafe {
            assert!(libc::setsid() >= 0, "setsid");
            assert_eq!(libc::ioctl(slave, TIOCSCTTY, 0), 0, "TIOCSCTTY");
        }
    }
}
