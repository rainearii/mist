use mud_client::Session;

fn setup(script: &str) -> Session {
    let mut session = Session::new("test", ".".as_ref()).unwrap();
    session.connect("example.invalid", 4000);
    session.lua.load(script).exec().unwrap();
    session
}

#[test]
fn a_command_sent_from_a_trigger_is_wrapped_when_the_pass_ends() {
    let s = setup(
        r#"
        setConfig("showSentText", "script")
        setWindowWrap("main", 20)
        tempExactMatchTrigger("outer", function()
            local before = getLineCount()
            send("say one two three four five six", true)
            delta = getLineCount() - before
            sent = getLines(getLineCount() - 1, getLineCount())[1]
        end)
        feedTriggers("outer\n")
        assert(delta == 2, "rows added during the pass: " .. delta)
        assert(sent == "say one two three four five six", sent)
        local rows = getLines(0, getLastLineNumber() + 1)
        for _, row in ipairs(rows) do assert(#row <= 20, row) end
        assert(table.concat(rows, "|"):find("outer|say one two", 1, true), table.concat(rows, "|"))
    "#,
    );
    assert!(s.profile.automation.borrow().errors.is_empty());
}

#[test]
fn remote_echo_commands_stay_out_of_text_and_html_logs() {
    for html in [false, true] {
        let home = tempfile::tempdir().unwrap();
        let mut s = Session::new("log", home.path()).unwrap();
        s.connect("example.invalid", 4000);
        let path = {
            let mut windows = s.profile.windows.borrow_mut();
            windows.log.request(0, true, html, false, mud_core::Color::BLACK);
            windows.log.snapshot()["path"].as_str().unwrap().to_owned()
        };
        s.lua
            .load(r#"setConfig("showSentText","script") send("before-visible",true)"#)
            .exec()
            .unwrap();
        s.receive(b"\xff\xfb\x01").unwrap();
        s.lua.load(r#"send("hidden-test-value",true)"#).exec().unwrap();
        s.receive(b"\xff\xfc\x01").unwrap();
        s.lua
            .load(r#"send("after-visible",true) assert(startLogging(false))"#)
            .exec()
            .unwrap();
        let text = std::fs::read_to_string(path).unwrap();
        assert!(!text.contains("hidden-test-value"), "logged a remote-echo command");
        assert_eq!(text.matches("before-visible").count(), 1);
        assert_eq!(text.matches("after-visible").count(), 1);
    }
}

#[test]
fn a_script_command_is_never_printed_while_the_server_echoes() {
    let mut s = setup(r#"setConfig("showSentText", "script") send("look", true)"#);
    let text = |s: &Session| {
        s.lua
            .load(r#"return table.concat(getLines(0, getLastLineNumber() + 1), "|")"#)
            .eval::<String>()
            .unwrap()
    };
    assert!(text(&s).contains("look"));
    s.receive(b"\xff\xfb\x01").unwrap();
    s.lua.load(r#"send("hunter2", true)"#).exec().unwrap();
    s.receive(b"ok\r\n").unwrap();
    assert!(!text(&s).contains("hunter2"), "{}", text(&s));
    s.receive(b"\xff\xfc\x01").unwrap();
    s.lua.load(r#"send("north", true)"#).exec().unwrap();
    assert!(text(&s).contains("north"));
}

#[test]
fn trim_listener_errors_survive_trigger_and_alias_callbacks() {
    let mut s = setup(
        r#"
        createMiniConsole("trim",0,0,300,200)
        setConsoleBufferSize("trim",100,10)
        local function fill() echo("trim",string.rep("x\n",110)) end
        tempAlias("^trim-alias$",fill)
        tempExactMatchTrigger("trim-trigger",function()
            fill()
            expandAlias("trim-alias",false)
        end)
        function raiseEvent(event)
            if event=="sysBufferShrinkEvent" then error("trim callback failed") end
        end
    "#,
    );
    s.receive(b"trim-trigger\n").unwrap();
    let state = s.profile.automation.borrow();
    assert_eq!(
        state
            .errors
            .iter()
            .filter(|e| e.contains("trim callback failed"))
            .count(),
        2,
        "{:?}",
        state.errors
    );
}

#[test]
fn split_prompt_pairs_survive_a_nested_offline_feed() {
    let home = tempfile::tempdir().unwrap();
    let session = Session::new("pair", home.path()).unwrap();
    session
        .lua
        .load(
            r#"
        tempExactMatchTrigger("pair>",function() assert(feedTelnet("nested\n")) end)
        assert(feedTelnet("pair><T_IAC><T_EOR>"))
        assert(feedTelnet("<T_IAC><T_GA>next\n"))
        assert(feedTelnet("reverse><T_IAC><T_GA>"))
        assert(feedTelnet("<T_IAC><T_EOR>last\n"))
        assert(table.concat(getLines(0,getLastLineNumber()+1),"|")=="pair>|nested|next|reverse>|last|")
    "#,
        )
        .exec()
        .unwrap();
    assert!(session.profile.automation.borrow().errors.is_empty());
}

#[test]
fn nested_echo_defers_its_line_break_until_dispatch_finishes() {
    let s = setup(
        r#"
        tempExactMatchTrigger("outer", function()
            feedTriggers("inner\n")
            local before = getLineCount()
            echo(" joined\nstill joined")
            delta = getLineCount() - before
        end)
        feedTriggers("outer\n")
        assert(delta == 0)
        assert(table.concat(getLines(0, getLastLineNumber()+1), "|") == "outer|inner| joined|still joined|")
    "#,
    );
    assert!(s.profile.automation.borrow().errors.is_empty());
}

#[test]
fn trigger_snapshot_survives_user_cursor_movement_and_nested_feed() {
    let mut s = setup(
        r#"
        tempExactMatchTrigger("inner", function()
            assert(line == "inner" and getCurrentLine() == line)
            assert(not isPrompt())
            inner = true
        end)
        tempRegexTrigger("^go (猫)$", function()
            assert(isPrompt() and line == "go 猫")
            assert(moveCursor(0, 0))
            assert(getCurrentLine() == "go A" and not isPrompt())
            assert(selectCaptureGroup(2) == 1 and getSelection() == "A")
            assert(line == "go 猫")
            assert(feedTriggers("inner\n"))
            assert(inner and line == "go 猫" and getCurrentLine() == "go A")
            assert(selectString("A", 1) == 3)
            assert(moveCursor(0, 1) and isPrompt())
            assert(selectCaptureGroup(2) == 1 and getSelection() == "猫")
            assert(moveCursor(0, 0))
            done = true
        end)
        "#,
    );
    s.receive("go A\ngo 猫".as_bytes()).unwrap();
    s.receive(b"\xff\xf9").unwrap();
    assert_eq!(s.profile.automation.borrow().errors, Vec::<String>::new());
    s.lua
        .load(r#"assert(done and line == "go 猫" and getCurrentLine() == "go A" and not isPrompt())"#)
        .exec()
        .unwrap();
}

#[test]
fn clear_window_preserves_prompt_only_during_the_trigger_pass() {
    let mut s = setup(
        r#"
        tempPromptTrigger(function()
            clearWindow()
            assert(isPrompt())
            assert(getCurrentLine() == "")
            done = true
        end)
        "#,
    );
    s.receive(b"HP>\xff\xf9").unwrap();
    assert_eq!(s.profile.automation.borrow().errors, Vec::<String>::new());
    s.lua.load("assert(done and not isPrompt())").exec().unwrap();
}

#[test]
fn named_and_numeric_captures_follow_main_edits_even_inside_an_alias() {
    let mut s = setup(
        r#"
        tempAlias("^revise$", function()
            assert(selectCaptureGroup("item") == -1)
            replace("🪙🪙")
        end)
        tempRegexTrigger("^(?<item>猫) (?<count>12)$", function()
            assert(selectCaptureGroup("item") == 1)
            expandAlias("revise", false)
            assert(selectCaptureGroup(2) == 1 and getSelection() == "🪙🪙")
            assert(selectCaptureGroup("count") == 1 and getSelection() == "12")
            replaceWildcard(3, "3")
            assert(selectCaptureGroup("count") == 1 and getSelection() == "3")
            assert(matches.item == "猫" and matches.count == "12")
            assert(selectCaptureGroup(1) == 1 and getSelection() == "🪙🪙 3")
            assert(moveCursor(0, getLineNumber()))
            insertText("😀")
            assert(selectCaptureGroup("item") == 1 and getSelection() == "🪙🪙")
            cut()
            assert(selectCaptureGroup("count") == 1 and getSelection() == "3")
            done = true
        end)
    "#,
    );
    s.receive("猫 12\n".as_bytes()).unwrap();
    assert_eq!(s.profile.automation.borrow().errors, Vec::<String>::new());
    s.lua.load("assert(done)").exec().unwrap();
}

#[test]
fn named_captures_select_whole_groups_on_wrapped_rows() {
    let mut s = setup(
        r#"
        assert(setWindowWrap("main", 6))
        tempRegexTrigger("^hello (?<name>猫) (?<count>42)$", function()
            assert(selectCaptureGroup("name") == 1 and getSelection() == "猫")
            replace("abc")
            assert(selectCaptureGroup("count") == 1 and getSelection() == "42")
            -- The row is still whole during the pass, as in Mudlet.
            assert(selectCaptureGroup(1) == 1 and getSelection() == "hello abc 42")
            done = true
        end)
    "#,
    );
    s.receive("hello 猫 42\n".as_bytes()).unwrap();
    assert_eq!(s.profile.automation.borrow().errors, Vec::<String>::new());
    s.lua.load("assert(done)").exec().unwrap();
}

#[test]
fn duplicate_names_select_the_value_exposed_by_matches_and_ignore_other_consoles() {
    let mut s = setup(
        r#"
        assert(mudlet.supports.namedPatterns)
        assert(createBuffer("other"))
        echo("other", "cat")
        tempRegexTrigger("(?J)^(?<tag>one) (?<tag>two)$", function()
            assert(matches.tag == "two")
            assert(selectString("other","cat",1) == 0)
            replace("other","kitten")
            assert(selectCaptureGroup("tag") == 1 and getSelection() == matches.tag)
            assert(selectCaptureGroup(1) == 1)
            replace("short")
            assert(selectCaptureGroup("tag") == 0)
            done = true
        end)
    "#,
    );
    s.receive(b"one two\n").unwrap();
    assert_eq!(s.profile.automation.borrow().errors, Vec::<String>::new());
    s.lua.load("assert(done)").exec().unwrap();
}

#[test]
fn display_and_transcript_filters_combine_after_siblings_and_keep_echoes_in_order() {
    for html in [false, true] {
        for hide in [false, true] {
            for omit in [false, true] {
                let home = tempfile::tempdir().unwrap();
                let mut s = Session::new("filters", home.path()).unwrap();
                s.connect("localhost", 4000);
                let file = serde_json::json!({"version":1,"aliases":[],"timers":[],"triggers":[
                    {"name":"display","enabled":true,"source":"echo('notice\\n')",
                     "data":[{"substring":"target"}],"options":{"hide_output":hide}},
                    {"name":"log","enabled":true,"source":"observed=getCurrentLine()",
                     "data":[{"substring":"target"}],"options":{"omit_log":omit}}
                ]});
                s.profile
                    .automation
                    .borrow_mut()
                    .import_named(&s.lua, file.to_string().as_bytes())
                    .unwrap();
                let windows = &s.profile.windows;
                let path = {
                    let mut model = windows.borrow_mut();
                    model.log.request(0, true, html, false, mud_core::Color::BLACK);
                    model.log.snapshot()["path"].as_str().unwrap().to_owned()
                };
                s.receive(b"before\ntarget\nafter\n").unwrap();
                // TConsoleModel::echo embeds the newline until the sibling
                // has read this row. The final console below is wrapped.
                assert_eq!(s.lua.globals().get::<String>("observed").unwrap(), "targetnotice\n");
                s.lua.load("assert(startLogging(false))").exec().unwrap();
                let display = s.take_display();
                let log = std::fs::read_to_string(path).unwrap();
                let console = s
                    .profile
                    .windows
                    .borrow()
                    .main
                    .buffer
                    .lines
                    .iter()
                    .map(|l| l.text_string())
                    .collect::<Vec<_>>()
                    .join("\n");
                assert_eq!(display.contains("target"), !hide);
                assert_eq!(console.contains("target"), !hide, "{console}");
                assert_eq!(log.contains("target"), !omit, "{log}");
                // A shown line carries the echo in every view, a hidden one leaves it.
                let seen = if hide {
                    "before\nnotice\nafter"
                } else {
                    "before\ntargetnotice\nafter"
                };
                assert!(display.contains(seen), "{display:?}");
                assert!(console.contains(seen), "{console:?}");
                if !html {
                    let kept = if omit {
                        "before\nnotice\nafter\n"
                    } else {
                        "before\ntargetnotice\nafter\n"
                    };
                    assert!(log.contains(kept), "{log:?}");
                }
                for text in [&log, &display, &console] {
                    assert!(text.find("before").unwrap() < text.find("notice").unwrap());
                    assert!(text.find("notice").unwrap() < text.find("after").unwrap());
                }
            }
        }
    }
}

#[test]
fn nested_feed_and_deleted_rows_do_not_hide_unrelated_lines() {
    let mut s = setup("");
    let file = serde_json::json!({"version":1,"aliases":[],"timers":[],"triggers":[
        {"name":"outer","enabled":true,"source":"feedTriggers('inner\\n')","data":[{"exact":"outer"}]},
        {"name":"inner","enabled":true,"source":"deleteLine(); echo('kept\\n')",
         "data":[{"exact":"inner"}],"options":{"hide_output":true}}
    ]});
    s.profile
        .automation
        .borrow_mut()
        .import_named(&s.lua, file.to_string().as_bytes())
        .unwrap();
    s.receive(b"outside\nouter\n").unwrap();
    assert_eq!(s.take_display(), "outside\nouterkept\n");
    let model = s.profile.windows.borrow();
    let lines = model
        .main
        .buffer
        .lines
        .iter()
        .map(|l| l.text_string())
        .collect::<Vec<_>>();
    // As in Mudlet, the echo joins the last line left after the delete.
    assert_eq!(lines, ["outside", "outerkept", ""]);
}

#[test]
fn switching_logs_inside_callback_finishes_input_in_original_file_only() {
    let home = tempfile::tempdir().unwrap();
    let mut s = Session::new("logs", home.path()).unwrap();
    s.connect("localhost", 4000);
    let file = serde_json::json!({"version":1,"aliases":[],"timers":[],"triggers":[
        {"name":"switch","enabled":true,"source":"assert(startLogging(false)); _,_,newpath=startLogging(true); echo('new log\\n')","data":[{"exact":"switch"}]},
        {"name":"omit","enabled":true,"source":"","data":[{"exact":"omitted"}],"options":{"omit_log":true}}
    ]});
    s.profile
        .automation
        .borrow_mut()
        .import_named(&s.lua, file.to_string().as_bytes())
        .unwrap();
    s.lua.load("_,_,oldpath=startLogging(true)").exec().unwrap();
    s.receive(b"old log\nswitch\nomitted\nlast\n").unwrap();
    s.lua.load("assert(startLogging(false))").exec().unwrap();
    let read = |key: &str| std::fs::read_to_string(s.lua.globals().get::<String>(key).unwrap()).unwrap();
    assert_eq!(read("oldpath"), "old log\nswitch\n");
    assert_eq!(read("newpath"), "new log\nlast\n");
}

#[test]
fn one_shot_disarms_before_nested_feed_and_stays_disabled_on_export() {
    let mut s = setup("");
    let mut file = serde_json::json!({"version":1,"aliases":[],"timers":[],"triggers":[
        {"name":"once","enabled":true,"source":"n=(n or 0)+1; if n==1 then feedTriggers('hit\\n') end",
         "data":[{"substring":"hit"}],"options":{"once":true,"match_all":true}}
    ]});
    s.profile
        .automation
        .borrow_mut()
        .import_named(&s.lua, file.to_string().as_bytes())
        .unwrap();
    s.receive(b"hit hit\nhit\n").unwrap();
    assert_eq!(s.lua.globals().get::<i32>("n").unwrap(), 1);
    let saved: serde_json::Value =
        serde_json::from_slice(&s.profile.automation.borrow().export_named().unwrap()).unwrap();
    assert_eq!(saved["triggers"][0]["enabled"], false);
    assert_eq!(saved["triggers"][0]["options"]["once"], true);
    s.lua.load("assert(enableTrigger('once'))").exec().unwrap();
    s.receive(b"hit\nhit\n").unwrap();
    assert_eq!(s.lua.globals().get::<i32>("n").unwrap(), 2);
    file["triggers"][0]["options"]["stay_open"] = 1.into();
    let empty = setup("");
    assert!(empty
        .profile
        .automation
        .borrow_mut()
        .import_named(&empty.lua, file.to_string().as_bytes())
        .is_err());
    file["triggers"][0]["options"]["stay_open"] = 0.into();
    file["triggers"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"name":"nested","enabled":true,"source":"","parent":0,"data":[{"substring":"hit"}]}));
    assert!(empty
        .profile
        .automation
        .borrow_mut()
        .import_named(&empty.lua, file.to_string().as_bytes())
        .is_err());
}

#[test]
fn line_after_a_trigger_clear_lands_below_the_cleared_row() {
    let mut s = setup(
        r#"
        seen = {}
        tempRegexTrigger("^clear (now|see)", function()
            if matches[2] == "now" then
                clearWindow()
            else
                seen[#seen + 1] = getScroll() .. " of " .. getLastLineNumber("main")
            end
        end)
        "#,
    );
    s.receive(b"clear a\nclear now\nclear see 1\nclear b\nclear see 2\n")
        .unwrap();
    assert_eq!(s.profile.automation.borrow().errors, Vec::<String>::new());
    s.lua
        .load(r#"assert(table.concat(seen, "|") == "1 of 1|1 of 3", table.concat(seen, "|"))"#)
        .exec()
        .unwrap();
}

#[test]
fn trigger_echo_joins_the_line_that_fired() {
    let mut s = setup(
        r#"
        tempExactMatchTrigger("hello", function() echo(" [seen]") end)
        tempExactMatchTrigger("two", function() echo(" [a]\n") end)
        tempPromptTrigger(function()
            deleteLine()
            gagged = isPrompt()
        end)
        "#,
    );
    s.receive(b"hello\nnext\ntwo\nlast\n").unwrap();
    assert_eq!(s.profile.automation.borrow().errors, Vec::<String>::new());
    s.lua
        .load(
            r#"
            local rows = getLines(0, getLineCount())
            assert(table.concat(rows, "|") == "hello [seen]|next|two [a]|last", table.concat(rows, "|"))
            "#,
        )
        .exec()
        .unwrap();
    s.receive(b"HP>\xff\xf9").unwrap();
    assert_eq!(s.profile.automation.borrow().errors, Vec::<String>::new());
    s.lua.load("assert(gagged == true)").exec().unwrap();
}

const ROWS: &str = r#"
    function rows()
        return getLines(0, getLastLineNumber("main") + 1)
    end
    function squashed()
        return (table.concat(rows()):gsub("%s", ""))
    end
"#;

fn wrapped(script: &str) -> Session {
    setup(&format!("{ROWS}\nsetWindowWrap(\"main\", 20)\n{script}"))
}

fn check(s: &Session, script: &str) {
    assert_eq!(s.profile.automation.borrow().errors, Vec::<String>::new());
    s.lua.load(script).exec().unwrap();
}

#[test]
fn a_trigger_can_delete_replace_and_wrap_the_line_by_number() {
    let mut s = wrapped(
        r#"
        tempRegexTrigger("^specWrapByName gag me$", function()
            deleteLine()
            echo("specWrapByName replacement")
            assert(getLineNumber() == getLastLineNumber("main") + 1)
            wrapLine("main", getLineNumber())
            done = true
        end)
    "#,
    );
    s.receive(b"\nspecWrapByName gag me\n").unwrap();
    check(
        &s,
        r#"
        assert(done)
        assert(squashed():find("specWrapByNamereplacement", 1, true), table.concat(rows(), "|"))
        assert(not squashed():find("gagme", 1, true), table.concat(rows(), "|"))
        for _, row in ipairs(rows()) do assert(#row <= 20, row) end
    "#,
    );
}

#[test]
fn a_hidden_line_wider_than_the_window_leaves_no_fragment() {
    let mut s = wrapped(r#"tempRegexTrigger("^hidden ", function() deleteLine() end)"#);
    s.receive(b"hidden one two three four five six seven\n").unwrap();
    check(
        &s,
        r#"assert(not squashed():find("hidden") and not squashed():find("seven"), table.concat(rows(), "|"))"#,
    );
}

#[test]
fn a_long_line_is_whole_during_the_pass_and_wrapped_after_it() {
    let mut s = wrapped(
        r#"
        tempRegexTrigger("^one ", function()
            seen = getLines(getLineCount(), getLineCount() + 1)[1]
        end)
    "#,
    );
    s.receive(b"one two three four five six seven\n").unwrap();
    check(
        &s,
        r#"
        assert(seen == "one two three four five six seven", seen)
        for _, row in ipairs(rows()) do assert(#row <= 20, row) end
        assert(squashed():find("onetwothreefourfivesixseven", 1, true), table.concat(rows(), "|"))
    "#,
    );
}

#[test]
fn every_line_of_one_packet_is_whole_for_its_trigger_and_then_wrapped() {
    let mut s = wrapped(
        r#"
        seen = {}
        tempRegexTrigger("^(one|seven) ", function()
            selectCurrentLine()
            seen[#seen + 1] = getSelection()
        end)
    "#,
    );
    s.receive(b"one two three four five six\nseven eight nine ten eleven\n")
        .unwrap();
    check(
        &s,
        r#"
        for _, row in ipairs(rows()) do assert(#row <= 20, row) end
        assert(squashed():find("onetwothreefourfivesixseveneightnineteneleven", 1, true))
        assert(seen[1] == "one two three four five six", seen[1])
        assert(seen[2] == "seven eight nine ten eleven", seen[2])
    "#,
    );
}

#[test]
fn logs_keep_a_wrapped_line_whole() {
    const LINE: &str = "one two three four five six seven";
    for html in [false, true] {
        let home = tempfile::tempdir().unwrap();
        let mut s = Session::new("log", home.path()).unwrap();
        s.connect("example.invalid", 4000);
        // A trigger makes the transcript wait for the end of the pass.
        s.lua
            .load(
                r#"
                setWindowWrap("main", 20)
                tempRegexTrigger("^one ", function()
                    selectCurrentLine()
                    setFgColor(1, 2, 3)
                    deselect()
                end)
            "#,
            )
            .exec()
            .unwrap();
        let path = {
            let mut windows = s.profile.windows.borrow_mut();
            windows.log.request(0, true, html, false, mud_core::Color::BLACK);
            windows.log.snapshot()["path"].as_str().unwrap().to_owned()
        };
        s.receive(format!("{LINE}\n").as_bytes()).unwrap();
        s.lua
            .load(format!(
                "{ROWS}\nfor _, row in ipairs(rows()) do assert(#row <= 20, row) end"
            ))
            .exec()
            .unwrap();
        s.lua.load("assert(startLogging(false))").exec().unwrap();
        let text = std::fs::read_to_string(path).unwrap();
        assert!(text.contains(LINE), "{text}");
        assert_eq!(text.contains("1,2,3"), html, "{text}");
    }
}

#[test]
fn spaces_dropped_at_the_end_of_a_full_row_keep_the_newline() {
    let mut s = wrapped("");
    let (a, b) = ("a".repeat(20), "b".repeat(20));
    s.receive(format!("{a} {b} \nnext\n").as_bytes()).unwrap();
    assert_eq!(s.take_display(), format!("{a} {b} \nnext\n"));
    check(
        &s,
        r#"
        local all = table.concat(rows(), "|")
        assert(all:find(("a"):rep(20) .. "|" .. ("b"):rep(20) .. "|next", 1, true), all)
    "#,
    );
}

/// Hides `one two … seven` after `source` has run for the same line.
fn hide_after(source: &str) -> Session {
    let mut s = wrapped("");
    let file = serde_json::json!({"version":1,"aliases":[],"timers":[],"triggers":[
        {"name":"first","enabled":true,"source":source,"data":[{"substring":"one two"}]},
        {"name":"hide","enabled":true,"source":"","data":[{"substring":"one two"}],"options":{"hide_output":true}}
    ]});
    s.profile
        .automation
        .borrow_mut()
        .import_named(&s.lua, file.to_string().as_bytes())
        .unwrap();
    s.receive(b"one two three four five six seven\n").unwrap();
    s
}

#[test]
fn hiding_a_long_line_keeps_only_the_echo_that_joined_it() {
    for echo in [
        r#"echo("[x]")"#,
        r#"echo("\n[x]")"#,
        r#"echoLink("[x]", "", "")"#,
        r#"createBuffer("b") echo("b", "[x]") selectString("b", "[x]", 1) copy("b") appendBuffer()"#,
    ] {
        let s = hide_after(echo);
        check(
            &s,
            r#"
            local all = squashed()
            assert(all:find("[x]", 1, true), all)
            for _, word in ipairs({"one", "three", "five", "seven"}) do assert(not all:find(word), all) end
        "#,
        );
    }
}

#[test]
fn an_echo_on_the_next_line_leaves_no_blank_row_for_the_hidden_one() {
    let s = hide_after(r#"echo("\n[x]\n")"#);
    let windows = s.profile.windows.borrow();
    let rows: Vec<_> = windows.main.buffer.lines.iter().map(|l| l.text_string()).collect();
    assert_eq!(rows, ["[x]", ""]);
}

#[test]
fn an_echo_survives_a_later_edit_of_the_hidden_line() {
    let s = hide_after(
        r#"echo("[A]") selectCurrentLine() moveCursor("main", 35, getLineNumber()) insertText("tag") echo("[B]")"#,
    );
    check(&s, r#"assert(squashed() == "[A][B]", squashed())"#);
}

#[test]
fn the_cursor_is_on_the_fresh_line_after_a_hidden_one() {
    let mut s = setup("");
    s.profile
        .automation
        .borrow_mut()
        .import_named(
            &s.lua,
            br#"{"version":1,"aliases":[],"timers":[],"triggers":[{"name":"hide","enabled":true,
                "source":"","data":[{"exact":"hidden"}],"options":{"hide_output":true}}]}"#,
        )
        .unwrap();
    s.receive(b"keep\nhidden\n").unwrap();
    s.lua.load("deleteLine()").exec().unwrap();
    assert_eq!(s.profile.windows.borrow().main.buffer.lines[0].text_string(), "keep");
}

#[test]
fn an_echo_kept_from_a_wrapped_hidden_line_has_its_time() {
    use mud_core::buffer::{NO_TIMESTAMP, WRAPPED_TIMESTAMP};
    let s = hide_after(r#"wrapLine("main", getLineNumber()) echo("[x]")"#);
    let windows = s.profile.windows.borrow();
    let time = windows.main.buffer.lines[0].time;
    assert!(time != NO_TIMESTAMP && time != WRAPPED_TIMESTAMP, "{time}");
}

#[test]
fn a_kept_echo_row_keeps_its_hanging_indent() {
    let s = hide_after(
        r#"setWindowWrapHangingIndent("main", 3) echo("[x]" .. ("y"):rep(40)) wrapLine("main", getLineNumber())"#,
    );
    let windows = s.profile.windows.borrow();
    let rows: Vec<_> = windows.main.buffer.lines.iter().map(|l| l.text_string()).collect();
    assert!(rows.iter().any(|row| row.starts_with("   y")), "{rows:?}");
    assert!(
        rows.iter().all(|row| !row.contains("one") && !row.contains("seven")),
        "{rows:?}"
    );
}

#[test]
fn hiding_a_line_a_trigger_already_wrapped_leaves_no_fragment() {
    let s = hide_after(r#"wrapLine("main", getLineNumber()) echo("[x]")"#);
    check(
        &s,
        r#"
        local all = squashed()
        assert(all:find("[x]", 1, true), all)
        for _, word in ipairs({"one", "three", "five", "seven"}) do assert(not all:find(word), all) end
    "#,
    );
}

#[test]
fn an_echo_wrapped_on_a_hidden_line_keeps_every_letter() {
    // The spaces dropped at a wrap are no indent of the row below it.
    for (before, gap) in [
        ("", " "),
        ("", "    "),
        (r#"wrapLine("main", getLineNumber())"#, " "),
        (r#"wrapLine("main", getLineNumber())"#, "    "),
    ] {
        let s = hide_after(&format!(
            r#"{before} echo("[x] alpha bravo charlie{gap}delta foxtrot golf") wrapLine("main", getLineNumber())"#
        ));
        check(
            &s,
            r#"
            local all = squashed()
            assert(all:find("[x]alphabravocharliedeltafoxtrotgolf", 1, true), table.concat(rows(), "|"))
            assert(not all:find("one", 1, true) and not all:find("seven", 1, true), all)
        "#,
        );
    }
}

#[test]
fn hiding_a_line_a_script_edited_hides_all_of_its_text() {
    for edit in [
        r#"moveCursor("main", 0, getLineNumber()) insertText("[tag]\n")"#,
        r#"moveCursor("main", 8, getLineNumber()) insertText("[tag]\n")"#,
        r#"moveCursor("main", 0, getLineNumber()) insertText("[tag]\n") wrapLine("main", getLineNumber())"#,
        r#"moveCursor("main", 0, getLineNumber()) insertText("[tag]\n") wrapLine("main", getLineNumber() - 1)"#,
        r#"moveCursor("main", 0, getLineNumber()) insertText("[tag]\n") wrapLine("main", getLineNumber() + 1)"#,
        r#"moveCursor("main", 0, getLineNumber()) insertText("[tag]\n") wrapLine("main", getLineNumber() - 1) wrapLine("main", getLineNumber())"#,
        r#"moveCursor("main", 8, getLineNumber()) insertText("[tag]\n") wrapLine("main", getLineNumber())"#,
        r#"moveCursor("main", 8, getLineNumber()) insertText("[tag]\n") wrapLine("main", getLineNumber() - 1)"#,
        r#"moveCursor("main", 8, getLineNumber()) insertText("[tag]\n") wrapLine("main", getLineNumber() + 1)"#,
        r#"moveCursor("main", 8, getLineNumber()) insertText("[tag]\n") wrapLine("main", getLineNumber() - 1) wrapLine("main", getLineNumber())"#,
        r#"selectString("one", 1) replace("ONEONEONEONEONE") wrapLine("main", getLineNumber())"#,
        r#"selectString("one two three", 1) replace("x") wrapLine("main", getLineNumber())"#,
        r#"setWindowWrapHangingIndent("main", 3) wrapLine("main", getLineNumber())"#,
        r#"setWindowWrapIndent("main", 4) wrapLine("main", getLineNumber()) selectCurrentLine() replace("x")"#,
    ] {
        let s = hide_after(&format!(r#"{edit} echo("[x]")"#));
        check(
            &s,
            r#"
            local all = squashed()
            assert(all:find("[x]", 1, true), all)
            for _, word in ipairs({"ONE", "one", "two", "three", "four", "five", "six", "seven", "[tag]"}) do
                assert(not all:find(word, 1, true), all)
            end
        "#,
        );
    }
}

#[test]
fn a_replacement_joined_to_the_row_above_a_deleted_line_is_wrapped() {
    // The sent command adds a row below, so the row above is not the last one.
    let mut s = wrapped(
        r#"
        setConfig("showSentText", "script")
        tempRegexTrigger("^gone$", function()
            deleteLine()
            echo("joined text that is much wider than the window")
            send("look", true)
        end)
    "#,
    );
    s.receive(b"above\ngone\n").unwrap();
    check(
        &s,
        r#"
        for _, row in ipairs(rows()) do assert(#row <= 20, row) end
        assert(squashed():find("joinedtextthatismuchwiderthanthewindow", 1, true), table.concat(rows(), "|"))
    "#,
    );
}

/// The first of these triggers wraps the red and green line, the others see it afterwards.
fn wrap_in_pass(before: &str, after: &str) -> Session {
    let mut s = wrapped(&format!(
        r#"
        setWindowWrapIndent("main", 2)
        tempRegexTrigger("^AAAA WRAP", function()
            {before}
            wrapLine("main", getLineNumber())
            {after}
        end)
        colored, picked = {{}}, {{}}
        tempAnsiColorTrigger(1, -1, function() table.insert(colored, matches[1]) end)
        tempRegexTrigger("^AAAA (WRAP) .*(gggg)$", function()
            for i = 2, 3 do
                selectCaptureGroup(i)
                table.insert(picked, (getSelection()))
            end
            deselect()
        end)
    "#
    ));
    s.receive(b"\n\x1b[31mAAAA\x1b[32m WRAP bbbb cccc dddd eeee ffff gggg\x1b[0m\n")
        .unwrap();
    s
}

#[test]
fn original_colors_shift_with_the_indent_a_trigger_wraps_in() {
    let recolor = r#"selectString("AAAA", 1) setFgColor(0, 0, 255) deselect() resetFormat()"#;
    let insert = r#"moveCursor("main", 0, getLineNumber()) insertText("Z")"#;
    let again = r#"wrapLine("main", getLineNumber())"#;
    for (before, after) in [("", ""), (recolor, ""), ("", insert), (recolor, insert), ("", again)] {
        let s = wrap_in_pass(before, after);
        check(
            &s,
            r#"assert(table.concat(colored, "|") == "  AAAA", table.concat(colored, "|"))"#,
        );
    }
}

#[test]
fn a_wrap_indent_takes_the_color_of_text_inserted_before_it() {
    let s = wrap_in_pass(r#"moveCursor("main", 0, getLineNumber()) insertText("Q")"#, "");
    check(
        &s,
        r#"assert(table.concat(colored, "|") == "AAAA", table.concat(colored, "|"))"#,
    );
}

#[test]
fn captures_follow_a_line_a_trigger_wrapped() {
    let s = wrap_in_pass("", "");
    check(
        &s,
        r#"assert(table.concat(picked, "|") == "WRAP|gggg", table.concat(picked, "|"))"#,
    );
    // An earlier edit leaves only the first row to select on.
    let s = wrap_in_pass(r#"moveCursor("main", 0, getLineNumber()) insertText("Q")"#, "");
    check(&s, r#"assert(picked[1] == "WRAP", table.concat(picked, "|"))"#);
}

#[test]
fn a_line_an_echo_joined_stays_whole_for_the_next_trigger() {
    // Links and pasted buffers do not take echo()'s own path.
    for echo in [r#"echo("[x]")"#, r#"echoLink("[x]", "", "")"#] {
        let mut s = wrapped(&format!(
            r#"
        tempRegexTrigger("^one two", function() {echo} end)
        tempRegexTrigger("^one two", function() seen = getCurrentLine() end)
    "#
        ));
        s.receive(b"one two three four five six seven\n").unwrap();
        check(&s, r#"assert(seen == "one two three four five six seven[x]", seen)"#);
    }
}

#[test]
fn a_wrap_indent_is_counted_even_when_the_line_starts_with_spaces() {
    let mut s = wrapped(
        r#"
        setWindowWrapIndent("main", 2)
        tempRegexTrigger("END$", function() wrapLine("main", getLineNumber()) end)
        tempAnsiColorTrigger(1, -1, function() red = matches[1] end)
    "#,
    );
    s.receive(format!("\n\x1b[31m  \x1b[32m{}END\x1b[0m\n", " ".repeat(30)).as_bytes())
        .unwrap();
    check(&s, r#"assert(red == "    ", "[" .. tostring(red) .. "]")"#);
}

#[test]
fn a_line_wrapped_in_its_pass_is_matched_live_after_the_row_above_goes() {
    let s = wrap_in_pass("", r#"moveCursor("main", 0, getLineNumber() - 1) deleteLine()"#);
    check(
        &s,
        r#"assert(table.concat(colored, "|") == "  AAAA", table.concat(colored, "|"))"#,
    );
}

#[test]
fn hiding_an_edited_wrapped_line_without_its_first_row_hides_the_rest() {
    let s = hide_after(
        r#"moveCursor("main", 0, getLineNumber()) insertText("Q") wrapLine("main", getLineNumber()) deleteLine()"#,
    );
    check(&s, r#"assert(squashed() == "", squashed())"#);
}

fn silenced(s: &Session) -> String {
    let windows = s.profile.windows.borrow();
    let mut units = Vec::new();
    for line in &windows.main.buffer.lines {
        for (unit, cell) in line.text.iter().zip(line.format.iter()) {
            if cell.flags.contains(mud_core::Attr::SILENCED) {
                units.push(*unit);
            }
        }
    }
    String::from_utf16(&units).unwrap()
}

#[test]
fn silencing_text_reaches_every_row_of_a_wrapped_line() {
    let mut s = wrapped(
        r#"
        tempRegexTrigger("^one two", function()
            moveCursor("main", 0, getLineNumber())
            insertText("Q")
            wrapLine("main", getLineNumber())
            silenceText("seven")
        end)
    "#,
    );
    s.receive(b"one two three four five six seven\n").unwrap();
    assert_eq!(silenced(&s), "seven");

    for edit in ["", r#"moveCursor("main", 0, y) insertText("Q")"#] {
        let mut s = wrapped(&format!(
            r#"
            tempRegexTrigger("^AAAA", function()
                local y = getLineNumber()
                {edit}
                wrapLine("main", y)
                setWindowWrap("main", 10)
                wrapLine("main", y + 1)
                silenceText("BBBBB")
            end)
        "#
        ));
        let line = format!("{}{}{}\n", "A".repeat(20), "B".repeat(20), "C".repeat(20));
        s.receive(line.as_bytes()).unwrap();
        let found = silenced(&s);
        assert!(found.len() >= 19 && found.bytes().all(|b| b == b'B'), "{edit}: {found}");
    }
}

#[test]
fn a_nested_feed_can_wrap_the_line_of_the_pass_around_it() {
    let mut s = wrapped(
        r#"
        tempRegexTrigger("^one two", function()
            outer = getLineNumber()
            feedTriggers("\nINNER\n")
            silenceText("seven")
        end)
        tempExactMatchTrigger("INNER", function() wrapLine("main", outer) end)
    "#,
    );
    s.receive(b"\none two three four five six seven\n").unwrap();
    assert_eq!(silenced(&s), "seven");
}

#[test]
fn a_color_trigger_sees_a_line_its_pass_edited_and_removed_as_it_last_was() {
    // The colours stay those of the game; the text is the edited one.
    for (before, line, edit) in [
        (
            "",
            r"\n\27[31mRED\27[32mtail\27[0m\n",
            r#"selectString("RED", 1) cut() clearWindow()"#,
        ),
        (
            "",
            r"\n\27[31mRED\27[32mtail\27[0m\n",
            r#"selectString("RED", 1) cut() deleteLine()"#,
        ),
        (
            r#"setConsoleBufferSize("main", 100, 10)"#,
            r"\27[31mRED\27[32mtail\27[0m\n",
            r#"selectString("RED", 1) cut() feedTriggers(string.rep("filler\n", 120))"#,
        ),
        (
            "",
            r"\n\27[31mRED\27[32mtail\27[0m\n",
            r#"resetFormat() replaceLine("plain") deleteLine()"#,
        ),
        // An echo makes the line longer than the colours it came with.
        (
            "",
            r"\n\27[31mREDtail\27[0m\n",
            r#"echo("!") resetFormat() replaceLine("plain")"#,
        ),
    ] {
        let s = setup("");
        let seen: Option<String> = s
            .lua
            .load(format!(
                r#"
                clearWindow()
                {before}
                tempTrigger("REDtail", function() {edit} end)
                tempAnsiColorTrigger(1, -1, function() seen = matches[1] end)
                feedTriggers("{line}")
                return seen
            "#
            ))
            .eval()
            .unwrap();
        assert_eq!(seen, None, "{edit}");
    }
    // Removed without an edit, it still matches, however it went.
    for remove in [
        "deleteLine()",
        "clearWindow()",
        r#"feedTriggers(string.rep("filler\n", 120))"#,
    ] {
        let s = setup("");
        let seen: Option<String> = s
            .lua
            .load(format!(
                r#"
                setConsoleBufferSize("main", 100, 10)
                tempTrigger("REDtail", function() {remove} end)
                tempAnsiColorTrigger(1, -1, function() seen = matches[1] end)
                feedTriggers("\n\27[31mRED\27[32mtail\27[0m\n")
                return seen
            "#
            ))
            .eval()
            .unwrap();
        assert_eq!(seen.as_deref(), Some("RED"), "{remove}");
    }
}

#[test]
fn text_inserted_after_an_echo_keeps_the_original_colors_in_step() {
    let s = setup("");
    let seen: String = s
        .lua
        .load(
            r#"
            tempTrigger("RED", function()
                selectString("RED", 1)
                local r, g, b = getFgColor()
                deselect()
                resetFormat()
                echo("ab")
                setFgColor(r, g, b)
                moveCursor(5, getLineNumber())
                insertText("cd")
                text = getCurrentLine()
            end)
            tempAnsiColorTrigger(1, -1, function() seen = matches[1] end)
            feedTriggers("\n\27[31mRED\27[0m\n")
            return text .. "|" .. tostring(seen)
        "#,
        )
        .eval()
        .unwrap();
    assert_eq!(seen, "REDabcd|RED");
}

#[test]
fn pasted_text_moves_the_original_colors_of_the_line() {
    let s = setup("");
    let seen: Option<String> = s
        .lua
        .load(
            r#"
            setWindowWrap("main", 20)
            tempTrigger("RRGG", function()
                local y = getLineNumber()
                wrapLine("main", y)
                selectString("GG", 1) copy() deselect()
                moveCursor(0, y) paste()
            end)
            tempAnsiColorTrigger(1, -1, function() seen = matches[1] end)
            feedTriggers("\n\27[31mRR\27[32mGG abcde abcde abcde abcde\27[0m\n")
            return seen
        "#,
        )
        .eval()
        .unwrap();
    assert_eq!(seen.as_deref(), Some("RR"));
}

#[test]
fn a_nested_feed_leaves_a_cursor_on_another_row_at_its_number() {
    let s = setup("");
    let seen: String = s
        .lua
        .load(
            r#"
            clearWindow()
            tempExactMatchTrigger("OUT", function()
                moveCursor(0, 1)
                feedTriggers("IN\n")
                seen = getCurrentLine()
            end)
            tempExactMatchTrigger("IN", function() moveCursor(0, 0) deleteLine() end)
            feedTriggers("A\nB\nOUT\n")
            return seen
        "#,
        )
        .eval()
        .unwrap();
    assert_eq!(seen, "OUT");
}

#[test]
fn hiding_a_wrapped_line_takes_rows_shorter_than_a_later_hanging_indent() {
    let mut s = wrapped(
        r#"
        tempRegexTrigger("^one ", function()
            wrapLine("main", getLineNumber())
            setWindowWrapHangingIndent("main", 8)
        end)
    "#,
    );
    let hide = serde_json::json!({"version":1,"aliases":[],"timers":[],"triggers":[
        {"name":"hide","enabled":true,"source":"","data":[{"substring":"one"}],"options":{"hide_output":true}}
    ]});
    s.profile
        .automation
        .borrow_mut()
        .import_named(&s.lua, hide.to_string().as_bytes())
        .unwrap();
    s.receive(b"one two three four five\nnext\n").unwrap();
    check(
        &s,
        r#"
        assert(not squashed():find("five"), table.concat(rows(), "|"))
        assert(squashed():find("next"), table.concat(rows(), "|"))
    "#,
    );
}

#[test]
fn html_log_keeps_the_colors_of_a_line_its_trigger_wrapped() {
    const LINE: &str = "one two three four five six seven";
    for (before, after) in [
        ("", ""),
        (r#"setWindowWrapIndent("main", 4)"#, ""),
        (
            r#"setWindowWrapHangingIndent("main", 4)"#,
            r#"setWindowWrapHangingIndent("main", 0)"#,
        ),
        (
            r#"setWindowWrapHangingIndent("main", 2)"#,
            r#"setWindowWrapHangingIndent("main", 8)"#,
        ),
    ] {
        html_log_of_a_wrapped_line(LINE, before, after);
    }
}

#[track_caller]
fn html_log_of_a_wrapped_line(line: &str, before: &str, after: &str) {
    let home = tempfile::tempdir().unwrap();
    let mut s = Session::new("log", home.path()).unwrap();
    s.connect("example.invalid", 4000);
    s.lua
        .load(format!(
            r#"
            setWindowWrap("main", 20)
            {before}
            tempRegexTrigger("^one ", function()
                selectString("one", 1)
                setFgColor(1, 2, 3)
                selectString("seven", 1)
                setFgColor(4, 5, 6)
                deselect()
                wrapLine("main", getLineNumber())
                {after}
            end)
        "#
        ))
        .exec()
        .unwrap();
    let path = {
        let mut windows = s.profile.windows.borrow_mut();
        windows.log.request(0, true, true, false, mud_core::Color::BLACK);
        windows.log.snapshot()["path"].as_str().unwrap().to_owned()
    };
    s.receive(format!("{line}\n").as_bytes()).unwrap();
    s.lua.load("assert(startLogging(false))").exec().unwrap();
    let text = std::fs::read_to_string(path).unwrap();
    assert!(
        text.contains("1,2,3") && text.contains("4,5,6"),
        "{before} {after}: {text}"
    );
    // Nothing of the line is lost or repeated.
    let body = text.split_once("<body>").unwrap().1;
    let mut plain = String::new();
    let mut tag = false;
    for c in body.chars() {
        match c {
            '<' => tag = true,
            '>' => tag = false,
            c if !tag => plain.push(c),
            _ => {}
        }
    }
    assert_eq!(plain.trim(), line, "{before} {after}: {text}");
}

#[test]
fn reopening_the_row_after_a_trigger_pass_keeps_the_buffer_limit() {
    let mut s = setup(
        r#"
        setConsoleBufferSize("main", 100, 1)
        tempRegexTrigger("^line", function() echo("\nextra") end)
    "#,
    );
    for i in 0..120 {
        s.receive(format!("line {i}\n").as_bytes()).unwrap();
        let rows = s.profile.windows.borrow().main.buffer.lines.len();
        assert!(rows <= 100, "{rows} rows after line {i}");
    }
}
