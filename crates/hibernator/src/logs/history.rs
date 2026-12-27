use std::collections::VecDeque;
use std::fmt::Write as _;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use hib_core::{ClearReason, Event, Level, RuleId, RuleResult};
use serde::{Deserialize, Serialize};

const CAPACITY: usize = 256;
const MAX_BYTES: u64 = 128 * 1024;
const FILE: &str = "history.json";

// Configured names can contain arbitrary text. Restrict them both on write
// and on read so a path, URL or terminal escape never becomes a label.
fn label(name: &str) -> &str {
    if !name.trim().is_empty()
        && name.len() <= 96
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || " -_+()".contains(c))
    {
        name
    } else {
        "[redacted]"
    }
}

#[derive(Serialize, Deserialize)]
struct Entry {
    unix_seconds: u64,
    decision: Decision,
}

// Never serialize Event directly. RuleResult carries free-form strings.
#[derive(Serialize, Deserialize)]
enum Decision {
    Pressure(Level, Level),
    Marked(String, Level, u64),
    Cleared(String, ClearReason),
    Blocked(String, RuleId, Outcome),
}

#[derive(Debug, Serialize, Deserialize)]
enum Outcome {
    Active,
    Unknown,
    Clear,
}

impl From<&Event> for Decision {
    fn from(event: &Event) -> Self {
        match event {
            Event::LevelChanged { from, to } => Self::Pressure(*from, *to),
            Event::Marked { app, level, idle } => {
                Self::Marked(label(app).into(), *level, idle.as_secs())
            }
            Event::Cleared { app, reason } => Self::Cleared(label(app).into(), *reason),
            Event::Blocked { app, rule, result } => {
                let outcome = match result {
                    RuleResult::Active(_) => Outcome::Active,
                    RuleResult::Unknown(_) => Outcome::Unknown,
                    RuleResult::Clear => Outcome::Clear,
                };
                Self::Blocked(label(app).into(), *rule, outcome)
            }
        }
    }
}

pub(super) struct History {
    dir: PathBuf,
    uid: u32,
}

impl History {
    pub(super) fn new(home: &Path, uid: u32) -> Self {
        Self {
            dir: home.join(".hibernator"),
            uid,
        }
    }

    fn check_file(&self, path: &Path) -> io::Result<()> {
        let meta = path.symlink_metadata()?;
        if !meta.is_file()
            || meta.uid() != self.uid
            || meta.mode() & 0o777 != 0o600
            || meta.nlink() != 1
        {
            return Err(ErrorKind::PermissionDenied.into());
        }
        Ok(())
    }

    fn read(&self) -> io::Result<VecDeque<Entry>> {
        let dir = self.dir.symlink_metadata()?;
        if !dir.is_dir() || dir.uid() != self.uid || dir.mode() & 0o777 != 0o700 {
            return Err(ErrorKind::PermissionDenied.into());
        }
        let path = self.dir.join(FILE);
        self.check_file(&path)?;
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(ErrorKind::InvalidData.into());
        }
        let entries: VecDeque<Entry> = serde_json::from_slice(&bytes)?;
        if entries.len() > CAPACITY
            || entries.iter().any(|entry| match &entry.decision {
                Decision::Pressure(..) => false,
                Decision::Marked(app, ..)
                | Decision::Cleared(app, ..)
                | Decision::Blocked(app, ..) => label(app) != app,
            })
        {
            return Err(ErrorKind::InvalidData.into());
        }
        Ok(entries)
    }

    fn entries(&self) -> io::Result<VecDeque<Entry>> {
        match self.read() {
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(VecDeque::new()),
            other => other,
        }
    }

    pub(super) fn append(&self, unix_seconds: u64, events: &[Event]) -> io::Result<()> {
        if let Err(err) = DirBuilder::new().mode(0o700).create(&self.dir)
            && err.kind() != ErrorKind::AlreadyExists
        {
            return Err(err);
        }
        let mut entries = self.entries()?;
        let recent = &events[events.len().saturating_sub(CAPACITY)..];
        let discard = (entries.len() + recent.len()).saturating_sub(CAPACITY);
        entries.drain(..discard);
        entries.extend(recent.iter().map(|event| Entry {
            unix_seconds,
            decision: event.into(),
        }));
        let bytes = serde_json::to_vec(&entries)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(ErrorKind::InvalidData.into());
        }

        // Readers see a complete snapshot even during rotation. The daemon
        // holds the instance lock, so there's only one writer.
        let temp = self.dir.join("history.tmp");
        // Recover an interrupted write without following links.
        match self.check_file(&temp) {
            Ok(()) => fs::remove_file(&temp)?,
            Err(err) if err.kind() == ErrorKind::NotFound => (),
            Err(err) => return Err(err),
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)?;
        let result = file
            .write_all(&bytes)
            .and_then(|()| fs::rename(&temp, self.dir.join(FILE)));
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }

    pub(super) fn report(&self) -> io::Result<String> {
        let entries = self.entries()?;
        if entries.is_empty() {
            return Ok("No recorded decisions yet.\n".into());
        }
        let mut text = String::from("Time (Unix seconds)  Decision\n");
        for entry in entries {
            let description = match entry.decision {
                Decision::Pressure(from, to) => format!("Pressure changed from {from:?} to {to:?}"),
                Decision::Marked(app, level, idle) => {
                    format!("{} marked WouldAct ({level:?}, idle {idle}s)", label(&app))
                }
                Decision::Cleared(app, reason) => format!("{} cleared ({reason:?})", label(&app)),
                Decision::Blocked(app, rule, outcome) => {
                    format!("{} blocked by {rule} ({outcome:?})", label(&app))
                }
            };
            writeln!(text, "{:<21}{description}", entry.unix_seconds).unwrap();
        }
        Ok(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::time::Duration;

    fn test_history(name: &str) -> (PathBuf, History) {
        let home = std::env::temp_dir().join(format!("hib-log-{}-{name}", std::process::id()));
        fs::create_dir(&home).unwrap();
        let log = History::new(&home, home.metadata().unwrap().uid());
        (home, log)
    }

    fn clear(reason: ClearReason) -> Event {
        Event::Cleared {
            app: "VS Code".into(),
            reason,
        }
    }

    #[test]
    fn reports_decisions_and_control_clears_without_raw_reasons() {
        let (home, log) = test_history("report");
        assert_eq!(log.report().unwrap(), "No recorded decisions yet.\n");
        assert!(!log.dir.exists());
        log.append(
            1234567890,
            &[
                Event::LevelChanged {
                    from: Level::Calm,
                    to: Level::High,
                },
                Event::Marked {
                    app: "VS Code".into(),
                    level: Level::High,
                    idle: Duration::from_secs(180),
                },
                clear(ClearReason::Pause),
                clear(ClearReason::Stop),
                Event::Blocked {
                    app: "VS Code".into(),
                    rule: RuleId::K2,
                    result: RuleResult::Active("private title /file".into()),
                },
                Event::Blocked {
                    app: "VS Code".into(),
                    rule: RuleId::K8,
                    result: RuleResult::Unknown("clipboard https://private".into()),
                },
                Event::Cleared {
                    app: "/private/name\n".into(),
                    reason: ClearReason::Rule,
                },
            ],
        )
        .unwrap();
        let report = log.report().unwrap();
        assert!(report.contains("1234567890           Pressure changed from Calm to High"));
        assert!(report.contains("VS Code marked WouldAct (High, idle 180s)"));
        assert!(report.contains("VS Code cleared (Pause)"));
        assert!(report.contains("VS Code cleared (Stop)"));
        assert!(report.contains("VS Code blocked by K2 (Active)"));
        assert!(report.contains("VS Code blocked by K8 (Unknown)"));
        assert!(report.contains("[redacted] cleared (Rule)"));
        let path = log.dir.join(FILE);
        assert_eq!(log.dir.metadata().unwrap().mode() & 0o777, 0o700);
        assert_eq!(path.metadata().unwrap().mode() & 0o777, 0o600);
        let stored = fs::read_to_string(path).unwrap();
        for secret in ["private", "title", "file", "clipboard", "https"] {
            assert!(!stored.contains(secret) && !report.contains(secret));
        }
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn retains_latest_events_across_batches_and_interrupted_writes() {
        let (home, log) = test_history("rotation");
        log.append(1, &vec![clear(ClearReason::Pause); CAPACITY + 1])
            .unwrap();
        assert_eq!(log.entries().unwrap().len(), CAPACITY);
        OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(log.dir.join("history.tmp"))
            .unwrap();
        log.append(2, &[clear(ClearReason::Stop)]).unwrap();
        let report = log.report().unwrap();
        assert_eq!(report.matches("(Pause)").count(), CAPACITY - 1);
        assert!(report.ends_with("cleared (Stop)\n"));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn rejects_links_public_permissions_and_corrupt_history() {
        let (home, log) = test_history("unsafe");
        let path = log.dir.join(FILE);
        let target = home.join("other");
        fs::write(&target, "secret").unwrap();
        DirBuilder::new().mode(0o700).create(&log.dir).unwrap();
        symlink(&target, &path).unwrap();
        assert!(log.report().is_err());
        assert!(log.append(1, &[clear(ClearReason::Stop)]).is_err());
        assert_eq!(fs::read_to_string(target).unwrap(), "secret");
        fs::remove_file(&path).unwrap();
        log.append(1, &[clear(ClearReason::Stop)]).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(log.report().is_err());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        fs::write(&path, "secret").unwrap();
        assert!(log.report().is_err());
        fs::remove_dir_all(home).unwrap();
    }
}
