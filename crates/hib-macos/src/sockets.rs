//! Socket send queues and listening ports.
//!
//! Upload means unsent data queued on a socket. Listening means a TCP socket
//! in the listen state, or a bound UDP socket with a local port.

use std::fmt;

use hib_core::SocketInspect;
use libproc::bsd_info::BSDInfo;
use libproc::file_info::{ListFDs, ProcFDType, pidfdinfo};
use libproc::net_info::{SocketFDInfo, SocketInfoKind, TcpSIState};
use libproc::proc_pid::{listpidinfo, pidinfo};

/// One process's socket summary. Ports are numbers, never addresses.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProcessSockets {
    pub pid: u32,
    pub send_queued: bool,
    pub listen_port: Option<u16>,
}

/// A socket reading that could not be taken.
#[derive(Debug)]
pub struct SocketError {
    message: String,
}

impl SocketError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for SocketError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SocketError {}

/// Inspect sockets of `pids`. Upload is queued send data on any of them.
pub fn inspect_sockets(pids: &[u32]) -> SocketInspect {
    let mut saw_readable = false;
    let mut failed = false;
    for &pid in pids {
        match read_process_sockets(pid) {
            Ok(sample) => {
                saw_readable = true;
                if sample.send_queued {
                    return SocketInspect::Queued { pid };
                }
            }
            Err(_) => failed = true,
        }
    }
    if failed {
        SocketInspect::Failed
    } else if saw_readable || pids.is_empty() {
        SocketInspect::Idle
    } else {
        SocketInspect::Failed
    }
}

/// Read send-queue and listen state for one process.
pub fn read_process_sockets(pid: u32) -> Result<ProcessSockets, SocketError> {
    let pid_i32 = i32::try_from(pid).map_err(|_| SocketError::new("bad pid"))?;
    let info = pidinfo::<BSDInfo>(pid_i32, 0).map_err(SocketError::new)?;
    let max_len = usize::try_from(info.pbi_nfiles)
        .unwrap_or(16)
        .saturating_add(16)
        .max(16);
    let fds = listpidinfo::<ListFDs>(pid_i32, max_len).map_err(SocketError::new)?;
    let mut send_queued = false;
    let mut listen_port = None;
    for fd in fds {
        if !matches!(ProcFDType::from(fd.proc_fdtype), ProcFDType::Socket) {
            continue;
        }
        let Ok(socket) = pidfdinfo::<SocketFDInfo>(pid_i32, fd.proc_fd) else {
            continue;
        };
        if socket.psi.soi_snd.sbi_cc > 0 {
            send_queued = true;
        }
        if listen_port.is_none() {
            listen_port = listen_port_of(&socket);
        }
    }
    Ok(ProcessSockets {
        pid,
        send_queued,
        listen_port,
    })
}

fn listen_port_of(socket: &SocketFDInfo) -> Option<u16> {
    match SocketInfoKind::from(socket.psi.soi_kind) {
        SocketInfoKind::Tcp => {
            // SAFETY: soi_kind is Tcp, so pri_tcp is the active union member.
            let tcp = unsafe { socket.psi.soi_proto.pri_tcp };
            if matches!(TcpSIState::from(tcp.tcpsi_state), TcpSIState::Listen) {
                Some(network_port(tcp.tcpsi_ini.insi_lport))
            } else {
                None
            }
        }
        SocketInfoKind::In => {
            // SAFETY: soi_kind is In, so pri_in is the active union member.
            let info = unsafe { socket.psi.soi_proto.pri_in };
            let port = network_port(info.insi_lport);
            (port != 0).then_some(port)
        }
        _ => None,
    }
}

fn network_port(raw: i32) -> u16 {
    u16::from_be(raw as u16)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, Stdio};

    const HELPER_ENV: &str = "HIBERNATOR_TEST_HELPER";

    #[test]
    fn sockets_helper_listens() {
        if std::env::var_os(HELPER_ENV).as_deref() != Some(std::ffi::OsStr::new("listen")) {
            return;
        }
        run_listen_helper();
    }

    #[test]
    fn sockets_helper_fills_send_queue() {
        if std::env::var_os(HELPER_ENV).as_deref() != Some(std::ffi::OsStr::new("queue")) {
            return;
        }
        run_queue_helper();
    }

    #[test]
    fn sockets_this_process_sees_queued_send_data() {
        let listener = listen_loopback();
        let port = local_port(listener);
        let client = connect_loopback(port);
        let accepted = accept_one(listener);
        set_nonblock(client);
        let mut queued = false;
        for _ in 0..1000 {
            fill_send_queue(client);
            if read_process_sockets(std::process::id())
                .expect("sockets")
                .send_queued
            {
                queued = true;
                break;
            }
        }
        close_fd(client);
        close_fd(accepted);
        close_fd(listener);
        assert!(queued, "send queue should be visible");
    }

    #[test]
    fn sockets_detects_helper_listening_on_a_port() {
        let mut child = spawn_helper("sockets::tests::sockets_helper_listens", "listen", None);
        let stdout = child.stdout.take().expect("helper stdout");
        let mut reader = BufReader::new(stdout);
        let line = read_helper_line(&mut reader);
        let port: u16 = line.parse().expect("port");
        assert!(port > 0);
        let sample = read_process_sockets(child.id()).expect("sockets");
        drop(child.stdin.take());
        let status = child.wait().expect("helper exit");
        assert!(status.success(), "helper exited {status}");
        assert_eq!(sample.listen_port, Some(port));
    }

    #[test]
    fn sockets_detects_helper_with_queued_send_data() {
        let listener = listen_loopback();
        let port = local_port(listener);
        let mut child = spawn_helper(
            "sockets::tests::sockets_helper_fills_send_queue",
            "queue",
            Some(port),
        );
        let stdout = child.stdout.take().expect("helper stdout");
        let mut reader = BufReader::new(stdout);
        let line = read_helper_line(&mut reader);
        assert_eq!(line, "connected");
        let accepted = accept_one(listener);
        {
            let stdin = child.stdin.as_mut().expect("helper stdin");
            writeln!(stdin, "fill").expect("tell helper to fill");
            stdin.flush().expect("flush fill");
        }
        let line = read_helper_line(&mut reader);
        assert_eq!(line, "ready");
        let mut inspect = SocketInspect::Idle;
        for _ in 0..200 {
            inspect = inspect_sockets(&[child.id()]);
            if matches!(inspect, SocketInspect::Queued { .. }) {
                break;
            }
        }
        drop(child.stdin.take());
        let status = child.wait().expect("helper exit");
        close_fd(accepted);
        close_fd(listener);
        assert!(status.success(), "helper exited {status}");
        assert_eq!(inspect, SocketInspect::Queued { pid: child.id() });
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

    fn spawn_helper(test_name: &str, kind: &str, port: Option<u16>) -> std::process::Child {
        let mut command = Command::new(std::env::current_exe().expect("test binary"));
        command
            .args(["--exact", test_name, "--nocapture"])
            .env(HELPER_ENV, kind)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(port) = port {
            command.env("HIBERNATOR_TEST_PORT", port.to_string());
        }
        command.spawn().expect("start helper")
    }

    fn run_listen_helper() {
        let fd = listen_loopback();
        let port = local_port(fd);
        let mut stdout = std::io::stdout();
        writeln!(stdout, "{port}").expect("port");
        stdout.flush().expect("flush");
        wait_stdin();
        close_fd(fd);
        std::process::exit(0);
    }

    fn run_queue_helper() {
        let port: u16 = std::env::var("HIBERNATOR_TEST_PORT")
            .expect("port")
            .parse()
            .expect("port number");
        let fd = connect_loopback(port);
        let mut stdout = std::io::stdout();
        writeln!(stdout, "connected").expect("connected");
        stdout.flush().expect("flush");
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).expect("fill command");
        // Keep a blocking writer running so unsent bytes stay queued while the
        // parent inspects. Loopback can drain a non-blocking fill before the read.
        std::thread::spawn(move || {
            let buf = [1u8; 1024];
            loop {
                // SAFETY: write fills this helper's connected socket until the process exits.
                let n = unsafe { libc::write(fd, buf.as_ptr().cast(), buf.len()) };
                if n < 0 {
                    break;
                }
            }
        });
        writeln!(stdout, "ready").expect("ready");
        stdout.flush().expect("flush");
        wait_stdin();
        std::process::exit(0);
    }

    fn wait_stdin() {
        let mut stdin = std::io::stdin();
        let mut buf = Vec::new();
        let _ = std::io::Read::read_to_end(&mut stdin, &mut buf);
    }

    fn listen_loopback() -> i32 {
        // SAFETY: socket, bind and listen use a local IPv4 loopback address.
        let fd = unsafe {
            let fd = libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0);
            assert!(fd >= 0, "socket");
            let mut addr: libc::sockaddr_in = std::mem::zeroed();
            addr.sin_family = libc::AF_INET as libc::sa_family_t;
            addr.sin_port = 0;
            addr.sin_addr = libc::in_addr {
                s_addr: 0x7f00_0001u32.to_be(),
            };
            let addr_len = std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t;
            assert_eq!(
                libc::bind(fd, (&raw const addr).cast(), addr_len),
                0,
                "bind"
            );
            let buf: i32 = 1024;
            libc::setsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_RCVBUF,
                (&raw const buf).cast(),
                std::mem::size_of::<i32>() as libc::socklen_t,
            );
            assert_eq!(libc::listen(fd, 1), 0, "listen");
            fd
        };
        set_cloexec(fd);
        fd
    }

    fn connect_loopback(port: u16) -> i32 {
        // SAFETY: connect uses a local IPv4 loopback address.
        let fd = unsafe {
            let fd = libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0);
            assert!(fd >= 0, "socket");
            let mut addr: libc::sockaddr_in = std::mem::zeroed();
            addr.sin_family = libc::AF_INET as libc::sa_family_t;
            addr.sin_port = port.to_be();
            addr.sin_addr = libc::in_addr {
                s_addr: 0x7f00_0001u32.to_be(),
            };
            let addr_len = std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t;
            assert_eq!(
                libc::connect(fd, (&raw const addr).cast(), addr_len),
                0,
                "connect"
            );
            let buf: i32 = 1024;
            libc::setsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_SNDBUF,
                (&raw const buf).cast(),
                std::mem::size_of::<i32>() as libc::socklen_t,
            );
            fd
        };
        set_cloexec(fd);
        fd
    }

    fn local_port(fd: i32) -> u16 {
        // SAFETY: getsockname writes a sockaddr_in for this listening socket.
        unsafe {
            let mut addr: libc::sockaddr_in = std::mem::zeroed();
            let mut len = std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t;
            assert_eq!(
                libc::getsockname(fd, (&raw mut addr).cast(), &mut len),
                0,
                "getsockname"
            );
            u16::from_be(addr.sin_port)
        }
    }

    fn set_nonblock(fd: i32) {
        // SAFETY: fcntl F_SETFL only changes this helper's socket flags.
        unsafe {
            let flags = libc::fcntl(fd, libc::F_GETFL);
            assert!(flags >= 0, "F_GETFL");
            assert_eq!(libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK), 0);
        }
    }

    fn fill_send_queue(fd: i32) {
        let buf = [0u8; 4096];
        for _ in 0..10_000 {
            // SAFETY: write sends bytes on this helper's connected socket.
            let n = unsafe { libc::write(fd, buf.as_ptr().cast(), buf.len()) };
            if n <= 0 {
                break;
            }
        }
    }

    fn accept_one(listener: i32) -> i32 {
        // SAFETY: accept takes one connection on this test's listening socket.
        let fd = unsafe {
            let fd = libc::accept(listener, std::ptr::null_mut(), std::ptr::null_mut());
            assert!(fd >= 0, "accept");
            fd
        };
        set_cloexec(fd);
        fd
    }

    fn set_cloexec(fd: i32) {
        // SAFETY: fcntl FD_CLOEXEC keeps this socket out of helper processes.
        unsafe {
            let flags = libc::fcntl(fd, libc::F_GETFD);
            assert!(flags >= 0, "F_GETFD");
            assert_eq!(libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC), 0);
        }
    }

    fn close_fd(fd: i32) {
        // SAFETY: fd was opened by this test or helper.
        unsafe {
            libc::close(fd);
        }
    }
}
