use mud_client::Session;
use mud_core::{Attr, Color};

const WILL: &[u8] = b"\xff\xfb\x5b";
const WONT: &[u8] = b"\xff\xfc\x5b";

#[test]
fn only_the_regex_subject_omits_unpaired_surrogates() {
    let mut s = session();
    s.lua
        .load(
            r#"
        tempRegexTrigger("ab",function() seen=line end)
        tempTrigger("ab",function() literal=true end)
    "#,
        )
        .exec()
        .unwrap();
    s.receive(WILL).unwrap();
    s.receive(b"a&#xD800;b\na&#xfffd;b\n&#xd83d;&#xde03;\n").unwrap();
    assert_eq!(s.take_display(), "a�b\na�b\n😃\n");
    s.lua.load("assert(seen=='a�b' and not literal)").exec().unwrap();
}

fn session() -> Session {
    let mut s = Session::new("mxp", ".".as_ref()).unwrap();
    s.connect("example.invalid", 4000);
    s.lua
        .load(
            r#"
        events={}
        lines={}
        for _,e in ipairs({"sysProtocolEnabled","sysProtocolDisabled"}) do
            registerAnonymousEventHandler(e,function(name,p) if p=="MXP" then table.insert(events,name) end end)
        end
        tempRegexTrigger(".+",function() table.insert(lines,line) end)
    "#,
        )
        .exec()
        .unwrap();
    s
}

#[test]
fn nested_panels_and_tabs_share_their_parent_and_release_space() {
    let mut s = session();
    s.receive(WILL).unwrap();
    s.lua.load("width=getColumnCount('main')").exec().unwrap();
    s.receive(b"\x1b[6z<FRAME outer WIDTH=50%><DEST outer><FRAME child WIDTH=50%></DEST>\n")
        .unwrap();
    s.lua
        .load(
            r#"
        assert(getColumnCount("main")==width/2)
        assert(getColumnCount("child")<getColumnCount("outer"))
    "#,
        )
        .exec()
        .unwrap();
    s.receive(b"<FRAME a DOCK=outer ALIGN=client><FRAME b DOCK=outer ALIGN=client>\n")
        .unwrap();
    s.lua
        .load("assert(windowVisible('a') and not windowVisible('b'))")
        .exec()
        .unwrap();
    s.receive(b"<FRAME a ACTION=close>\n").unwrap();
    s.lua.load("assert(windowVisible('b'))").exec().unwrap();
    s.receive(b"<FRAME outer ACTION=close>\n").unwrap();
    s.lua
        .load("assert(getColumnCount('main')==width and not windowType('b') and not windowType('child'))")
        .exec()
        .unwrap();
}

#[test]
fn frame_ownership_count_and_remote_input_are_bounded() {
    let mut s = session();
    s.receive(WILL).unwrap();
    s.receive(b"\x1b[6z<FRAME tab><DEST tab>").unwrap();
    for _ in 0..256 {
        s.receive(&[b'x'; 8192]).unwrap();
    }
    s.receive(b"</DEST>\n").unwrap();
    {
        let w = s.profile.windows.borrow();
        let lines = &w.consoles["tab"].buffer.lines;
        assert_eq!(lines.iter().map(|r| r.text.len()).sum::<usize>(), 65_536);
    }
    s.receive(format!("<FRAME long TITLE='{}'>\n", "a".repeat(1024)).as_bytes())
        .unwrap();
    s.lua.load("assert(windowType('long') == nil)").exec().unwrap();
    for i in 1..=20 {
        s.receive(format!("<FRAME f{i}>\n").as_bytes()).unwrap();
    }
    s.lua
        .load(
            r#"
        assert(windowType("f19") == "miniconsole" and windowType("f20") == nil)
        assert(deleteMiniConsole("tab"))
        assert(createMiniConsole("tab",0,0,100,100))
        echo("tab","mine")
    "#,
        )
        .exec()
        .unwrap();
    s.receive(b"<DEST tab EOF>foreign</DEST><FRAME tab ACTION=close>\n")
        .unwrap();
    s.receive(WONT).unwrap();
    s.lua
        .load(
            r#"
        assert(windowType("f19")==nil)
        assert(getLines("tab",0,1)[1]=="mine")
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn negotiated_markup_precedes_triggers_and_preserves_styles_across_reads() {
    let wire = "<B>Sea <C FORE='#123456' BACK=lime>🌊&amp;</C></B><br>fish &#x1F41F; &lt;b&gt;\n";
    for step in [1, 2, 7, 128] {
        let mut s = session();
        s.receive(WILL).unwrap();
        assert_eq!(s.take_output(), b"\xff\xfd\x5b");
        let mut display = String::new();
        for part in wire.as_bytes().chunks(step) {
            s.receive(part).unwrap();
            display.push_str(&s.take_display());
        }
        assert_eq!(display, "Sea 🌊&\nfish 🐟 <b>\n");
        assert_eq!(
            s.lua.globals().get::<Vec<String>>("lines").unwrap(),
            ["Sea 🌊&", "fish 🐟 <b>"]
        );
        let model = s.profile.windows.borrow();
        let line = &model.main.buffer.lines[0];
        assert_eq!(line.format.len(), 7);
        assert!(line.format.iter().all(|cell| cell.flags.contains(Attr::BOLD)));
        for cell in &line.format[4..] {
            assert_eq!(cell.fg, Color::rgb(0x12, 0x34, 0x56));
            assert_eq!(cell.bg, Color::rgb(0, 255, 0));
        }
    }
}

#[test]
fn modes_negotiation_and_reconnect_are_scoped() {
    let mut s = session();
    s.receive(b"<B>plain</B>\n").unwrap();
    s.receive(WILL).unwrap();
    s.receive(b"\x1b[2").unwrap();
    s.receive(b"z<B>locked</B>\n<B>open</B>\n\x1b[7z&copy;\n&copy;\n\x1b[3z&copy;\n")
        .unwrap();
    s.receive(WONT).unwrap();
    s.receive(b"<B>off</B>\n").unwrap();
    assert_eq!(
        s.take_display(),
        "<B>plain</B>\n<B>locked</B>\nopen\n&copy;\n&copy;\n©\n<B>off</B>\n"
    );
    s.receive(WILL).unwrap();
    s.disconnect();
    s.connect("example.invalid", 4000);
    assert_eq!(
        s.lua.globals().get::<Vec<String>>("events").unwrap(),
        [
            "sysProtocolEnabled",
            "sysProtocolDisabled",
            "sysProtocolEnabled",
            "sysProtocolDisabled"
        ]
    );
    s.lua.load("setConfig('enableMXP',false)").exec().unwrap();
    s.receive(WILL).unwrap();
    assert_eq!(s.take_output(), b"\xff\xfe\x5b");
    s.receive(b"<b>off</b>\n").unwrap();
    assert_eq!(s.take_display(), "<b>off</b>\n");
}

#[test]
fn commands_are_inert_and_malformed_tokens_cannot_swallow_the_next_line() {
    let mut s = session();
    s.receive(WILL).unwrap();
    s.take_output();
    s.receive(b"<SEND href='quit > now'>visible</SEND><PASSWORD><USER><IMAGE src='foo'><A href='file:///x'>here</A>\n")
        .unwrap();
    s.receive(b"<HP> <c red\n&unterminated\n&#27;[31m\n\x1b[3m<u>safe</u>\n")
        .unwrap();
    assert_eq!(
        s.take_display(),
        "<SEND href='quit > now'>visible</SEND>here\n<HP> <c red\n&unterminated\n&#27;[31m\nsafe\n"
    );
    assert!(s.take_output().is_empty());
    let model = s.profile.windows.borrow();
    let line = &model.main.buffer.lines[4];
    assert!(line.format[0].flags.contains(Attr::ITALIC | Attr::UNDERLINE));
}

#[test]
fn nobr_consumes_one_network_newline_including_split_tokens() {
    let wire = "<B>AT&T<nobr>\r\nbold</B>\r\na<NOBR><br>b\nc\nx<NOBR>&unfinished\ny\nz\n";
    for step in [1, 2, 11, wire.len()] {
        let mut s = session();
        s.receive(WILL).unwrap();
        let mut display = String::new();
        for chunk in wire.as_bytes().chunks(step) {
            s.receive(chunk).unwrap();
            display.push_str(&s.take_display());
        }
        assert_eq!(display, "AT&Tbold\na\nbc\nx&unfinishedy\nz\n");
        assert_eq!(
            s.lua.globals().get::<Vec<String>>("lines").unwrap(),
            ["AT&Tbold", "a", "bc", "x&unfinishedy", "z"]
        );
        let model = s.profile.windows.borrow();
        assert!(model.main.buffer.lines[0]
            .format
            .iter()
            .all(|c| c.flags.contains(Attr::BOLD)));
        assert!(!model.main.buffer.lines[1].format[0].flags.contains(Attr::BOLD));
    }
}

#[test]
fn nobr_chains_commit_bounded_lines_without_dropping_text() {
    let mut s = session();
    s.receive(WILL).unwrap();
    let wire = "a<NOBR>\n".repeat(100_000);
    for part in wire.as_bytes().chunks(8192) {
        s.receive(part).unwrap();
    }
    let mut display = s.take_display();
    assert!(display.contains('\n'), "no line committed after 100,000 joins");
    s.receive(b"z\nnext\n").unwrap();
    display.push_str(&s.take_display());
    assert!(display.ends_with("z\nnext\n"));
    assert_eq!(display.replace('\n', ""), format!("{}znext", "a".repeat(100_000)));
}

#[test]
fn nobr_shares_the_entity_budget_until_the_joined_line_commits() {
    let mut s = session();
    s.receive(WILL).unwrap();
    let word = "A".repeat(256);
    let wire = format!("\x1b[1z<!EN x '{word}'>{}<NOBR>\n&x;\n&x;\n", "&x;".repeat(16));
    s.receive(wire.as_bytes()).unwrap();
    assert_eq!(s.take_display(), format!("{}&x;\n{word}\n", word.repeat(16)));
}

#[test]
fn nobr_resets_at_prompts_mode_reset_and_negotiation_boundaries() {
    let mut s = session();
    s.receive(b"plain<NOBR>\n").unwrap();
    s.receive(WILL).unwrap();
    s.receive(b"hp<NOBR>\xff\xf9a\nb<NOBR>\x1b[3z\nc\nx<NOBR>\x04y\nz<NOBR>")
        .unwrap();
    s.receive(WONT).unwrap();
    s.receive(WILL).unwrap();
    s.receive(b"\nend\n").unwrap();
    assert_eq!(s.take_display(), "plain<NOBR>\nhpa\nb\nc\nx\ny\nz\nend\n");
    assert!(s.profile.windows.borrow().main.buffer.lines[1].prompt);
    s.receive(b"before<NOBR>").unwrap();
    s.disconnect();
    s.connect("example.invalid", 4000);
    s.receive(WILL).unwrap();
    s.receive(b"after\nagain\n").unwrap();
    assert_eq!(s.take_display(), "after\nagain\n");
}

#[test]
fn nobr_restores_line_mode_and_finishes_actions_even_when_text_joins() {
    let mut s = session();
    s.receive(WILL).unwrap();
    s.take_output();
    s.receive(b"\x1b[1zstart<NOBR>\n<SEND href='look'>open</SEND>\n")
        .unwrap();
    s.receive(b"\x1b[6z<SEND>north<NOBR>\nwest</SEND>\n").unwrap();
    s.receive(b"<A href='https://game.example/'>a<NOBR>\nb</A>\n").unwrap();
    assert!(s.take_output().is_empty());
    let model = s.profile.windows.borrow();
    let lines = &model.main.buffer.lines;
    assert!(lines[0].text_string().starts_with("start"));
    assert!(lines[0].text_string().contains("open"));
    assert!(lines[0].format.iter().all(|c| c.mxp_send == 0));
    assert_eq!(lines[1].text_string(), "northwest");
    assert!(lines[1].format[5..].iter().all(|c| c.mxp_send == 0));
    assert_eq!(lines[2].text_string(), "ab");
    assert_ne!(lines[2].format[0].uri_hint, 0);
    assert_eq!(lines[2].format[1].uri_hint, 0);
}

#[test]
fn nobr_local_markup_never_joins_or_consumes_a_network_break() {
    let mut s = session();
    s.lua
        .load("setConfig('specialForceMXPProcessorOn',true)")
        .exec()
        .unwrap();
    s.receive(b"game<NOBR>").unwrap();
    s.lua
        .load(r#"assert(feedTriggers("local<nobr>\nnext\n"))"#)
        .exec()
        .unwrap();
    s.receive(b"\r\nserver\n").unwrap();
    let model = s.profile.windows.borrow();
    let rows = &model.main.buffer.lines;
    assert_eq!(rows[0].text_string(), "gamelocal");
    assert_eq!(rows[1].text_string(), "next");
    assert_eq!(rows[2].text_string(), "server");
}

#[test]
fn nobr_and_sbr_preserve_utf8_and_style_but_leave_locked_text_literal() {
    let mut s = session();
    s.receive(WILL).unwrap();
    for b in "<B>Café<sbr>naïve</B> AT&T<SBR>red\n\x1b[2z<NOBR><SBR>\nnew\n".as_bytes() {
        s.receive(&[*b]).unwrap();
    }
    assert_eq!(s.take_display(), "Café naïve AT&T red\n<NOBR><SBR>\nnew\n");
    let model = s.profile.windows.borrow();
    let row = &model.main.buffer.lines[0];
    assert!(row.format[4].flags.contains(Attr::BOLD));
    assert!(!row.format[10].flags.contains(Attr::BOLD));
}

#[test]
fn mxp_breaks_prompts_and_wrapped_prose_stay_in_order() {
    let mut s = session();
    s.lua
        .load("setConfig('undoServerWrap',true);setConfig('undoServerWrapWidth',20)")
        .exec()
        .unwrap();
    s.receive(WILL).unwrap();
    s.receive(b"<b>Light across the sea</b>\nsoftly.\nOne<br>Two&newline;<i>HP&gt;</i>\xff\xf9")
        .unwrap();
    assert_eq!(s.take_display(), "Light across the sea softly.\nOne\nTwo\nHP>");
    assert!(s.profile.windows.borrow().main.buffer.lines[3].prompt);
}

#[test]
fn live_config_and_local_feeds_do_not_reinterpret_literal_text() {
    let mut s = session();
    s.receive(WILL).unwrap();
    s.lua
        .load(
            r#"feedTriggers("<i>local</i>\n")
        setConfig("enableMXP",false)"#,
        )
        .exec()
        .unwrap();
    s.receive(b"<i>literal</i>\n").unwrap();
    s.lua.load("setConfig('enableMXP',true)").exec().unwrap();
    s.receive(b"\x1b[2z\x1b[4z<br><i>locked</i>\n<i>on</i>\n").unwrap();
    assert_eq!(
        s.lua.globals().get::<Vec<String>>("lines").unwrap(),
        ["<i>local</i>", "<i>literal</i>", "<i>locked</i>", "on"]
    );
}

#[test]
fn explicit_mxp_for_local_text_is_independent_of_wire_markup() {
    let mut s = session();
    s.lua
        .load("assert(setConfig('specialForceMXPProcessorOn', true))")
        .exec()
        .unwrap();
    s.receive(b"<b").unwrap();
    s.lua.load(r#"assert(feedTriggers("<i>fed</i>\n"))"#).exec().unwrap();
    s.receive(b">wire</b>\n").unwrap();
    s.lua
        .load(
            r#"assert(setConfig("specialForceMXPProcessorOn", false))
        assert(feedTriggers("<i>literal</i>\n"))"#,
        )
        .exec()
        .unwrap();
    assert_eq!(
        s.lua.globals().get::<Vec<String>>("lines").unwrap(),
        ["fed", "wire", "<i>literal</i>"]
    );
    assert!(s.take_output().is_empty());
}

#[test]
fn forced_local_mode_stays_secure_and_rules_are_separate_rows() {
    let mut s = session();
    s.lua
        .load(
            r#"
        assert(setConfig("specialForceMXPProcessorOn",true))
        assert(feedTriggers("\27[7z<B>first</B>\n"))
        assert(feedTriggers("\27[2z<I>second</I><HR>third\n"))
    "#,
        )
        .exec()
        .unwrap();
    let width = s.profile.windows.borrow().main.buffer.wrap_at;
    assert_eq!(
        s.lua.globals().get::<Vec<String>>("lines").unwrap(),
        vec![
            "first".to_owned(),
            "second".to_owned(),
            "-".repeat(width as usize),
            "third".to_owned()
        ]
    );
    s.receive(b"\x1b[2z<B>wire</B>\n").unwrap();
    assert_eq!(
        s.profile.windows.borrow().main.buffer.lines[4].text_string(),
        "<B>wire</B>"
    );
}

#[test]
fn mxp_rule_expansion_is_bounded_per_line() {
    let mut s = session();
    s.receive(WILL).unwrap();
    s.profile.windows.borrow_mut().main.buffer.wrap_at = 4096;
    s.receive(b"left<hr><hr><hr>right\n").unwrap();
    let lines = s.lua.globals().get::<Vec<String>>("lines").unwrap();
    assert_eq!(
        lines
            .iter()
            .filter(|s| s.starts_with('-'))
            .map(String::len)
            .sum::<usize>(),
        4096
    );
}
