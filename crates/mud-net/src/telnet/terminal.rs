//! Server-requested terminal discovery via MTTS and MNES.
//! https://tintin.mudhalla.net/protocols/mtts/
//! https://tintin.mudhalla.net/protocols/mnes/
use super::{frame, Telnet, NEW_ENVIRON, TTYPE};

const CLIENT: &str = "MIST";
const TERMINAL: &str = "ANSI-256COLOR";
const ANSI: u16 = 1;
const UTF8: u16 = 4;
const COLOR256: u16 = 8;
const SCREEN_READER: u16 = 64;
const TRUECOLOR: u16 = 256;
const MNES: u16 = 512;
const TLS: u16 = 2048;

const VAR: u8 = 0;
const VALUE: u8 = 1;
const USERVAR: u8 = 3;

// Keep only mutable values actually disclosed by a successful SEND.
// A peer cannot subscribe us to arbitrary names or grow this state.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Reported {
    mnes: bool,
    charset: Option<&'static str>,
    mtts: Option<u16>,
    utf8: Option<bool>,
}

#[derive(Debug, Default)]
pub(super) enum Cycle {
    #[default]
    Name,
    Terminal,
    Features,
    // The repeated final answer must match even if a Lua script has
    // changed the preferred encoding between the third and fourth SEND.
    End(u16),
}

impl Telnet {
    fn features(&self) -> u16 {
        let mut bits = ANSI | COLOR256 | TRUECOLOR | TLS;
        if self.charset.eq_ignore_ascii_case("UTF-8") {
            bits |= UTF8;
        }
        if self.advertise_screen_reader {
            bits |= SCREEN_READER;
        }
        if self.allow_new_environ && self.allow_mnes {
            bits |= MNES;
        }
        bits
    }

    pub(super) fn terminal_type(&mut self) -> Vec<u8> {
        if !self.allow_mtts {
            self.terminal_cycle = Cycle::Name;
        }
        let reply = match self.terminal_cycle {
            Cycle::Name => {
                if self.allow_mtts {
                    self.terminal_cycle = Cycle::Terminal;
                }
                if self.version_in_ttype {
                    format!("\0{CLIENT} {}", env!("CARGO_PKG_VERSION"))
                } else {
                    format!("\0{CLIENT}")
                }
            }
            Cycle::Terminal => {
                self.terminal_cycle = Cycle::Features;
                format!("\0{TERMINAL}")
            }
            Cycle::Features => {
                let bits = self.features();
                self.terminal_cycle = Cycle::End(bits);
                format!("\0MTTS {bits}")
            }
            Cycle::End(bits) => format!("\0MTTS {bits}"),
        };
        frame(TTYPE, reply.as_bytes())
    }

    /// Has the peer requested any variables that can change during play?
    pub fn environment_watched(&self) -> bool {
        self.environment.mtts.is_some() || self.environment.charset.is_some() || self.environment.utf8.is_some()
    }

    /// Return a NEW-ENVIRON INFO frame when advertised fields change.
    /// Call before flushing outgoing bytes, including after a Lua encoding change.
    pub fn environment_update(&mut self) -> Option<Vec<u8>> {
        const INFO: u8 = 2;
        if !self.local[NEW_ENVIRON as usize]
            || !self.allow_ttype
            || !self.allow_new_environ
            || self.environment.mnes != self.allow_mnes
        {
            self.environment = Reported::default();
            return None;
        }
        let kind = if self.allow_mnes { VAR } else { USERVAR };
        let mut reply = Vec::new();
        let mut append = |name: &[u8], value: &[u8]| {
            if reply.is_empty() {
                reply.push(INFO);
            }
            reply.push(kind);
            reply.extend(name);
            reply.push(VALUE);
            reply.extend(value);
        };
        let features = self.features();
        if let Some(previous) = &mut self.environment.mtts {
            if *previous != features {
                append(b"MTTS", features.to_string().as_bytes());
                *previous = features;
            }
        }
        if let Some(previous) = &mut self.environment.charset {
            if *previous != self.charset && self.charset.bytes().all(|b| b.is_ascii_graphic()) {
                append(b"CHARSET", self.charset.as_bytes());
                *previous = self.charset;
            }
        }
        if let Some(previous) = &mut self.environment.utf8 {
            let utf8 = features & UTF8 != 0;
            if *previous != utf8 {
                append(b"UTF-8", if utf8 { b"1" } else { b"0" });
                *previous = utf8;
            }
        }
        (!reply.is_empty()).then(|| frame(NEW_ENVIRON, &reply))
    }

    // NEW-ENVIRON is used strictly for the MUD variables below. In particular,
    // only values from this fixed list can be returned to a requesting server.
    pub(super) fn environment_reply(&mut self) -> Option<Vec<u8>> {
        const SEND: u8 = 1;
        const IS: u8 = 0;
        let request = self.payload.strip_prefix(&[SEND])?;
        if request.len() > 4096 {
            return None;
        }
        let features = self.features();
        let bits = features.to_string();
        // Stage changes so a malformed trailing name cannot subscribe the peer.
        let mut reported = if self.environment.mnes == self.allow_mnes {
            self.environment
        } else {
            Reported {
                mnes: self.allow_mnes,
                ..Default::default()
            }
        };
        let common = [
            ("CLIENT_NAME", CLIENT),
            ("CLIENT_VERSION", env!("CARGO_PKG_VERSION")),
            ("TERMINAL_TYPE", TERMINAL),
            ("MTTS", &bits),
            ("CHARSET", self.charset),
        ];
        let standard = [
            ("ANSI", "1"),
            ("VT100", "0"),
            ("256_COLORS", "1"),
            (
                "UTF-8",
                if self.charset.eq_ignore_ascii_case("UTF-8") {
                    "1"
                } else {
                    "0"
                },
            ),
            ("TRUECOLOR", "1"),
            ("TLS", "1"),
        ];
        let kind = if self.allow_mnes { VAR } else { USERVAR };
        let fields = common
            .into_iter()
            .chain(standard.into_iter().filter(|_| !self.allow_mnes));
        let mut reply = vec![IS];
        let mut append = |tag, name: &[u8], value: Option<&str>| {
            reply.push(tag);
            reply.extend(name);
            if let Some(text) = value.filter(|s| s.bytes().all(|b| b.is_ascii_graphic())) {
                reply.push(VALUE);
                reply.extend(text.as_bytes());
                match name {
                    b"MTTS" => reported.mtts = Some(features),
                    b"CHARSET" => reported.charset = Some(self.charset),
                    b"UTF-8" => reported.utf8 = Some(features & UTF8 != 0),
                    _ => {}
                }
            }
        };
        if request.is_empty() {
            for (key, value) in fields {
                append(kind, key.as_bytes(), Some(value));
            }
        } else {
            // Preserve request order and echo undefined names without a value.
            // Never consult the process environment, even for well-known names.
            let mut rest = request;
            let mut count = 0;
            let mut expanded = false;
            while let Some((&tag, tail)) = rest.split_first() {
                if count >= 64 || !(tag == VAR || tag == kind) {
                    return None;
                }
                count += 1;
                let end = tail
                    .iter()
                    .position(|&b| b == VAR || b == USERVAR)
                    .unwrap_or(tail.len());
                let (name, next) = tail.split_at(end);
                if name.is_empty() {
                    if tag == kind {
                        // Bound expansion even if the peer repeats a wildcard.
                        if expanded {
                            return None;
                        }
                        expanded = true;
                        for (key, value) in fields.clone() {
                            append(tag, key.as_bytes(), Some(value));
                        }
                    }
                    rest = next;
                    continue;
                }
                if !name
                    .iter()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
                {
                    return None;
                }
                let value = fields
                    .clone()
                    .find(|(key, _)| tag == kind && key.as_bytes() == name)
                    .map(|(_, v)| v);
                append(tag, name, value);
                rest = next;
            }
        }
        self.environment = reported;
        Some(frame(NEW_ENVIRON, &reply))
    }
}
