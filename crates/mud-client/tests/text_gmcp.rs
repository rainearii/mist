//! GMCP as text, which only the plain SSH shell may carry.
use mud_client::{Session, Transport};
use std::path::Path;

const VITALS: &[u8] = b"You wait.\r\n> \x1b_tsu-gmcp Char.Vitals {\"hp\":5}\x1b\\\nNorth.\r\n";

fn session(transport: Transport) -> Session {
    let mut s = Session::new("test", Path::new(".")).unwrap();
    s.connect_with_transport("thebigwave.net", 22, transport);
    s.lua
        .load(
            r#"
            seen, enabled = 0, 0
            registerAnonymousEventHandler("gmcp.Char.Vitals", function() seen = seen + 1 end)
            registerAnonymousEventHandler("sysProtocolEnabled", function(_, n) if n == "GMCP" then enabled = enabled + 1 end end)
        "#,
        )
        .exec()
        .unwrap();
    s
}

fn number(s: &Session, code: &str) -> i64 {
    s.lua.load(code).eval().unwrap()
}

#[test]
fn the_shell_reads_messages_and_shows_no_blank_line() {
    for size in [1, 7, VITALS.len()] {
        let mut s = session(Transport::SshShell);
        let mut text = String::new();
        for part in VITALS.chunks(size) {
            s.receive(part).unwrap();
            text.push_str(&s.take_display());
        }
        assert_eq!(text, "You wait.\n> North.\n", "{size}");
        assert_eq!(number(&s, "return gmcp.Char.Vitals.hp"), 5);
        assert_eq!((number(&s, "return seen"), number(&s, "return enabled")), (1, 1));
        assert!(s.gmcp_as_text());
        // Nothing goes back: a shell would read a GMCP frame as typing.
        s.lua.load(r#"sendGMCP("Core.Ping")"#).exec().unwrap();
        assert_eq!(s.take_output(), b"");
        s.disconnect();
        assert!(!s.gmcp_as_text());
    }
}

#[test]
fn no_other_connection_reads_them() {
    for transport in [Transport::Telnet, Transport::Tls, Transport::SshSubsystem] {
        let mut s = session(transport);
        s.receive(VITALS).unwrap();
        assert!(!s.gmcp_as_text(), "{transport:?}");
        assert_eq!(number(&s, "return seen"), 0, "{transport:?}");
    }
}

#[test]
fn neither_scripts_nor_a_switched_off_setting_can_use_the_route() {
    let mut s = session(Transport::SshShell);
    s.lua
        .load(r#"feedTriggers("\27_tsu-gmcp Char.Vitals {\"hp\":5}\27\\\n")"#)
        .exec()
        .unwrap();
    s.receive(b"North.\r\n").unwrap();
    assert_eq!(number(&s, "return seen"), 0);
    s.lua.load(r#"setConfig("enableGMCP", false)"#).exec().unwrap();
    s.receive(VITALS).unwrap();
    assert_eq!(number(&s, "return seen"), 0);
    assert!(!s.gmcp_as_text());
}

#[test]
fn a_shell_that_negotiated_gmcp_keeps_using_it() {
    let mut s = session(Transport::SshShell);
    s.receive(b"\xff\xfb\xc9").unwrap();
    s.take_output();
    s.receive(VITALS).unwrap();
    assert_eq!(number(&s, "return seen"), 0);
    s.lua.load(r#"sendGMCP("Core.Ping")"#).exec().unwrap();
    assert!(s.take_output().starts_with(b"\xff\xfa\xc9Core.Ping"));
}

#[test]
fn a_package_offer_or_sign_in_message_is_refused() {
    let mut s = session(Transport::SshShell);
    s.lua
        .load(r#"registerAnonymousEventHandler("gmcp.Client", function() seen = seen + 1 end)"#)
        .exec()
        .unwrap();
    for body in [
        r#"Client.GUI {"version":"1","url":"https://game.test/a.mpackage"}"#,
        r#"Char.Login.Default {"type":["password-credentials"]}"#,
    ] {
        s.receive(format!("\x1b_tsu-gmcp {body}\x1b\\\n").as_bytes()).unwrap();
    }
    assert!(s.package_offers.is_empty());
    assert_eq!(number(&s, "return seen"), 0);
    assert_eq!(s.take_display(), "");
    assert_eq!(s.take_output(), b"");
}

#[test]
fn a_closed_connection_still_says_how_it_was_made() {
    for transport in [
        Transport::Telnet,
        Transport::Tls,
        Transport::SshShell,
        Transport::SshSubsystem,
    ] {
        let mut s = session(transport);
        s.disconnect();
        assert_eq!(s.profile.automation.borrow().transport, transport);
        assert!(!s.gmcp_as_text());
        // Scripts ask about the connection, and there is none.
        let now: String = s.lua.load("return (getConnectionTransport())").eval().unwrap();
        assert_eq!(now, "none");
    }
}
