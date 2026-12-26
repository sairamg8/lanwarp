use std::process::Command;

#[test]
fn cli_binary_prints_help_and_version() {
    let bin = env!("CARGO_BIN_EXE_warpdrop");
    let out = Command::new(bin).arg("--help").output().unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("share"));
    assert!(stdout.contains("receive"));
    assert!(stdout.contains("send"));
    assert!(stdout.contains("pull"));
    assert!(stdout.contains("peers"));
}
