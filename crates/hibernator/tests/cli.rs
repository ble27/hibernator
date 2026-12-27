use std::process::Command;

fn hibernator() -> Command {
    Command::new(env!("CARGO_BIN_EXE_hibernator"))
}

#[test]
fn version_exits_zero() {
    let status = hibernator()
        .arg("--version")
        .status()
        .expect("failed to run hibernator --version");
    assert!(status.success(), "hibernator --version exited {status}");
}

#[test]
fn unknown_command_exits_two() {
    let status = hibernator()
        .arg("not-a-command")
        .status()
        .expect("failed to run hibernator with an unknown command");
    assert_eq!(status.code(), Some(2));
}

#[cfg(not(target_os = "macos"))]
#[test]
fn probe_memory_needs_macos() {
    let output = hibernator()
        .args(["probe", "memory"])
        .output()
        .expect("failed to run hibernator probe memory");
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("needs macOS"), "stderr was {stderr:?}");
}

#[cfg(not(target_os = "macos"))]
#[test]
fn probe_apps_needs_macos() {
    let output = hibernator()
        .args(["probe", "apps"])
        .output()
        .expect("failed to run hibernator probe apps");
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("needs macOS"), "stderr was {stderr:?}");
}

#[cfg(not(target_os = "macos"))]
#[test]
fn probe_front_needs_macos() {
    let output = hibernator()
        .args(["probe", "front"])
        .output()
        .expect("failed to run hibernator probe front");
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("needs macOS"), "stderr was {stderr:?}");
}

#[cfg(not(target_os = "macos"))]
#[test]
fn probe_windows_needs_macos() {
    let output = hibernator()
        .args(["probe", "windows"])
        .output()
        .expect("failed to run hibernator probe windows");
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("needs macOS"), "stderr was {stderr:?}");
}

#[cfg(not(target_os = "macos"))]
#[test]
fn probe_audio_needs_macos() {
    let output = hibernator()
        .args(["probe", "audio"])
        .output()
        .expect("failed to run hibernator probe audio");
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("needs macOS"), "stderr was {stderr:?}");
}

#[cfg(not(target_os = "macos"))]
#[test]
fn probe_camera_needs_macos() {
    let output = hibernator()
        .args(["probe", "camera"])
        .output()
        .expect("failed to run hibernator probe camera");
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("needs macOS"), "stderr was {stderr:?}");
}

#[cfg(not(target_os = "macos"))]
#[test]
fn probe_power_needs_macos() {
    let output = hibernator()
        .args(["probe", "power"])
        .output()
        .expect("failed to run hibernator probe power");
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("needs macOS"), "stderr was {stderr:?}");
}

#[cfg(not(target_os = "macos"))]
#[test]
fn probe_rules_needs_macos() {
    let output = hibernator()
        .args(["probe", "rules", "chrome"])
        .output()
        .expect("failed to run hibernator probe rules");
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("needs macOS"), "stderr was {stderr:?}");
}

#[test]
fn rules_requires_an_app_before_probing() {
    for args in [vec!["probe", "rules"], vec!["probe", "rules", ""]] {
        let output = hibernator().args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&output.stderr).contains("needs an app name"));
    }
}

#[cfg(target_os = "macos")]
#[test]
fn rules_rejects_invalid_settings_before_reading_apps() {
    let home = std::env::temp_dir().join(format!("hibernator-config-{}", std::process::id()));
    std::fs::create_dir(&home).unwrap();
    let dir = home.join(".config/hibernator");
    std::fs::create_dir_all(&dir).unwrap();
    let config = dir.join("config.toml");
    std::fs::write(&config, "mode = [").unwrap();
    let output = hibernator()
        .env("HOME", &home)
        .args(["probe", "rules", "example"])
        .output()
        .unwrap();
    std::fs::remove_file(config).unwrap();
    std::fs::remove_dir(dir).unwrap();
    std::fs::remove_dir(home.join(".config")).unwrap();
    std::fs::remove_dir(home).unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("invalid settings"));
}

#[cfg(not(target_os = "macos"))]
#[test]
fn login_agent_needs_macos() {
    for command in ["install", "uninstall"] {
        let output = hibernator().arg(command).output().unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&output.stderr).contains("needs macOS"));
    }
}

#[cfg(not(target_os = "macos"))]
#[test]
fn observe_needs_macos() {
    let output = hibernator().arg("observe").output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("needs macOS"));
}

#[test]
fn offline_commands_use_the_core_message() {
    for args in [
        &["status"][..],
        &["status", "--json"],
        &["why", "demo"],
        &["pause"],
        &["pause", "1"],
        &["resume"],
        &["stop"],
    ] {
        let output = hibernator()
            .args(args)
            .env("HOME", format!("/tmp/hib-offline-{}", std::process::id()))
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        assert_eq!(output.stderr, hib_core::not_running_text().as_bytes());
    }
}

#[cfg(not(target_os = "macos"))]
#[test]
fn daemon_needs_macos() {
    let output = hibernator().arg("daemon").output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("needs macOS"));
}

#[test]
fn pause_requires_positive_whole_minutes_when_given() {
    for value in ["0", "-1", "1.5", "later", "4294967296"] {
        let output = hibernator().args(["pause", value]).output().unwrap();
        assert_eq!(output.status.code(), Some(2));
    }
}
