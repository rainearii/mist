//! The console text API as Lua scripts see it. Each test runs a Lua chunk
//! whose `assert`s hold the expectations.

use std::cell::RefCell;
use std::rc::Rc;

use mlua::Lua;
use mud_core::{Attr, Color, Console};
use mud_lua::console::{self, SharedWindows, Windows};

const PRELUDE: &str = r##"
-- Both results of a call as one comparable string.
function two(...)
  local a, b = ...
  return tostring(a) .. "|" .. tostring(b)
end
-- The error message of a call that must raise.
function raised(f, ...)
  local ok, message = pcall(f, ...)
  assert(not ok, "expected an error")
  return message
end
function eq(got, want)
  if got ~= want then error("got " .. tostring(got) .. ", want " .. tostring(want), 2) end
end
"##;

/// A main console and the mini console "mini".
fn setup() -> (Lua, SharedWindows) {
    let lua = Lua::new();
    let mut windows = Windows::new();
    windows.consoles.insert("mini".into(), Console::new());
    let windows: SharedWindows = Rc::new(RefCell::new(windows));
    console::register(&lua, &windows).expect("register");
    lua.load(PRELUDE).exec().expect("prelude");
    (lua, windows)
}

fn run(chunk: &str) -> (Lua, SharedWindows) {
    let (lua, windows) = setup();
    if let Err(error) = lua.load(chunk).set_name("=lua").exec() {
        panic!("{error}");
    }
    (lua, windows)
}

#[test]
fn every_function_is_a_global() {
    let (lua, _) = setup();
    for name in console::function_names() {
        let value: mlua::Value = lua.globals().get(name).unwrap();
        assert!(value.is_function(), "{name} is not defined");
    }
    assert_eq!(console::function_names().count(), 124);
}

#[test]
fn main_text_sheet_covers_the_latest_display_font() {
    let (lua, windows) = run(r#"
        local events = {}
        function raiseEvent(event, subject, family, size)
            events[#events + 1] = {event, subject, family, size}
        end
        assert(setProfileStyleSheet("TTextEdit { font-family: serif; font-size: 25pt; }"))
        eq(#events, 0)
        assert(setFont("main", "monospace"))
        assert(setFontSize(17))
        assert(setFontSize("main", 17))
        eq(#events, 4)
        eq(events[1][3], "monospace")
        eq(table.concat(events[3], "|"), "sysFontChangeEvent|main|monospace|17")
        eq(table.concat(events[4], "|"), "sysSettingChanged|main window font|monospace|17")
        eq(getFont(), "monospace")
        eq(getFontSize(), 25)
        eq(getFontSize("main"), 25)
        eq(two(calcFontSize()), two(calcFontSize(25)))
        eq(two(calcFontSize("main", true)), two(calcFontSize(25)))
        eq(getMainConsoleWidth(), calcFontSize(17) * (getWindowWrap("main") + 1))
        function checkQuiet() eq(#events, 4) end
        "#);
    assert_eq!(windows.borrow().main_text_font(), ("serif", 25));
    lua.load(
        r#"
        assert(setProfileStyleSheet("TTextEdit { font-family: serif; }"))
        eq(getFontSize(), 17)
        checkQuiet()
        "#,
    )
    .exec()
    .unwrap();
    assert_eq!(windows.borrow().main_text_font(), ("serif", 17));
    lua.load(
        r#"
        assert(setProfileStyleSheet(""))
        eq(getFontSize(), 17)
        eq(two(calcFontSize()), two(calcFontSize(17)))
        checkQuiet()
        "#,
    )
    .exec()
    .unwrap();
    assert_eq!(windows.borrow().main_text_font(), ("monospace", 17));
}

#[test]
fn main_setting_reads_the_display_font_after_font_listeners() {
    run(r#"
        assert(setProfileStyleSheet("TTextEdit { font-size: 25pt; }"))
        local settings = {}
        function raiseEvent(event, subject, family, size)
            if event == "sysFontChangeEvent" and size == 17 then
                setFontSize(18)
            elseif event == "sysSettingChanged" then
                settings[#settings + 1] = size
            end
        end
        assert(setFontSize(17))
        eq(table.concat(settings, ","), "18,18")
        eq(getFontSize(), 25)
        assert(setProfileStyleSheet(""))
        eq(getFontSize(), 18)
        "#);
}

#[test]
fn echo_writes_to_main_or_a_named_console() {
    let (_, windows) = run(r##"
        eq(echo("hello\r\n"), true)
        eq(echo("main", "world"), true)
        eq(echo("mini", "small"), true)
        eq(two(echo("nope", "x")), "nil|console/label 'nope' does not exist")
        eq(raised(echo), "echo: bad argument #1 type (text to display as string expected, got no value!)")
        eq(raised(echo, {}, "x"), "echo: bad argument #1 type (console name as string is optional, got table!)")
        eq(raised(echo, "mini", {}), "echo: bad argument #2 type (text to display as string expected, got table!)")
    "##);
    let windows = windows.borrow();
    assert_eq!(windows.main.lines(0, 9), ["hello", "world"]);
    assert_eq!(windows.consoles["mini"].lines(0, 9), ["small"]);
}

#[test]
fn lines_and_cursor() {
    run(r##"
        echo("one\ntwo\nthree")
        eq(getLastLineNumber(), 2)
        eq(getLastLineNumber("nope"), -1)
        eq(getLineCount(), 2)
        eq(two(getLineCount("nope")), 'nil|window "nope" not found')
        eq(table.concat(getLines(0, 2), ","), "one,two")
        eq(table.concat(getLines("main", 2, 0), ","), "three,two")
        eq(#getLines("mini", 0, 0), 0)
        eq(two(getLines("nope", 0, 1)), "nil|mini console, user window or buffer 'nope' not found")
        eq(raised(getLines, 0), "getLines: bad argument #2 type (end line as number expected, got no value!)")

        eq(moveCursor(1, 1), true)
        eq(getLineNumber(), 1)
        eq(getColumnNumber(), 1)
        eq(getCurrentLine(), "two")
        eq(moveCursor("main", 0, 9), false)
        eq(getCurrentLine("main"), "two")
        eq(two(moveCursor("nope", 0, 0)), 'nil|window "nope" not found')
        eq(raised(moveCursor, "a", 1), "moveCursor: bad argument #1 type (x as number expected, got string!)")
        eq(raised(moveCursor, {}, 1, 1), "moveCursor: bad argument #1 type (window name as string expected, got table)!")

        eq(select("#", moveCursorEnd()), 0)
        eq(getLineNumber(), 2)
        eq(getColumnNumber(), 4)

        eq(two(getCurrentLine("nope")), 'ERROR: mini console does not exist|window "nope" not found')
        eq(two(getCurrentLine("nope", true)), 'nil|window "nope" not found')
        eq(getCurrentLine(true), "three")
        eq(getWindowWrap(), 100)
        eq(getWindowWrap("mini"), 100)
    "##);
}

#[test]
fn delete_and_clear() {
    let (_, windows) = run(r##"
        echo("one\ntwo\nthree")
        moveCursor(0, 1)
        eq(deleteLine(), true)
        eq(table.concat(getLines(0, 9), ","), "one,three")
        -- Removing the last row leaves the cursor past the buffer end.
        -- Another delete must not disturb the selection on the earlier row.
        assert(moveCursor(0,0) and selectSection(1,2) and moveCursor(0,1))
        assert(deleteLine() and deleteLine())
        eq(getSelection(), "ne")
        eq(two(deleteLine("nope")), 'nil|window "nope" not found')
        echo("mini", "gone")
        eq(select("#", clearWindow("mini")), 0)
        eq(two(clearWindow("nope")), 'nil|window "nope" not found')
        eq(raised(clearWindow, {}), "clearUserWindow: bad argument #1 type (window name as string is optional, got table!)")
    "##);
    assert_eq!(windows.borrow().consoles["mini"].lines(0, 9), [""]);
}

#[test]
fn selections() {
    run(r##"
        echo("ab ab ab")
        eq(selectString("ab", 2), 3)
        eq(table.concat({getSelection()}, "|"), "ab|3|2")
        eq(selectString("main", "zz", 1), -1)
        eq(table.concat({getSelection()}, "|"), "|0|0")
        eq(selectSection(1, 4), true)
        eq((getSelection()), "b ab")
        eq(selectSection(7, 4), false)
        eq(select("#", selectCurrentLine()), 0)
        eq(select(3, getSelection()), 8)
        eq(deselect(), true)
        eq(select(3, getSelection()), 0)
        eq(two(selectSection("nope", 0, 1)), 'nil|window "nope" not found')
        eq(raised(selectString, {}, 1), "selectString: bad argument #1 type (text to select as string expected, got table!)")
        eq(raised(selectString, "a"), "selectString: bad argument #2 type (match count {1 for first} as number expected, got no value!)")

        selectSection(3, 2)
        clearWindow()
        selectSection(0, 0)
        echo("x\nlonger line")
        moveCursor(0, 1); selectSection(5, 3); moveCursor(0, 0); deleteLine(); deleteLine()
        eq(two(getSelection()), "nil|the selection is no longer valid")
    "##);
}

#[test]
fn colours_and_attributes() {
    let (_, windows) = run(r##"
        echo("plain ")
        eq(setFgColor(10, 20, 30), true)
        eq(setBgColor(1, 2, 3, 4), true)
        eq(setBold(true), true)
        eq(setUnderline("main", true), true)
        echo("fancy")
        selectString("fancy", 1)
        local f = getTextFormat()
        eq(table.concat(f.foreground, ","), "10,20,30")
        eq(table.concat(f.background, ","), "1,2,3")
        eq(f.backgroundAlpha, 4)
        eq(f.bold, true); eq(f.underline, true); eq(f.underlineStyle, "solid")
        eq(f.italic, false); eq(f.overline, false); eq(f.reverse, false); eq(f.strikeout, false)
        eq(f.blinking, "none"); eq(f.concealed, false); eq(f.alternateFont, 0)

        eq(resetFormat(), true)
        moveCursor(0, 0)
        f = getTextFormat("main")
        eq(table.concat(f.foreground, ","), "192,192,192")
        eq(f.bold, false); eq(f.underlineStyle, "none")

        selectSection(0, 5)
        eq(setItalics(true), true); eq(setOverline(true), true); eq(setReverse(true), true); eq(setStrikeOut(true), true)
        f = getTextFormat()
        eq(f.italic and f.overline and f.reverse and f.strikeout, true)

        eq(two(setFgColor(256, 0, 0)), "nil|red value 256 needs to be between 0-255")
        eq(two(setFgColor(0, -1, 0)), "nil|green value -1 needs to be between 0-255")
        eq(two(setBgColor("mini", 0, 0, 300)), "nil|blue value 300 needs to be between 0-255")
        eq(two(setBgColor(0, 0, 0, 256)), "nil|alpha value 256 needs to be between 0-255")
        eq(two(setBgColor(1e12, 0, 0)), "nil|red value 2147483647 needs to be between 0-255")
        eq(two(setFgColor("nope", 1, 2, 3)), 'nil|window "nope" not found')
        eq(setBgColor("mini", "5", 6, 7), true)
        eq(raised(setBgColor, {}, 1, 2), "setBgColor: bad argument #1 type (window name as string, or red value 0-255 as number expected, got table!)")
        eq(raised(setBgColor, "mini", "x", 2, 3), "setBgColor: bad argument #2 type (red value 0-255 as number expected, got string!)")
        eq(raised(setBgColor, 1, 2), "setBgColor: bad argument #3 type (blue value 0-255 as number expected, got no value!)")
        eq(raised(setFgColor, 1, 2), "setFgColor: bad argument #3 type (blue component value as number expected, got no value!)")
        eq(raised(setBold, "x"), "setBold: bad argument #1 type (enable bold attribute as boolean expected, got string!)")
        eq(raised(setBold), "setBold: bad argument #1 type (enable bold attribute as boolean expected, got no value!)")

        eq(two(getTextFormat("nope")), "nil|window 'nope' not found")
        eq(two(getTextFormat("mini")), "nil|no character under cursor or selection in window 'mini'")
        clearWindow()
        eq(two(getTextFormat()), "nil|current selection invalid in window 'main'")
    "##);
    let windows = windows.borrow();
    assert_eq!(windows.consoles["mini"].format.bg, Color::rgb(5, 6, 7));
    assert!(!windows.main.format.flags.contains(Attr::BOLD));
}

#[test]
fn links() {
    let (lua, windows) = run(r##"
        clicked = 0
        eq(echoLink("north", "send('n')", "Go north"), true)
        eq(echoLink("mini", "f", function() clicked = clicked + 1 end, "Call", true), true)
        eq(echoLink(" x", "cmd", "hint", true), true)
        eq(two(echoLink("nope", "t", "c", "h")), 'nil|window "nope" not found')
        eq(raised(echoLink, "t", {}, "h"), "echoLink: bad argument #2 type (command as string or function expected, got table!)")
        eq(raised(echoLink, "t", "c"), "echoLink: bad argument #3 type (hint as string expected, got no value!)")
        eq(raised(echoLink, "w", "t", "c", "h", 1), "echoLink: bad argument #5 type (useCurrentFormat as boolean expected, got number!)")
        eq(raised(echoLink, "t", print), "echoLink: bad argument #3 type (hint as string expected, got no value!)")

        eq(two(setLink("cmd", "tip")), "nil|no text is selected - cannot create link")
        selectString("x", 1)
        eq(setLink("main", "cmd2", "tip2"), true)
        eq(raised(setLink, {}, "tip"), "setLink: bad argument #1 type (command as string or function expected, got table!)")

        eq(two(insertLink("", "c", "h")), "nil|text is empty - cannot create link")
        moveCursor(0, 0)
        eq(insertLink("[go]", "c", "h"), true)
        eq(getCurrentLine(), "[go]north x")
        eq(getColumnNumber(), 4)
    "##);
    let w = windows.borrow();
    let link_at = |console: &Console, x: usize| {
        let id = console.buffer.lines[0].format[x].link_index;
        console.buffer.links.get(id).cloned().expect("a link")
    };
    let north = link_at(&w.main, 4);
    assert_eq!(
        (north.commands, north.hints, north.functions),
        (vec!["send('n')".to_string()], vec!["Go north".to_string()], vec![0])
    );
    assert_eq!(w.main.buffer.lines[0].format[4].fg, Color::rgb(80, 160, 255));
    assert_eq!(link_at(&w.main, 10).commands, ["cmd2"]);
    assert_eq!(link_at(&w.main, 0).hints, ["h"]);

    let call = link_at(&w.consoles["mini"], 0);
    assert_eq!(call.commands, [""]);
    // The rejected echoLink(…, print) call must not have kept its function.
    assert_eq!(call.functions, [1]);
    let function = w.link_function(&lua, call.functions[0]).expect("the function");
    assert!(w.link_function(&lua, 2).is_none());
    drop(w);
    function.call::<()>(()).unwrap();
    assert_eq!(lua.globals().get::<i32>("clicked").unwrap(), 1);
}

#[test]
fn insert_replace_and_clipboard() {
    let (_, windows) = run(r##"
        echo("hello world\nlast")
        moveCursor(0, 0)
        eq(insertText(">"), true)
        eq(getCurrentLine(), ">hello world")
        eq(insertText("mini", "m"), true)
        eq(two(insertText("nope", "x")), 'nil|window "nope" not found')
        eq(raised(insertText), "insertText: bad argument #1 type (text as string expected, got no value!)")

        selectString("world", 1)
        eq(replace("there"), true)
        eq(getCurrentLine(), ">hello there")
        selectString("there", 1)
        eq(replace("main", "you", true), true)
        eq(getCurrentLine(), ">hello you")
        eq(two(replace("nope", "x")), 'nil|window "nope" not found')

        selectString("hello", 1)
        eq(select("#", copy()), 0)
        eq(select("#", appendBuffer("mini")), 0)
        eq(select("#", paste("mini")), 0)
        eq(cut(), true)
        eq(getCurrentLine(), "> you")
        moveCursorEnd()
        eq(select("#", paste()), 0)
        moveCursorEnd()
        eq(select("#", paste("main")), 0)
        local _, copies = table.concat(getLines(0, 10), "|"):gsub("hello", "")
        eq(copies, 2)
        eq(two(cut("nope")), 'nil|window "nope" not found')
        eq(two(copy("nope")), 'nil|window "nope" not found')
    "##);
    let mini = windows.borrow().consoles["mini"].lines(0, 9).join("|");
    assert_eq!(mini.matches("hello").count(), 2, "{mini}");
}

#[test]
fn borders_share_state_across_individual_and_shorthand_calls() {
    run(r#"
        function check(t, r, b, l)
            local sizes = getBorderSizes()
            eq(sizes.top, t) eq(sizes.right, r) eq(sizes.bottom, b) eq(sizes.left, l)
            eq(getBorderTop(), t) eq(getBorderRight(), r) eq(getBorderBottom(), b) eq(getBorderLeft(), l)
        end
        check(0,0,0,0)
        eq(setBorderSizes("3"), true) check(3,3,3,3)
        setBorderSizes(1,2) check(1,2,1,2)
        setBorderSizes(3,4,5) check(3,4,5,4)
        setBorderSizes(1,2,3,4,{}) check(1,2,3,4)
        setBorderTop(1000000) setBorderRight(-1000000) setBorderBottom(1.9) setBorderLeft(-2.9)
        eq(setBorderSizes(), true)
        check(1000000,-1000000,1,-2)
    "#);
}

#[test]
fn border_validation_is_atomic_and_checks_types_first() {
    run(r#"
        setBorderSizes(9)
        eq(raised(setBorderSizes, 1000001, {}),
           "setBorderSizes: bad argument #2 type (new width as number expected, got table!)")
        eq(two(setBorderSizes(1,2,-1000000.5)),
           "nil|border size -1000000.5 (argument #3) is out of range, it must be between -1000000 and 1000000")
        eq(two(setBorderLeft(1000001)),
           "nil|border size 1000001 (argument #1) is out of range, it must be between -1000000 and 1000000")
        eq(getBorderTop(), 9) eq(getBorderLeft(), 9)
    "#);
}

#[test]
fn fonts_belong_to_the_named_console() {
    run(r#"
        eq(getFont(), "Bitstream Vera Sans Mono")
        eq(getFontSize("main"), 14)
        eq(setFontSize("mini", 1000), true)
        eq(setFontSize(18), true)
        eq(getFontSize("mini"), 1000)
        eq(getFontSize(nil), 18)
        eq(two(setFontSize("mini", 0)), "nil|size cannot be 0 or negative")
        eq(two(setFontSize(nil, 1001)), "nil|size 1001 is too large, it cannot be more than 1000")
        eq(two(getFont("absent")), 'nil|window "absent" not found')
        eq(two(setFontSize("absent", 0)), "nil|size cannot be 0 or negative")
        eq(getFontSize("mini"), 1000)
    "#);
}

#[test]
fn headless_font_metrics_follow_mudlet_overloads() {
    let (lua, windows) = run(r#"
        setFontSize(15)
        setFontSize("mini", 10)
        eq(two(calcFontSize()), "12|24")
        eq(two(calcFontSize(true)), "12|24")
        eq(two(calcFontSize(nil, false)), "12|24")
        eq(two(calcFontSize("mini", true)), "8|16")
        eq(two(calcFontSize("mini", nil)), "8|16")
        eq(two(calcFontSize("20")), "16|32")
        eq(two(calcFontSize(20, "Mono", false)), "16|32")
        eq(two(calcFontSize(20, true)), "16|32")
        eq(two(calcFontSize("missing")), 'nil|window "missing" not found')
        eq(raised(calcFontSize, 10, nil), "calcFontSize: bad argument #2 type (font name as string expected, got nil!)")
        eq(raised(calcFontSize, {}, {}), "calcFontSize: bad argument #1 type (font size as number expected, got table!)")
        eq(getFontSize(), 15)
    "#);
    windows.borrow_mut().labels.insert("title".into(), Default::default());
    lua.load(
        r#"eq(two(calcFontSize("title")), 'nil|window "title" is of type "label", which this function cannot use')"#,
    )
    .exec()
    .unwrap();
}

#[test]
fn window_coordinates_and_dock_size_cache() {
    let (lua, windows) = run(r#"
        eq(two(getMainWindowSize()), "nil|the profile has no main window")
        eq(two(getMousePosition()), "nil|the profile has no main window")
        eq(two(getUserWindowSize("mini")), "nil|user window name 'mini' not found")
        eq(raised(getUserWindowSize, {}), "getUserWindowSize: bad argument #1 type (window name as string expected, got table)!")
    "#);
    {
        let mut w = windows.borrow_mut();
        w.main_window_size = Some((800, 600));
        w.mouse_position = Some((-2, 310));
        w.user_window_sizes.insert("MAIN".into(), (120, 220));
        w.user_window_sizes.insert("dock".into(), (49, 100));
    }
    lua.load(
        r#"
        eq(two(getMainWindowSize()), "800|600")
        eq(two(getMousePosition()), "-2|310")
        eq(two(getUserWindowSize()), "800|600")
        eq(two(getUserWindowSize("Main")), "800|600")
        eq(two(getUserWindowSize("MAIN")), "120|220")
        eq(two(getUserWindowSize("dock")), "49|100")
    "#,
    )
    .exec()
    .unwrap();
    for (width, expected) in [(50, (50, 50)), (49, (50, 50)), (200, (200, 200))] {
        windows
            .borrow_mut()
            .user_window_sizes
            .insert("dock".into(), (width, width));
        assert_eq!(
            lua.load(r#"getUserWindowSize("dock")"#).eval::<(i32, i32)>().unwrap(),
            expected
        );
    }
}

#[test]
fn toggling_scrolling_requires_a_visible_subconsole() {
    let (lua, windows) = run(r#"
        eq(scrollingActive(), true)
        eq(two(disableScrolling()), "nil|scrolling cannot be enabled/disabled for the 'main' window")
        eq(two(enableScrolling("gone")), 'nil|window "gone" not found')
        eq(disableScrolling("mini"), true)
        eq(scrollingActive("mini"), false)
        eq(enableScrolling("mini"), true)
        eq(scrollingActive("mini"), true)
    "#);
    windows.borrow_mut().consoles.get_mut("mini").unwrap().is_buffer = true;
    lua.load(
        r#"
        eq(two(disableScrolling("mini")), 'nil|scrolling cannot be enabled/disabled for buffer "mini"')
        eq(scrollingActive("mini"), true)
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn backgrounds_and_profile_styles_are_independent() {
    let (lua, windows) = setup();
    windows.borrow_mut().image_loadable = Some(|s| s == "valid.png");
    lua.load(r#"
        eq(setProfileStyleSheet("QLabel {color:red}"), true)
        eq(setBackgroundImage("main.png"), true)
        eq(setBackgroundImage("mini", [[a\b]], 4), true)
        eq(setBackgroundImage("valid.png", 5, true), true)
        eq(two(setBackgroundImage("main","bad",5,true)), "nil|could not use 'bad' as a full window background image")
        eq(two(setBackgroundImage("mini","x",2,true)), "nil|the full window background can only be used with the main console")
        eq(two(resetBackgroundImage("mini",true)), "nil|the full window background can only be reset on the main console")
        eq(raised(setBackgroundImage, "x", 6, 0), "setBackgroundImage: bad argument #3 type (fullWindow as boolean expected, got number!)")
        eq(two(setBackgroundImage("x",5)), "nil|mode 'cover' is not supported for the main display - pass true as the 4th argument to apply it to the full window background instead")
    "#).exec().unwrap();
    {
        let w = windows.borrow();
        assert_eq!(w.profile_style_sheet, "QLabel {color:red}");
        assert_eq!(w.main.background.as_ref().unwrap().mode, 1);
        assert_eq!(w.consoles["mini"].background.as_ref().unwrap().source, r"a\b");
        assert_eq!(w.full_window_background.as_ref().unwrap().source, "valid.png");
    }
    lua.load("assert(resetBackgroundImage(true))").exec().unwrap();
    assert!(windows.borrow().full_window_background.is_none());
    assert!(windows.borrow().main.background.is_some());
    lua.load(r#"assert(resetBackgroundImage()) assert(resetBackgroundImage("mini"))"#)
        .exec()
        .unwrap();
    assert!(windows.borrow().main.background.is_none());
    assert!(windows.borrow().consoles["mini"].background.is_none());
}

#[test]
fn label_background_precedes_named_console_and_tint_resets() {
    let (lua, windows) = setup();
    {
        let mut w = windows.borrow_mut();
        w.image_loadable = Some(|s| s == "label.svg");
        w.labels.entry("mini".into()).or_default().svg_tint = Some(Color::BLACK);
    }
    lua.load(r#"
        eq(two(resetSvgTint("gone")), "nil|label 'gone' not found")
        eq(resetSvgTint("mini"), true)
        eq(setBackgroundImage("mini", "label.svg"), true)
        eq(two(setBackgroundImage("mini","bad")), "nil|console or label 'mini' not found, or 'bad' could not be loaded as an image")
    "#).exec().unwrap();
    assert!(windows.borrow().consoles["mini"].background.is_none());
    assert!(windows.borrow().labels["mini"].svg_tint.is_none());
    assert_eq!(windows.borrow().labels["mini"].image.as_deref(), Some("label.svg"));
    lua.load(r#"assert(resetBackgroundImage("mini"))"#).exec().unwrap();
    assert!(windows.borrow().labels["mini"].image.is_none());
}

#[test]
fn popup_actions_preserve_order_title_and_function_handles() {
    let (lua, windows) = run(r##"
        clicked = 0
        local function click() clicked=clicked+1 end
        eq(echoPopup("menu", {"send('n')",click}, {"Choose", "North", "Call"}), true)
        eq(echoPopup("mini", "mini", {click}, {"Title","Call"},true), true)
        eq(echoPopup("!", {"again"}, {"Repeat"},true), true)
        eq(selectString("!",1),4)
        eq(setPopup("main", {click,"send('s')"}, {"Call","South"}),true)
        moveCursor(0,0)
        eq(insertPopup("go", {12}, {34}),true)
        eq(getCurrentLine(),"gomenu!")
    "##);
    let w = windows.borrow();
    let link_at = |console: &Console, x: usize| {
        let id = console.buffer.lines[0].format[x].link_index;
        console.buffer.links.get(id).cloned().unwrap()
    };
    let menu = link_at(&w.main, 2);
    assert_eq!(menu.commands, ["send('n')", ""]);
    assert_eq!(menu.hints, ["Choose", "North", "Call"]);
    assert_eq!(menu.functions, [0, 1]);
    assert_eq!(link_at(&w.consoles["mini"], 0).functions, [2]);
    assert_eq!(link_at(&w.main, 6).functions, [3, 0]);
    assert_eq!(link_at(&w.main, 0).commands, ["12"]);
    assert_eq!(link_at(&w.main, 0).hints, ["34"]);
    let callback = w.link_function(&lua, 1).unwrap();
    drop(w);
    callback.call::<()>(()).unwrap();
    assert_eq!(lua.globals().get::<i32>("clicked").unwrap(), 1);
}

#[test]
fn rejected_popups_keep_no_callbacks() {
    let (lua, windows) = run(r##"
        eq(two(setPopup({print},{"tip"})), "nil|no text is selected - cannot create popup")
        eq(two(insertPopup("",{print},{"tip"})), "nil|text is empty - cannot create popup")
        eq(two(echoPopup("missing","x",{print},{"tip"})), 'nil|window "missing" not found')
        eq(two(echoPopup("x",{print},{})), "nil|command table and hint table sizes do not match up (1 and 0, either they must be the same or there should be one extra hint) - cannot create popup")
        eq(raised(setPopup, true, {}), "setPopup: bad argument #1 type (commands/functions as table expected, got boolean!)")
        eq(raised(insertPopup, "x", {false}, {}), "insertPopup: bad item #1 in table argument #2 in type (command as string or function expected, got boolean!)")
        eq(raised(echoPopup, "x", {print}, {false}), "echoPopup: bad item #1 in table argument #3 in type (hint as string expected, got boolean!)")
        eq(raised(echoPopup, "mini", "x", {print}, {}, 1), "echoPopup: bad argument #5 type (useCurrentFormat as boolean expected, got number!)")
    "##);
    assert!(windows.borrow().link_function(&lua, 1).is_none());
}

#[test]
fn hidden_buffers_preserve_colours_and_have_independent_limits() {
    let (_, w) = run(r#"
      assert(getColumnCount()==80 and getRowCount()==24)
      assert(getMainConsoleWidth()>0 and not getColumnCount("missing"))
      assert(select('#', getBackgroundColor())==4)
      assert(createBuffer("stash"))
      assert(not createBuffer("stash"))
      assert(setConsoleBufferSize("stash", 200, 500))
      eq(two(getConsoleBufferSize("stash")), "200|20")
      assert(not setConsoleBufferSize("stash",500,20,true))
      assert(setConsoleBufferSize(10,0))
      eq(two(getConsoleBufferSize()),"100|1")
      assert(setConsoleBufferSize(4000,100,true))
      eq(two(getConsoleBufferSize()),"10000000|100")
      setFgColor(128,0,0)
      setBgColor(0,128,0)
      echo("hello")
      moveCursor(0,0)
      assert(selectSection(0,3))
      assert(isAnsiFgColor(4) and isAnsiBgColor(6))
      assert(not isAnsiFgColor(3) and not isAnsiBgColor(17))
      copy()
      assert(pasteWindow("stash"))
      moveCursor("stash",0,0)
      assert(selectSection("stash",0,1))
      assert(table.concat({getFgColor("stash")},",")=="128,0,0")
      assert(table.concat({getBgColor("stash")},",")=="0,128,0")
      assert(not pasteWindow("missing"))
    "#);
    assert!(w.borrow().consoles["stash"].is_buffer);
}

#[test]
fn timestamps_preserve_milliseconds_and_wrapping_sentinels() {
    let (lua, w) = setup();
    w.borrow_mut().main.buffer.clock = || 3_723_004;
    lua.load(
        r#"
      echo("timed")
      -- tests/local_time.rs checks the hour, which depends on the time zone
      assert(getTimestamp(0):match("^%d%d:%d%d:%d%d%.004 $"),getTimestamp(0))
      assert(not getTimestamp(-1) and not getTimestamp(5))
      assert(not getTimestamp("missing",0))
      local now=getTime()
      assert(now.year>=2026 and now.month>=1 and now.month<=12 and now.msec<1000)
      assert(getTime(true):match("^%d%d%d%d%.%d%d%.%d%d %d%d:%d%d:%d%d%.%d%d%d$"))
      assert(getTime(true,"'Clock' HH:mm"):match("^Clock %d%d:%d%d$"))
    "#,
    )
    .exec()
    .unwrap();
    w.borrow_mut().main.buffer.lines[0].time = mud_core::buffer::WRAPPED_TIMESTAMP;
    lua.load("assert(getTimestamp(0)=='------------ ')").exec().unwrap();
}

#[test]
fn text_format_replaces_the_write_style_without_repainting_a_selection() {
    run(r#"
        echo("old")
        assert(moveCursor(0,0) and selectSection(0,3))
        assert(setTextFormat("main",-7,40.5,288,10,20,30,1,true,0,false,1,true,"fast"))
        assert(not getTextFormat().bold)
        deselect()
        assert(not setTextFormat("main",0,0,0,0,0,0,false,false,false,false,false,false,"bad"))
        raised(setTextFormat,"main",0,0,0,0,0,0,true,"no",true)
        echo("new")
        assert(moveCursor(3,0))
        local f=getTextFormat()
        assert(f.bold and f.underline and not f.italic and not f.strikeout)
        assert(f.overline and f.reverse and f.blinking=="fast")
        eq(table.concat(f.background,","),"0,41,255")
        eq(table.concat(f.foreground,","),"10,20,30")
        assert(setTextFormat("mini",1,2,3,4,5,6,false,false,true))
        echo("mini","other")
        assert(moveCursor("mini",0,0) and getTextFormat("mini").italic)
    "#);
}

#[test]
fn wrap_existing_text_with_distinct_indents() {
    let (lua, windows) = setup();
    lua.load(
        r#"
        echo("mini","aaa bbb ccc ddd")
        assert(setWindowWrapIndent("mini",2))
        assert(setWindowWrapHangingIndent("mini",1))
        assert(not setWindowWrapIndent("mini",-1))
        assert(not setWindowWrapHangingIndent("absent",1))
    "#,
    )
    .exec()
    .unwrap();
    windows.borrow_mut().console_mut("mini").unwrap().buffer.wrap_at = 8;
    lua.load(
        r#"
        assert(wrapLine("mini",0))
        assert(wrapLine("mini",0))
        assert(not wrapLine("mini",4))
        assert(not wrapLine(-1))
        assert(wrapLine(0))
    "#,
    )
    .exec()
    .unwrap();
    let w = windows.borrow();
    let b = &w.consoles["mini"].buffer;
    assert_eq!(b.line_text(0).unwrap(), "  aaa ");
    assert_eq!(b.line_text(1).unwrap(), " bbb ccc");
    assert_eq!(b.line_text(2).unwrap(), " ddd");
}

#[test]
fn font_choices_and_border_colours_are_validated_before_changes() {
    run(r#"
        assert(getAvailableFonts().monospace)
        assert(setFont("serif"))
        assert(setFont("mini","Monospace"))
        assert(not setFont("mini",""))
        assert(not setFont("mini","monospace\0extra"))
        assert(not setFont("mini","this font definitely does not exist 123"))
        eq(getFont("mini"),"monospace")
        eq(getFont(),"serif")
        assert(setBorderColor(4,12,128))
        assert(not setBorderColor(1,2,256))
        eq(table.concat({getBorderColor()},","),"4,12,128")
    "#);
}

#[test]
fn console_view_controls_leave_cursor_and_text_alone() {
    run(r#"
        echo("one\ntwo\nthree")
        echo("mini","x\ny\nz")
        local line=getLineNumber()
        eq(getScroll(),2)
        scrollUp()
        eq(getScroll(),1)
        scrollTo("mini",0)
        echo("\nfour")
        eq(getScroll("main"),1)
        eq(getScroll("mini"),0)
        scrollDown(100)
        eq(getScroll(),3)
        scrollTo()
        echo("\nfive")
        eq(getScroll(),4)
        scrollUp(100)
        eq(getScroll(),0)
        eq(getLineNumber(),line)
        eq(getLines(0,1)[1],"one")
        assert(not timeStampsEnabled())
        assert(enableTimeStamps())
        assert(timeStampsEnabled("main"))
        assert(not enableTimeStamps("main"))
        assert(not timeStampsEnabled("mini"))
        assert(disableTimeStamps())
        assert(not disableTimeStamps())
        assert(not getScroll("unknown"))
        disableScrollBar()
        assert(not getScrollBarVisible())
        enableScrollBar("main")
        assert(getScrollBarVisible())
        disableScrolling("mini")
        scrollTo("mini",0)
        eq(getScroll("mini"),2)
    "#);
}

#[test]
fn insert_html_matches_plain_main_console_insertion() {
    run(r#"
        echo("abc")
        moveCursor(1,0)
        eq(select('#',insertHTML("<b>&</b>")),0)
        eq(getCurrentLine(),"a<b>&</b>bc")
        assert(not setLinkStyle("missing","blue","red"))
    "#);
}

#[test]
fn console_actions_are_independent_and_snapshots_are_copies() {
    run(r#"
        assert(addMouseEvent("first","go"))
        assert(not addMouseEvent("first","other"))
        assert(addMouseEvent("second","go","Travel","Go north"))
        local a=getMouseEvents()
        assert(a.first["event name"]=="go" and a.first["display name"]=="first")
        assert(a.first["tooltip text"]=="" and a.second["tooltip text"]=="Go north")
        a.second["display name"]="changed"
        assert(getMouseEvents().second["display name"]=="Travel")
        assert(removeMouseEvent("first") and not removeMouseEvent("first"))
        assert(not getMouseEvents().first)
    "#);
}

#[test]
fn rejected_links_do_not_retain_lua_callbacks() {
    let (lua, windows) = run(r#"
        assert(not echoLink("missing", "x", print, "tip"))
        assert(not insertLink("", print, "tip"))
        assert(not setLink(print, "tip"))
    "#);
    assert!(windows.borrow().link_function(&lua, 1).is_none());
}

#[test]
fn trigger_links_preserve_the_main_cursor_and_capture_positions() {
    use mud_core::automation::LineInput;
    use mud_lua::{automation::process_console_line, profile::Profile};
    let lua = Lua::new();
    let profile = Profile::new("console", ".");
    profile.register(&lua).unwrap();
    lua.load(
        r#"
        echo("red fish")
        tempRegexTrigger("red (fish)", function()
            assert(moveCursor(4,0))
            assert(insertLink("§", "go", "go"))
            assert(getColumnNumber()==4)
            assert(insertPopup("!", {"go"}, {"go"}))
            assert(getColumnNumber()==4)
            assert(getCurrentLine()=="red !§fish")
            assert(selectCaptureGroup(2)==1 and getSelection()=="fish")
            assert(moveCursor(0,0))
            assert(deleteLine())
            assert(not insertLink("gone", print, "tip"))
            assert(not insertPopup("gone", {print}, {"tip"}))
            ran = true
        end)
    "#,
    )
    .exec()
    .unwrap();
    process_console_line(
        &lua,
        &profile.automation,
        LineInput {
            regex_text: None,
            text: "red fish",
            is_prompt: false,
            style: None,
        },
        &profile.windows,
        0,
    )
    .unwrap();
    assert!(
        profile.automation.borrow().errors.is_empty(),
        "{:?}",
        profile.automation.borrow().errors
    );
    assert!(lua.globals().get::<bool>("ran").unwrap());
    assert!(profile.windows.borrow().main.buffer.is_empty());
    assert!(profile.windows.borrow().link_function(&lua, 1).is_none());
}

#[test]
fn trimming_releases_callbacks_except_for_copied_links() {
    let (lua, windows) = setup();
    windows.borrow_mut().main.buffer.set_buffer_size(100, 10);
    lua.load(
        r#"
        echoPopup("first", {function() clicked = true end, print}, {"Run", "Print"})
        selectString("first", 1)
        copy()
        echo("\n")
        for n=2,99 do echoLink("x\n", print, "run") end
    "#,
    )
    .exec()
    .unwrap();
    assert_eq!(windows.borrow().main.buffer.links.len(), 99);
    lua.load(r#"echoLink("last\n", print, "run")"#).exec().unwrap();
    let w = windows.borrow();
    assert_eq!(w.main.buffer.links.len(), 90);
    assert!(w.link_function(&lua, 3).is_none());
    assert!(w.link_function(&lua, 101).is_some());
    drop(w);
    lua.load(r#"clearWindow() paste("mini")"#).exec().unwrap();
    windows.borrow_mut().clipboard.clear();
    let callback = windows.borrow().link_function(&lua, 1).unwrap();
    callback.call::<()>(()).unwrap();
    assert!(lua.globals().get::<bool>("clicked").unwrap());
    lua.load(r#"clearWindow("mini")"#).exec().unwrap();
    let w = windows.borrow();
    assert!(w.main.buffer.links.is_empty());
    assert!(w.link_function(&lua, 1).is_none());
    assert!(w.link_function(&lua, 2).is_none());
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "run alone to measure RSS on Linux"]
fn linked_scrollback_memory() {
    let (lua, windows) = setup();
    let append = lua
        .load(r#"for n=1,10000 do echoLink("look north\n", function() return n end, "look") end"#)
        .into_function()
        .unwrap();
    for batch in 0..=10 {
        if batch > 0 {
            append.call::<()>(()).unwrap();
        }
        lua.expire_registry_values();
        lua.gc_collect().unwrap();
        let status = std::fs::read_to_string("/proc/self/status").unwrap();
        let rss = status.lines().find(|s| s.starts_with("VmRSS:")).unwrap();
        eprintln!(
            "rows={} links={} {rss}",
            batch * 10000,
            windows.borrow().main.buffer.links.len()
        );
    }
}

#[test]
fn rejected_link_callbacks_are_collectible_without_another_registry_write() {
    for rejection in [
        r#"assert(not echoLink("missing", "x", callback, "tip"))"#,
        r#"assert(not echoPopup("x", {callback}, {}))"#,
        r#"assert(not pcall(echoPopup, "x", {callback}, {false}))"#,
    ] {
        // Isolate each rejection so slot reuse cannot release an earlier callback.
        let (lua, _windows) = run(&format!(
            r#"
            weak = setmetatable({{}}, {{__mode="v"}})
            local function callback() end
            weak[1] = callback
            {rejection}
        "#
        ));
        lua.gc_collect().unwrap();
        lua.load("assert(weak[1] == nil)").exec().unwrap();
    }
}

#[test]
fn clearing_links_allows_lua_to_collect_callbacks_without_new_links() {
    let (lua, _windows) = run(r#"
        weak = setmetatable({}, {__mode="v"})
        local function callback() end
        weak[1] = callback
        echoLink("action", callback, "call")
        clearWindow()
    "#);
    lua.gc_collect().unwrap();
    lua.load("assert(weak[1] == nil)").exec().unwrap();
}

#[test]
fn paste_left_of_the_line_leaves_it_alone() {
    run(r#"
        createBuffer("src") createBuffer("dst")
        echo("src", "beta\n")
        echo("dst", "xxxxx\nyyy\n")
        assert(selectString("src", "beta", 1) == 0)
        copy("src")
        assert(moveCursor("dst", -1, 0) == true)
        paste("dst")
        assert(getLines("dst", 0, 1)[1] == "xxxxx", getLines("dst", 0, 1)[1])
        assert(moveCursor("dst", 2, 0) == true)
        paste("dst")
        assert(getLines("dst", 0, 1)[1] == "xxbetaxxx", getLines("dst", 0, 1)[1])
    "#);
}

#[test]
fn insert_text_shows_each_invalid_byte_as_its_own_replacement() {
    // QString::fromUtf8: a truncated emoji is three bytes, so three U+FFFD.
    run(r#"
        createBuffer("b")
        local replacement = "\239\191\189"
        for _, case in ipairs({{"\128", 1}, {"\240\159\152", 3}, {"\237\160\128", 3}}) do
            clearWindow("b")
            echo("b", "AB\n")
            moveCursor("b", 0, 0)
            insertText("b", case[1])
            local line = getLines("b", 0, 1)[1]
            assert(line == string.rep(replacement, case[2]) .. "AB", line)
        end
    "#);
}

#[test]
fn overflow_listener_can_query_and_clear_the_same_pane() {
    let lua = Lua::new();
    let dir = tempfile::tempdir().unwrap();
    let profile = mud_lua::profile::Profile::new("overflow", dir.path());
    profile.register(&lua).unwrap();
    lua.load(
        r#"
        assert(createMiniConsole("pane",0,0,400,120))
        assert(disableScrolling("pane"))
        local seen = {}
        function raiseEvent(event,name,amount)
            if event ~= "sysWindowOverflowEvent" then return end
            assert(name == "pane" and getLineCount(name)+1-getRowCount(name)==amount)
            clearWindow(name)
            table.insert(seen,amount)
        end
        echo("pane", string.rep("a\n",getRowCount("pane")+2))
        assert(#seen == 1 and seen[1] == 3)
        assert(enableScrolling("pane"))
        echo("pane", string.rep("a\n",getRowCount("pane")+2))
        assert(#seen == 1)
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn shrink_errors_and_depth_limit_reach_the_script_log() {
    let lua = Lua::new();
    let dir = tempfile::tempdir().unwrap();
    let profile = mud_lua::profile::Profile::new("shrink", dir.path());
    profile.register(&lua).unwrap();
    profile
        .windows
        .borrow_mut()
        .consoles
        .insert("mini".into(), Console::new());
    lua.load(
        r#"
    setConsoleBufferSize("mini",100,10)
    local function fill() assert(echo("mini",string.rep("line\n",110))) end
    raiseEvent=function(event)
        if event=="sysBufferShrinkEvent" then error("broken shrink listener") end
    end
    fill()
    raiseEvent=function(event)
        if event=="sysBufferShrinkEvent" then fill() end
    end
    fill()
    "#,
    )
    .exec()
    .unwrap();
    let automation = profile.automation.borrow();
    assert!(
        automation.errors.iter().any(|e| e.contains("broken shrink listener")),
        "{:?}",
        automation.errors
    );
    assert!(
        automation
            .errors
            .iter()
            .any(|e| e.contains("sysBufferShrinkEvent") && e.contains("depth")),
        "{:?}",
        automation.errors
    );
}

#[test]
fn a_buffer_starts_with_the_main_consoles_wrap() {
    let (lua, windows) = setup();
    {
        let buffer = &mut windows.borrow_mut().main.buffer;
        (buffer.wrap_at, buffer.wrap_indent, buffer.wrap_hanging_indent) = (47, 3, 5);
    }
    lua.load(r#"assert(createBuffer("kept"))"#).exec().unwrap();
    let windows = windows.borrow();
    let buffer = &windows.consoles["kept"].buffer;
    assert_eq!(
        (buffer.wrap_at, buffer.wrap_indent, buffer.wrap_hanging_indent),
        (47, 3, 5)
    );
}

#[test]
fn paste_window_refuses_the_main_console() {
    run(r#"
        local ok, why = pasteWindow("main")
        eq(ok, nil)
        eq(why, 'window "main" is of type "main", which this function cannot use')
    "#);
}

#[test]
fn paste_window_refuses_an_empty_name() {
    run(r#"
        local ok, why = pasteWindow("")
        eq(ok, nil)
        eq(why, 'window "" not found')
    "#);
}

#[test]
fn paste_window_names_a_label_it_cannot_use() {
    let (lua, windows) = setup();
    windows.borrow_mut().labels.insert("title".into(), Default::default());
    lua.load(
        r#"
        local ok, why = pasteWindow("title")
        eq(ok, nil)
        eq(why, 'window "title" is of type "label", which this function cannot use')
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn scroll_down_onto_the_last_line_follows_again() {
    run(r#"
        for i = 1, 10 do echo("mini", "line " .. i .. "\n") end
        scrollTo("mini", 2)
        eq(getScroll("mini"), 2)
        scrollDown("mini", getLastLineNumber("mini") - 2)
        echo("mini", "a\nb\n")
        eq(getScroll("mini"), getLastLineNumber("mini"))
    "#);
}

#[test]
fn scroll_down_past_the_end_follows_again() {
    run(r#"
        for i = 1, 10 do echo("mini", "line " .. i .. "\n") end
        scrollTo("mini", 2)
        scrollDown("mini", 100)
        echo("mini", "a\nb\n")
        eq(getScroll("mini"), getLastLineNumber("mini"))
    "#);
}

#[test]
fn scroll_up_by_a_negative_count_past_the_end_follows_again() {
    run(r#"
        for i = 1, 10 do echo("mini", "line " .. i .. "\n") end
        scrollTo("mini", 2)
        scrollUp("mini", -100)
        echo("mini", "a\nb\n")
        eq(getScroll("mini"), getLastLineNumber("mini"))
    "#);
}
