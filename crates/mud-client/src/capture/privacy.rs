//! Filter inflated server bytes before they reach the recorder. Never write
//! part of a subnegotiation: even its option may arrive in the next read.
//! These states follow mud_net::Telnet::feed, including malformed SB recovery.
use mud_client::auth::sensitive_field;

const IAC: u8 = 255;
const WILL: u8 = 251;
const WONT: u8 = 252;
const SB: u8 = 250;
const SE: u8 = 240;
const ECHO: u8 = 1;
const MCCP1: u8 = 85;
const MAX_SB: usize = 256 * 1024;
/// GMCP as text on the plain SSH shell, framed as in `text_gmcp`.
const TEXT_GMCP: &[u8] = b"\x1b_tsu-gmcp ";
const ESC: u8 = 0x1b;

#[derive(Default, Clone, Copy)]
enum State {
    #[default]
    Data,
    Command,
    Negotiation(u8),
    Option,
    Payload(u8),
    Escape(u8),
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Text {
    #[default]
    Plain,
    Body,
    Escape,
    /// The line feed after a message that was left out goes too.
    Dropped,
}

#[derive(Default)]
pub(crate) struct Filter {
    state: State,
    hidden: bool,
    save_frame: bool,
    payload: Vec<u8>,
    // MCCP1 uses WILL SE without an IAC. Recognize it even when inactive.
    first_will: bool,
    first_byte: bool,
    text: Text,
    /// How much of `TEXT_GMCP` has matched and is held back.
    matched: usize,
    body: Vec<u8>,
    /// All of the text message so far may be recorded.
    save_body: bool,
    /// The game may echo a password on this line, which has text or not.
    private_line: bool,
    texted: bool,
}

impl Filter {
    pub fn stop(&mut self) {
        self.save_frame = false;
        self.payload.clear();
        self.save_body = false;
        self.body.clear();
    }

    /// A password went out without the game hiding typing: leave out the next line with text.
    pub fn hide_line(&mut self) {
        self.private_line = true;
        self.texted = false;
    }

    /// Game text, and messages inside it. `save` is false while nothing may be recorded.
    fn text(&mut self, byte: u8, save: bool, out: &mut Vec<u8>) {
        self.save_body &= save;
        match self.text {
            Text::Dropped if byte == b'\r' => {}
            Text::Dropped => {
                self.text = Text::Plain;
                if byte != b'\n' {
                    self.plain(byte, save, out);
                }
            }
            Text::Plain => self.plain(byte, save, out),
            Text::Escape if byte == b'\\' => {
                let body = std::mem::take(&mut self.body);
                if self.save_body && !self.private_line && safe(201, &body) {
                    out.extend_from_slice(TEXT_GMCP);
                    out.extend(body);
                    out.extend([ESC, byte]);
                    self.text = Text::Plain;
                } else {
                    self.text = Text::Dropped;
                }
            }
            Text::Escape => {
                self.body.clear();
                self.text = Text::Plain;
                self.plain(ESC, save, out);
                self.plain(byte, save, out);
            }
            Text::Body => match byte {
                ESC => self.text = Text::Escape,
                b'\n' | 7 => {
                    self.body.clear();
                    self.text = Text::Plain;
                    if byte == b'\n' {
                        self.plain(byte, save, out);
                    }
                }
                _ => {
                    self.save_body &= self.body.len() < MAX_SB;
                    if self.save_body {
                        self.body.push(byte);
                    } else {
                        self.body.clear();
                    }
                }
            },
        }
    }

    fn plain(&mut self, byte: u8, save: bool, out: &mut Vec<u8>) {
        if byte != TEXT_GMCP[self.matched] {
            for &held in &TEXT_GMCP[..std::mem::take(&mut self.matched)] {
                self.visible(held, save, out);
            }
        }
        if byte != TEXT_GMCP[self.matched] {
            self.visible(byte, save, out);
            return;
        }
        self.matched += 1;
        if self.matched == TEXT_GMCP.len() {
            self.matched = 0;
            self.text = Text::Body;
            self.save_body = save;
        }
    }

    fn visible(&mut self, byte: u8, save: bool, out: &mut Vec<u8>) {
        if self.private_line {
            self.texted |= !byte.is_ascii_whitespace();
            if byte != b'\n' || !self.texted {
                return;
            }
            self.private_line = false;
        }
        if save {
            out.push(byte);
            if byte == IAC {
                out.push(byte);
            }
        }
    }

    /// Returns the bytes that may be recorded. Game text is left out while typing is hidden.
    pub fn feed(&mut self, bytes: &[u8], recording: bool) -> Vec<u8> {
        use State::*;
        let mut out = Vec::new();
        let mut rest = bytes;
        while !rest.is_empty() {
            // Most of it is text between commands and messages: no byte of that changes a state.
            if matches!(self.state, Data) && self.text == Text::Plain && self.matched == 0 && !self.private_line {
                let end = rest.iter().position(|b| matches!(*b, IAC | ESC)).unwrap_or(rest.len());
                let (text, more) = rest.split_at(end);
                if recording && !self.hidden {
                    out.extend_from_slice(text);
                }
                rest = more;
            }
            let Some((&byte, more)) = rest.split_first() else { break };
            rest = more;
            self.state = match self.state {
                Data if byte == IAC => {
                    self.save_frame = recording && !self.hidden;
                    Command
                }
                Data => {
                    self.text(byte, recording && !self.hidden, &mut out);
                    Data
                }
                Negotiation(verb) => {
                    if byte == ECHO && matches!(verb, WILL | WONT) {
                        self.hidden = verb == WILL;
                    } else if self.save_frame {
                        out.extend([IAC, verb, byte]);
                    }
                    Data
                }
                Option => {
                    self.payload.clear();
                    self.first_will = false;
                    self.first_byte = true;
                    Payload(byte)
                }
                Payload(MCCP1) if byte == SE && self.first_will => {
                    if self.save_frame {
                        out.extend([IAC, SB, MCCP1, WILL, SE]);
                    }
                    Data
                }
                Payload(option) if byte == IAC => Escape(option),
                Escape(option) if byte == SE => {
                    if self.save_frame && safe(option, &self.payload) {
                        // All permitted payloads are UTF-8 or empty, hence
                        // no literal IAC needs re-escaping.
                        out.extend([IAC, SB, option]);
                        out.extend_from_slice(&self.payload);
                        out.extend([IAC, SE]);
                    }
                    self.payload.clear();
                    Data
                }
                Command | Escape(_) if byte != IAC => {
                    // A new command interrupted an unterminated SB. Discard it.
                    self.payload.clear();
                    match byte {
                        SB => Option,
                        WILL..=254 => Negotiation(byte),
                        _ => {
                            if self.save_frame {
                                out.extend([IAC, byte]);
                            }
                            Data
                        }
                    }
                }
                Command => {
                    self.text(byte, self.save_frame, &mut out);
                    Data
                }
                Payload(option) | Escape(option) => {
                    self.first_will = option == MCCP1 && byte == WILL && self.first_byte;
                    self.first_byte = false;
                    if self.payload.len() == MAX_SB {
                        self.stop();
                    }
                    if self.save_frame {
                        self.payload.push(byte);
                    }
                    Payload(option)
                }
            };
        }
        out
    }
}

// Unknown extensions (including Telnet AUTHENTICATION and NEW-ENVIRON) may
// carry opaque credentials. Allow only known gameplay channels and markers.
fn safe(option: u8, bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    match option {
        85 | 86 | 91 => bytes.is_empty(),
        69 => {
            mud_net::msdp::decode(bytes).is_ok_and(|fields| {
                fields.iter().all(|(key, _)| {
                    matches!(
                        key.to_ascii_uppercase().as_str(),
                        "HEALTH"
                            | "HEALTH_MAX"
                            | "MANA"
                            | "MANA_MAX"
                            | "MOVEMENT"
                            | "MOVEMENT_MAX"
                            | "EXPERIENCE"
                            | "LEVEL"
                            | "ROOM"
                            | "ROOM_NAME"
                            | "ROOM_VNUM"
                            | "ROOM_EXITS"
                            | "AREA_NAME"
                            | "OPPONENT_HEALTH"
                            | "OPPONENT_HEALTH_MAX"
                            | "CHARACTER_NAME"
                    )
                })
            }) && !private_text(text)
        }
        200 | 201 => {
            let (module, data) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
            if !matches!(
                module.to_ascii_lowercase().as_str(),
                "char.vitals"
                    | "char.status"
                    | "char.statusvars"
                    | "char.name"
                    | "char.base"
                    | "char.items.list"
                    | "char.items.add"
                    | "char.items.remove"
                    | "char.items.update"
                    | "room.info"
                    | "room.players"
                    | "room.addplayer"
                    | "room.removeplayer"
                    | "room.brief"
                    | "room.num"
                    | "room.exits"
                    | "char_vitals"
                    | "room_brief"
                    | "room_num"
            ) {
                return false;
            }
            if data.is_empty() {
                return true;
            }
            if option == 200 {
                return !private_text(data);
            }
            safe_json(data)
        }
        _ => false,
    }
}

fn private_text(text: &str) -> bool {
    sensitive_field(text)
        || text
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
            .filter(|part| !part.is_empty())
            .any(sensitive_field)
}

fn safe_json(mut text: &str) -> bool {
    // Check every decoded string including duplicated or escaped object keys.
    // Deserializing to a map alone would hide earlier values of duplicate keys.
    if serde_json::from_str::<serde::de::IgnoredAny>(text).is_err() {
        return false;
    }
    while let Some(start) = text.find('"') {
        text = &text[start..];
        let mut strings = serde_json::Deserializer::from_str(text).into_iter::<String>();
        let Some(Ok(value)) = strings.next() else { return false };
        if private_text(&value) {
            return false;
        }
        text = &text[strings.byte_offset()..];
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_split_keeps_gameplay_and_omits_credentials() {
        let visible = b"before\xff\xff\xff\xfb\xc9\xff\xfa\xc9Char.Vitals {\"hp\":42}\xff\xf0\xff\xfaE\x01HEALTH\x0242\xff\xf0\xff\xfa\xc8Char.Vitals H:42\xff\xf0";
        let after = b"after\xff\xf9";
        let expected = [visible.as_slice(), after].concat();
        for secret in [
            b"\xff\xfa\xc9Char.Login.Default {\"password\":\"hidden\"}\xff\xf0".as_slice(),
            b"\xff\xfa\xc9Char.Status {\"status\":[{\"access\\u0054oken\":\"hidden\"}],\"status\":42}\xff\xf0",
            b"\xff\xfa\xc9Char.Vitals {\"hp\":42,\"secret\":\"hidden\"}\xff\xf0",
            b"\xff\xfa\xc8Auth.Request hidden\xff\xf0",
            b"\xff\xfaE\x01ROOM\x02\x03\x01AUTH\x02hidden\x04\xff\xf0",
            b"\xff\xfa%hidden\xff\xffmore\xff\xf0",
            b"\xff\xfb\x01hidden\xff\xfa\xc9Char.Name \"hidden\"\xff\xf0\xff\xfc\x01",
        ] {
            let wire = [visible.as_slice(), secret, after].concat();
            for i in 0..=wire.len() {
                let mut f = Filter::default();
                let mut out = f.feed(&wire[..i], true);
                out.extend(f.feed(&wire[i..], true));
                assert_eq!(out, expected, "split {i}");
            }
        }
    }

    #[test]
    fn every_split_filters_messages_sent_as_text() {
        let wire = b"a\x1b[1mb\x1b_tsu-gmcp Char.Vitals {\"hp\":42}\x1b\\\r\nc\x1b_tsu-gmcp Char.Login {\"password\":\"hidden\"}\x1b\\\r\nd\x1b_tsu-gmcp Char.Login hidden\ne\x1b_tsu-gmcp Char.Login hidden\x1b[0mf\x1b_tsu-gmcp Char.\xff\xf9Name {\"token\":\"hidden\"}\x1b\\\ng\x1b\x1b_other\xff\xff";
        let expected =
            b"a\x1b[1mb\x1b_tsu-gmcp Char.Vitals {\"hp\":42}\x1b\\\r\ncd\ne\x1b[0mf\xff\xf9g\x1b\x1b_other\xff\xff";
        for i in 0..=wire.len() {
            let mut f = Filter::default();
            let mut out = f.feed(&wire[..i], true);
            out.extend(f.feed(&wire[i..], true));
            assert_eq!(out, expected, "split {i}");
        }
        // Recording that starts inside a message leaves out all of it.
        let mut f = Filter::default();
        f.feed(b"\x1b_tsu-gmcp Char.Vitals {\"hp\"", false);
        assert_eq!(f.feed(b":42}\x1b\\\nok", true), b"ok");
        assert!(f.feed(b"\x1b_tsu-gmcp Char.Vitals ", true).is_empty());
        assert!(f.feed(&vec![b'x'; MAX_SB + 4], true).is_empty());
        assert_eq!(f.feed(b"\x1b\\\nok", true), b"ok");
    }

    #[test]
    fn text_before_the_recording_is_left_out() {
        let mut f = Filter::default();
        assert!(f.feed(b"before\r\n", false).is_empty());
        assert_eq!(f.feed(b"after\r\n", true), b"after\r\n");
    }

    #[test]
    fn the_line_after_a_guessed_password_is_left_out() {
        let wire = b"\r\nsec\xff\xf9ret\r\nwelcome";
        for i in 0..=wire.len() {
            let mut f = Filter::default();
            assert_eq!(f.feed(b"Password: ", true), b"Password: ");
            f.hide_line();
            let mut out = f.feed(&wire[..i], true);
            out.extend(f.feed(&wire[i..], true));
            assert_eq!(out, b"\xff\xf9\nwelcome", "split {i}");
        }
    }

    #[test]
    fn malformed_overlong_or_partial_subnegotiations_do_not_leak() {
        let mut f = Filter::default();
        assert!(f.feed(b"\xff\xfa\xc9Char.Login ", true).is_empty());
        assert!(f.feed(&vec![b'x'; MAX_SB + 4], true).is_empty());
        assert_eq!(f.feed(b"tail\xff\xf0safe", true), b"safe");
        assert_eq!(
            f.feed(b"\xff\xfa\xc9Char.Login hidden\xff\xfb\x01hidden\xff\xfc\x01ok", true),
            b"ok"
        );
        let mccp = b"\xff\xfaU\xfb\xf0inflated\xff\xfaV\xff\xf0tail";
        let clean: Vec<u8> = mccp.chunks(1).flat_map(|c| f.feed(c, true)).collect();
        assert_eq!(clean, mccp);
    }
}
