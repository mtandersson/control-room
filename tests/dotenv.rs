//! The binary reads `.env` from its working directory. Invented values only.
use std::{
    io::{BufRead, BufReader},
    path::Path,
    process::{Command, Stdio},
};

fn command(dir: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_control-room"));
    command.current_dir(dir).stderr(Stdio::piped());
    // The private view reads its sources from the start. Nothing listens here.
    command.env("HTTPS_PROXY", "http://127.0.0.1:9");
    command.env_remove("NO_PROXY").env_remove("no_proxy");
    command.env_remove("https_proxy");
    for (name, _) in std::env::vars_os() {
        let name = name.to_string_lossy().into_owned();
        if name.starts_with("CONTROL_ROOM_") || name == "FINGRID" || name == "ENTSOE" {
            command.env_remove(name);
        }
    }
    command
}

/// Startup messages up to and including the listening line.
fn startup(mut command: Command) -> String {
    let mut child = command.spawn().unwrap();
    let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
    let mut seen = String::new();
    for line in &mut lines {
        let line = line.unwrap();
        seen.push_str(&line);
        seen.push('\n');
        if line.contains("http://") {
            break;
        }
    }
    child.kill().unwrap();
    child.wait().unwrap();
    seen
}

#[test]
fn env_file_is_read_and_the_environment_wins() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(".env"),
        "CONTROL_ROOM_ENABLE_PRIVATE_LIVE=1\nCONTROL_ROOM_BIND=127.0.0.1:0\n",
    )
    .unwrap();
    let output = startup(command(dir.path()));
    assert!(output.contains("Loaded settings from .env"), "{output}");
    assert!(output.contains("Private live view enabled"), "{output}");

    // An explicit non-loopback bind overrides the file, and is then refused.
    let mut overridden = command(dir.path());
    overridden.env("CONTROL_ROOM_BIND", "0.0.0.0:0");
    let output = overridden.output().unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("loopback"));
}

#[test]
fn malformed_env_file_stops_without_echoing_it() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(".env"), "FINGRID=\"invented-secret\n").unwrap();
    let output = command(dir.path()).output().unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(".env could not be read"), "{stderr}");
    assert!(!stderr.contains("invented-secret"));
}
