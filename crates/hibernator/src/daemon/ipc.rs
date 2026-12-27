//! Use $HOME/.hibernator/daemon.sock or /tmp/hibernator-<uid>/daemon.sock
//! for long paths. Both require a user-owned 0700 directory.
//! One JSON request per connection, framed by closing the write half.
//! Limit connections, bytes and lifetime. Never block the sampler on a client.

use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::io::{self, ErrorKind, Read, Write};
use std::net::Shutdown;
use std::os::unix::{
    fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    net::{UnixListener, UnixStream},
};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::{Reply, Request};

const SOCKET: &str = "daemon.sock";
const MAX_CLIENTS: usize = 16;
const MAX_REQUEST: usize = 4096;
const MAX_REPLY: usize = 1024 * 1024;
const LIFETIME: Duration = Duration::from_secs(5);
const UNAVAILABLE: &str = "can't contact the monitor";
const UNSAFE: &str = "can't safely access the monitor socket";
const RUNNING: &str = "hibernator is already running";

pub(super) fn directory(home: &Path, uid: u32) -> PathBuf {
    let dir = home.join(".hibernator");
    // Darwin sockaddr_un.sun_path holds 104 bytes including the terminator.
    if dir.join(SOCKET).as_os_str().len() < 104 {
        dir
    } else {
        PathBuf::from(format!("/tmp/hibernator-{uid}"))
    }
}

fn private(dir: &Path, uid: u32) -> Result<(), String> {
    match dir.symlink_metadata() {
        Ok(meta) if meta.is_dir() && meta.uid() == uid && meta.mode() & 0o777 == 0o700 => Ok(()),
        Err(err) if err.kind() == ErrorKind::NotFound => Err(hib_core::not_running_text()),
        _ => Err(UNSAFE.into()),
    }
}

pub(super) fn query(dir: &Path, uid: u32, request: Request) -> Reply {
    private(dir, uid)?;
    let path = dir.join(SOCKET);
    match path.symlink_metadata() {
        Ok(meta) if meta.file_type().is_socket() && meta.uid() == uid => {}
        Err(err) if err.kind() == ErrorKind::NotFound => return Err(hib_core::not_running_text()),
        _ => return Err(UNSAFE.into()),
    }
    let mut socket = UnixStream::connect(path).map_err(|err| match err.kind() {
        ErrorKind::NotFound | ErrorKind::ConnectionRefused => hib_core::not_running_text(),
        _ => UNAVAILABLE.into(),
    })?;
    let bytes = serde_json::to_vec(&request).map_err(|_| "invalid request")?;
    if bytes.len() > MAX_REQUEST {
        return Err("request too long".into());
    }
    let mut reply = Vec::new();
    socket
        .set_read_timeout(Some(LIFETIME))
        .and_then(|_| socket.set_write_timeout(Some(LIFETIME)))
        .and_then(|_| socket.write_all(&bytes))
        .and_then(|_| socket.shutdown(Shutdown::Write))
        .and_then(|_| socket.take(MAX_REPLY as u64 + 1).read_to_end(&mut reply))
        .map_err(|_| UNAVAILABLE)?;
    serde_json::from_slice(&reply).map_err(|_| UNAVAILABLE)?
}

pub(super) struct Server {
    listener: UnixListener,
    clients: Vec<Client>,
    path: PathBuf,
    inode: u64,
    // Keep the same lock file across restarts. Removing it would let two
    // processes lock different inodes while recovering a stale socket.
    _lock: File,
}

impl Drop for Server {
    fn drop(&mut self) {
        if self
            .path
            .symlink_metadata()
            .is_ok_and(|meta| meta.ino() == self.inode && meta.file_type().is_socket())
        {
            let _ = fs::remove_file(&self.path);
        }
    }
}

impl Server {
    pub(super) fn bind(dir: &Path, uid: u32) -> Result<Self, String> {
        if let Err(err) = DirBuilder::new().mode(0o700).create(dir)
            && err.kind() != ErrorKind::AlreadyExists
        {
            return Err(UNSAFE.into());
        }
        private(dir, uid)?;
        let lock_path = dir.join("daemon.lock");
        if let Ok(meta) = lock_path.symlink_metadata()
            && (!meta.is_file() || meta.uid() != uid)
        {
            return Err(UNSAFE.into());
        }
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(lock_path)
            .map_err(|_| UNSAFE)?;
        lock.try_lock().map_err(|err| match err {
            fs::TryLockError::WouldBlock => RUNNING,
            fs::TryLockError::Error(_) => UNSAFE,
        })?;
        let path = dir.join(SOCKET);
        if let Ok(meta) = path.symlink_metadata() {
            if !meta.file_type().is_socket() || meta.uid() != uid {
                return Err(UNSAFE.into());
            }
            match UnixStream::connect(&path) {
                Err(err) if err.kind() == ErrorKind::ConnectionRefused => {
                    fs::remove_file(&path).map_err(|_| UNSAFE)?;
                }
                Ok(_) => return Err(RUNNING.into()),
                Err(_) => return Err(UNSAFE.into()),
            }
        }
        let listener = UnixListener::bind(&path).map_err(|_| UNSAFE)?;
        let inode = path.symlink_metadata().map_err(|_| UNSAFE)?.ino();
        let server = Self {
            listener,
            clients: vec![],
            path,
            inode,
            _lock: lock,
        };
        fs::set_permissions(&server.path, Permissions::from_mode(0o600)).map_err(|_| UNSAFE)?;
        server
            .listener
            .set_nonblocking(true)
            .map_err(|_| UNAVAILABLE)?;
        Ok(server)
    }

    pub(super) fn poll(
        &mut self,
        mut handle: impl FnMut(Request) -> Reply,
    ) -> Result<bool, String> {
        while self.clients.len() < MAX_CLIENTS {
            match self.listener.accept() {
                Ok((stream, _)) => {
                    stream.set_nonblocking(true).map_err(|_| UNAVAILABLE)?;
                    self.clients.push(Client {
                        stream,
                        deadline: Instant::now() + LIFETIME,
                        buffer: Vec::new(),
                        sent: None,
                    });
                }
                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                Err(err) if err.kind() == ErrorKind::ConnectionAborted => break,
                Err(_) => return Err(UNAVAILABLE.into()),
            }
        }

        let mut stopped = false;
        self.clients.retain_mut(|client| {
            if stopped || Instant::now() >= client.deadline {
                return false;
            }
            match client.poll(&mut |request| {
                stopped = matches!(request, Request::Stop);
                handle(request)
            }) {
                // Defer EOF for stop until Drop has unlinked the socket.
                Ok(keep) => keep || stopped,
                Err(err) => err.kind() == ErrorKind::WouldBlock,
            }
        });
        Ok(stopped)
    }
}

struct Client {
    stream: UnixStream,
    deadline: Instant,
    buffer: Vec<u8>,
    sent: Option<usize>,
}

impl Client {
    fn poll(&mut self, handle: &mut impl FnMut(Request) -> Reply) -> io::Result<bool> {
        if self.sent.is_none() {
            // WouldBlock leaves any partial input in the buffer until next tick.
            let remaining = MAX_REQUEST + 1 - self.buffer.len();
            (&self.stream)
                .take(remaining as u64)
                .read_to_end(&mut self.buffer)?;
            let reply = if self.buffer.len() > MAX_REQUEST {
                Err("request too long".into())
            } else {
                serde_json::from_slice(&self.buffer)
                    .map_err(|_| "invalid request".to_string())
                    .and_then(handle)
            };
            self.buffer = serde_json::to_vec(&reply)?;
            if self.buffer.len() > MAX_REPLY {
                self.buffer = serde_json::to_vec(&Reply::Err("report too large".into()))?;
            }
            self.sent = Some(0);
        }
        let sent = self.sent.as_mut().expect("reply prepared");
        let count = self.stream.write(&self.buffer[*sent..])?;
        *sent += count;
        Ok(count != 0 && *sent < self.buffer.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::monitor::Monitor;
    use std::{
        os::unix::fs::symlink,
        sync::atomic::{AtomicUsize, Ordering},
        thread,
    };

    struct Home(PathBuf);

    impl Home {
        fn new() -> Self {
            static COUNT: AtomicUsize = AtomicUsize::new(0);
            let path = PathBuf::from(format!(
                "/tmp/hib-test-{}-{}",
                std::process::id(),
                COUNT.fetch_add(1, Ordering::Relaxed)
            ));
            DirBuilder::new().mode(0o700).create(&path).unwrap();
            Self(path)
        }

        fn endpoint(&self) -> (PathBuf, u32) {
            let uid = self.0.metadata().unwrap().uid();
            (directory(&self.0, uid), uid)
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn round_trips_with_partial_client_and_clean_shutdown() {
        let home = Home::new();
        let (dir, uid) = home.endpoint();
        let status = || query(&dir, uid, Request::Status { json: false });
        assert_eq!(status().unwrap_err(), hib_core::not_running_text());
        let mut server = Server::bind(&dir, uid).unwrap();
        let mut partial = UnixStream::connect(dir.join(SOCKET)).unwrap();
        partial.write_all(b"{").unwrap();
        let worker = thread::spawn(move || {
            let config =
                hib_core::Config::parse("[[app]]\nid='com.example.App'\nname='demo'").unwrap();
            let mut monitor = Monitor::new(config, |_| {});
            let start = Instant::now();
            while !server
                .poll(|req| monitor.handle(start.elapsed(), req))
                .unwrap()
            {
                assert!(start.elapsed() < LIFETIME);
                thread::sleep(Duration::from_millis(1));
            }
        });
        assert!(status().unwrap().contains("Dry run"));
        let json = query(&dir, uid, Request::Status { json: true }).unwrap();
        let doc: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(doc["version"], hib_core::STATUS_JSON_VERSION);
        assert!(
            query(&dir, uid, Request::Why("demo".into()))
                .unwrap()
                .contains("demo")
        );
        assert_eq!(
            query(&dir, uid, Request::Why("other".into())).unwrap_err(),
            "other is not listed.\n"
        );
        query(&dir, uid, Request::Pause(None)).unwrap();
        assert!(status().unwrap().contains("Paused until resume."));
        query(&dir, uid, Request::Resume).unwrap();
        assert!(!status().unwrap().contains("Paused"));
        query(&dir, uid, Request::Stop).unwrap();
        worker.join().unwrap();
        assert!(!dir.join(SOCKET).exists());
        assert_eq!(status().unwrap_err(), hib_core::not_running_text());
    }

    #[test]
    fn rejects_malformed_and_oversized_requests_and_expires_idle_clients() {
        let home = Home::new();
        let (dir, uid) = home.endpoint();
        let mut server = Server::bind(&dir, uid).unwrap();
        for data in [b"not a request".to_vec(), vec![b' '; MAX_REQUEST + 1]] {
            let mut client = UnixStream::connect(dir.join(SOCKET)).unwrap();
            client.write_all(&data).unwrap();
            client.shutdown(Shutdown::Write).unwrap();
            assert!(!server.poll(|_| panic!("unexpected dispatch")).unwrap());
            assert!(
                serde_json::from_reader::<_, Reply>(client)
                    .unwrap()
                    .is_err()
            );
        }
        let _idle = UnixStream::connect(dir.join(SOCKET)).unwrap();
        server.poll(|_| unreachable!()).unwrap();
        server.clients[0].deadline = Instant::now();
        server.poll(|_| unreachable!()).unwrap();
        assert!(server.clients.is_empty());
    }

    #[test]
    fn private_single_instance_and_safe_recovery() {
        let home = Home::new();
        let (dir, uid) = home.endpoint();
        let path = dir.join(SOCKET);
        let first = Server::bind(&dir, uid).unwrap();
        assert_eq!(path.metadata().unwrap().mode() & 0o777, 0o600);
        assert_eq!(Server::bind(&dir, uid).err().unwrap(), RUNNING);
        drop(first);
        let live = UnixListener::bind(&path).unwrap();
        assert_eq!(Server::bind(&dir, uid).err().unwrap(), RUNNING);
        drop(live);
        drop(Server::bind(&dir, uid).unwrap());
        fs::write(&path, b"keep").unwrap();
        assert!(Server::bind(&dir, uid).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"keep");
        fs::remove_file(&path).unwrap();
        symlink(dir.join("daemon.lock"), &path).unwrap();
        assert!(Server::bind(&dir, uid).is_err());
        assert!(path.is_symlink());
        assert!(private(&dir, uid.wrapping_add(1)).is_err());
        fs::set_permissions(&dir, Permissions::from_mode(0o755)).unwrap();
        assert!(Server::bind(&dir, uid).is_err());
        assert_eq!(
            directory(Path::new(&"a".repeat(120)), uid),
            PathBuf::from(format!("/tmp/hibernator-{uid}"))
        );
    }
}
