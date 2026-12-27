//! `getTimestamp` and `getTime` answer in the player's time zone; saved logs stay in UTC.
//! The time zone comes from the process environment, so the check runs in a child process.
use mlua::Lua;
use mud_lua::console::{self, Windows};
use std::{cell::RefCell, process::Command, rc::Rc};

const ZONE: &str = "Asia/Kolkata"; // UTC+5:30 all year

#[test]
fn stamps_use_the_players_time_zone() {
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "in_the_players_zone", "--ignored", "--nocapture"])
        .env("TZ", ZONE)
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
#[ignore = "run by stamps_use_the_players_time_zone with TZ set"]
fn in_the_players_zone() {
    assert_eq!(std::env::var("TZ").as_deref(), Ok(ZONE));
    let lua = Lua::new();
    let windows = Rc::new(RefCell::new(Windows::new()));
    // 21 December 2026, 20:00:03.004 UTC: already the 22nd in India.
    windows.borrow_mut().main.buffer.clock = || 1_797_883_203_004;
    console::register(&lua, &windows).unwrap();
    lua.load(
        r#"
      echo("timed")
      assert(getTimestamp(0) == "01:30:03.004 ", getTimestamp(0))
      -- getTime reads the real clock. Retry when the minute turns between the two reads.
      local want, got, whole
      for _ = 1, 3 do
        want = os.date("!%Y.%m.%d %H:%M", os.time() + 19800)
        whole = getTime()
        got = getTime(true, "yyyy.MM.dd HH:mm")
        if want == got then break end
      end
      assert(want == got, want .. " / " .. got)
      assert(string.format("%04d.%02d.%02d %02d:%02d", whole.year, whole.month, whole.day, whole.hour, whole.min) == want)
    "#,
    )
    .exec()
    .unwrap();
}
