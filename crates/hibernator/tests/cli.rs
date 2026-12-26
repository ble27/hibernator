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
