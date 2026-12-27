//! Installing or removing a package restarts Lua. The main console stays.
use mud_client::Session;

fn session(script: &str) -> Session {
    let s = Session::new("status", ".".as_ref()).unwrap();
    s.lua.load(script).exec().unwrap();
    s
}

fn online(script: &str) -> Session {
    let mut s = session(script);
    s.connect("example.invalid", 4000);
    s
}

fn restart(old: &mut Session, script: &str) -> Session {
    let mut fresh = session(script);
    fresh.resume_connection(old);
    fresh
}

fn text(s: &Session) -> Vec<String> {
    let windows = s.profile.windows.borrow();
    windows.main.buffer.lines.iter().map(|l| l.text_string()).collect()
}

#[test]
fn text_and_colours_stay_and_the_open_line_continues() {
    let mut old = online("");
    old.receive(b"First\r\n\x1b[31mRed line\r\nHalf ").unwrap();
    assert!(old.take_display().ends_with("Half "));
    let red = old.profile.windows.borrow().main.buffer.lines[1].format[0];
    let mut fresh = restart(&mut old, "");
    fresh.receive(b"a line\r\nNext\r\n").unwrap();
    // The terminal client already printed the first half.
    assert_eq!(fresh.take_display(), "a line\nNext\n");
    assert_eq!(text(&fresh)[..4], ["First", "Red line", "Half a line", "Next"]);
    let windows = fresh.profile.windows.borrow();
    let rows = &windows.main.buffer.lines;
    assert_eq!(rows[1].format[0].fg, red.fg);
    assert_ne!(rows[0].format[0].fg, red.fg);
    // Neither the open colour nor the rest of its line was lost.
    assert_eq!(rows[2].format[8].fg, red.fg);
}

#[test]
fn startup_text_of_the_new_scripts_comes_after() {
    let mut old = online("");
    old.receive(b"Before\r\n").unwrap();
    let mut fresh = restart(&mut old, r#"echo("Loaded\n")"#);
    fresh.receive(b"After\r\n").unwrap();
    assert_eq!(text(&fresh)[..3], ["Before", "Loaded", "After"]);
    fresh
        .lua
        .load(r#"moveCursor(0,1) assert(getCurrentLine()=="Loaded",getCurrentLine())"#)
        .exec()
        .unwrap();
}

#[test]
fn script_links_become_text_and_command_links_stay() {
    let mut old = session(
        r#"
        echoLink("call", function() end, "Old") echo(" ")
        echoLink("send", [[send("look")]], "Look") echo("\n")
    "#,
    );
    let fresh = restart(&mut old, r#"echoLink("new", [[send("new")]], "New")"#);
    assert_eq!(text(&fresh)[..2], ["call send", "new"]);
    let windows = fresh.profile.windows.borrow();
    let buffer = &windows.main.buffer;
    let link = |row: usize, col: usize| buffer.links.get(buffer.lines[row].format[col].link_index);
    assert!(link(0, 0).is_none());
    assert_eq!(link(0, 5).unwrap().commands, [r#"send("look")"#]);
    assert_eq!(link(0, 5).unwrap().hints, ["Look"]);
    assert_eq!(link(1, 0).unwrap().commands, [r#"send("new")"#]);
}

#[test]
fn the_line_limit_still_holds() {
    let mut old = online("");
    let lines: String = (0..900).map(|i| format!("old {i}\r\n")).collect();
    old.receive(lines.as_bytes()).unwrap();
    let mut fresh = restart(&mut old, r#"setConsoleBufferSize("main",200,50) echo("Loaded\n")"#);
    // The next line would trim too, so look before it comes.
    assert!(text(&fresh).len() <= 201, "{}", text(&fresh).len());
    fresh.receive(b"After\r\n").unwrap();
    let rows = text(&fresh);
    assert!(rows.len() <= 201, "{}", rows.len());
    let end = rows.iter().rposition(|l| l == "After").unwrap();
    assert_eq!(rows[end - 2..=end], ["old 899", "Loaded", "After"]);
}
