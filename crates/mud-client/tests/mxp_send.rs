use mud_client::{snapshot, Session};

fn suggestions(s: &Session) -> Vec<Vec<String>> {
    snapshot::lines(s)
        .into_iter()
        .flatten()
        .filter_map(|span| span.suggestion.map(|(_, choices)| choices))
        .collect()
}

#[test]
fn send_events_are_data_only_and_skip_hidden_input() {
    let mut s = Session::new("events", ".".as_ref()).unwrap();
    s.connect("example.invalid", 4000);
    s.lua
        .load(
            r#"
        calls=0
        registerAnonymousEventHandler("mxp.send",function()
            calls=calls+1
            assert(next(mxp.send.actions)==nil)
        end)
    "#,
        )
        .exec()
        .unwrap();
    s.receive(b"\xff\xfb\x5b\x1b[6z<SEND href='look &text;'>north</SEND>\n")
        .unwrap();
    s.lua.load("assert(calls==1 and mxp.send.text=='north' and mxp.send.href=='look north' and next(mxp.send.actions)==nil)").exec().unwrap();
    s.receive(b"<SEND>\x1b[8mhidden\x1b[0m</SEND>\n").unwrap();
    s.receive(b"<!ELEMENT signal FLAG='signal' ATT='where'>\x1b[8m<signal hidden>\x1b[0m\n")
        .unwrap();
    s.receive(b"\xff\xfb\x01<SEND>private</SEND><signal private>\n<SEND>more")
        .unwrap();
    s.receive(b"\xff\xfc\x01public</SEND>\n").unwrap();
    s.receive(b"\xff\xfb\x01<signal private\xff\xfc\x01>\n").unwrap();
    s.lua.load("assert(mxp.signal==nil)").exec().unwrap();
    s.lua
        .load("assert(calls==1 and mxp.send.text=='north')")
        .exec()
        .unwrap();
}

#[test]
fn suggestions_require_secure_tags_and_a_live_visible_connection() {
    let mut s = Session::new("send", ".".as_ref()).unwrap();
    s.connect("example.invalid", 4000);
    s.receive(b"\xff\xfb\x5b").unwrap();
    s.take_output();
    s.receive(b"<send href='bad'>open</send>\n\x1b[1z\x1b[8m<send href='secret'>hidden</send>\x1b[0m\n")
        .unwrap();
    assert!(suggestions(&s).is_empty());
    for b in b"\x1b[1z<SEND HREF='Look Here|Take Key' HINT='hi'>choice</SEND> plain\n" {
        s.receive(&[*b]).unwrap();
    }
    assert_eq!(suggestions(&s), [["Look Here", "Take Key"]]);
    assert!(s.take_output().is_empty());
    s.receive(b"\xff\xfb\x01").unwrap();
    assert!(suggestions(&s).is_empty());
    s.receive(b"\xff\xfc\x01").unwrap();
    assert_eq!(suggestions(&s).len(), 1);
    s.receive(b"\xff\xfc\x5b").unwrap();
    assert!(suggestions(&s).is_empty());
    s.receive(b"\xff\xfb\x5b\x1b[1z<send 'new'>action</send>\n").unwrap();
    assert_eq!(suggestions(&s), [["new"]]);
    s.disconnect();
    assert!(suggestions(&s).is_empty());
}

#[test]
fn label_substitution_requires_a_complete_visible_label() {
    let mut s = Session::new("send", ".".as_ref()).unwrap();
    s.connect("example.invalid", 4000);
    s.receive(b"\xff\xfb\x5b\x1b[6z<send>North").unwrap();
    assert!(suggestions(&s).is_empty());
    s.receive(b"</send> <send href='get &text;|look &text;'>Golden Key</send>\n")
        .unwrap();
    let choices = suggestions(&s);
    assert_eq!(choices[0], ["North"]);
    assert_eq!(choices[1], ["get Golden Key", "look Golden Key"]);
    s.receive(b"<send>public\x1b[8mprivate\x1b[0m</send>\n<send>a|b</send>\n<send>partial<br>more</send>\n")
        .unwrap();
    assert_eq!(suggestions(&s), choices);
}

#[test]
fn temporary_secure_version_does_not_enable_the_next_tag() {
    let mut s = Session::new("send", ".".as_ref()).unwrap();
    s.connect("example.invalid", 4000);
    s.receive(b"\xff\xfb\x5b").unwrap();
    s.take_output();
    s.receive(b"\x1b[4z<VERSION>test<VERSION><SEND href='quit'>x</SEND>\n")
        .unwrap();
    assert_eq!(s.take_display(), "test<VERSION><SEND href='quit'>x</SEND>\n");
    assert!(suggestions(&s).is_empty());
    assert!(s.take_output().is_empty());
}
