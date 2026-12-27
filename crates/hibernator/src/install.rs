//! Per-user login agent. Only launchd manages the daemon's lifetime.

use std::process::ExitCode;

pub fn run(install: bool) -> ExitCode {
    #[cfg(not(target_os = "macos"))]
    let result: Result<(), String> = Err("the login agent needs macOS".into());
    #[cfg(target_os = "macos")]
    let result = agent::apply(install);

    match result {
        Ok(()) => {
            if install {
                println!("Login agent installed.");
            } else {
                println!("Login agent removed. Settings kept.");
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(any(target_os = "macos", all(test, unix)))]
mod agent {
    use std::fs::{self, OpenOptions};
    use std::io::{ErrorKind, Write};
    use std::os::unix::fs::OpenOptionsExt;
    use std::path::Path;

    use hib_core::config::{Config, DEFAULT_CONFIG_TOML};

    const LABEL: &str = "local.hibernator.daemon";
    type Result<T> = std::result::Result<T, String>;

    #[cfg(target_os = "macos")]
    pub(super) fn apply(install: bool) -> Result<()> {
        use std::{env, path::PathBuf, process::Command};

        let home = env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .ok_or("missing or invalid HOME")?;
        let executable = if install {
            Some(env::current_exe().map_err(|_| "can't locate this executable")?)
        } else {
            None
        };
        let uid = Command::new("/usr/bin/id")
            .arg("-u")
            .output()
            .ok()
            .filter(|out| out.status.success())
            .and_then(|out| String::from_utf8(out.stdout).ok())
            .and_then(|s| s.trim().parse::<u32>().ok())
            .ok_or("can't determine the current user")?;
        reconcile(&home, executable.as_deref(), uid, |args| {
            let output = Command::new("/bin/launchctl")
                .args(args)
                .output()
                .map_err(|_| "can't run launchctl")?;
            output
                .status
                .code()
                .ok_or_else(|| "launchctl interrupted".into())
        })
    }

    fn xml(path: &Path) -> Result<String> {
        let text = path.to_str().ok_or("launch agent paths must be UTF-8")?;
        if text.contains(['\u{fffe}', '\u{ffff}']) || text.contains(char::is_control) {
            return Err("unsupported character in launch agent path".into());
        }
        Ok(text
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
            .replace('\'', "&apos;"))
    }

    fn plist(home: &Path, executable: &Path) -> Result<String> {
        let program = xml(executable)?;
        let home = xml(home)?;
        Ok(format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key><string>{LABEL}</string>
    <key>ProgramArguments</key>
    <array><string>{program}</string><string>daemon</string></array>
    <key>EnvironmentVariables</key>
    <dict><key>HOME</key><string>{home}</string></dict>
    <key>RunAtLoad</key><true/>
</dict>
</plist>
"#
        ))
    }

    fn create(path: &Path, text: &str) -> std::io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)?;
        if let Err(err) = file.write_all(text.as_bytes()) {
            let _ = fs::remove_file(path);
            return Err(err);
        }
        Ok(())
    }

    fn settings(home: &Path) -> Result<()> {
        let dir = home.join(".config/hibernator");
        fs::create_dir_all(&dir).map_err(|_| "can't create settings directory")?;
        let path = dir.join("config.toml");
        match create(&path, DEFAULT_CONFIG_TOML) {
            Err(err) if err.kind() != ErrorKind::AlreadyExists => {
                return Err("can't create settings".into());
            }
            _ => {}
        }
        let source = fs::read_to_string(path).map_err(|_| "can't read settings")?;
        Config::parse(&source).map_err(|_| "invalid settings, run check-config for details")?;
        Ok(())
    }

    // Recognize our exact template, allowing the executable to have moved.
    fn existing(path: &Path, home: &Path) -> Result<Option<String>> {
        match path.symlink_metadata() {
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
            Ok(meta) if meta.is_file() => {}
            _ => return Err("can't safely access login agent".into()),
        }
        let text = fs::read_to_string(path).map_err(|_| "can't read login agent")?;
        let template = plist(home, Path::new(""))?;
        let (before, after) = template.split_once("<array><string>").unwrap();
        let program = text
            .strip_prefix(before)
            .and_then(|s| s.strip_prefix("<array><string>"))
            .and_then(|s| s.strip_suffix(after));
        if !program.is_some_and(|s| s.starts_with('/') && !s.contains('<')) {
            return Err("refusing to change an unfamiliar login agent".into());
        }
        Ok(Some(text))
    }

    fn reconcile(
        home: &Path,
        executable: Option<&Path>,
        uid: u32,
        mut launchctl: impl FnMut(&[&str]) -> Result<i32>,
    ) -> Result<()> {
        let dir = home.join("Library/LaunchAgents");
        let path = dir.join(format!("{LABEL}.plist"));
        let file = path.to_str().ok_or("login agent path must be UTF-8")?;
        let desired = if let Some(executable) = executable {
            settings(home)?;
            Some(plist(home, executable)?)
        } else {
            None
        };
        let current = existing(&path, home)?;
        if desired.is_none() && current.is_none() {
            return Ok(());
        }

        let domain = format!("gui/{uid}");
        let target = format!("{domain}/{LABEL}");
        let loaded = match launchctl(&["print", &target])? {
            0 if current.is_none() => return Err("login agent label already in use".into()),
            0 => true,
            113 => false, // launchctl: Could not find service
            code => {
                return Err(format!(
                    "launchctl print failed ({code}), check the GUI session"
                ));
            }
        };
        let mut run = |args: &[&str]| match launchctl(args)? {
            0 => Ok(()),
            code => Err(format!("launchctl {} failed ({code})", args[0])),
        };
        if loaded && current == desired {
            // Without -k, kickstart leaves a running instance alone.
            return run(&["kickstart", &target]);
        }
        if loaded {
            run(&["bootout", &target])?;
        }
        let Some(text) = desired else {
            return fs::remove_file(path).map_err(|_| "can't remove login agent".into());
        };
        if current.is_none() {
            fs::create_dir_all(dir).map_err(|_| "can't create login agent directory")?;
            create(&path, &text).map_err(|_| "can't create login agent")?;
        } else if current.as_ref() != Some(&text) {
            let temp = path.with_extension(format!("{}.tmp", std::process::id()));
            create(&temp, &text).map_err(|_| "can't write login agent")?;
            if fs::rename(&temp, &path).is_err() {
                let _ = fs::remove_file(temp);
                return Err("can't replace login agent".into());
            }
        }
        run(&["bootstrap", &domain, file])
            .map_err(|error| format!("{error}. Login agent saved. Retry install or run uninstall."))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        const PROGRAM: &str = "/A & B/<test>/'\"/hibernator";

        fn with_home(name: &str, test: impl FnOnce(&Path, &Path, &Path)) {
            let home = std::env::temp_dir().join(format!("hib & {name}-{}", std::process::id()));
            fs::create_dir(&home).unwrap();
            let path = home.join(format!("Library/LaunchAgents/{LABEL}.plist"));
            let config = home.join(".config/hibernator/config.toml");
            test(&home, &path, &config);
            fs::remove_dir_all(home).unwrap();
        }

        fn simulate(home: &Path, executable: Option<&str>, calls: &[(&str, i32)]) -> Result<()> {
            let mut expected = calls.iter();
            let result = reconcile(home, executable.map(Path::new), 501, |args| {
                let (command, status) = expected.next().expect("unexpected launchctl");
                assert_eq!(args[0], *command);
                if *command == "bootstrap" {
                    let path = home.join(format!("Library/LaunchAgents/{LABEL}.plist"));
                    assert_eq!(args[1..], ["gui/501", path.to_str().unwrap()]);
                    assert!(path.is_file());
                } else {
                    assert_eq!(args[1..], ["gui/501/local.hibernator.daemon"]);
                }
                Ok(*status)
            });
            assert_eq!(expected.next(), None);
            result
        }

        #[test]
        fn install_restart_move_and_remove_preserve_settings() {
            with_home("lifecycle", |home, path, config| {
                simulate(home, Some(PROGRAM), &[("print", 113), ("bootstrap", 0)]).unwrap();
                assert_eq!(fs::read_to_string(config).unwrap(), DEFAULT_CONFIG_TOML);
                let text = fs::read_to_string(path).unwrap();
                assert!(text.contains("<string>/A &amp; B/&lt;test&gt;/&apos;&quot;/hibernator</string><string>daemon</string>"));
                assert!(text.contains("hib &amp; lifecycle"));
                fs::write(config, "# user edits").unwrap();
                simulate(home, Some(PROGRAM), &[("print", 0), ("kickstart", 0)]).unwrap();
                assert_eq!(text, fs::read_to_string(path).unwrap());
                simulate(
                    home,
                    Some("/new"),
                    &[("print", 0), ("bootout", 0), ("bootstrap", 0)],
                )
                .unwrap();
                assert!(
                    fs::read_to_string(path)
                        .unwrap()
                        .contains("<string>/new</string>")
                );
                let other = path.with_file_name("other.plist");
                fs::write(&other, "other").unwrap();
                simulate(home, None, &[("print", 0), ("bootout", 0)]).unwrap();
                simulate(home, None, &[]).unwrap();
                assert!(!path.exists());
                assert_eq!(fs::read_to_string(config).unwrap(), "# user edits");
                assert_eq!(fs::read_to_string(other).unwrap(), "other");
            });
        }

        #[test]
        fn launchctl_errors_are_retryable_and_bad_settings_prevent_install() {
            with_home("retry", |home, path, config| {
                assert!(simulate(home, Some(PROGRAM), &[("print", 1)]).is_err());
                assert!(!path.exists());
                assert!(
                    simulate(home, Some(PROGRAM), &[("print", 113), ("bootstrap", 5)]).is_err()
                );
                simulate(home, Some(PROGRAM), &[("print", 113), ("bootstrap", 0)]).unwrap();
                fs::write(config, "mode = [").unwrap();
                assert!(
                    simulate(home, Some(PROGRAM), &[])
                        .unwrap_err()
                        .contains("invalid settings")
                );
                assert!(simulate(home, None, &[("print", 0), ("bootout", 5)]).is_err());
                assert!(path.exists());
                simulate(home, None, &[("print", 113)]).unwrap();
                assert_eq!(fs::read_to_string(config).unwrap(), "mode = [");
                assert!(!path.exists());
            });
        }

        #[test]
        fn refuse_unrelated_services_files_and_symlinks() {
            with_home("collision", |home, path, config| {
                assert!(simulate(home, Some(PROGRAM), &[("print", 0)]).is_err());
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, "other").unwrap();
                assert!(simulate(home, Some(PROGRAM), &[]).is_err());
                assert!(simulate(home, None, &[]).is_err());
                assert_eq!(fs::read_to_string(path).unwrap(), "other");
                fs::remove_file(path).unwrap();
                std::os::unix::fs::symlink(config, path).unwrap();
                assert!(simulate(home, None, &[]).is_err());
                assert!(path.is_symlink());
            });
        }
    }
}
