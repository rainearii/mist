use mud_client::Session;

#[test]
fn matchers_get_the_newline_but_console_text_colors_and_line_do_not() {
    let home = tempfile::tempdir().unwrap();
    let mut session = Session::new("test", home.path()).unwrap();
    session.connect("example.invalid", 4000);
    session
        .lua
        .load(
            r##"
        tempRegexTrigger([[^tag red\n$]], function() actualLine = line end)
        tempAnsiColorTrigger(1, -1, function() colored = matches[1] end)
        assert(tempComplexRegexTrigger("paint", [[^tag ([^(]+)]], function() captured = matches[2] end,
                                      0,0,0,0,0,"#123456",0,0,0,0))
    "##,
        )
        .exec()
        .unwrap();
    session.receive(b"tag \x1b[31mred\x1b[0m\n").unwrap();
    session
        .lua
        .load(
            r#"
        assert(actualLine == "tag red")
        assert(colored == "red")
        assert(captured == "red\n")
    "#,
        )
        .exec()
        .unwrap();
    let windows = session.profile.windows.borrow();
    let row = &windows.main.buffer.lines[0];
    assert_eq!(row.text_string(), "tag red");
    let highlight = mud_core::Color::rgb(0x12, 0x34, 0x56);
    assert!(row.format[4..7].iter().all(|cell| cell.fg == highlight));
}

#[test]
fn an_empty_console_row_counts_towards_a_stay_open_window() {
    let home = tempfile::tempdir().unwrap();
    let session = Session::new("test", home.path()).unwrap();
    session
        .lua
        .load(
            r#"
        local seen = {}
        assert(tempComplexRegexTrigger("repeat", "^go$", function()
            table.insert(seen, line)
        end, 0,0,0,0,0,0,0,0,2,0))
        feedTriggers("go\n\nnext\nlast\n")
        assert(table.concat(seen, ",") == "go,,next")
    "#,
        )
        .exec()
        .unwrap();
}
