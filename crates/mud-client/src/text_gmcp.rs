//! GMCP as text on the plain SSH shell, which carries no telnet options.
//! Tsunami sends each message as `ESC _ tsu-gmcp <package> <json> ESC \`
//! and a line feed. Everything else stays ordinary game text.
use super::*;

const START: &[u8] = b"\x1b_tsu-gmcp ";
/// The bound telnet puts on one message.
const MAX: usize = 1024 * 1024;

#[derive(Default)]
enum State {
    /// How much of `START` has matched.
    #[default]
    Text,
    Body,
    /// An ESC inside the message. Only `\` ends it properly.
    Escape,
    /// The line feed after a message belongs to it.
    Ended,
}

#[derive(Default)]
pub(super) struct Reader {
    state: State,
    matched: usize,
    body: Vec<u8>,
    refused: bool,
    /// A message has been accepted on this connection.
    pub active: bool,
}

impl Reader {
    /// Moves the messages out of the text, in order. A sequence may be split
    /// across reads at any byte.
    pub fn split(&mut self, events: Vec<Event>) -> Vec<Event> {
        let mut out = Vec::with_capacity(events.len());
        for event in events {
            match event {
                Event::Data(data) => self.text(&data, &mut out),
                event => out.push(event),
            }
        }
        out
    }

    fn text(&mut self, data: &[u8], out: &mut Vec<Event>) {
        let mut text = Vec::with_capacity(data.len());
        for &byte in data {
            match self.state {
                State::Ended if byte == b'\r' => {}
                State::Ended => {
                    self.state = State::Text;
                    if byte != b'\n' {
                        self.plain(byte, &mut text);
                    }
                }
                State::Text => self.plain(byte, &mut text),
                State::Escape if byte == b'\\' => {
                    self.state = State::Ended;
                    let body = std::mem::take(&mut self.body);
                    if !std::mem::take(&mut self.refused) && allowed(&body) {
                        if !text.is_empty() {
                            out.push(Event::Data(std::mem::take(&mut text)));
                        }
                        self.active = true;
                        out.push(Event::Gmcp(body));
                    }
                }
                State::Escape => {
                    // The message was cut short. This ESC may start another.
                    self.abandon();
                    self.plain(0x1b, &mut text);
                    self.plain(byte, &mut text);
                }
                State::Body => match byte {
                    0x1b => self.state = State::Escape,
                    // The text parser ends these strings here too, so a lost
                    // end never swallows the game text that follows.
                    b'\n' | 7 => {
                        self.abandon();
                        if byte == b'\n' {
                            text.push(byte);
                        }
                    }
                    _ if self.refused => {}
                    _ if self.body.len() == MAX => self.refuse(),
                    _ => self.body.push(byte),
                },
            }
        }
        if !text.is_empty() {
            out.push(Event::Data(text));
        }
    }

    fn plain(&mut self, byte: u8, text: &mut Vec<u8>) {
        if byte != START[self.matched] {
            text.extend_from_slice(&START[..self.matched]);
            self.matched = 0;
        }
        if byte != START[self.matched] {
            text.push(byte);
            return;
        }
        self.matched += 1;
        if self.matched == START.len() {
            self.matched = 0;
            self.state = State::Body;
        }
    }

    fn refuse(&mut self) {
        self.refused = true;
        self.body = Vec::new();
    }

    fn abandon(&mut self) {
        self.refuse();
        self.refused = false;
        self.state = State::Text;
    }
}

/// Another player may get escape bytes into game text, so this route carries
/// less than telnet: nothing about signing in, and nothing from `Client`, which
/// offers packages and plays media, or from M*st's own `Mist` messages.
fn allowed(body: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(body) else {
        return false;
    };
    let name = text.split(' ').next().unwrap_or_default();
    let module = name.split('.').next().unwrap_or_default();
    name.bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        && !["client", "mist"].iter().any(|own| module.eq_ignore_ascii_case(own))
        && auth::public_gmcp(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(reader: &mut Reader, data: &[u8]) -> (String, Vec<String>) {
        let (mut text, mut messages) = (Vec::new(), Vec::new());
        for event in reader.split(vec![Event::Data(data.to_vec())]) {
            match event {
                Event::Data(data) => text.extend(data),
                Event::Gmcp(data) => messages.push(String::from_utf8(data).unwrap()),
                _ => unreachable!(),
            }
        }
        (String::from_utf8(text).unwrap(), messages)
    }

    #[test]
    fn messages_leave_the_text_however_the_reads_are_split() {
        let input = "You wait.\n> \x1b_tsu-gmcp Char.Vitals {\"hp\":5}\x1b\\\r\n\x1b_tsu-gmcp room {\"name\":\"Caf\u{e9}\"}\x1b\\\n\nNorth\x1b[1m\x1b\x1b_other\x1b\\\n";
        let text = "You wait.\n> \nNorth\x1b[1m\x1b\x1b_other\x1b\\\n";
        let messages = ["Char.Vitals {\"hp\":5}", "room {\"name\":\"Caf\u{e9}\"}"];
        for at in 0..=input.len() {
            let mut reader = Reader::default();
            let (mut first, mut found) = read(&mut reader, &input.as_bytes()[..at.min(input.len())]);
            let (rest, more) = read(&mut reader, &input.as_bytes()[at..]);
            first.push_str(&rest);
            found.extend(more);
            assert_eq!(
                (first.as_str(), found.as_slice()),
                (text, &messages.map(String::from)[..]),
                "{at}"
            );
            assert!(reader.active);
        }
    }

    #[test]
    fn damaged_and_oversized_messages_are_dropped() {
        for (input, text) in [
            // Not the exact prefix.
            ("\x1b_tsu-gmcpx a {}\x1b\\\n", "\x1b_tsu-gmcpx a {}\x1b\\\n"),
            ("\x1b_TSU-GMCP a {}\x1b\\\n", "\x1b_TSU-GMCP a {}\x1b\\\n"),
            // The end is lost, another way of ending, and a control character.
            ("\x1b_tsu-gmcp a {\nNorth", "\nNorth"),
            ("\x1b_tsu-gmcp a {}\x07\nNorth", "\nNorth"),
            ("\x1b_tsu-gmcp a {}\x1b[1mNorth", "\x1b[1mNorth"),
            ("\x1b_tsu-gmcp a \x01{}\x1b\\\nNorth", "North"),
            // Not a message.
            ("\x1b_tsu-gmcp a {]\x1b\\\nNorth", "North"),
            ("\x1b_tsu-gmcp  {}\x1b\\\nNorth", "North"),
            ("\x1b_tsu-gmcp a/b {}\x1b\\\nNorth", "North"),
        ] {
            let mut reader = Reader::default();
            assert_eq!(read(&mut reader, input.as_bytes()), (text.into(), vec![]), "{input:?}");
            assert!(!reader.active);
            assert_eq!(
                read(&mut reader, b"\x1b_tsu-gmcp ok {}\x1b\\\n").1,
                ["ok {}"],
                "{input:?}"
            );
        }
        for (size, taken) in [(MAX, 1), (MAX + 1, 0)] {
            let mut reader = Reader::default();
            let body = format!("a \"{}\"", "x".repeat(size - 4));
            let (text, messages) = read(&mut reader, format!("\x1b_tsu-gmcp {body}\x1b\\\nNorth").as_bytes());
            assert_eq!((text.as_str(), messages.len()), ("North", taken));
            assert_eq!(reader.body.capacity(), 0);
        }
    }

    #[test]
    fn messages_with_side_effects_are_refused() {
        for body in [
            r#"Client.GUI {"version":"1","url":"https://game.test/a.mpackage"}"#,
            r#"client.media.play {"name":"a.mp3","url":"https://game.test/"}"#,
            "Client.Media.Listener {}",
            r#"Char.Login.Default {"type":["password-credentials"]}"#,
            "Mist.OIDC.Accepted {}",
            "mist.other {}",
            r#"Char.Status {"tok\u0065n":"x"}"#,
        ] {
            let mut reader = Reader::default();
            let input = format!("\x1b_tsu-gmcp {body}\x1b\\\n");
            assert_eq!(read(&mut reader, input.as_bytes()), (String::new(), vec![]), "{body}");
            assert!(!reader.active);
        }
    }
}
