use mud_client::{snapshot, Session};

fn setup() -> Session {
    let mut s = Session::new("links", ".".as_ref()).unwrap();
    s.connect("example.invalid", 4000);
    s.receive(b"\xff\xfb\x5b").unwrap();
    s.take_output();
    s
}

fn links(s: &Session) -> Vec<(String, String)> {
    snapshot::lines(s)
        .into_iter()
        .flatten()
        .filter_map(|span| {
            let uri = span.uri?;
            assert!(span.link.is_none() && span.link_index == 0 && span.suggestion.is_none());
            Some((span.text, uri))
        })
        .collect()
}

#[test]
fn explicit_links_preserve_labels_without_sending_or_substituting() {
    let mut s = setup();
    s.lua
        .load("tempRegexTrigger('Pier', function() seen=line end)")
        .exec()
        .unwrap();
    for b in b"<A href='https://ignored.org/'>Open</A> \x1b[4z<A HINT='not real' HREF = 'https://game.example/Pier?a=1&amp;b=2'><B>Pier&amp;Sea</B></A> Away\n"{
        s.receive(&[*b]).unwrap();
    }
    assert_eq!(s.take_display(), "Open Pier&Sea Away\n");
    assert_eq!(s.lua.globals().get::<String>("seen").unwrap(), "Open Pier&Sea Away");
    assert_eq!(
        links(&s),
        [("Pier&Sea".into(), "https://game.example/Pier?a=1&b=2".into())]
    );
    assert!(s.take_output().is_empty());
    s.receive(b"\xff\xfb\x01").unwrap();
    assert!(links(&s).is_empty());
    s.disconnect();
    assert!(links(&s).is_empty());
}

#[test]
fn malformed_concealed_and_overlapping_links_cannot_inherit_actions() {
    let mut s = setup();
    s.receive(b"\x1b[6z<A href='file:///x'>file</A><A href='https://a' href='http://b'>dup</A>\n\x1b[8m<A https://secret>\x1b[0mvisible</A><A http://good>\x1b[8mhidden\x1b[0m</A>\n").unwrap();
    assert!(links(&s).is_empty());
    s.receive(b"\x1b]8;;http://outer\x07<A href='javascript:x'>bad</A><SEND href='north'>move</SEND><A http://inner/>map</A>outer\x1b]8;;\x07\n").unwrap();
    assert_eq!(
        links(&s),
        [
            ("map".into(), "http://inner/".into()),
            ("outer".into(), "http://outer".into())
        ]
    );
}

#[test]
fn reset_prompt_break_and_line_end_close_the_active_anchor() {
    let mut s = setup();
    s.receive(b"\x1b[6z<A 'https://a'>a<br>b<A 'https://b'>c&newline;d<A 'https://c'>e\xff\xf9f<A 'https://d'>g\nh<A 'https://e'>i<reset>j<A 'https://f'>k\x1b[3zl\n").unwrap();
    assert_eq!(
        links(&s).into_iter().map(|(label, _)| label).collect::<String>(),
        "acegik"
    );
}
