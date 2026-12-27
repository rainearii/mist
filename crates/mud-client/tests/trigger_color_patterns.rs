use mud_client::Session;

#[test]
fn color_captures_follow_edits_without_adopting_recolors() {
    let home = tempfile::tempdir().unwrap();
    let mut session = Session::new("test", home.path()).unwrap();
    session.connect("example.invalid", 4000);
    session
        .lua
        .load(
            r#"
        tempTrigger("greengreen", function()
            assert(selectString("green", 1) == 0)
            setFgColor(0, 0, 255)
            deselect()
            resetFormat()
            moveCursor(5, getLineNumber())
            insertText("X")
        end)
        tempAnsiColorTrigger(2, -1, function()
            captured = table.concat(matches, "/")
            assert(selectCaptureGroup(2) == 1)
            selected = getSelection()
        end)
        tempRegexTrigger("^greengreen$", function() original = matches[1] end)
    "#,
        )
        .exec()
        .unwrap();
    session.receive(b"\x1b[32mgreengreen\x1b[0m\n").unwrap();
    session
        .lua
        .load(r#"assert(captured == "green/green" and selected == "green" and original == "greengreen")"#)
        .exec()
        .unwrap();
}

#[test]
fn deleted_and_extended_rows_keep_their_own_color_matches() {
    let home = tempfile::tempdir().unwrap();
    let mut session = Session::new("test", home.path()).unwrap();
    session.connect("example.invalid", 4000);
    session
        .lua
        .load(
            r#"
        colors = {}
        tempTrigger("gone", deleteLine)
        tempTrigger("extend", function()
            selectString("red", 1)
            copy()
            selectCurrentLine()
            replace("a longer line")
            deselect()
            appendBuffer()
        end)
        tempAnsiColorTrigger(1, -1, function() table.insert(colors, matches[1]) end)
    "#,
        )
        .exec()
        .unwrap();
    session
        .receive(b"\x1b[31mgone\x1b[0m\nextend \x1b[31mred\x1b[0m\n")
        .unwrap();
    session
        .lua
        .load(r#"assert(table.concat(colors, ",") == "gone,red", table.concat(colors, ","))"#)
        .exec()
        .unwrap();
}

#[test]
fn the_legacy_and_ansi_constructors_keep_distinct_color_contracts() {
    let home = tempfile::tempdir().unwrap();
    let mut session = Session::new("test", home.path()).unwrap();
    session.connect("example.invalid", 4000);
    session
        .lua
        .load(
            r#"
        local id = tempColorTrigger(300, 4, function() unexpected = true end)
        assert(type(id) == "number")
        assert(tempAnsiColorTrigger(300, 1, "") == nil)
        local bad, err = tempAnsiColorTrigger(-1, function() end)
        assert(bad == nil and err:find("ignore both foreground and background", 1, true))
    "#,
        )
        .exec()
        .unwrap();
    session.receive(b"\x1b[30;41mblack on red\x1b[0m\n").unwrap();
    session.lua.load("assert(not unexpected)").exec().unwrap();
}

#[test]
fn complex_ansi_patterns_with_no_usable_color_are_retained_disabled() {
    let home = tempfile::tempdir().unwrap();
    let mut session = Session::new("test", home.path()).unwrap();
    session.connect("example.invalid", 4000);
    session
        .lua
        .load(
            r#"
        local function add(name, fg)
            return tempComplexRegexTrigger(name, "ANSI_COLORS_F{" .. fg .. "}_B{IGNORE}",
                function() fired = true end, 0,"fg","bg",0,0,0,0,0,0,0)
        end
        assert(add("disabled", "002"))
        assert(isActive("disabled", "trigger") == 1)
        assert(add("disabled", "999") > 0)
        assert(exists("disabled", "trigger") == 1 and isActive("disabled", "trigger") == 0)
        assert(add("ignored", "IGNORE") > 0)
        assert(isActive("ignored", "trigger") == 0)
        tempAnsiColorTrigger(2, function() control = true end)
    "#,
        )
        .exec()
        .unwrap();
    session.receive(b"\x1b[32mgreen\x1b[0m\n").unwrap();
    session.lua.load("assert(control and not fired)").exec().unwrap();
}
