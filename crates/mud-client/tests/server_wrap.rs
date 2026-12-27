use mud_client::Session;

fn setup() -> Session {
    let mut s = Session::new("wrap", ".".as_ref()).unwrap();
    s.connect("example.invalid", 4000);
    s.lua
        .load(
            r#"
        assert(setConfig("undoServerWrapWidth",20))
        assert(setConfig("undoServerWrap",true))
        lines={}
        tempRegexTrigger(".*", function() table.insert(lines,line) end)
    "#,
        )
        .exec()
        .unwrap();
    s
}

fn lines(s: &Session) -> Vec<String> {
    s.lua.globals().get("lines").unwrap()
}

#[test]
fn joins_styled_paragraph_before_triggers_across_arbitrary_reads() {
    let wire = "Light across the sea\r\n\x1b[31mdances on the water\x1b[0m\nsoftly.\n";
    for step in [1, 4, 100] {
        let mut s = setup();
        let mut display = String::new();
        for chunk in wire.as_bytes().chunks(step) {
            s.receive(chunk).unwrap();
            display.push_str(&s.take_display());
        }
        let joined = "Light across the sea dances on the water softly.";
        assert_eq!(lines(&s), [joined]);
        assert_eq!(display, format!("{joined}\n"));
        let windows = s.profile.windows.borrow();
        let row = &windows.main.buffer.lines[0];
        assert_eq!(row.text_string(), joined);
        assert_eq!(row.text.len(), row.format.len());
        assert_ne!(row.format[21].fg, row.format[0].fg);
    }
}

#[test]
fn preserves_structural_breaks_and_spaces() {
    for next in [
        "  indented.",
        "2. Next.",
        "[101] Menu.",
        "• Item.",
        "Light across again.",
        "-----",
    ] {
        let mut s = setup();
        s.receive(format!("Light across the sea\n{next}\n").as_bytes()).unwrap();
        assert_eq!(lines(&s), ["Light across the sea", next]);
    }
    let mut s = setup();
    s.receive(b"A fine little\ncat.\nLights on the sea.\nTwinkle.\nLight across the sea\n softly.\n")
        .unwrap();
    assert_eq!(
        lines(&s),
        [
            "A fine little cat.",
            "Lights on the sea.",
            "Twinkle.",
            "Light across the sea softly."
        ]
    );
}

#[test]
fn flushes_on_prompt_echo_change_timeout_and_disconnect() {
    let mut s = setup();
    let row = b"Light across the sea\n";
    s.receive(row).unwrap();
    assert!(lines(&s).is_empty());
    s.receive(b"HP> \xff\xf9").unwrap();
    assert_eq!(lines(&s), ["Light across the sea", "HP> "]);
    s.receive(row).unwrap();
    s.receive(b"\xff\xfb\x01").unwrap();
    assert_eq!(lines(&s).len(), 3);
    s.receive(b"\xff\xfc\x01").unwrap();
    s.receive(row).unwrap();
    std::thread::sleep(s.server_wrap_wait().unwrap());
    s.tick();
    assert_eq!(lines(&s).len(), 4);
    s.receive(row).unwrap();
    s.disconnect();
    assert_eq!(lines(&s).len(), 5);
}

#[test]
fn settings_do_not_reflow_synthetic_or_disabled_input() {
    let mut s = setup();
    s.lua
        .load(
            r#"
        feedTriggers("Light across the sea\nsoftly.\n")
        setConfig("undoServerWrap",false)
    "#,
        )
        .exec()
        .unwrap();
    s.receive(b"Light across the sea\nsoftly.\n").unwrap();
    assert_eq!(
        lines(&s),
        ["Light across the sea", "softly.", "Light across the sea", "softly."]
    );
}

#[test]
fn offline_telnet_joins_and_flushes_but_local_escape_sequences_end_with_the_call() {
    let s = Session::new("wrap", ".".as_ref()).unwrap();
    s.lua
        .load(
            r#"
        assert(setConfig("undoServerWrapWidth",20))
        assert(setConfig("undoServerWrap",true))
        lines={}
        tempRegexTrigger(".*",function() table.insert(lines,line) end)
        assert(feedTelnet("Light across the sea\r\n"))
        assert(#lines == 0)
        assert(feedTelnet("softly.\r\n"))
        assert(lines[1]=="Light across the sea softly.")
        assert(feedTriggers("a\027_ignored"))
        assert(feedTriggers("b\027\\c\n"))
        assert(lines[2]=="abc")
        feedTelnet("Light across the sea\r\n")
        assert(#lines==2)
    "#,
        )
        .exec()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(330));
    mud_lua::automation::run_timers(&s.lua, &s.profile.automation);
    assert_eq!(lines(&s)[2], "Light across the sea");
}

#[test]
fn offline_telnet_encoding_diagnostic_preserves_the_rejection() {
    let s = Session::new("encoding", ".".as_ref()).unwrap();
    s.lua
        .load(
            r#"
        assert(setServerEncoding("CP437"))
        local ok, reason=feedTriggers("中")
        assert(ok==nil and reason:find("cannot be conveyed in the current game server encoding",1,true))
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn a_truncated_local_character_does_not_consume_the_next_feed() {
    let s = Session::new("truncated", ".".as_ref()).unwrap();
    s.lua
        .load(
            r#"
        tempRegexTrigger("^localtail:", function() seen = line end)
        feedTriggers("localtail:" .. string.char(226, 130))
        feedTriggers("\n")
        assert(seen == "localtail:�", seen)
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn server_wrap_counts_utf16_units_and_preserves_eight_columns_of_tolerance() {
    for len in [66, 67] {
        let mut s = setup();
        s.lua
            .load("assert(setConfig('undoServerWrapWidth',78))")
            .exec()
            .unwrap();
        let head = format!("🌊{}", "x".repeat(len - 2));
        s.receive(format!("{head}\n").as_bytes()).unwrap();
        assert!(lines(&s).is_empty());
        s.receive(b"one more word.\n").unwrap();
        if len == 66 {
            assert_eq!(lines(&s), [head, "one more word.".to_owned()]);
        } else {
            assert_eq!(lines(&s), [format!("{head} one more word.")]);
        }
    }
}

#[test]
fn server_wrap_at_78_preserves_indented_continuations_before_checking_word_fit() {
    // With one separator and "one", 66 + 1 + 3 + 8 exactly fits.
    // A second leading space is a structural break even when the word would not fit.
    for (len, trailing, leading, join) in [
        (66, "", "", false),
        (67, "", "", true),
        (66, "", " ", false),
        (67, "", " ", true),
        (66, "", "  ", false),
        (67, "", "  ", false),
        (67, "", "   ", false),
        (66, " ", "", false),
        (66, " ", " ", true),
    ] {
        let mut s = setup();
        s.lua
            .load("assert(setConfig('undoServerWrapWidth',78))")
            .exec()
            .unwrap();
        let head = format!("{} alpha{trailing}", "x".repeat(len - 6));
        let next = format!("{leading}one more word.");
        s.receive(format!("{head}\r\n").as_bytes()).unwrap();
        assert!(lines(&s).is_empty());
        s.receive(format!("{next}\r\n").as_bytes()).unwrap();
        let expected = if join {
            let gap = if trailing.is_empty() && leading.is_empty() {
                " "
            } else {
                ""
            };
            vec![format!("{head}{gap}{next}")]
        } else {
            vec![head, next]
        };
        assert_eq!(
            lines(&s),
            expected,
            "len={len}, trailing={trailing:?}, leading={leading:?}"
        );
    }
}

#[test]
fn nested_offline_rows_rejoin_the_parent_stream_once() {
    let s = Session::new("wrap", ".".as_ref()).unwrap();
    s.lua
        .load(
            r#"
        assert(setConfig("undoServerWrapWidth",20))
        assert(setConfig("undoServerWrap",true))
        lines={}
        tempRegexTrigger(".*",function() table.insert(lines,line) end)
        tempExactMatchTrigger("Go.",function()
            assert(feedTelnet("Light across the sea\r\n"))
        end)
        assert(feedTelnet("Go.\r\nsoftly.\r\n"))
        assert(feedTelnet("Go.\r\n2. Another entry\r\n"))
        -- Rendering the held marker feeds another row before the next marker is stored.
        tempExactMatchTrigger("2. Another entry",function()
            assert(feedTelnet("Nested again\r\n"))
        end)
        assert(feedTelnet("3. Final entry\r\n4. Done.\r\n"))
    "#,
        )
        .exec()
        .unwrap();
    assert_eq!(
        lines(&s),
        [
            "Go.",
            "Light across the sea softly.",
            "Go.",
            "Light across the sea",
            "2. Another entry",
            "Nested again",
            "3. Final entry",
            "4. Done.",
        ]
    );
}
