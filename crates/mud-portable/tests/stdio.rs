//! An assistant talks to `mist --terminal --mcp-bridge` over stdin and stdout. The client is a shell script.
#![cfg(unix)]

use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};
use tempfile::TempDir;

/// Another process writes the script. If this one did, a program started by another test
/// could inherit the open file, and Linux refuses to run a file that is open for writing.
fn write_program(path: &Path, text: &str) {
    let done = Command::new("sh")
        .args(["-c", r#"printf %s "$2" >"$1" && chmod 755 "$1""#, "sh"])
        .arg(path)
        .arg(text)
        .status()
        .unwrap();
    assert!(done.success());
}

fn start(script: &str) -> (TempDir, Child) {
    let root = tempfile::tempdir().unwrap();
    let release = root.path().join("versions/1");
    fs::create_dir_all(&release).unwrap();
    let copied = Command::new("cp")
        .args([Path::new(env!("CARGO_BIN_EXE_mist")), &root.path().join("mist")])
        .status()
        .unwrap();
    assert!(copied.success());
    for name in ["mist-client", "mist-desktop"] {
        write_program(&release.join(name), &format!("#!/bin/sh\n{script}\n"));
    }
    fs::write(
        root.path().join("active.json"),
        r#"{"current":1,"previous":null,"highest":1}"#,
    )
    .unwrap();
    let child = Command::new(root.path().join("mist"))
        .args(["--terminal", "--mcp-bridge", "--port", "4000"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    (root, child)
}

#[test]
fn the_launcher_passes_lines_arguments_and_the_exit_code() {
    let (_root, mut child) = start(r#"echo "$@"; read -r line; echo "got $line"; cat; exit 7"#);
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let mut line = || {
        let mut text = String::new();
        output.read_line(&mut text).unwrap();
        text
    };
    // Nothing of the launcher's own comes before the answers, and each arrives while input stays open.
    assert_eq!(line(), "--mcp-bridge --port 4000\n");
    writeln!(input, "{{\"é\":1}}").unwrap();
    assert_eq!(line(), "got {\"é\":1}\n");
    drop(input);
    assert_eq!(child.wait().unwrap().code(), Some(7));
    let mut errors = String::new();
    child.stderr.unwrap().read_to_string(&mut errors).unwrap();
    assert_eq!(errors, "");
}

#[test]
fn a_killed_launcher_leaves_no_bridge_behind() {
    let (_root, mut child) = start("echo ready; cat; echo ended");
    let input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    output.read_line(&mut line).unwrap();
    child.kill().unwrap();
    child.wait().unwrap();
    drop(input);
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut rest = String::new();
        // Ends only once the client closed its side too.
        output.read_to_string(&mut rest).unwrap();
        tx.send(rest)
    });
    assert_eq!(rx.recv_timeout(Duration::from_secs(20)).unwrap(), "ended\n");
}
