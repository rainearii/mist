//! Reads a `telnet://host:port` link. Any web page can send one, so only the
//! plain form is accepted: no user, path, query, escapes or other characters.
use std::{ffi::OsStr, net::Ipv6Addr};

// "telnet://", the longest host name, a port and a slash.
const LIMIT: usize = 9 + 253 + 6 + 1;

#[derive(Debug, PartialEq)]
pub struct Link {
    /// In lower case. An IPv6 address has no brackets.
    pub host: String,
    pub port: u16,
}

/// Whether the launcher deals with this argument, even when the link is not valid.
pub fn is_link(argument: &OsStr) -> bool {
    scheme(argument.to_string_lossy().as_bytes())
}

fn scheme(text: &[u8]) -> bool {
    text.get(..7).is_some_and(|s| s.eq_ignore_ascii_case(b"telnet:"))
}

pub fn parse(text: &str) -> Option<Link> {
    if text.len() > LIMIT || !scheme(text.as_bytes()) {
        return None;
    }
    let server = text[7..].strip_prefix("//")?;
    let server = server.strip_suffix('/').unwrap_or(server);
    let (host, port) = match server.strip_prefix('[') {
        Some(rest) => {
            let (address, rest) = rest.split_once(']')?;
            let address: Ipv6Addr = address.parse().ok()?;
            let port = if rest.is_empty() {
                None
            } else {
                Some(rest.strip_prefix(':')?)
            };
            (address.to_string(), port)
        }
        None => {
            let (host, port) = match server.split_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (server, None),
            };
            if host.len() > 253 || !host.split('.').all(label) {
                return None;
            }
            (host.to_ascii_lowercase(), port)
        }
    };
    let port = match port {
        None => 23,
        // `parse` alone would accept "+23".
        Some(port) if port.bytes().all(|b| b.is_ascii_digit()) => port.parse().ok().filter(|port| *port != 0)?,
        Some(_) => return None,
    };
    Some(Link { host, port })
}

fn label(text: &str) -> bool {
    (1..=63).contains(&text.len())
        && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && !text.starts_with('-')
        && !text.ends_with('-')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_links_are_read() {
        for (text, host, port) in [
            ("telnet://game.example:4000", "game.example", 4000),
            ("telnet://game.example", "game.example", 23),
            ("TELNET://Game.Example:4000/", "game.example", 4000),
            ("telnet://192.0.2.7:65535", "192.0.2.7", 65535),
            ("telnet://[2001:DB8::1]:4000/", "2001:db8::1", 4000),
            ("telnet://[::1]", "::1", 23),
            ("telnet://my-game.example:1", "my-game.example", 1),
        ] {
            assert_eq!(
                parse(text),
                Some(Link {
                    host: host.into(),
                    port
                }),
                "{text}"
            );
        }
        let longest = format!(
            "telnet://{}:65535/",
            [&"a".repeat(63)[..]; 3].join(".") + "." + &"b".repeat(61)
        );
        assert_eq!(longest.len(), LIMIT);
        assert!(parse(&longest).is_some());
    }

    #[test]
    fn anything_else_in_a_link_is_refused() {
        let long_label = format!("telnet://{}.example", "a".repeat(64));
        let long_host = format!("telnet://{}", vec!["a"; 128].join("."));
        let long_port = format!("telnet://a:{}23", "0".repeat(300));
        for text in [
            "",
            "telnet:",
            "telnet://",
            "telnet:///",
            "telnet:game.example",
            "telnet:/game.example",
            "http://game.example",
            " telnet://game.example",
            "telnet://game.example ",
            "telnet://robin@game.example",
            "telnet://robin:secret@game.example:23",
            "telnet://game.example/path",
            "telnet://game.example//",
            "telnet://game.example/../x",
            "telnet://game.example?x",
            "telnet://game.example#x",
            "telnet://game.example\\x",
            "telnet://game%2eexample",
            "telnet://game.example%00",
            "telnet://game.example\n",
            "telnet://game.example\u{1b}[0m",
            "telnet://game_one.example",
            "telnet://g\u{e4}me.example",
            "telnet://-game.example",
            "telnet://--command",
            "telnet://game.-example",
            "telnet://game-.example",
            "telnet://game..example",
            "telnet://.example",
            "telnet://game.example.",
            "telnet://game.example:",
            "telnet://game.example:0",
            "telnet://game.example:65536",
            "telnet://game.example:+23",
            "telnet://game.example:-23",
            "telnet://game.example:2x",
            "telnet://game.example:23:24",
            "telnet://::1",
            "telnet://[::1",
            "telnet://[::1]23",
            "telnet://[::1%eth0]",
            "telnet://[game.example]",
            "telnet://\"game.example\"",
            &long_label,
            &long_host,
            &long_port,
        ] {
            assert_eq!(parse(text), None, "{text:?}");
        }
    }

    #[test]
    fn every_telnet_argument_goes_to_the_launcher() {
        for text in ["telnet:", "Telnet://x", "telnet:--command"] {
            assert!(is_link(OsStr::new(text)), "{text}");
        }
        for text in ["", "telnet", "--telnet:", "game.example", "t\u{e4}lnet:"] {
            assert!(!is_link(OsStr::new(text)), "{text}");
        }
    }
}
