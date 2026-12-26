//! Open files: look only for unfinished download names.
//!
//! Paths stay inside this check. Callers learn only whether a download file is
//! open, never the path.

use std::ffi::CStr;
use std::fmt;
use std::mem::{self, MaybeUninit};

use hib_core::{FileInspect, is_unfinished_download_name};
use libc::{c_void, proc_pidfdinfo, vnode_info_path};
use libproc::bsd_info::BSDInfo;
use libproc::file_info::{ListFDs, ProcFDType};
use libproc::proc_pid::{listpidinfo, pidinfo};

const PROC_PIDFDVNODEPATHINFO: i32 = 2;

/// A file reading that could not be taken.
#[derive(Debug)]
pub struct FileError {
    message: String,
}

impl FileError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for FileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for FileError {}

#[repr(C)]
struct ProcFileInfo {
    fi_openflags: u32,
    fi_status: u32,
    fi_offset: i64,
    fi_type: i32,
    fi_guardflags: u32,
}

#[repr(C)]
struct VnodeFdInfoWithPath {
    pfi: ProcFileInfo,
    pvip: vnode_info_path,
}

/// Inspect open files of `pids` for unfinished download names.
pub fn inspect_downloads(pids: &[u32]) -> FileInspect {
    let mut failed = false;
    for &pid in pids {
        match inspect_one(pid) {
            Ok(Some(())) => return FileInspect::DownloadOpen { pid },
            Ok(None) => {}
            Err(_) => failed = true,
        }
    }
    if failed {
        FileInspect::Failed
    } else {
        FileInspect::Clear
    }
}

fn inspect_one(pid: u32) -> Result<Option<()>, FileError> {
    let pid_i32 = i32::try_from(pid).map_err(|_| FileError::new("bad pid"))?;
    let info = pidinfo::<BSDInfo>(pid_i32, 0).map_err(FileError::new)?;
    let max_len = usize::try_from(info.pbi_nfiles)
        .unwrap_or(16)
        .saturating_add(16)
        .max(16);
    let fds = listpidinfo::<ListFDs>(pid_i32, max_len).map_err(FileError::new)?;
    for fd in fds {
        if !matches!(ProcFDType::from(fd.proc_fdtype), ProcFDType::VNode) {
            continue;
        }
        if vnode_is_download(pid_i32, fd.proc_fd) {
            return Ok(Some(()));
        }
    }
    Ok(None)
}

fn vnode_is_download(pid: i32, fd: i32) -> bool {
    let mut info = MaybeUninit::<VnodeFdInfoWithPath>::zeroed();
    let size = mem::size_of::<VnodeFdInfoWithPath>() as i32;
    // SAFETY: `info` is a writable buffer of the vnode path flavor size.
    let ret = unsafe {
        proc_pidfdinfo(
            pid,
            fd,
            PROC_PIDFDVNODEPATHINFO,
            info.as_mut_ptr().cast::<c_void>(),
            size,
        )
    };
    if ret <= 0 {
        return false;
    }
    // SAFETY: the kernel filled the buffer on success.
    let info = unsafe { info.assume_init() };
    path_is_download(&info.pvip)
}

fn path_is_download(path: &vnode_info_path) -> bool {
    let mut bytes = [0u8; 1024];
    let mut offset = 0;
    for chunk in path.vip_path {
        for value in chunk {
            if offset >= bytes.len() {
                break;
            }
            bytes[offset] = value as u8;
            offset += 1;
        }
    }
    let cstr = CStr::from_bytes_until_nul(&bytes).unwrap_or(c"");
    let Ok(text) = cstr.to_str() else {
        return false;
    };
    is_unfinished_download_name(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, Stdio};

    const HELPER_ENV: &str = "HIBERNATOR_TEST_HELPER";

    #[test]
    fn files_helper_holds_download() {
        if std::env::var_os(HELPER_ENV).as_deref() != Some(std::ffi::OsStr::new("download")) {
            return;
        }
        run_download_helper();
    }

    #[test]
    fn files_detects_helper_holding_unfinished_download() {
        maybe_run_download_helper();
        let dir = std::env::temp_dir();
        let path = dir.join(format!("hib-{}-part.crdownload", std::process::id()));
        File::create(&path).expect("create download stand-in");
        let mut child = Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "files::tests::files_helper_holds_download",
                "--nocapture",
            ])
            .env(HELPER_ENV, "download")
            .env("HIBERNATOR_TEST_DOWNLOAD", &path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("start helper");
        let stdout = child.stdout.take().expect("helper stdout");
        let mut reader = BufReader::new(stdout);
        let line = read_helper_line(&mut reader);
        assert_eq!(line, "ready");
        let inspect = inspect_downloads(&[child.id()]);
        drop(child.stdin.take());
        let status = child.wait().expect("helper exit");
        let _ = std::fs::remove_file(&path);
        assert!(status.success(), "helper exited {status}");
        assert_eq!(inspect, FileInspect::DownloadOpen { pid: child.id() });
    }

    #[test]
    fn files_clear_when_no_download_is_open() {
        let inspect = inspect_downloads(&[std::process::id()]);
        assert_ne!(inspect, FileInspect::Failed);
        if let FileInspect::DownloadOpen { pid } = inspect {
            assert_eq!(pid, std::process::id());
        }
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

    fn maybe_run_download_helper() {
        if std::env::var_os(HELPER_ENV).as_deref() == Some(std::ffi::OsStr::new("download")) {
            run_download_helper();
        }
    }

    fn run_download_helper() {
        let path = std::env::var_os("HIBERNATOR_TEST_DOWNLOAD").expect("download path");
        let _file = File::open(&path).expect("open download stand-in");
        let mut stdout = std::io::stdout();
        writeln!(stdout, "ready").expect("ready");
        stdout.flush().expect("flush");
        let mut stdin = std::io::stdin();
        let mut buf = Vec::new();
        let _ = std::io::Read::read_to_end(&mut stdin, &mut buf);
        std::process::exit(0);
    }
}
