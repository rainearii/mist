use std::{fs, process::Command};

#[test]
fn debug_console_is_opt_in_and_separate_from_game_text_and_host_control() {
    let dir = tempfile::tempdir().unwrap();
    let replay = dir.path().join("replay.dat");
    fs::write(&replay, b"\0\0\0\0\0\0\0\x05A7Q1\n").unwrap();
    let script = dir.path().join("diagnostics.lua");
    fs::write(
        &script,
        r#"
        debugc("ready Ω\nnext\27[31m")
        printDebug("settings loaded", true)
        debugc("Console: http://127.0.0.1:6000/#sensitive")
        debugc("forged\nMudWindow: malicious")
        debugc("MudFocus: malicious")
        debugc("MudReady: malicious")
        debugc("secret control-key")
        printError("existing error")
    "#,
    )
    .unwrap();
    for enabled in [false, true] {
        let out = Command::new(env!("CARGO_BIN_EXE_mist-client"))
            .env("MUD_DEBUG_CONSOLE_ACTIVE", if enabled { "1" } else { "0" })
            .env("MUD_DESKTOP_RESIZE_KEY", "control-key")
            .arg("--replay")
            .arg(&replay)
            .arg("--home")
            .arg(dir.path())
            .arg("--script")
            .arg(&script)
            .output()
            .unwrap();
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert!(out.status.success(), "{stderr}");
        assert_eq!(out.stdout, b"A7Q1\n");
        assert_eq!(
            stderr.contains(r"Lua debug: ready Ω\nnext\u{1b}[31m"),
            enabled,
            "{stderr}"
        );
        assert_eq!(stderr.contains("settings loaded"), enabled, "{stderr}");
        assert!(stderr.contains("Lua: existing error"), "{stderr}");
        for private in ["A7Q1", "sensitive", "malicious", "control-key", "\x1b"] {
            assert!(!stderr.contains(private), "{stderr}");
        }
    }
}
