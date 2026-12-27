//! Run separately with cargo test -p mud-portable --test monitor -- --ignored
//! This test detaches its test process from the caller's console.
#![cfg(windows)]

use std::{
    fs::{self, OpenOptions},
    io::Write,
    os::windows::{io::AsRawHandle, process::CommandExt},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::System::Console::{AttachConsole, FreeConsole, ReadConsoleOutputCharacterW, COORD};

#[test]
#[ignore = "opens a visible Windows console"]
fn separate_console_reports_nested_writes_and_filters_session_urls() {
    let root = tempfile::tempdir().unwrap();
    let nested = root.path().join("nested");
    fs::create_dir(&nested).unwrap();
    const CREATE_NEW_CONSOLE: u32 = 0x10;
    let mut monitor = Command::new(env!("CARGO_BIN_EXE_mist"))
        .arg("--debug-monitor")
        .arg(root.path())
        .creation_flags(CREATE_NEW_CONSOLE)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    // SAFETY: only this isolated test process changes its console attachment.
    unsafe { FreeConsole() };
    let deadline = Instant::now() + Duration::from_secs(15);
    // SAFETY: the process ID belongs to the helper we just spawned.
    while unsafe { AttachConsole(monitor.id()) } == 0 {
        assert!(Instant::now() < deadline, "could not attach to monitor");
        thread::sleep(Duration::from_millis(100));
    }
    let console = OpenOptions::new().read(true).open("CONOUT$").unwrap();
    let mut input = monitor.stdin.take().unwrap();
    writeln!(input, "Console: http://127.0.0.1:92/#sensitive\nLua debug: sample line").unwrap();
    let mut last_write = None;
    loop {
        let mut buf = [0u16; 8192];
        let mut count = 0;
        // SAFETY: console remains open and buf has room for the requested characters.
        let ok = unsafe {
            ReadConsoleOutputCharacterW(
                console.as_raw_handle(),
                buf.as_mut_ptr(),
                buf.len() as u32,
                COORD { X: 0, Y: 0 },
                &mut count,
            )
        };
        assert_ne!(ok, 0);
        let screen = String::from_utf16_lossy(&buf[..count as usize]);
        assert!(!screen.contains("sensitive"));
        if screen.contains("sample line") && screen.contains("preferences.json") {
            break;
        }
        assert!(Instant::now() < deadline, "monitor timed out: {}", screen.trim());
        // The watcher starts asynchronously, so retry until it sees a save.
        if screen.contains("Watching") && last_write.is_none_or(|t: Instant| t.elapsed() >= Duration::from_millis(500))
        {
            fs::write(nested.join("preferences.json"), "{}").unwrap();
            last_write = Some(Instant::now());
        }
        thread::sleep(Duration::from_millis(100));
    }
    drop(input);
    while monitor.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline + Duration::from_secs(3) {
            let _ = monitor.kill();
            panic!("monitor stayed open after launcher disconnected");
        }
        thread::sleep(Duration::from_millis(100));
    }
    assert!(monitor.wait().unwrap().success());
}
