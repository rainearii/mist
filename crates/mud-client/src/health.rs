//! What works on this connection, in words the player can act on.
use mud_client::{Session, Transport};
use mud_lua::automation::Outgoing;
use serde_json::{json, Value};

pub(crate) const TSUNAMI_SUBSYSTEM: &str = "telnet@thebigwave.net";

pub(crate) fn tsunami(host: &str) -> bool {
    matches!(
        host.to_ascii_lowercase().as_str(),
        "tsunami.thebigwave.net" | "thebigwave.net"
    )
}

/// The plain SSH shell carries no telnet options. Say so when the player asked
/// for more, or when their game is known to offer more.
pub(crate) fn ssh_notice(host: &str, subsystem: Option<&str>, transport: Transport) -> Option<String> {
    if transport != Transport::SshShell {
        return None;
    }
    let tsunami = tsunami(host);
    let mut text = match subsystem {
        Some(name) => {
            format!("The game refused the SSH subsystem {name}. M*st is using the plain SSH shell instead.\n")
        }
        None if tsunami => "M*st is using the plain SSH shell, because this connection has no SSH subsystem.\n".into(),
        None => return None,
    };
    text.push_str(
        "GMCP may not work here, so vitals and the map may not update. The game cannot learn your window width.\n",
    );
    text.push_str(&match subsystem {
        Some(TSUNAMI_SUBSYSTEM) if tsunami => "Connect again later to try the subsystem again.\n".into(),
        _ if tsunami => {
            format!(
                "To fix it, set SSH subsystem to {TSUNAMI_SUBSYSTEM} in the connection's settings and connect again.\n"
            )
        }
        _ => "Check SSH subsystem in the connection's settings, or ask the game which name to use.\n".into(),
    });
    Some(text)
}

/// Remember a refused subsystem for the panel, and say what the plain shell lacks.
pub(crate) fn opened(
    session: &mut Session,
    host: &str,
    subsystem: Option<&str>,
    transport: Transport,
) -> Option<String> {
    session.subsystem_refused = subsystem.is_some() && transport == Transport::SshShell;
    ssh_notice(host, subsystem, transport)
}

/// Counts and switches only, never a name, an address or anything the game sent.
/// Null while input is hidden.
pub(crate) fn snapshot(session: &Session) -> Value {
    if session.remote_echo {
        return Value::Null;
    }
    let state = session.profile.automation.borrow();
    let tsunami = state.peer.as_ref().is_some_and(|(host, _)| tsunami(host));
    json!({
        "tsunami": tsunami,
        "refused": session.subsystem_refused,
        "gmcp": if session.gmcp_as_text() { "text" } else if state.gmcp_enabled { "on" } else { "off" },
        "gmcpAllowed": session.profile.config.borrow().switch("enableGMCP") == Some(true),
        "canAskForText": can_ask_for_text(session),
        "vitals": state.vitals_package.is_some(),
        "room": session.room_data.received(),
        "width": session.reported_width(),
        "disabled": crate::package_manager::disabled(session),
        "errors": crate::screen::error_count(session),
    })
}

/// Tsunami's command means nothing to another game, and a hidden prompt would
/// take it as the password.
fn can_ask_for_text(session: &Session) -> bool {
    let state = session.profile.automation.borrow();
    !session.remote_echo
        && state.connected
        && state.transport == Transport::SshShell
        && state.peer.as_ref().is_some_and(|(host, _)| tsunami(host))
        && !state.gmcp_enabled
        && session.profile.config.borrow().switch("enableGMCP") == Some(true)
}

/// The player pressed the button that types `gmcp text on`.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    #[serde(rename = "gmcpText")]
    profile: u64,
}

impl Request {
    pub fn apply(self, session: &Session, generation: u64) -> bool {
        if self.profile != generation || !can_ask_for_text(session) {
            return false;
        }
        let command = "gmcp text on".to_owned();
        let mut state = session.profile.automation.borrow_mut();
        state.outbox.push(Outgoing::Command(command.clone()));
        state.command_echoes.push(command);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(host: &str, transport: Transport) -> Session {
        let mut s = Session::new("test", std::path::Path::new(".")).unwrap();
        s.connect_with_transport(host, 22, transport);
        s
    }

    fn press(s: &mut Session) -> Vec<u8> {
        let request: Request = serde_json::from_str(r#"{"gmcpText":3}"#).unwrap();
        let accepted = request.apply(s, 3);
        let sent = s.take_output();
        assert_eq!(accepted, !sent.is_empty());
        assert_eq!(accepted, snapshot(s)["canAskForText"] == true);
        sent
    }

    #[test]
    fn the_panel_reports_what_arrived_on_this_connection() {
        let mut s = session("game.test", Transport::SshShell);
        assert!(opened(&mut s, "game.test", Some("telnet"), Transport::SshShell).is_some());
        let first = snapshot(&s);
        assert_eq!(
            first,
            json!({"tsunami":false,"refused":true,"gmcp":"off","gmcpAllowed":true,"canAskForText":false,
                "vitals":false,"room":false,"width":null,"disabled":0,"errors":0})
        );
        s.receive(b"\x1b_tsu-gmcp Char.Vitals {\"hp\":5}\x1b\\\n\x1b_tsu-gmcp Room.Info {\"num\":1,\"name\":\"Pier\"}\x1b\\\n")
            .unwrap();
        let now = snapshot(&s);
        assert_eq!(
            (&now["gmcp"], &now["vitals"], &now["room"]),
            (&json!("text"), &json!(true), &json!(true))
        );
        let mut fresh = session("game.test", Transport::SshShell);
        fresh.resume_connection(&mut s);
        assert_eq!(snapshot(&fresh)["refused"], true);
        s = fresh;
        s.disconnect();
        s.connect_with_transport("game.test", 23, Transport::Telnet);
        let next = snapshot(&s);
        assert_eq!(
            (&next["gmcp"], &next["vitals"], &next["room"], &next["refused"]),
            (&json!("off"), &json!(false), &json!(false), &json!(false))
        );
        s.receive(&[255, 253, 31]).unwrap();
        assert!(snapshot(&s)["width"].as_u64().unwrap() > 0);
        s.mark_remote_echo(true);
        assert_eq!(snapshot(&s), Value::Null);
    }

    #[test]
    fn the_button_types_one_command_only_on_tsunamis_plain_shell() {
        let mut s = session("thebigwave.net", Transport::SshShell);
        assert_eq!(press(&mut s), b"gmcp text on\r\n");
        let windows = s.profile.windows.borrow();
        assert!(windows
            .main
            .buffer
            .lines
            .iter()
            .any(|l| l.text_string() == "gmcp text on"));
        drop(windows);

        let stale: Request = serde_json::from_str(r#"{"gmcpText":2}"#).unwrap();
        assert!(!stale.apply(&s, 3));
        assert!(serde_json::from_str::<Request>(r#"{"gmcpText":3,"command":"quit"}"#).is_err());

        s.mark_remote_echo(true);
        assert_eq!(press(&mut s), b"");
        s.mark_remote_echo(false);
        s.lua.load(r#"setConfig("enableGMCP", false)"#).exec().unwrap();
        assert_eq!(press(&mut s), b"");
        s.lua.load(r#"setConfig("enableGMCP", true)"#).exec().unwrap();
        s.receive(b"\x1b_tsu-gmcp Char.Vitals {\"hp\":5}\x1b\\\n").unwrap();
        assert_eq!(press(&mut s), b"");
        s.disconnect();
        assert!(!can_ask_for_text(&s));

        let mut dropped = session("thebigwave.net", Transport::SshShell);
        dropped.profile.automation.borrow_mut().connected = false;
        assert_eq!(press(&mut dropped), b"");

        assert_eq!(press(&mut session("game.test", Transport::SshShell)), b"");
        for transport in [Transport::Telnet, Transport::Tls, Transport::SshSubsystem] {
            assert_eq!(press(&mut session("thebigwave.net", transport)), b"");
        }
    }

    #[test]
    fn the_plain_shell_is_explained_only_when_more_was_expected() {
        let notice = |host, name, transport| ssh_notice(host, name, transport).unwrap_or_default();
        for transport in [Transport::Telnet, Transport::Tls, Transport::SshSubsystem] {
            assert_eq!(notice("thebigwave.net", Some("x"), transport), "");
        }
        let shell = Transport::SshShell;
        assert_eq!(notice("game.test", None, shell), "");
        assert_eq!(notice("thebigwave.net.game.test", None, shell), "");
        let other = notice("game.test", Some("telnet"), shell);
        assert!(
            other.contains("refused the SSH subsystem telnet.") && !other.contains("thebigwave"),
            "{other}"
        );
        for name in [None, Some("telnet")] {
            let text = notice("Tsunami.TheBigWave.net", name, shell);
            assert!(text.contains("set SSH subsystem to telnet@thebigwave.net"), "{text}");
            assert_eq!(text.contains("refused"), name.is_some(), "{text}");
        }
        assert!(notice("thebigwave.net", Some(TSUNAMI_SUBSYSTEM), shell).contains("again later"));
    }
}
