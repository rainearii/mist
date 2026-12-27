use mlua::Lua;
use mud_lua::{automation::process_line, profile::Profile};

fn setup(script: &str) -> (Lua, Profile) {
    let lua = Lua::new();
    let profile = Profile::new("filters", ".");
    profile.register(&lua).unwrap();
    lua.load(script).exec().unwrap();
    (lua, profile)
}

#[test]
fn nested_filters_select_absolute_utf16_columns_across_global_matches() {
    let (lua, profile) = setup(
        r#"
        echo("😀<xAB> <xCD>")
        moveCursor(0,0)
        log = {}
        outer = permRegexTrigger("outer", "", {"<(x..)(!)?>"}, "table.insert(log, 'outer')")
        inner = permRegexTrigger("inner", "outer", {"^x(..)$"}, "table.insert(log, matches[1])")
        permRegexTrigger("leaf", "inner", {"^(..)$"}, [[
            assert(selectCaptureGroup(2) == 1)
            local text, column = getSelection()
            table.insert(log, text .. column)
        ]])
        permRegexTrigger("all", "outer", {"^.*$"}, "table.insert(log, 'seen:' .. matches[1])")
    "#,
    );
    {
        let mut state = profile.automation.borrow_mut();
        let outer = lua.globals().get::<i32>("outer").unwrap();
        state.set_filter(outer);
        state.set_filter(lua.globals().get("inner").unwrap());
        state.triggers.get_mut(outer).unwrap().data.match_all = true;
    }
    process_line(&lua, &profile.automation, "😀<xAB> <xCD>", false).unwrap();
    assert_eq!(profile.automation.borrow().errors, Vec::<String>::new());
    lua.load("assert(table.concat(log, ',') == 'outer,xAB,AB4,seen:xAB,xCD,CD10,seen:xCD', table.concat(log, ','))")
        .exec()
        .unwrap();
}

#[test]
fn literal_filter_passes_only_needle_while_plain_parent_keeps_the_input() {
    let (lua, profile) = setup(
        r#"
        log = {}
        root = permSubstringTrigger("literal", "", {"cat"}, "")
        permRegexTrigger("filtered", "literal", {"^.+$"}, "table.insert(log, matches[1])")
        permSubstringTrigger("plain", "", {"cat"}, "")
        permRegexTrigger("normal", "plain", {"^.+$"}, "table.insert(log, matches[1])")
    "#,
    );
    profile
        .automation
        .borrow_mut()
        .set_filter(lua.globals().get("root").unwrap());
    process_line(&lua, &profile.automation, "a cat", false).unwrap();
    lua.load("assert(table.concat(log, ',') == 'cat,a cat')")
        .exec()
        .unwrap();
}

#[test]
fn multiline_capture_selection_uses_original_rows_and_utf16_offsets() {
    use mud_core::automation::LineInput;
    use mud_lua::automation::process_console_line;
    let (lua, profile) = setup(
        r#"
        echo("😀first:red\nsecond:blue")
        moveCursor(0,1)
        id = permRegexTrigger("pair", "", {"first:(?<shade>.+)$", "second:(.+)$"}, [[
            multimatches[1][2] = "wrong"
            assert(selectCaptureGroup("shade",1)==1)
            local text, x = getSelection()
            assert(text=="red" and x==8)
            assert(selectCaptureGroup(2,2)==1 and getSelection()=="blue")
            assert(selectCaptureGroup(2,3)==-1 and selectCaptureGroup(2)==-1)
            tested=true
        ]])
    "#,
    );
    profile
        .automation
        .borrow_mut()
        .set_line_delta(lua.globals().get("id").unwrap(), 2);
    for (index, text) in ["😀first:red", "second:blue"].into_iter().enumerate() {
        process_console_line(
            &lua,
            &profile.automation,
            LineInput {
                regex_text: None,
                text,
                is_prompt: false,
                style: None,
            },
            &profile.windows,
            index,
        )
        .unwrap();
    }
    assert!(
        profile.automation.borrow().errors.is_empty(),
        "{:?}",
        profile.automation.borrow().errors
    );
    lua.load("assert(tested and selectCaptureGroup(2,1)==-1)")
        .exec()
        .unwrap();
}

#[test]
fn multiline_selection_follows_trimmed_scrollback_and_rejects_stale_spans() {
    use mud_core::automation::LineInput;
    use mud_lua::automation::process_console_line;
    for changed in [false, true] {
        let (lua, profile) = setup(
            r#"
            echo("older\nfirst:red\nsecond")
            id=permRegexTrigger("pair","",{"first:(.+)$","second"},[[
                selected=selectCaptureGroup(2,1)
                if selected==1 then picked=getSelection() end
            ]])
        "#,
        );
        profile
            .automation
            .borrow_mut()
            .set_line_delta(lua.globals().get("id").unwrap(), 2);
        let process = |text| {
            process_console_line(
                &lua,
                &profile.automation,
                LineInput {
                    regex_text: None,
                    text,
                    is_prompt: false,
                    style: None,
                },
                &profile.windows,
                1,
            )
            .unwrap()
        };
        process("first:red");
        {
            let mut model = profile.windows.borrow_mut();
            let lines = &mut model.main.buffer.lines;
            lines.pop_front();
            if changed {
                lines[0].text[6] = u16::from(b'b');
            }
        }
        process("second");
        assert_eq!(lua.globals().get::<i32>("selected").unwrap(), i32::from(!changed));
        if !changed {
            assert_eq!(lua.globals().get::<String>("picked").unwrap(), "red");
        }
    }
}
