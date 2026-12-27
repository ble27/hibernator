use std::process::Command;

#[cfg(target_os = "macos")]
#[test]
fn logs_reads_private_history_without_a_running_daemon() {
    use std::fs::{self, DirBuilder, OpenOptions};
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};

    let home = std::env::temp_dir().join(format!("hib-logs-cli-{}", std::process::id()));
    fs::create_dir(&home).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_hibernator"));
    command.arg("logs").env("HOME", &home);
    let output = command.output().unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"No recorded decisions yet.\n");

    let dir = home.join(".hibernator");
    DirBuilder::new().mode(0o700).create(&dir).unwrap();
    let path = dir.join("history.json");
    OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&path)
        .unwrap()
        .write_all(br#"[{"unix_seconds":42,"decision":{"Cleared":["Editor","Stop"]}}]"#)
        .unwrap();
    let output = command.output().unwrap();
    assert!(output.status.success());
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .contains("Editor cleared (Stop)")
    );

    fs::write(path, "sensitive").unwrap();
    let output = command.output().unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert_eq!(output.stderr, b"Can't safely read decision history.\n");
    fs::remove_dir_all(home).unwrap();
}

#[cfg(not(target_os = "macos"))]
#[test]
fn logs_needs_macos() {
    let output = Command::new(env!("CARGO_BIN_EXE_hibernator"))
        .arg("logs")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("needs macOS")
    );
}
