//! Saved logs are often shared, so their stamps stay in UTC whatever the player's time zone is.
use mud_client::Session;
use std::process::Command;

#[test]
fn saved_logs_keep_utc_stamps() {
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "log_in_the_players_zone", "--ignored", "--nocapture"])
        .env("TZ", "Asia/Kolkata")
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success() && text.contains("1 passed"), "{text}");
}

#[test]
#[ignore = "run by saved_logs_keep_utc_stamps with TZ set"]
fn log_in_the_players_zone() {
    let home = tempfile::tempdir().unwrap();
    let mut s = Session::new("log", home.path()).unwrap();
    s.connect("example.invalid", 4000);
    let path = {
        let mut windows = s.profile.windows.borrow_mut();
        // 21 December 2026, 20:00:03.004 UTC: 01:30 on the 22nd in India.
        windows.main.buffer.clock = || 1_797_883_203_004;
        windows.log.request(0, true, false, true, mud_core::Color::BLACK);
        windows.log.snapshot()["path"].as_str().unwrap().to_owned()
    };
    s.lua
        .load(r#"feedTriggers("a line\n") assert(getTimestamp(getLineCount() - 1):find("^01:30:"))"#)
        .exec()
        .unwrap();
    drop(s);
    let log = std::fs::read_to_string(path).unwrap();
    assert!(log.contains("20:00:03.004 a line"), "{log}");
}
