//! Automatic updates run beside the desktop program. The programs of the test releases are shell scripts.
#![cfg(unix)]

use ed25519_dalek::{Signer, SigningKey};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    net::TcpListener,
    path::Path,
    process::{Child, Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;

const KEY: [u8; 32] = [7; 32];

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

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

fn program(path: &Path, script: &str) {
    write_program(path, &format!("#!/bin/sh\n{script}\n"));
}

/// A pack at release 1 whose desktop program runs `desktop`.
fn pack(feed: &str, desktop: &str) -> TempDir {
    let root = tempfile::tempdir().unwrap();
    let release = root.path().join("versions/1");
    fs::create_dir_all(&release).unwrap();
    let copied = Command::new("cp")
        .args([Path::new(env!("CARGO_BIN_EXE_mist")), &root.path().join("mist")])
        .status()
        .unwrap();
    assert!(copied.success());
    program(&release.join("mist-client"), "");
    program(&release.join("mist-desktop"), desktop);
    fs::write(
        root.path().join("active.json"),
        r#"{"current":1,"previous":null,"highest":1}"#,
    )
    .unwrap();
    let key = hex(SigningKey::from_bytes(&KEY).verifying_key().as_bytes());
    let config = json!({"automatic": true, "public_key": key, "feed": feed});
    fs::write(root.path().join("updates.json"), config.to_string()).unwrap();
    root
}

/// A local feed that offers release 2.
fn feed() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let script = b"#!/bin/sh\necho two\n";
    fs::create_dir(dir.path().join("2")).unwrap();
    for name in ["mist-client", "mist-desktop"] {
        fs::write(dir.path().join("2").join(name), script).unwrap();
    }
    let spec = json!({"bytes": script.len(), "sha256": hex(&Sha256::digest(script))});
    let platform = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
    let manifest =
        json!({"sequence": 2, "platform": platform, "client": spec, "desktop": spec, "loader": null}).to_string();
    let signature = SigningKey::from_bytes(&KEY).sign(manifest.as_bytes());
    fs::write(dir.path().join("latest.json"), manifest).unwrap();
    fs::write(dir.path().join("latest.sig"), signature.to_bytes()).unwrap();
    dir
}

fn start(root: &Path, args: &[&str]) -> Child {
    Command::new(root.join("mist"))
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

fn run(root: &Path, args: &[&str]) -> Output {
    start(root, args).wait_with_output().unwrap()
}

fn state(root: &Path) -> Value {
    serde_json::from_slice(&fs::read(root.join("active.json")).unwrap()).unwrap()
}

/// The server accepts connections and never answers.
#[test]
fn a_silent_server_holds_up_neither_the_start_nor_the_maintenance_switches() {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let feed = format!("https://{}/feed/", server.local_addr().unwrap());
    let pack = pack(&feed, "touch ../started; while ! [ -e ../close ]; do sleep .05; done");
    let root = pack.path();
    let begin = Instant::now();
    let mut mist = start(root, &[]);
    while !root.join("started").exists() {
        assert!(
            begin.elapsed() < Duration::from_secs(4),
            "the game waits for the server"
        );
        thread::sleep(Duration::from_millis(20));
    }
    // The check still runs. Only a selection of a release may keep others out.
    assert!(run(root, &["--disable-auto-update"]).status.success());
    // Without the update the next window opens and closes at once.
    fs::write(root.join("close"), "").unwrap();
    let second = Instant::now();
    assert!(run(root, &[]).status.success());
    assert!(second.elapsed() < Duration::from_secs(3), "{:?}", second.elapsed());
    assert!(mist.wait().unwrap().success());
    assert!(begin.elapsed() < Duration::from_secs(9), "{:?}", begin.elapsed());
    assert_eq!(state(root)["current"], 1);
}

#[test]
fn an_update_is_installed_beside_the_running_release_and_opens_next_time() {
    let feed = feed();
    let pack = pack(feed.path().to_str().unwrap(), "echo one");
    let root = pack.path();
    // Left behind by a starter that ended during a download.
    fs::create_dir(root.join("versions/.staging-old")).unwrap();
    fs::write(root.join("versions/.staging-old/mist-client"), "part").unwrap();
    assert_eq!(run(root, &[]).stdout, b"one\n");
    assert_eq!(state(root), json!({"current": 2, "previous": 1, "highest": 2}));
    let mut names: Vec<_> = fs::read_dir(root.join("versions"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    names.sort();
    assert_eq!(names, ["1", "2"]);
    assert_eq!(run(root, &[]).stdout, b"two\n");
}

/// A release that cannot open the game must not keep the player from the one that repairs it.
#[test]
fn a_release_that_does_not_start_still_gets_its_successor() {
    let feed = feed();
    let pack = pack(feed.path().to_str().unwrap(), "exit 3");
    let root = pack.path();
    fs::remove_file(root.join("versions/1/mist-desktop")).unwrap();
    assert!(!run(root, &[]).status.success());
    assert_eq!(run(root, &[]).stdout, b"two\n");
}
