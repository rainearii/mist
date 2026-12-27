use mud_client::{snapshot, Session};
use mud_core::{Attr, Color};

fn session() -> Session {
    let mut s = Session::new("elements", ".".as_ref()).unwrap();
    s.connect("example.invalid", 4000);
    s.receive(b"\xff\xfb\x5b").unwrap();
    s.take_output();
    s
}

#[test]
fn custom_styles_compile_once_and_restore_outer_formatting() {
    let mut s = session();
    s.lua
        .load(r#"tempRegexTrigger("^Storm", function() seen=line end)"#)
        .exec()
        .unwrap();
    let wire = "\x1b[4z<!ELEMENT Gale_1 '<B><Color FORE=\"#123456\" BACK=navy><U>' OPEN>\
                <I><GALE_1>St<c red>or</c>m</gale_1>!</I>.\n";
    for byte in wire.bytes() {
        s.receive(&[byte]).unwrap();
    }
    assert_eq!(s.take_display(), "Storm!.\n");
    assert_eq!(s.lua.globals().get::<String>("seen").unwrap(), "Storm!.");
    let w = s.profile.windows.borrow();
    let cells = &w.main.buffer.lines[0].format;
    for (i, cell) in cells[..5].iter().enumerate() {
        assert!(cell.flags.contains(Attr::BOLD | Attr::UNDERLINE | Attr::ITALIC));
        assert_eq!(cell.bg, Color::rgb(0, 0, 128));
        assert_eq!(
            cell.fg,
            if (2..4).contains(&i) {
                Color::rgb(255, 0, 0)
            } else {
                Color::rgb(0x12, 0x34, 0x56)
            }
        );
    }
    assert!(cells[5].flags.contains(Attr::ITALIC));
    assert!(!cells[5].flags.intersects(Attr::BOLD | Attr::UNDERLINE));
    assert!(!cells[6].flags.contains(Attr::ITALIC));
}

#[test]
fn secure_only_by_default_and_scoped_to_mxp_session() {
    let mut s = session();
    s.receive(b"<!EL x '<u>' OPEN><x>0</x>\n\x1b[4z<!EL X '<u>'><x>1</x>\n\x1b[1z<x>2</x>\n")
        .unwrap();
    assert_eq!(s.take_display(), "<x>0</x>\n<x>1</x>\n2\n");
    s.receive(b"\x1b[4z<!EL x '<i>' OPEN><!EL x DELETE><x>3</x>\n\x1b[2z<x>4</x>\n\x1b[3z<x>5</x>\n")
        .unwrap();
    assert_eq!(s.take_display(), "3\n<x>4</x>\n<x>5</x>\n");
    s.receive(b"\x1b[1z<!EL x '<u>' OPEN><x>6<!EL x DELETE></x>7<x>\n")
        .unwrap();
    assert_eq!(s.take_display(), "67<x>\n");
    assert!(!s.profile.windows.borrow().main.buffer.lines[6].format[1]
        .flags
        .contains(Attr::UNDERLINE));
    s.receive(b"\x1b[1z<!EL y '<b>' OPEN>\xff\xfc\x5b\xff\xfb\x5b<y>\n")
        .unwrap();
    assert_eq!(s.take_display(), "<y>\n");
}

#[test]
fn templates_cannot_emit_actions_recurse_or_partially_replace_a_style() {
    let mut s = session();
    s.receive(b"\x1b[6z<!EL x '<i>'><!EL b '<s>'><b>1</b>\n").unwrap();
    for invalid in [
        "<send href=quit>",
        "<a href=https://example.org>",
        "<x>",
        "<br>",
        "literal",
        "<c &color;>",
        "<reset>",
        "<user>",
    ] {
        s.receive(format!("<!EL x '<u>{invalid}'><x>2</x>\n").as_bytes())
            .unwrap();
    }
    assert_eq!(s.take_display(), format!("1\n{}", "2\n".repeat(8)));
    assert!(s.take_output().is_empty());
    assert!(snapshot::lines(&s)
        .into_iter()
        .flatten()
        .all(|span| span.suggestion.is_none()));
    let w = s.profile.windows.borrow();
    let lines = &w.main.buffer.lines;
    assert!(lines[0].format[0].flags.contains(Attr::BOLD));
    for row in lines.iter().skip(1).take(8) {
        assert!(row.format[0].flags.contains(Attr::ITALIC));
        assert!(!row.format[0].flags.contains(Attr::UNDERLINE));
    }
}

#[test]
fn bound_definitions_and_template_depth_but_allow_replacement_and_deletion_at_capacity() {
    let mut s = session();
    s.receive(b"\x1b[6z<!EL deep '<b><b><b><b><b><b><b><b><b>'><deep>\n")
        .unwrap();
    for i in 0..129 {
        s.receive(format!("<!EL t{i} '<b>'>").as_bytes()).unwrap();
    }
    s.receive(b"<t127>a</t127><t128>\n<!EL t127 '<i>'><t127>b</t127><!EL t0 DELETE><!EL t128 '<b>'><t128>c</t128>\n")
        .unwrap();
    assert_eq!(s.take_display(), "<deep>\na<t128>\nbc\n");
    assert!(s.profile.windows.borrow().main.buffer.lines[2].format[0]
        .flags
        .contains(Attr::ITALIC));
}

#[test]
fn declared_colour_attributes_bind_per_tag_and_restore_nested_values() {
    let mut s = session();
    let wire = "\x1b[4z<!EL role '<b><c fore=\"&Ink;\" back=&paper;>' ATT='ink=red paper=navy' OPEN>\
                <Role>A<role #abc white>B</role>C</role><ROLE paper = 'LIME' INK=#123456>D</role>\
                <role ink=unknown>E</role>F\n";
    for byte in wire.bytes() {
        s.receive(&[byte]).unwrap();
    }
    assert_eq!(s.take_display(), "ABCDEF\n");
    let w = s.profile.windows.borrow();
    let cells = &w.main.buffer.lines[0].format;
    for i in [0, 2, 4] {
        assert_eq!(cells[i].fg, Color::rgb(255, 0, 0));
        assert_eq!(cells[i].bg, Color::rgb(0, 0, 128));
    }
    assert_eq!(cells[1].fg, Color::rgb(170, 187, 204));
    assert_eq!(cells[1].bg, Color::rgb(255, 255, 255));
    assert_eq!(cells[3].fg, Color::rgb(0x12, 0x34, 0x56));
    assert_eq!(cells[3].bg, Color::rgb(0, 255, 0));
    assert!(cells[..5].iter().all(|c| c.flags.contains(Attr::BOLD)));
    assert!(!cells[5].flags.contains(Attr::BOLD));
}

#[test]
fn colour_slots_cannot_expand_commands_or_replace_definitions_with_bad_declarations() {
    let mut s = session();
    s.receive(b"\x1b[6z<!EL tone '<i><c &ink;>' ATT=ink>").unwrap();
    for invalid in [
        "ATT='ink ink'",
        "ATT='ink=#1234'",
        "ATT='different'",
        "ATT='ink a b c d e f g h i j k l m n o p'",
    ] {
        s.receive(format!("<!EL tone '<u><c &ink;>' {invalid}>").as_bytes())
            .unwrap();
    }
    s.receive(b"<c blue><tone ink='<send href=quit>'>a</tone><tone>b</tone><tone red>c</tone></c>\n")
        .unwrap();
    assert_eq!(s.take_display(), "abc\n");
    assert!(s.take_output().is_empty());
    assert!(snapshot::lines(&s)
        .into_iter()
        .flatten()
        .all(|span| span.suggestion.is_none()));
    let w = s.profile.windows.borrow();
    let cells = &w.main.buffer.lines[0].format;
    assert_eq!(cells[0].fg, Color::rgb(0, 0, 255));
    assert_eq!(cells[1].fg, Color::rgb(0, 0, 255));
    assert_eq!(cells[2].fg, Color::rgb(255, 0, 0));
    assert!(cells[..3].iter().all(|c| c.flags.contains(Attr::ITALIC)));
}

#[test]
fn separate_attribute_lists_bind_colours_by_name_and_do_not_restyle_open_frames() {
    let mut s = session();
    let wire = b"\x1b[4z<!EL badge '<b><c &ink; &paper;>' OPEN>\
                <!AT badge ink=white paper=white><badge>pending</badge>\n\
                \x1b[4z<!ATTLIST BADGE 'paper=navy ink=RED'>\
                <badge>A<badge lime #abc>B</badge>\
                \x1b[4z<!AT badge ink=cyan paper=yellow>C</badge>\
                <badge>D</badge><badge blue black>E</badge>F\n";
    for byte in wire {
        s.receive(&[*byte]).unwrap();
    }
    assert_eq!(s.take_display(), "<badge>pending</badge>\nABCDEF\n");
    let w = s.profile.windows.borrow();
    let cells = &w.main.buffer.lines[1].format;
    for i in [0, 2] {
        assert_eq!(cells[i].fg, Color::rgb(255, 0, 0));
        assert_eq!(cells[i].bg, Color::rgb(0, 0, 128));
    }
    assert_eq!(cells[1].fg, Color::rgb(170, 187, 204));
    assert_eq!(cells[1].bg, Color::rgb(0, 255, 0));
    assert_eq!(cells[3].fg, Color::rgb(0, 255, 255));
    assert_eq!(cells[3].bg, Color::rgb(255, 255, 0));
    assert_eq!(cells[4].fg, Color::rgb(0, 0, 255));
    assert_eq!(cells[4].bg, Color::BLACK);
    assert!(cells[..5].iter().all(|cell| cell.flags.contains(Attr::BOLD)));
    assert!(!cells[5].flags.contains(Attr::BOLD));
}

#[test]
fn invalid_lists_leave_active_styles_unchanged_and_pending_styles_expire() {
    let mut s = session();
    s.receive(
        b"\x1b[6z<!EL tone '<i><c &ink;>' ATT='ink=blue'>\
        <!AT tone 'ink=red ink=white'><tone>a</tone>\
        <!EL tone '<u><c &ink; &paper;>'><!AT tone ink=lime><tone>b</tone>\
        <!AT tone ink=lime paper='<send href=quit>'><tone>c</tone>\
        <!AT tone ink=lime paper=red><tone>d</tone>\n\
        <!EL gone '<c &ink;>'><!EL gone DELETE><!AT gone ink=red><gone>\n\
        <!EL gone '<c &ink;>'>\x1b[3z\x1b[1z<!AT gone ink=red><gone>\n",
    )
    .unwrap();
    assert_eq!(s.take_display(), "abcd\n<gone>\n<gone>\n");
    assert!(s.take_output().is_empty());
    assert!(snapshot::lines(&s)
        .into_iter()
        .flatten()
        .all(|span| span.suggestion.is_none()));
    let w = s.profile.windows.borrow();
    let cells = &w.main.buffer.lines[0].format;
    for cell in &cells[..3] {
        assert_eq!(cell.fg, Color::rgb(0, 0, 255));
        assert!(cell.flags.contains(Attr::ITALIC));
    }
    assert_eq!(cells[3].fg, Color::rgb(0, 255, 0));
    assert!(cells[3].flags.contains(Attr::UNDERLINE));
}

#[test]
fn secure_custom_send_is_a_reviewable_suggestion_only() {
    let mut s = session();
    let wire = "\x1b[4z<!EL Item '<SEND HREF=\"Look &ID;|Take &id; &text;\">' ATT='id'>\
                <item 13>open</item>\n\
                \x1b[1z<Item ID='Blue Gem'>Here</iTEM>! <item 9>There</item>\n";
    for byte in wire.bytes() {
        s.receive(&[byte]).unwrap();
    }
    assert_eq!(s.take_display(), "<item 13>open</item>\nHere! There\n");
    assert!(s.take_output().is_empty());
    let choices: Vec<_> = snapshot::lines(&s)
        .into_iter()
        .flatten()
        .filter_map(|span| span.suggestion.map(|(_, cmds)| cmds))
        .collect();
    assert_eq!(
        choices,
        [["Look Blue Gem", "Take Blue Gem Here"], ["Look 9", "Take 9 There"]]
    );
}

#[test]
fn unsafe_or_oversize_custom_send_expansions_stay_inert() {
    let mut s = session();
    s.receive(b"\x1b[6z<!EL item '<send href=\"Take &id;\">' ATT=id>")
        .unwrap();
    for args in [
        "",
        "a|b",
        "&text;",
        "'<send quit>'",
        "id=one id=two",
        "unknown=x",
        "x\u{202e}y",
        &"z".repeat(252),
    ] {
        s.receive(format!("<item {args}>Here</item>\n").as_bytes()).unwrap();
    }
    s.receive(
        b"<!EL bad '<send href=\"Take &id;\">' ATT=id OPEN><bad 5>invalid</bad>\n\
        <!EL item DELETE><item 5>gone</item>\n",
    )
    .unwrap();
    assert!(snapshot::lines(&s)
        .into_iter()
        .flatten()
        .all(|span| span.suggestion.is_none()));
    assert!(s.take_output().is_empty());
}

#[test]
fn secure_custom_send_binds_defaults_only_after_valid_declarations() {
    let mut s = session();
    let wire = "\x1b[6z<!EL item '<send href=\"Look &ID;\">' ATT='id=Blue'>\
                <item>old</item>\n\
                <!EL item '<send href=\"Take &id; from &bag;\">'>\
                <!ATTLIST item 'id=Red'><item>still old</item>\n\
                <!ATTLIST ITEM 'Bag=Pack ID=\"Blue Gem\"'><item>new</item>\n\
                <item Chest>positional</item><item id=Gold>named</item>\n\
                <!ATTLIST item 'id bag=Vault'><item Coin>reordered</item>\n\
                <item>missing</item>\n";
    for byte in wire.bytes() {
        s.receive(&[byte]).unwrap();
    }
    let choices: Vec<_> = snapshot::lines(&s)
        .into_iter()
        .flatten()
        .filter_map(|span| span.suggestion.map(|(_, cmds)| cmds))
        .collect();
    assert_eq!(
        choices,
        [
            ["Look Blue"],
            ["Look Blue"],
            ["Take Blue Gem from Pack"],
            ["Take Blue Gem from Chest"],
            ["Take Gold from Pack"],
            ["Take Coin from Vault"]
        ]
    );
    assert!(s.take_output().is_empty());
}

#[test]
fn custom_send_rejects_unsafe_defaults_and_explicit_invalid_values() {
    let mut s = session();
    s.receive(b"\x1b[6z<!EL item '<send href=\"Take &id;\">'>").unwrap();
    for value in ["x|quit", "&text;", "x\u{202e}y", "''", "x ID=y"] {
        s.receive(format!("<!ATTLIST item \"id={value}\"><item>bad</item>\n").as_bytes())
            .unwrap();
    }
    s.receive(
        b"<!ATTLIST item 'id=Default'><item id=''>empty</item><item x|y>bad</item>\n\
        <!EL other '<send href=\"Take &id;\">' ATT='id=a|quit'><other>bad</other>\n\
        \x1b[0z<item>open</item>\n",
    )
    .unwrap();
    assert!(snapshot::lines(&s)
        .into_iter()
        .flatten()
        .all(|span| span.suggestion.is_none()));
    assert!(s.take_output().is_empty());
}

#[test]
fn mixed_send_restores_style_and_keeps_review_on_the_label_only() {
    let mut s = session();
    let wire = "\x1b[6z<!EL Loot '<B><SEND HREF=\"Take &id;|Look &text;\"><C red>' ATT=id>\
                <I><Loot 12>Gem</loot>!</I>.\n\
                <!EL Loot '<SEND HREF=\"View &id;\"><U>'><!AT loot id=Map>\
                <Loot>Here</Loot>!\n";
    for byte in wire.bytes() {
        s.receive(&[byte]).unwrap();
    }
    assert_eq!(s.take_display(), "Gem!.\nHere!\n");
    assert!(s.take_output().is_empty());
    let choices: Vec<_> = snapshot::lines(&s)
        .into_iter()
        .flatten()
        .filter_map(|span| span.suggestion.map(|(_, cmds)| cmds))
        .collect();
    assert_eq!(choices.len(), 2);
    assert_eq!(choices[0], ["Take 12", "Look Gem"]);
    assert_eq!(choices[1], ["View Map"]);
    let w = s.profile.windows.borrow();
    let lines = &w.main.buffer.lines;
    let first = &lines[0].format;
    assert!(first[0].flags.contains(Attr::BOLD | Attr::ITALIC));
    assert_eq!(first[0].fg, Color::rgb(255, 0, 0));
    assert!(first[3].flags.contains(Attr::ITALIC));
    assert!(!first[3].flags.contains(Attr::BOLD));
    assert_eq!(first[3].mxp_send, 0);
    assert!(!first[4].flags.contains(Attr::ITALIC));
    assert!(lines[1].format[0].flags.contains(Attr::UNDERLINE));
    assert!(!lines[1].format[4].flags.contains(Attr::UNDERLINE));
}

#[test]
fn mixed_send_is_secure_atomic_and_cancels_on_unbalanced_style_close() {
    let mut s = session();
    s.receive(b"\x1b[6z<!EL old '<i>'>").unwrap();
    for (body, flags) in [
        ("<b><send href=\"Take &id;\">", "ATT=id OPEN"),
        ("<send href=\"Take &id;\"><send href=\"Use &id;\">", "ATT=id"),
        ("<b><send href=\"Take &id;\"><br>", "ATT=id"),
        ("<b><send href=\"Take &id;\"><c &missing;>", "ATT=id"),
        ("<b><b><b><b><b><b><b><b><b><send href=\"Take &id;\">", "ATT=id"),
    ] {
        s.receive(format!("<!EL old '{body}' {flags}><old 5>a</old>\n").as_bytes())
            .unwrap();
    }
    s.receive(
        b"<!EL loot '<b><send href=\"Take &id; &text;\">' ATT=id>\
                <i><loot 7>Gem</i>outer</loot>\n\
                <loot a|b>unsafe</loot>\n\
                \x1b[0z<loot 7>open</loot>\n",
    )
    .unwrap();
    assert!(snapshot::lines(&s)
        .into_iter()
        .flatten()
        .all(|span| span.suggestion.is_none()));
    assert!(s.take_output().is_empty());
    let w = s.profile.windows.borrow();
    let lines = &w.main.buffer.lines;
    for line in lines.iter().take(5) {
        assert!(line.format[0].flags.contains(Attr::ITALIC));
        assert!(!line.format[0].flags.contains(Attr::BOLD));
    }
    assert!(!lines[5].format[3].flags.intersects(Attr::BOLD | Attr::ITALIC));
    assert_eq!(lines[5].format[3].mxp_send, 0);
    assert!(!lines[6].format[0].flags.contains(Attr::BOLD));
}

#[test]
fn mixed_send_resolves_colours_and_commands_together() {
    let mut s = session();
    let wire =
        "\x1b[6z<!EL loot '<C &ink; &paper;><SEND HREF=\"Take &id;|Look &text;\"><B>' ATT='id ink=Red paper=navy'>\
                <loot Gem>A</loot>!\n\
                <!AT loot 'paper=black id ink'><loot ink=#abc id=Coin>B</loot>\n\
                <!AT loot 'id ink'><loot white Key Blue>C</loot>\n\
                <loot id=Key ink=unknown>D</loot><loot id=Key>E</loot>\n\
                <!EL view '<send href=\"View &text;\"><C &shade;>'><!AT view shade=red><view>Map</view>\n";
    for byte in wire.bytes() {
        s.receive(&[byte]).unwrap();
    }
    assert!(s.take_output().is_empty());
    let choices: Vec<_> = snapshot::lines(&s)
        .into_iter()
        .flatten()
        .filter_map(|span| span.suggestion.map(|(_, cmds)| cmds))
        .collect();
    assert_eq!(
        choices,
        [
            vec!["Take Gem", "Look A"],
            vec!["Take Coin", "Look B"],
            vec!["Take Key", "Look C"],
            vec!["View Map"]
        ]
    );
    let w = s.profile.windows.borrow();
    let lines = &w.main.buffer.lines;
    let cell = |i: usize| &lines[i].format[0];
    assert_eq!(cell(0).fg, Color::rgb(255, 0, 0));
    assert_eq!(cell(0).bg, Color::rgb(0, 0, 128));
    assert!(!lines[0].format[1].flags.contains(Attr::BOLD));
    assert_eq!(cell(1).fg, Color::rgb(170, 187, 204));
    assert_eq!(cell(2).bg, Color::rgb(255, 255, 255));
    assert!(!cell(3).flags.contains(Attr::BOLD));
}
