//! The main thread owns the engine, AppKit run loop and nonblocking clients.

use std::process::ExitCode;

#[cfg(any(target_os = "macos", all(test, unix)))]
mod ipc;
#[cfg(any(target_os = "macos", all(test, unix)))]
mod monitor;

#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) enum Request {
    Status { json: bool },
    Why(String),
    Pause(Option<std::num::NonZeroU32>),
    Resume,
    Stop,
}

type Reply = Result<String, String>;

pub(crate) fn run(request: Option<Request>) -> ExitCode {
    match execute(request) {
        Ok(text) => {
            print!("{text}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{}", error.trim_end());
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn execute(request: Option<Request>) -> Reply {
    match request {
        Some(_) => Err(hib_core::not_running_text()),
        None => Err("the daemon needs macOS".into()),
    }
}

#[cfg(target_os = "macos")]
fn execute(request: Option<Request>) -> Reply {
    use crate::sample::{self, Sampler};
    use hib_core::FRONT_POLL_INTERVAL;
    use hib_macos::frontmost::{WorkspaceEvent, WorkspaceWatch};
    use std::{
        path::PathBuf,
        time::{Duration, Instant},
    };

    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or("missing or invalid HOME")?;
    let uid = hib_macos::effective_uid();
    let dir = ipc::directory(&home, uid);
    if let Some(request) = request {
        return ipc::query(&dir, uid, request);
    }

    let config = sample::load_config()?;
    let mut server = ipc::Server::bind(&dir, uid)?;
    let watch = WorkspaceWatch::start().map_err(|_| "can't watch workspace changes")?;
    let mut monitor = monitor::Monitor::new(config, crate::logs::record);
    let mut sampler = Sampler::new();
    let start = Instant::now();
    let mut next_front = Duration::ZERO;
    loop {
        let stopped = hib_macos::with_autorelease_pool(|| {
            for event in watch.pending() {
                let now = start.elapsed();
                match event {
                    WorkspaceEvent::Front(app) => {
                        monitor.front(now, app.as_ref().map(|a| a.id.as_str()));
                    }
                    WorkspaceEvent::Sleep => monitor.sleep(now),
                    WorkspaceEvent::Wake => {
                        monitor.wake();
                        sampler = Sampler::new();
                    }
                }
            }
            let now = start.elapsed();
            if monitor.due(now) {
                if monitor.reload(now, sample::load_config()) {
                    sampler = Sampler::new();
                }
                monitor.sample(now, sampler.read(&monitor.config));
                next_front = now + FRONT_POLL_INTERVAL;
            } else if now >= next_front && !monitor.sleeping {
                let app = hib_macos::read_front_app();
                monitor.front(now, app.as_ref().map(|a| a.id.as_str()));
                next_front = now + FRONT_POLL_INTERVAL;
            }
            let stopped = server.poll(|request| monitor.handle(start.elapsed(), request))?;
            if !stopped {
                hib_macos::pump_run_loop(Duration::from_millis(100));
            }
            Ok::<_, String>(stopped)
        })?;
        if stopped {
            return Ok(String::new());
        }
    }
}
