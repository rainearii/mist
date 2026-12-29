use mud_client::Session;
use mud_core::Attr;

fn session() -> Session {
    let mut s = Session::new("test", ".".as_ref()).unwrap();
    s.connect("example.invalid", 4000);
    s
}

#[test]
fn announcements_filter_overlaps_unicode_and_nested_triggers() {
    let mut s = session();
    s.lua
        .load(
            r#"
        tempTrigger("🐟",function()
            feedTriggers("nested\n")
            moveCursorEnd()
            silenceText("🐟")
            silenceText("aba")
        end)
        tempExactMatchTrigger("nested",function()
            silenceLine()
            announce("check","importantmostrecent")
        end)
    "#,
        )
        .exec()
        .unwrap();
    s.receive("🐟one ababatwo\n".as_bytes()).unwrap();
    assert!(s.profile.automation.borrow().errors.is_empty());
    let w = s.profile.windows.borrow();
    let row = &w.main.buffer.lines[0];
    assert_eq!(row.text_string(), "🐟one ababatwo");
    assert!(row.format[..2].iter().all(|c| c.flags.contains(Attr::SILENCED)));
    assert!(row.format[6..11].iter().all(|c| c.flags.contains(Attr::SILENCED)));
    assert_eq!(w.announcements[0], (1, true, "check".to_owned()));
    assert_eq!(w.announcements[1], (2, false, "one two".to_owned()));
    assert_eq!(w.announcements.len(), 2);
}

#[test]
fn announcements_omit_spoilers_and_hidden_links_after_local_overlays() {
    let mut s = session();
    s.profile.windows.borrow_mut().main.buffer.clock = || 100;
    s.lua
        .load(
            r#"
            tempTrigger("secret", function()
                seen = line
                assert(selectSection(7, 6))
                assert(setLink("clicked = true", "local action"))
            end)
        "#,
        )
        .exec()
        .unwrap();
    s.receive(
        b"before \x1b]8;;send:u?config={\"spoiler\":true}\x07secret\x1b]8;;\x07after\n\
          first \x1b]8;;send:x?config={\"visibility\":{\"action\":\"reveal\",\"delay\":120}}\x07later\x1b]8;;\x07last\n\
          prefix\x1b]8;;send:y?config={\"visibility\":{\"action\":\"reveal\",\"delay\":120,\"wholeline\":true}}\x07gone\x1b]8;;\x07suffix\n\
          \x1b]8;;https://game.example/\x07visible\x1b]8;;\x07\n",
    )
    .unwrap();
    assert!(s.profile.automation.borrow().errors.is_empty());
    assert_eq!(s.lua.globals().get::<String>("seen").unwrap(), "before secretafter");
    let windows = s.profile.windows.borrow();
    let messages: Vec<_> = windows
        .announcements
        .iter()
        .map(|(_, _, message)| message.as_str())
        .collect();
    assert_eq!(messages, ["before after", "first last", "visible"]);
    assert_eq!(windows.main.buffer.lines[2].text_string(), "prefixgonesuffix");
}

#[test]
fn incoming_mode_after_triggers_and_argument_checks() {
    let mut s = session();
    s.lua
        .load(
            r#"
        assert(not getLineSilencing())
        assert(not pcall(getLineSilencing,"main"))
        assert(not pcall(silenceText))
        assert(not pcall(silenceLine,true))
        assert(not pcall(announce,"bad","secret"))
        assert(not silenceLine("bad"))
        tempExactMatchTrigger("start",function() silenceLine("on") end)
        tempExactMatchTrigger("stop",function() silenceLine("off") end)
    "#,
        )
        .exec()
        .unwrap();
    s.receive(b"start\nmiddle\nstop\n\x1b[8mconcealed\x1b[0mvisible\n")
        .unwrap();
    assert_eq!(s.profile.windows.borrow().announcements.len(), 2);
    assert_eq!(s.profile.windows.borrow().announcements[0].2, "stop");
    assert_eq!(s.profile.windows.borrow().announcements[1].2, "visible");
    s.lua.load(r#"silenceLine("on"); assert(getLineSilencing()); clearWindow(); assert(not getLineSilencing()); silenceLine("on")"#).exec().unwrap();
    s.disconnect();
    s.lua.load("assert(not getLineSilencing())").exec().unwrap();
}

#[test]
fn a_long_announcement_ends_after_2048_characters() {
    // A plain row and one with a hidden part are read by different code.
    for hidden in ["", "\x1b[8mhidden\x1b[0m"] {
        let mut s = session();
        s.receive(format!("{hidden}{}\n", "aé🐟".repeat(900)).as_bytes())
            .unwrap();
        let windows = s.profile.windows.borrow();
        let message = &windows.announcements[0].2;
        assert!(message.starts_with("aé🐟aé🐟"));
        assert_eq!(message.chars().count(), 2048);
    }
}

#[test]
fn a_burst_leaves_the_last_32_announcements_with_their_own_text() {
    let mut s = session();
    let line = |n: usize| format!("{n}{}", "x".repeat(60 - n));
    let burst: String = (1..=50).map(|n| line(n) + "\n").collect();
    s.receive(burst.as_bytes()).unwrap();
    let windows = s.profile.windows.borrow();
    let expected: Vec<_> = (19..=50).map(|n| (n as u64, false, line(n))).collect();
    assert!(windows.announcements.iter().eq(&expected));
}

#[test]
fn text_without_a_terminal_is_not_kept_for_one() {
    let mut s = session();
    s.receive(b"one\ntwo> ").unwrap();
    s.drop_display();
    s.receive(b"three\n").unwrap();
    assert_eq!(s.take_display(), "three\n");
}
