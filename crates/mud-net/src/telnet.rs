// Follows Mudlet src/ctelnet.cpp (option negotiation and subnegotiation) at e78d575.
// Copyright (C) 2002-2005 by Tomas Mecir, 2008-2013 by Heiko Koehn, 2013-2026
// by Stephen Lyons, 2014-2017 by Ahmed Charles, 2015 by Florian Scheel, 2016 by
// Ian Adkins, 2017 by Michael Hupp, 2017 by Colton Rasbury, 2023-2025 by Lecker
// Kebap. GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

//! Incremental Telnet framing and server-initiated option negotiation.
//! Counterpart to Mudlet's ctelnet.cpp. Bytes stay in the game encoding until
//! the caller decodes them. In particular, 0xff may be a printable character.

mod terminal;

const IAC: u8 = 255;
const DONT: u8 = 254;
const DO: u8 = 253;
const WONT: u8 = 252;
const WILL: u8 = 251;
const SB: u8 = 250;
const GA: u8 = 249;
const SE: u8 = 240;
const EOR: u8 = 239;

const ECHO: u8 = 1;
const SGA: u8 = 3;
const TTYPE: u8 = 24;
const OPT_EOR: u8 = 25;
const NAWS: u8 = 31;
const LINEMODE: u8 = 34;
const NEW_ENVIRON: u8 = 39;
const CHARSET: u8 = 42;
const REQUEST: u8 = 1;
const ACCEPTED: u8 = 2;
const REJECTED: u8 = 3;
pub(crate) const MSDP: u8 = 69;
const MSSP: u8 = 70;
const MCCP1: u8 = 85;
const MCCP2: u8 = 86;
const MSP: u8 = 90;
const MXP: u8 = 91;
pub const CHANNEL102: u8 = 102;
const ATCP: u8 = 200;
const GMCP: u8 = 201;

/// Bound memory even if a server never closes a subnegotiation.
pub(crate) const MAX_PAYLOAD: usize = 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Data(Vec<u8>),
    /// Complete negotiation reply for the transport to write verbatim.
    Send(Vec<u8>),
    Msdp(Vec<u8>),
    MsdpEnabled(bool),
    Mssp(Vec<u8>),
    MsspEnabled(bool),
    MspEnabled(bool),
    MxpEnabled(bool),
    Atcp(Vec<u8>),
    AtcpEnabled(bool),
    Gmcp(Vec<u8>),
    GmcpEnabled(bool),
    Charset(&'static str),
    Channel102Enabled(bool),
    Channel102(u8, u8),
    RemoteEcho(bool),
    GoAhead,
    EndOfRecord,
    StartCompression,
    /// An unhandled option and its unescaped payload.
    Subnegotiation(u8, Vec<u8>),
    UnhandledCommand(u8, Option<u8>),
    ProtocolRejected(&'static str),
    TerminalOption(&'static str, bool),
    /// The whole payload has been discarded.
    SubnegotiationTooLong(u8),
}

#[derive(Clone, Copy, Debug, Default)]
enum State {
    #[default]
    Data,
    Command,
    Negotiate(u8),
    Option,
    Payload(u8),
    PayloadCommand(u8),
}

/// A few compressed bytes can hold thousands of questions. A connection
/// answers them up to this many bytes, far more than any game needs, and
/// then plays on without answering.
const MAX_ANSWERED: usize = 1024 * 1024;
/// About what the client sends when a game switches GMCP on.
const GMCP_GREETING: usize = 256;

/// One decoder per connection. Set preferences before processing server offers.
#[derive(Debug)]
pub struct Telnet {
    pub allow_msdp: bool,
    pub allow_mssp: bool,
    pub allow_msp: bool,
    pub allow_mxp: bool,
    pub allow_gmcp: bool,
    /// Lua feedTelnet may supply a single offline frame without a handshake.
    pub offline_gmcp: bool,
    pub allow_atcp: bool,
    /// Master switch for both incoming compression versions.
    pub allow_mccp2: bool,
    pub allow_naws: bool,
    pub allow_ttype: bool,
    pub allow_mtts: bool,
    pub advertise_screen_reader: bool,
    pub version_in_ttype: bool,
    pub allow_new_environ: bool,
    /// Use MNES VAR fields instead of RFC 1572 USERVAR fields.
    pub allow_mnes: bool,
    terminal_cycle: terminal::Cycle,
    environment: terminal::Reported,
    pub charset: &'static str,
    /// Restrict server choices to codecs supported by the host.
    pub resolve_charset: Option<fn(&str) -> Option<&'static str>>,
    /// Forward other Telnet commands and terminal negotiation notices to the host.
    pub report_unhandled: bool,
    /// Extra remote options explicitly enabled by scripts.
    pub extra_options: [bool; 256],
    /// Accept server-initiated charset negotiation.
    pub allow_charset: bool,
    state: State,
    remote: [bool; 256],
    local: [bool; 256],
    size: (u16, u16),
    payload: Vec<u8>,
    overflow: bool,
    /// Bytes sent so far because the peer asked.
    answered: usize,
}

impl Default for Telnet {
    fn default() -> Self {
        Self {
            allow_msdp: false,
            allow_mssp: true,
            allow_msp: false,
            allow_mxp: false,
            allow_gmcp: true,
            offline_gmcp: false,
            allow_atcp: false,
            allow_mccp2: true,
            allow_naws: true,
            allow_ttype: true,
            allow_mtts: true,
            advertise_screen_reader: false,
            version_in_ttype: false,
            allow_new_environ: true,
            allow_mnes: true,
            terminal_cycle: terminal::Cycle::default(),
            environment: terminal::Reported::default(),
            allow_charset: true,
            charset: "UTF-8",
            resolve_charset: None,
            report_unhandled: false,
            extra_options: [false; 256],
            state: State::Data,
            remote: [false; 256],
            local: [false; 256],
            size: (80, 24),
            payload: Vec::new(),
            overflow: false,
            answered: 0,
        }
    }
}

/// Escape literal IAC bytes in text or subnegotiation data before transmission.
pub fn escape_iac(data: &[u8]) -> Vec<u8> {
    let mut escaped = Vec::with_capacity(data.len());
    append_escaped(&mut escaped, data);
    escaped
}

fn append_escaped(out: &mut Vec<u8>, data: &[u8]) {
    for &byte in data {
        out.push(byte);
        if byte == IAC {
            out.push(IAC);
        }
    }
}

pub fn channel102_frame(bytes: [u8; 2]) -> Vec<u8> {
    frame(CHANNEL102, &bytes)
}

pub(crate) fn frame(option: u8, data: &[u8]) -> Vec<u8> {
    let mut bytes = vec![IAC, SB, option];
    append_escaped(&mut bytes, data);
    bytes.extend([IAC, SE]);
    bytes
}

// RFC 2066 section 2. An optional translation-table offer precedes the
// separator. We never supply a table. Echo the exact spelling we accept.
fn charset_offer<'a>(
    mut list: &'a [u8],
    preferred: &'static str,
    resolve: Option<fn(&str) -> Option<&'static str>>,
) -> Option<(&'a [u8], &'static str)> {
    if let Some(rest) = list.strip_prefix(b"[TTABLE]") {
        let (&version, names) = rest.split_first()?;
        if version == 0 {
            return None;
        }
        list = names;
    }
    let (&separator, names) = list.split_first()?;
    if separator == IAC {
        return None;
    }
    let mut selected = None;
    for name in names.split(|&byte| byte == separator) {
        if name.is_empty() || !name.iter().all(|b| (b' '..=b'~').contains(b)) {
            return None;
        }
        let codec = if name.eq_ignore_ascii_case(preferred.as_bytes()) {
            Some(preferred)
        } else {
            resolve.and_then(|f| f(std::str::from_utf8(name).ok()?))
        };
        if let Some(codec) = codec {
            if selected.is_none_or(|(_, current)| current != preferred && codec == preferred) {
                selected = Some((name, codec));
            }
        }
    }
    selected
}

impl Telnet {
    pub fn new() -> Self {
        Self::default()
    }

    fn channel102_enabled(&self) -> bool {
        self.local[CHANNEL102 as usize] || self.remote[CHANNEL102 as usize]
    }

    fn msp_enabled(&self) -> bool {
        self.remote[MSP as usize] || self.local[MSP as usize]
    }

    pub fn mxp_enabled(&self) -> bool {
        self.remote[MXP as usize] || self.local[MXP as usize]
    }

    pub fn mssp_enabled(&self) -> bool {
        self.remote[MSSP as usize] || self.local[MSSP as usize]
    }

    pub fn msdp_enabled(&self) -> bool {
        self.remote[MSDP as usize] || self.local[MSDP as usize]
    }

    pub fn atcp_enabled(&self) -> bool {
        self.remote[ATCP as usize] || self.local[ATCP as usize]
    }

    pub fn gmcp_enabled(&self) -> bool {
        self.remote[GMCP as usize]
    }

    /// Update the terminal dimensions in columns and rows. If the server
    /// requested NAWS, send the returned bytes on the same connection.
    pub fn set_window_size(&mut self, width: u16, height: u16) -> Option<Vec<u8>> {
        if self.size == (width, height) {
            return None;
        }
        self.size = (width, height);
        self.local[NAWS as usize].then(|| self.window_size_frame())
    }

    /// The size the server is told, once it has asked for it.
    pub fn reported_size(&self) -> Option<(u16, u16)> {
        self.local[NAWS as usize].then_some(self.size)
    }

    fn window_size_frame(&self) -> Vec<u8> {
        let [w0, w1] = self.size.0.to_be_bytes();
        let [h0, h1] = self.size.1.to_be_bytes();
        frame(NAWS, &[w0, w1, h0, h1])
    }

    /// Append events in wire order. Returns bytes consumed. At a negotiated
    /// MCCP start, stop immediately after SE, even in the middle of the
    /// input. The caller feeds the remaining bytes to its zlib decoder.
    pub fn feed(&mut self, input: &[u8], events: &mut Vec<Event>) -> usize {
        let mut data = Vec::new();
        let mut copied = 0;
        for (index, &byte) in input.iter().enumerate() {
            if index < copied {
                continue;
            }
            match self.state {
                State::Data if byte == IAC => self.state = State::Command,
                State::Data => {
                    // The whole run of text at once: byte by byte is slower.
                    let rest = &input[index..];
                    let run = rest.iter().position(|&byte| byte == IAC).unwrap_or(rest.len());
                    data.extend_from_slice(&rest[..run]);
                    copied = index + run;
                }
                State::Command if byte == IAC => {
                    data.push(IAC);
                    self.state = State::Data;
                }
                State::Command => {
                    if !data.is_empty() {
                        events.push(Event::Data(std::mem::take(&mut data)));
                    }
                    self.command(byte, events);
                }
                State::Negotiate(verb) => {
                    self.negotiate(verb, byte, events);
                    self.state = State::Data;
                }
                State::Option => {
                    self.payload.clear();
                    self.overflow = false;
                    self.state = State::Payload(byte);
                }
                // MCCP1 uses a bare WILL SE instead of IAC SE. Consume even
                // when disabled so already-inflated replays resume as text.
                State::Payload(MCCP1) if byte == SE && self.payload == [WILL] => {
                    self.state = State::Data;
                    if self.remote[MCCP1 as usize] {
                        events.push(Event::StartCompression);
                        return index + 1;
                    }
                }
                State::Payload(option) if byte == IAC => self.state = State::PayloadCommand(option),
                State::PayloadCommand(option) if byte == SE => {
                    self.state = State::Data;
                    if self.finish_payload(option, events) {
                        return index + 1;
                    }
                }
                State::PayloadCommand(option) if byte != IAC => {
                    // Mudlet treats the next command as an implicit SE for
                    // CHARSET. Keep the ordinary negotiated-list validation.
                    if option == CHARSET {
                        self.finish_payload(option, events);
                    }
                    self.command(byte, events);
                }
                State::Payload(option) | State::PayloadCommand(option) => {
                    if self.payload.len() < MAX_PAYLOAD {
                        self.payload.push(byte);
                    } else {
                        self.overflow = true;
                    }
                    self.state = State::Payload(option);
                }
            }
        }
        if !data.is_empty() {
            events.push(Event::Data(data));
        }
        input.len()
    }

    /// Queues an answer the peer asked for, within [`MAX_ANSWERED`].
    fn answer(&mut self, events: &mut Vec<Event>, bytes: Vec<u8>) {
        if self.answered < MAX_ANSWERED {
            self.answered += bytes.len();
            events.push(Event::Send(bytes));
        }
    }

    fn command(&mut self, byte: u8, events: &mut Vec<Event>) {
        self.state = match byte {
            WILL | WONT | DO | DONT => State::Negotiate(byte),
            SB => State::Option,
            _ => {
                match byte {
                    GA => events.push(Event::GoAhead),
                    EOR => events.push(Event::EndOfRecord),
                    _ if self.report_unhandled => events.push(Event::UnhandledCommand(byte, None)),
                    _ => {}
                }
                State::Data
            }
        };
    }

    fn negotiate(&mut self, verb: u8, option: u8, events: &mut Vec<Event>) {
        if self.report_unhandled
            && !matches!(
                option,
                SGA | ECHO
                    | OPT_EOR
                    | CHANNEL102
                    | CHARSET
                    | MSDP
                    | MSSP
                    | MSP
                    | MXP
                    | GMCP
                    | ATCP
                    | MCCP1
                    | MCCP2
                    | TTYPE
                    | NEW_ENVIRON
                    | NAWS
            )
        {
            events.push(Event::UnhandledCommand(verb, Some(option)));
        }
        // Line-oriented input cannot provide peer-requested line editing
        // or suppress the server's go-ahead markers. Refuse even when a
        // script registered LINEMODE as an extra option.
        if matches!((verb, option), (WILL, SGA | LINEMODE) | (DO, LINEMODE)) {
            self.answer(events, vec![IAC, if verb == WILL { DONT } else { WONT }, option]);
            if self.report_unhandled {
                events.push(Event::ProtocolRejected(if option == SGA {
                    "SUPPRESS_GO_AHEAD"
                } else {
                    "LINEMODE"
                }));
            }
            return;
        }
        // The client greets the game each time GMCP is switched on.
        if option == GMCP && self.answered >= MAX_ANSWERED {
            return;
        }
        let was_channel = self.channel102_enabled();
        let was_msp = self.msp_enabled();
        let was_mxp = self.mxp_enabled();
        let was_msdp = self.msdp_enabled();
        let was_mssp = self.mssp_enabled();
        let was_atcp = self.atcp_enabled();
        let remote = matches!(verb, WILL | WONT);
        let offer = matches!(verb, WILL | DO);
        // Some ATCP servers withdraw the only negotiated direction
        // with the opposite verb. Never enable a direction implicitly.
        if option == ATCP && !offer && was_atcp {
            let index = option as usize;
            if (remote && !self.remote[index]) || (!remote && !self.local[index]) {
                self.remote[index] = false;
                self.local[index] = false;
                events.push(Event::AtcpEnabled(false));
                return;
            }
        }
        // Mudlet maintains one switch for each of these protocols. Either
        // verb can grant or withdraw it, even across opposite directions.
        let (yes, no) = if remote { (DO, DONT) } else { (WILL, WONT) };
        let (accepted, active) = if matches!(option, GMCP | CHARSET) || (remote && option != NEW_ENVIRON) {
            let accept = match option {
                ECHO | OPT_EOR | CHANNEL102 => true,
                CHARSET => self.allow_charset,
                MSDP => self.allow_msdp,
                MSSP => self.allow_mssp,
                MSP => self.allow_msp,
                MXP => self.allow_mxp,
                GMCP => self.allow_gmcp,
                ATCP => self.allow_atcp,
                MCCP1 => self.allow_mccp2 && !self.remote[MCCP2 as usize],
                MCCP2 => self.allow_mccp2,
                NAWS | TTYPE => false,
                _ => self.extra_options[option as usize],
            };
            (accept, &mut self.remote[option as usize])
        } else {
            // Mudlet's ctelnet.cpp treats DO SGA as an unsupported request
            // (WONT). Only WILL SGA raises sysProtocolRejected above.
            let accept = option == CHANNEL102
                || (option == MSP && self.allow_msp)
                || (option == MXP && self.allow_mxp)
                || (option == MSDP && self.allow_msdp)
                || (option == MSSP && self.allow_mssp)
                || (option == ATCP && self.allow_atcp)
                || (option == TTYPE && self.allow_ttype)
                || (option == NEW_ENVIRON && self.allow_ttype && self.allow_new_environ)
                || (option == NAWS && self.allow_naws);
            (accept, &mut self.local[option as usize])
        };
        // Apply the current profile before suppressing duplicate offers.
        // Refuse a disabled option on the wire even if it was already off,
        // but notify ordinary protocol listeners only on transitions.
        if offer
            && *active
            && !matches!(
                option,
                GMCP | ATCP | MSDP | MSSP | MSP | MXP | NAWS | NEW_ENVIRON | CHARSET
            )
        {
            return;
        }
        let enable = offer && accepted;
        let mut changed = *active != enable;
        // Profile switches apply to both directions. On a refused re-offer
        // also withdraw the other half before processing the next payload.
        let withdraw_other = offer && !accepted && matches!(option, MSDP | MSSP | MSP | MXP | ATCP);
        // As in Mudlet, each refused WILL or DO needs its own negative
        // reply. A repeated WONT or DONT never starts another exchange.
        if !changed && (!offer || accepted) {
            return;
        }
        *active = enable;
        self.answer(events, vec![IAC, if enable { yes } else { no }, option]);
        if withdraw_other {
            let other = if remote { &mut self.local } else { &mut self.remote };
            if std::mem::take(&mut other[option as usize]) {
                self.answer(events, vec![IAC, if remote { WONT } else { DONT }, option]);
                changed = true;
            }
        }
        if self.report_unhandled {
            match (remote, option) {
                (false, NAWS) if offer => events.push(Event::TerminalOption("NAWS", enable)),
                (_, NEW_ENVIRON) if changed => events.push(Event::TerminalOption("NEW_ENVIRON", enable)),
                (_, CHARSET) if changed => events.push(Event::TerminalOption("CHARSET", enable)),
                _ => {}
            }
        }
        if !changed {
            return;
        }
        match (remote, option) {
            (_, CHANNEL102) if was_channel != self.channel102_enabled() => {
                events.push(Event::Channel102Enabled(self.channel102_enabled()));
            }
            (_, ATCP) => {
                if remote && enable {
                    let hello = concat!(
                        "hello Mist ",
                        env!("CARGO_PKG_VERSION"),
                        "\nchar_vitals 1\nroom_brief 1\nroom_exits 1\nmap_display 1\n"
                    );
                    self.answer(events, frame(ATCP, hello.as_bytes()));
                }
                if was_atcp != self.atcp_enabled() {
                    events.push(Event::AtcpEnabled(self.atcp_enabled()));
                }
            }
            (_, MSP) if was_msp != self.msp_enabled() => events.push(Event::MspEnabled(self.msp_enabled())),
            (_, MSSP) if was_mssp != self.mssp_enabled() => events.push(Event::MsspEnabled(self.mssp_enabled())),
            (_, MXP) if was_mxp != self.mxp_enabled() => events.push(Event::MxpEnabled(self.mxp_enabled())),
            (_, MSDP) => {
                if remote && enable {
                    self.answer(events, frame(MSDP, b"\x01LIST\x02COMMANDS"));
                    let identity = concat!(
                        "\x01CLIENT_NAME\x02Mist\x01CLIENT_VERSION\x02",
                        env!("CARGO_PKG_VERSION")
                    );
                    self.answer(events, frame(MSDP, identity.as_bytes()));
                }
                // Both directions share a single Lua table and lifecycle.
                if was_msdp != self.msdp_enabled() {
                    events.push(Event::MsdpEnabled(self.msdp_enabled()));
                }
            }
            (_, GMCP) => {
                self.answered += GMCP_GREETING;
                events.push(Event::GmcpEnabled(enable));
            }
            (true, ECHO) => events.push(Event::RemoteEcho(enable)),
            (_, NEW_ENVIRON) => self.environment = terminal::Reported::default(),
            (false, TTYPE) => self.terminal_cycle = terminal::Cycle::default(),
            (false, NAWS) if enable => self.answer(events, self.window_size_frame()),
            _ => {}
        }
    }

    /// True only at the transition from plain bytes to compressed bytes.
    fn finish_payload(&mut self, option: u8, events: &mut Vec<Event>) -> bool {
        if self.overflow {
            events.push(Event::SubnegotiationTooLong(option));
            return false;
        }
        match option {
            CHANNEL102 => {
                if self.channel102_enabled() {
                    if let [key, value] = self.payload.as_slice() {
                        events.push(Event::Channel102(*key, *value));
                    }
                }
            }
            MSDP if self.msdp_enabled() => events.push(Event::Msdp(std::mem::take(&mut self.payload))),
            MSSP if self.mssp_enabled() => events.push(Event::Mssp(std::mem::take(&mut self.payload))),
            ATCP if self.atcp_enabled() => events.push(Event::Atcp(std::mem::take(&mut self.payload))),
            GMCP if self.gmcp_enabled() || (self.offline_gmcp && self.allow_gmcp) => {
                events.push(Event::Gmcp(std::mem::take(&mut self.payload)));
            }
            MCCP1 | MCCP2 if self.remote[option as usize] && self.payload.is_empty() => {
                events.push(Event::StartCompression);
                return true;
            }
            TTYPE if self.local[TTYPE as usize] && self.payload == [1] => {
                let answer = self.terminal_type();
                self.answer(events, answer);
            }
            NEW_ENVIRON if self.local[NEW_ENVIRON as usize] && self.allow_ttype && self.allow_new_environ => {
                if let Some(reply) = self.environment_reply() {
                    self.answer(events, reply);
                }
            }
            CHARSET if self.remote[CHARSET as usize] => {
                if let Some(request) = self.payload.strip_prefix(&[REQUEST]) {
                    let reply = match charset_offer(request, self.charset, self.resolve_charset) {
                        Some((name, codec)) => {
                            if self.charset != codec {
                                self.charset = codec;
                                events.push(Event::Charset(codec));
                            }
                            frame(CHARSET, &[&[ACCEPTED][..], name].concat())
                        }
                        None => frame(CHARSET, &[REJECTED]),
                    };
                    self.answer(events, reply);
                }
            }
            // MXP markup travels in game text. Its optional empty start
            // marker must not trigger a second protocol-enabled event.
            MXP if self.payload.is_empty() || !self.mxp_enabled() => {}
            ATCP | MSDP | MSSP | GMCP | MCCP1 | MCCP2 | TTYPE | NEW_ENVIRON | CHARSET => {}
            _ => events.push(Event::Subnegotiation(option, std::mem::take(&mut self.payload))),
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Event::*;

    fn receive(parser: &mut Telnet, bytes: &[u8]) -> Vec<Event> {
        let mut events = vec![];
        assert_eq!(parser.feed(bytes, &mut events), bytes.len());
        events
    }

    #[test]
    fn text_between_commands_is_whole_at_every_split() {
        let wire = b"one\r\n\xff\xff\xff\xfftwo\xff\xf9three\xff\xff\xff\xf9\xff\xfa\xc9four\xff\xf0five";
        for i in 0..=wire.len() {
            let mut parser = Telnet::new();
            let mut events = receive(&mut parser, &wire[..i]);
            events.extend(receive(&mut parser, &wire[i..]));
            let text: Vec<u8> = events
                .iter()
                .flat_map(|event| match event {
                    Data(bytes) => bytes.as_slice(),
                    GoAhead => b"|",
                    _ => b"",
                })
                .copied()
                .collect();
            assert_eq!(text, b"one\r\n\xff\xfftwo|three\xff|five", "split {i}");
        }
    }

    #[test]
    fn escaped_iac_preserves_following_data_and_prompt_markers() {
        let bytes = b"a\xff\xffhello\xff\xf9b\xff\xef";
        assert_eq!(escape_iac(b"a\xffhello"), b"a\xff\xffhello");
        assert_eq!(
            receive(&mut Telnet::new(), bytes),
            [Data(b"a\xffhello".to_vec()), GoAhead, Data(vec![b'b']), EndOfRecord]
        );
        let mut parser = Telnet::new();
        assert_eq!(receive(&mut parser, b"a\xff"), [Data(vec![b'a'])]);
        assert_eq!(receive(&mut parser, b"\xffhello\xff"), [Data(b"\xffhello".to_vec())]);
        assert_eq!(receive(&mut parser, &[GA]), [GoAhead]);
    }

    #[test]
    fn mxp_offers_share_one_lifecycle_and_keep_markup_in_stream_order() {
        for (offer, reply, withdraw, ack) in [(WILL, DO, WONT, DONT), (DO, WILL, DONT, WONT)] {
            let mut bytes = vec![b'a', IAC, offer, MXP, IAC, offer, MXP];
            bytes.extend(frame(MXP, b""));
            bytes.extend([b'<', IAC, reply, MXP, IAC, withdraw, MXP, b'>']);
            bytes.extend([IAC, ack, MXP, IAC, ack, MXP, b'z']);
            for split in 0..=bytes.len() {
                let mut parser = Telnet::new();
                parser.report_unhandled = true;
                parser.allow_mxp = true;
                let mut events = receive(&mut parser, &bytes[..split]);
                events.extend(receive(&mut parser, &bytes[split..]));
                assert_eq!(
                    events,
                    [
                        Data(vec![b'a']),
                        Send(vec![IAC, reply, MXP]),
                        MxpEnabled(true),
                        Data(vec![b'<']),
                        Send(vec![IAC, offer, MXP]),
                        Send(vec![IAC, ack, MXP]),
                        Data(vec![b'>']),
                        Send(vec![IAC, withdraw, MXP]),
                        MxpEnabled(false),
                        Data(vec![b'z']),
                    ]
                );
                assert!(!parser.mxp_enabled());
            }
        }
    }

    #[test]
    fn mxp_requires_explicit_support_even_with_script_option_registered() {
        let mut parser = Telnet::new();
        parser.report_unhandled = true;
        parser.extra_options[MXP as usize] = true;
        let mut input = vec![IAC, WILL, MXP, IAC, DO, MXP];
        input.extend(frame(MXP, b""));
        input.extend(frame(MXP, b"bogus"));
        assert_eq!(
            receive(&mut parser, &input),
            [Send(vec![IAC, DONT, MXP]), Send(vec![IAC, WONT, MXP]),]
        );
        assert!(!parser.mxp_enabled());
    }

    #[test]
    fn mssp_handles_split_packets_and_both_negotiation_directions() {
        let payload = b"\x01PORT\x024000\x024001";
        let packet = frame(MSSP, payload);
        let mut input = packet.clone();
        input.extend([IAC, WILL, MSSP, IAC, WILL, MSSP, IAC, DO, MSSP, IAC, WONT, MSSP]);
        input.extend(&packet);
        input.extend([IAC, DONT, MSSP, IAC, DONT, MSSP]);
        input.extend(&packet);
        for split in 0..=input.len() {
            let mut parser = Telnet::new();
            let mut events = receive(&mut parser, &input[..split]);
            events.extend(receive(&mut parser, &input[split..]));
            assert_eq!(
                events,
                [
                    Send(vec![IAC, DO, MSSP]),
                    MsspEnabled(true),
                    Send(vec![IAC, WILL, MSSP]),
                    Send(vec![IAC, DONT, MSSP]),
                    Mssp(payload.to_vec()),
                    Send(vec![IAC, WONT, MSSP]),
                    MsspEnabled(false),
                ]
            );
            assert!(!parser.mssp_enabled());
        }
    }

    #[test]
    fn msdp_is_opt_in_and_announces_once_before_notifying_scripts() {
        let packet = frame(MSDP, b"\x01HP\x0210");
        let mut input = packet.clone();
        input.extend([IAC, WILL, MSDP, IAC, WILL, MSDP]);
        input.extend(&packet);
        input.extend([IAC, WONT, MSDP, IAC, WONT, MSDP]);
        input.extend(&packet);
        for split in 0..=input.len() {
            let mut parser = Telnet {
                allow_msdp: true,
                ..Default::default()
            };
            let mut events = receive(&mut parser, &input[..split]);
            events.extend(receive(&mut parser, &input[split..]));
            assert_eq!(
                events,
                [
                    Send(vec![IAC, DO, MSDP]),
                    Send(frame(MSDP, b"\x01LIST\x02COMMANDS")),
                    Send(frame(
                        MSDP,
                        format!(
                            "\x01CLIENT_NAME\x02Mist\x01CLIENT_VERSION\x02{}",
                            env!("CARGO_PKG_VERSION")
                        )
                        .as_bytes()
                    )),
                    MsdpEnabled(true),
                    Msdp(b"\x01HP\x0210".to_vec()),
                    Send(vec![IAC, DONT, MSDP]),
                    MsdpEnabled(false),
                ],
                "split at {split}"
            );
            assert!(!parser.msdp_enabled());
        }
    }

    #[test]
    fn msdp_disabled_only_after_both_directions_are_off() {
        let mut parser = Telnet::default();
        assert_eq!(receive(&mut parser, &[IAC, DO, MSDP]), [Send(vec![IAC, WONT, MSDP])]);
        parser.allow_msdp = true;
        assert_eq!(
            receive(&mut parser, &[IAC, DO, MSDP]),
            [Send(vec![IAC, WILL, MSDP]), MsdpEnabled(true)]
        );
        let events = receive(&mut parser, &[IAC, WILL, MSDP, IAC, DONT, MSDP]);
        assert!(events.iter().all(|e| matches!(e, Send(_))));
        assert!(parser.msdp_enabled());
        assert_eq!(
            receive(&mut parser, &[IAC, WONT, MSDP]),
            [Send(vec![IAC, DONT, MSDP]), MsdpEnabled(false)]
        );
    }

    #[test]
    fn disabled_profile_revokes_both_msdp_directions_on_reoffer() {
        for verb in [WILL, DO] {
            let mut parser = Telnet::new();
            parser.allow_msdp = true;
            receive(&mut parser, &[IAC, WILL, MSDP, IAC, DO, MSDP]);
            assert!(parser.msdp_enabled());
            parser.allow_msdp = false;
            let events = receive(
                &mut parser,
                &[IAC, verb, MSDP, IAC, SB, MSDP, 1, b'A', 2, b'B', IAC, SE],
            );
            assert!(!parser.msdp_enabled());
            assert!(events.contains(&MsdpEnabled(false)));
            assert!(events.iter().all(|e| matches!(e, Send(_) | MsdpEnabled(false))));
        }
    }

    #[test]
    fn gmcp_arrives_after_will_at_every_split() {
        let mut input = vec![IAC, WILL, GMCP];
        input.extend(frame(GMCP, b"Message \xfftext"));
        input.extend([IAC, GA]);
        for split in 0..=input.len() {
            let mut parser = Telnet::new();
            let mut events = receive(&mut parser, &input[..split]);
            events.extend(receive(&mut parser, &input[split..]));
            assert_eq!(
                events,
                [
                    Send(vec![IAC, DO, GMCP]),
                    GmcpEnabled(true),
                    Gmcp(b"Message \xfftext".to_vec()),
                    GoAhead
                ],
                "split at {split}"
            );
            assert!(parser.gmcp_enabled());
        }
    }

    #[test]
    fn refusals_and_repeated_offers_do_not_loop() {
        let mut parser = Telnet::new();
        assert!(receive(&mut parser, &frame(GMCP, b"early")).is_empty());
        assert_eq!(
            receive(&mut parser, &[IAC, WILL, GMCP, IAC, WILL, GMCP]),
            [Send(vec![IAC, DO, GMCP]), GmcpEnabled(true)]
        );
        assert!(receive(&mut parser, &[IAC, DO, GMCP]).is_empty());
        assert!(parser.gmcp_enabled());
        assert_eq!(
            receive(&mut parser, &[IAC, WONT, GMCP, IAC, WONT, GMCP]),
            [Send(vec![IAC, DONT, GMCP]), GmcpEnabled(false)]
        );
        assert!(!parser.gmcp_enabled());
        assert!(receive(&mut parser, &frame(GMCP, b"late")).is_empty());
        assert_eq!(
            receive(&mut parser, &[IAC, WILL, 44, IAC, DO, 44, IAC, WONT, 44, IAC, DONT, 44]),
            [Send(vec![IAC, DONT, 44]), Send(vec![IAC, WONT, 44])]
        );
    }

    #[test]
    fn charset_selects_utf8_with_original_spelling_at_every_split() {
        let mut bytes = vec![IAC, WILL, CHARSET, IAC, WILL, CHARSET];
        bytes.extend(frame(CHARSET, b"\x01;ISO-8859-1;uTf-8;ASCII"));
        bytes.extend(frame(CHARSET, b"\x01[TTABLE]\x01 UTF-8"));
        bytes.extend("é".as_bytes());
        for split in 0..=bytes.len() - 2 {
            let mut parser = Telnet::new();
            let mut events = receive(&mut parser, &bytes[..split]);
            events.extend(receive(&mut parser, &bytes[split..]));
            assert_eq!(
                events,
                [
                    Send(vec![IAC, DO, CHARSET]),
                    Send(frame(CHARSET, b"\x02uTf-8")),
                    Send(frame(CHARSET, b"\x02UTF-8")),
                    Data("é".as_bytes().to_vec()),
                ],
                "split at {split}"
            );
        }
    }

    #[test]
    fn charset_rejects_invalid_and_unsupported_lists_after_negotiation() {
        let mut parser = Telnet::new();
        let request = frame(CHARSET, b"\x01 UTF-8");
        assert!(receive(&mut parser, &request).is_empty());
        assert_eq!(
            receive(&mut parser, &[IAC, DO, CHARSET]),
            [Send(vec![IAC, WILL, CHARSET])]
        );
        assert_eq!(receive(&mut parser, &request), [Send(frame(CHARSET, b"\x02UTF-8"))]);
        receive(&mut parser, &[IAC, WONT, CHARSET]);
        assert!(receive(&mut parser, &request).is_empty());
        assert_eq!(
            receive(&mut parser, &[IAC, WILL, CHARSET]),
            [Send(vec![IAC, DO, CHARSET])]
        );
        for list in [
            &b"\x01"[..],
            b"\x01;ISO-8859-1;X-UTF-8",
            b"\x01;UTF-8;;X",
            b"\x01[TTABLE]\x00;UTF-8",
            b"\x01\xffUTF-8",
            b"\x01;UTF-8;\x00",
        ] {
            assert_eq!(
                receive(&mut parser, &frame(CHARSET, list)),
                [Send(frame(CHARSET, &[REJECTED]))]
            );
        }
        assert!(receive(&mut parser, &frame(CHARSET, &[REJECTED])).is_empty());
        assert_eq!(
            receive(&mut parser, &[IAC, WONT, CHARSET]),
            [Send(vec![IAC, DONT, CHARSET])]
        );
        assert!(receive(&mut parser, &request).is_empty());
    }

    #[test]
    fn compression_stops_before_the_first_zlib_byte() {
        let mut input = vec![IAC, WILL, MCCP2, IAC, SB, MCCP2, IAC, SE];
        let boundary = input.len();
        input.extend([0x78, 0x9c, IAC, GA]);
        for split in 0..boundary {
            let mut parser = Telnet::new();
            let mut events = receive(&mut parser, &input[..split]);
            let count = parser.feed(&input[split..], &mut events);
            assert_eq!(split + count, boundary);
            assert_eq!(events, [Send(vec![IAC, DO, MCCP2]), StartCompression]);
            // Only the caller deals with zlib. The parser resumes with decoded data.
            assert_eq!(receive(&mut parser, b"x"), [Data(vec![b'x'])]);
        }
        let mut parser = Telnet::new();
        assert!(receive(&mut parser, &frame(MCCP2, b"")).is_empty());
        receive(&mut parser, &[IAC, WILL, MCCP2]);
        assert!(receive(&mut parser, &frame(MCCP2, b"bad")).is_empty());
    }

    #[test]
    fn disabled_preferences_refuse_and_ignore() {
        let mut parser = Telnet {
            allow_gmcp: false,
            allow_mssp: false,
            allow_mccp2: false,
            allow_naws: false,
            allow_ttype: false,
            allow_charset: false,
            ..Default::default()
        };
        for option in [MSDP, MSSP, GMCP, MCCP1, MCCP2, CHARSET] {
            assert_eq!(
                receive(&mut parser, &[IAC, WILL, option]),
                [Send(vec![IAC, DONT, option])]
            );
            assert!(receive(&mut parser, &frame(option, b"")).is_empty());
        }
        for option in [TTYPE, NAWS, NEW_ENVIRON] {
            assert_eq!(
                receive(&mut parser, &[IAC, DO, option]),
                [Send(vec![IAC, WONT, option])]
            );
        }
        assert!(receive(&mut parser, &frame(TTYPE, &[1])).is_empty());
        assert_eq!(parser.set_window_size(90, 30), None);
    }

    #[test]
    fn repeated_refused_offers_each_get_one_reply_and_negative_acknowledgements_get_none() {
        for option in [44, LINEMODE, SGA] {
            for (offer, refusal, ack) in [(WILL, DONT, WONT), (DO, WONT, DONT)] {
                let mut parser = Telnet::new();
                let events = receive(&mut parser, &[IAC, offer, option].repeat(1000));
                assert_eq!(events.len(), 1000, "verb {offer}, option {option}");
                for event in events {
                    assert_eq!(event, Send(vec![IAC, refusal, option]));
                }
                assert!(receive(&mut parser, &[IAC, ack, option].repeat(1000)).is_empty());
            }
        }
    }

    #[test]
    fn local_and_remote_options_are_independent() {
        let mut parser = Telnet::new();
        let mut events = vec![];
        for byte in [
            IAC, WILL, SGA, IAC, DO, SGA, IAC, WILL, ECHO, IAC, WILL, OPT_EOR, IAC, WONT, ECHO,
        ] {
            events.extend(receive(&mut parser, &[byte]));
        }
        assert_eq!(
            events,
            [
                Send(vec![IAC, DONT, SGA]),
                Send(vec![IAC, WONT, SGA]),
                Send(vec![IAC, DO, ECHO]),
                RemoteEcho(true),
                Send(vec![IAC, DO, OPT_EOR]),
                Send(vec![IAC, DONT, ECHO]),
                RemoteEcho(false)
            ]
        );
    }

    #[test]
    fn terminal_capabilities_handle_pipelined_split_requests_and_server_copyover() {
        let mut parser = Telnet::new();
        let send = frame(TTYPE, &[1]);
        let mut bytes = vec![IAC, DO, TTYPE];
        bytes.extend(send.repeat(4));
        let events: Vec<_> = bytes.into_iter().flat_map(|b| receive(&mut parser, &[b])).collect();
        assert_eq!(
            events,
            [
                Send(vec![IAC, WILL, TTYPE]),
                Send(frame(TTYPE, b"\0MIST")),
                Send(frame(TTYPE, b"\0ANSI-256COLOR")),
                Send(frame(TTYPE, b"\0MTTS 2829")),
                Send(frame(TTYPE, b"\0MTTS 2829")),
            ]
        );
        parser.charset = "ISO-8859-1";
        assert!(receive(&mut parser, &[IAC, DO, TTYPE]).is_empty());
        assert_eq!(receive(&mut parser, &send), [Send(frame(TTYPE, b"\0MTTS 2829"))]);
        assert_eq!(
            receive(&mut parser, &[IAC, DONT, TTYPE]),
            [Send(vec![IAC, WONT, TTYPE])]
        );
        assert!(receive(&mut parser, &send).is_empty());
        receive(&mut parser, &[IAC, DO, TTYPE]);
        assert!(receive(&mut parser, &frame(TTYPE, &[1, 0])).is_empty());
        assert_eq!(
            receive(&mut parser, &send.repeat(3)),
            [
                Send(frame(TTYPE, b"\0MIST")),
                Send(frame(TTYPE, b"\0ANSI-256COLOR")),
                Send(frame(TTYPE, b"\0MTTS 2825")),
            ]
        );
    }

    #[test]
    fn mnes_discloses_only_requested_capabilities_and_uses_current_encoding() {
        let mut parser = Telnet::new();
        let request = frame(NEW_ENVIRON, b"\x01\0HOME\0CHARSET\0IPADDRESS\0CLIENT_NAME\0CHARSET");
        assert!(receive(&mut parser, &request).is_empty());
        assert_eq!(
            receive(&mut parser, &[IAC, WILL, NEW_ENVIRON]),
            [Send(vec![IAC, DO, NEW_ENVIRON])]
        );
        receive(&mut parser, &[IAC, DONT, NEW_ENVIRON]);
        assert_eq!(
            receive(&mut parser, &[IAC, DO, NEW_ENVIRON]),
            [Send(vec![IAC, WILL, NEW_ENVIRON])]
        );
        assert!(receive(&mut parser, &[IAC, DO, NEW_ENVIRON]).is_empty());
        assert_eq!(
            receive(&mut parser, &request),
            [Send(frame(
                NEW_ENVIRON,
                b"\0\0HOME\0CHARSET\x01UTF-8\0IPADDRESS\0CLIENT_NAME\x01MIST\0CHARSET\x01UTF-8"
            ))]
        );
        parser.charset = "ISO-8859-1";
        let expected = concat!(
            "\0\0CLIENT_NAME\x01MIST\0CLIENT_VERSION\x01",
            env!("CARGO_PKG_VERSION"),
            "\0TERMINAL_TYPE\x01ANSI-256COLOR\0MTTS\x012825\0CHARSET\x01ISO-8859-1"
        );
        for all in [&[1][..], &[1, 0]] {
            assert_eq!(
                receive(&mut parser, &frame(NEW_ENVIRON, all)),
                [Send(frame(NEW_ENVIRON, expected.as_bytes()))]
            );
        }
        let excessive = [vec![1], b"\0MTTS".repeat(65)].concat();
        assert!(receive(&mut parser, &frame(NEW_ENVIRON, &excessive)).is_empty());
        for bad in [
            b"\x01\x03USER".as_slice(),
            b"\x01\0CHARSET\x01x",
            b"\x02\0CLIENT_NAME",
            b"\x01\0MTTS\xff",
        ] {
            assert!(receive(&mut parser, &frame(NEW_ENVIRON, bad)).is_empty());
        }
        assert_eq!(
            receive(&mut parser, &[IAC, DONT, NEW_ENVIRON]),
            [Send(vec![IAC, WONT, NEW_ENVIRON])]
        );
        assert!(receive(&mut parser, &request).is_empty());
    }

    #[test]
    fn a_flood_of_questions_gets_a_bounded_answer() {
        let environment = frame(NEW_ENVIRON, &[1]);
        let terminal = frame(TTYPE, &[1]);
        for question in [
            &environment[..],
            &terminal,
            &frame(CHARSET, b"\x01;latin-9"),
            &[IAC, DO, NAWS, IAC, DONT, NAWS],
            &[IAC, WILL, ATCP, IAC, WONT, ATCP],
            &[IAC, WILL, MSDP, IAC, WONT, MSDP],
            &[IAC, DO, 99],
        ] {
            let mut parser = Telnet {
                allow_atcp: true,
                allow_msdp: true,
                ..Telnet::new()
            };
            receive(&mut parser, &[IAC, DO, NEW_ENVIRON, IAC, DO, TTYPE, IAC, WILL, CHARSET]);
            let sent: usize = receive(&mut parser, &question.repeat(400_000))
                .iter()
                .map(|event| if let Send(bytes) = event { bytes.len() } else { 0 })
                .sum();
            assert!(sent <= MAX_ANSWERED + 1024, "{question:?} got {sent} bytes");
            // Play goes on.
            assert_eq!(receive(&mut parser, b"You see"), [Data(b"You see".to_vec())]);
            assert_eq!(receive(&mut parser, &[IAC, WILL, ECHO]), [RemoteEcho(true)]);
        }
        let mut parser = Telnet::new();
        let greetings = receive(&mut parser, &[IAC, WILL, GMCP, IAC, WONT, GMCP].repeat(400_000))
            .iter()
            .filter(|event| matches!(event, GmcpEnabled(true)))
            .count();
        assert!((1000..=4096).contains(&greetings), "{greetings}");
    }

    #[test]
    fn environment_subscriptions_are_local_to_the_selected_mode() {
        let mut parser = Telnet::new();
        receive(&mut parser, &[IAC, DO, NEW_ENVIRON]);
        assert!(receive(&mut parser, &frame(NEW_ENVIRON, &[1, 0, 0])).is_empty());
        assert!(!parser.environment_watched());
        receive(&mut parser, &frame(NEW_ENVIRON, b"\x01\0MTTS"));
        assert!(parser.environment_watched());
        parser.charset = "CP437";
        assert_eq!(
            parser.environment_update(),
            Some(frame(NEW_ENVIRON, b"\x02\0MTTS\x012825"))
        );
        assert_eq!(parser.environment_update(), None);
        parser.allow_mnes = false;
        assert_eq!(parser.environment_update(), None);
        assert!(!parser.environment_watched());
        receive(&mut parser, &frame(NEW_ENVIRON, b"\x01\x03UTF-8"));
        assert!(parser.environment_watched());
        parser.allow_new_environ = false;
        parser.charset = "UTF-8";
        assert_eq!(parser.environment_update(), None);
        assert!(!parser.environment_watched());
    }

    #[test]
    fn disabling_new_environ_changes_the_capability_mask_and_refuses_requests() {
        let mut parser = Telnet {
            allow_new_environ: false,
            ..Default::default()
        };
        assert_eq!(
            receive(&mut parser, &[IAC, DO, NEW_ENVIRON]),
            [Send(vec![IAC, WONT, NEW_ENVIRON])]
        );
        receive(&mut parser, &[IAC, DO, TTYPE]);
        assert_eq!(
            receive(&mut parser, &frame(TTYPE, &[1]).repeat(3)).last(),
            Some(&Send(frame(TTYPE, b"\0MTTS 2317")))
        );
    }

    #[test]
    fn terminal_type_and_window_size_are_sent_only_when_requested() {
        let mut parser = Telnet::new();
        assert_eq!(parser.set_window_size(255, 0xff01), None);
        assert_eq!(parser.reported_size(), None);
        assert_eq!(
            receive(&mut parser, &[IAC, DO, NAWS]),
            [
                Send(vec![IAC, WILL, NAWS]),
                Send(vec![IAC, SB, NAWS, 0, IAC, IAC, IAC, IAC, 1, IAC, SE])
            ]
        );
        assert_eq!(parser.set_window_size(255, 0xff01), None);
        assert_eq!(
            parser.set_window_size(100, 40),
            Some(vec![IAC, SB, NAWS, 0, 100, 0, 40, IAC, SE])
        );
        assert_eq!(parser.reported_size(), Some((100, 40)));
        assert_eq!(receive(&mut parser, &[IAC, DONT, NAWS]), [Send(vec![IAC, WONT, NAWS])]);
        assert_eq!(parser.set_window_size(99, 40), None);
        assert_eq!(parser.reported_size(), None);
        assert!(receive(&mut parser, &frame(TTYPE, &[1])).is_empty());
        assert_eq!(receive(&mut parser, &[IAC, DO, TTYPE]), [Send(vec![IAC, WILL, TTYPE])]);
        assert_eq!(
            receive(&mut parser, &frame(TTYPE, &[1])),
            [Send(frame(TTYPE, b"\x00MIST"))]
        );
    }

    #[test]
    fn interrupted_and_oversized_payloads_do_not_poison_following_data() {
        let mut parser = Telnet::new();
        assert_eq!(
            receive(&mut parser, &[IAC, SB, 44, 0, IAC, GA, 7]),
            [GoAhead, Data(vec![7])]
        );
        assert!(receive(&mut parser, &[IAC, SB, 44]).is_empty());
        assert!(receive(&mut parser, &vec![0; MAX_PAYLOAD + 1]).is_empty());
        assert_eq!(
            receive(&mut parser, &[IAC, SE, 9]),
            [SubnegotiationTooLong(44), Data(vec![9])]
        );
        assert_eq!(
            receive(&mut parser, &frame(43, &[IAC])),
            [Subnegotiation(43, vec![IAC])]
        );
    }
}
