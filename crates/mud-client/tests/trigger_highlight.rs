use mud_client::Session;

#[test]
fn a_later_highlight_tracks_edits_before_and_inside_its_capture() {
    let home = tempfile::tempdir().unwrap();
    let mut session = Session::new("test", home.path()).unwrap();
    session.connect("example.invalid", 4000);
    session
        .lua
        .load(
            r##"
        tempRegexTrigger("^tag red orc$", function()
            assert(selectString("tag", 1) >= 0)
            replace("x")
            deselect()
            assert(selectString("red", 1) >= 0)
            replace("very red")
            deselect()
        end)
        assert(tempComplexRegexTrigger("paint", "(red orc)$", "", 0,0,0,0,0,"#123456","transparent",0,0,0))
        tempRegexTrigger("(red orc)$", function()
            assert(selectCaptureGroup(2) >= 0)
            assert(getSelection() == "very red orc")
            deselect()
        end)
    "##,
        )
        .exec()
        .unwrap();
    session.receive(b"tag red orc\n").unwrap();
    assert!(session.profile.automation.borrow().errors.is_empty());
    let windows = session.profile.windows.borrow();
    let row = &windows.main.buffer.lines[0];
    assert_eq!(String::from_utf16_lossy(&row.text), "x very red orc");
    let color = mud_core::Color::rgb(0x12, 0x34, 0x56);
    assert!(row.format[..2].iter().all(|cell| cell.fg != color));
    assert!(row.format[2..14].iter().all(|cell| cell.fg == color));
}
