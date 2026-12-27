// Ported from Mudlet src/TBuffer.cpp (translateToPlainText, parseChunk,
// commitLine, commitLineData, processUtf8Sequence) at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2014-2025 by Stephen Lyons and
// other Mudlet authors. GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

use encoding_rs::Encoding;

use crate::buffer::{BlankLineBehaviour, Line, TBuffer, NO_TIMESTAMP, WRAPPED_TIMESTAMP};
use crate::link_style::{LinkEvent, LinkHint};
use crate::tchar::TChar;

const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;
/// Telnet GA/EOR as the telnet layer passes it on: ends a line as a prompt.
pub const END_OF_FILE: u8 = 0xff;
pub const END_OF_TRANSMISSION: u8 = 0x04;
/// Longest CSI or OSC that is buffered while waiting for its end.
const MAX_SEQUENCE_LENGTH: usize = 4096;
const SHORT_ESCAPES: &[u8] = b"78c\\";
const REPLACEMENT: u16 = 0xFFFD;

fn is_commit_char(b: u8, markers: bool) -> bool {
    matches!(b, b'\n' | b'\r' | END_OF_TRANSMISSION) || (markers && b == END_OF_FILE)
}

/// What ends a string sequence along with its line: any line end but the
/// carriage return, which the telnet layer injects to flush a partial line.
fn ends_string_sequence(b: u8, markers: bool) -> bool {
    b != b'\r' && is_commit_char(b, markers)
}

fn csi_parameter_byte(b: u8) -> bool {
    (0x30..=0x3f).contains(&b)
}

fn csi_intermediate_byte(b: u8) -> bool {
    (0x20..=0x2f).contains(&b)
}

fn csi_final_byte(b: u8) -> bool {
    (0x40..=0x7e).contains(&b)
}

/// Data from the game that ends in a carriage return ends in the telnet
/// layer's flush marker, which is not text to decode.
fn decodable_length(data: &[u8], from_server: bool) -> usize {
    if from_server && data.last() == Some(&b'\r') {
        data.len() - 1
    } else {
        data.len()
    }
}

/// How the bytes of the game's text become characters.
#[derive(Default)]
pub enum TextDecoder {
    Ascii,
    Latin1,
    #[default]
    Utf8,
    /// ASCII plus a fixed mapping for bytes 0x80 through 0xFF.
    SingleByte(&'static [u16; 128]),
    /// Any other encoding, by its WHATWG label ("gbk", "big5", "euc-kr",
    /// "shift_jis", "windows-1252", "iso-8859-2", ...).
    Other(encoding_rs::Decoder),
}

impl TextDecoder {
    pub fn for_label(label: &str) -> Option<TextDecoder> {
        use crate::encoding::{canonical, legacy_table};
        match canonical(label).unwrap_or(label) {
            "ASCII" => Some(TextDecoder::Ascii),
            "ISO-8859-1" => Some(TextDecoder::Latin1),
            "UTF-8" => Some(TextDecoder::Utf8),
            other => {
                if let Some(table) = legacy_table(other) {
                    return Some(TextDecoder::SingleByte(table));
                }
                Encoding::for_label(other.as_bytes()).map(|e| TextDecoder::Other(e.new_decoder_without_bom_handling()))
            }
        }
    }
}

/// Parser state that lasts from one chunk of data to the next.
#[derive(Default)]
pub struct ParserState {
    pub(crate) decoder: TextDecoder,
    got_esc: bool,
    got_esc_charset: bool,
    got_csi: bool,
    /// Inside an OSC, or (with `got_string`) a DCS, SOS, PM or APC.
    got_osc: bool,
    got_string: bool,
    disable_osc8: bool,
    allow_palette: bool,
    palette_changed: bool,
    retained_style: crate::mxp::Style,
    uri_hint: u32,
    hints: UriHints,
    /// The start of a sequence or character whose rest has not arrived.
    incomplete: Vec<u8>,
    pair: PartialPair,
    /// The line being received.
    line_text: Vec<u16>,
    line_format: Vec<TChar>,
}

impl ParserState {
    /// Goes on where `previous` stopped, under this parser's own settings.
    pub(crate) fn resume(&mut self, previous: ParserState) {
        let new = std::mem::replace(self, previous);
        self.disable_osc8 = new.disable_osc8;
        self.allow_palette = new.allow_palette;
        self.palette_changed = new.palette_changed;
        // Identifiers are never reused, so both sets of links stay valid.
        self.hints.entries.extend(new.hints.entries);
        self.hints.evicted_private.extend(new.hints.evicted_private);
        self.hints.private_floor = self.hints.private_floor.max(new.hints.private_floor);
    }
}

/// OSC 8 and secure MXP A tags share a bounded store. These identifiers
/// never refer to Lua links, and eviction never reassigns an old handle.
#[derive(Default)]
pub(crate) struct UriHints {
    entries: std::collections::VecDeque<(u32, LinkHint)>,
    presets: crate::link_style::Presets,
    /// When game text last arrived, for links that expire on new output.
    last_output: i64,
    /// Evicted links whose text was, or could still become, withheld. In
    /// ascending order. Plain evicted links keep their text.
    evicted_private: std::collections::VecDeque<u32>,
    /// Every evicted link up to this one counts as private.
    private_floor: u32,
}

const EVICTED_PRIVATE: usize = 4096;

fn valid_authority(authority: &str) -> bool {
    let (host, port) = if let Some(v6) = authority.strip_prefix('[') {
        let Some((ip, tail)) = v6.split_once(']') else {
            return false;
        };
        if ip.parse::<std::net::Ipv6Addr>().is_err() {
            return false;
        }
        ("", tail)
    } else {
        let split = authority.find(':').unwrap_or(authority.len());
        let (host, port) = authority.split_at(split);
        if host.len() > 253
            || host.split('.').any(|part| {
                part.is_empty()
                    || part.len() > 63
                    || part.starts_with('-')
                    || part.ends_with('-')
                    || !part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
        {
            return false;
        }
        (host, port)
    };
    // Browsers reinterpret abbreviated, octal and hex IPv4 hosts.
    let last = host.rsplit('.').next().unwrap_or_default();
    if !last.is_empty()
        && (last.bytes().all(|b| b.is_ascii_digit()) || last.starts_with("0x") || last.starts_with("0X"))
        && host.parse::<std::net::Ipv4Addr>().is_err()
    {
        return false;
    }
    port.is_empty()
        || port
            .strip_prefix(':')
            .is_some_and(|p| p.bytes().all(|b| b.is_ascii_digit()) && p.parse::<u16>().is_ok_and(|n| n > 0))
}

impl UriHints {
    fn checked_web(uri: &str) -> Option<()> {
        if uri.len() > 512
            || !uri.bytes().all(|b| b.is_ascii_graphic())
            || uri.contains(['\\', '<', '>', '"', '`', '|'])
        {
            return None;
        }
        let (scheme, web) = uri.split_once("://")?;
        if !(scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
            || !valid_authority(web.split(['/', '?', '#']).next()?)
        {
            return None;
        }
        Some(())
    }

    pub(crate) fn add(&mut self, uri: &str) -> Option<u32> {
        Self::checked_web(uri)?;
        self.push(LinkHint::web(uri.to_owned()))
    }

    /// An OSC 8 link. An address that fails the checks is dropped; what the
    /// game styled around it stays, inert.
    fn add_link(&mut self, mut link: crate::link_style::OscLink, now: i64) -> Option<u32> {
        link.config.retain_web(|uri| Self::checked_web(uri).is_some());
        let uri = match &link.target {
            crate::link_style::Target::Web(uri) if Self::checked_web(uri).is_some() => Some(uri.clone()),
            _ => None,
        };
        let hint = LinkHint::new(link, uri, now);
        if hint.uri.is_none() && hint.is_plain() {
            return None;
        }
        // The newest link states what the game has selected.
        if let Some(selection) = hint.config.selection.clone() {
            self.select(&selection, hint.config.selected);
        }
        self.push(hint)
    }

    fn select(&mut self, selection: &crate::link_style::Selection, selected: bool) {
        for (_, hint) in &mut self.entries {
            hint.follow(selection, selected);
        }
    }

    fn click(&mut self, id: u32, now: i64) -> bool {
        let Some((_, hint)) = self.entries.iter_mut().rev().find(|(key, _)| *key == id && id != 0) else {
            return false;
        };
        if hint.click(now) {
            if let Some(selection) = hint.config.selection.clone() {
                let selected = !(selection.toggle && hint.config.selected);
                self.select(&selection, selected);
            }
        }
        true
    }

    fn push(&mut self, hint: LinkHint) -> Option<u32> {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(1);
        let id = NEXT
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |key| key.checked_add(1))
            .ok()?;
        if self.entries.len() >= 256 {
            if let Some((old, hint)) = self.entries.pop_front() {
                // No clock here: the last output is never later than now,
                // which can only keep a timed link private for longer.
                if hint.private_once_evicted(self.last_output) {
                    if self.evicted_private.len() >= EVICTED_PRIVATE {
                        self.private_floor = self.evicted_private.pop_front().unwrap_or(self.private_floor);
                    }
                    self.evicted_private.push_back(old);
                }
            }
        }
        self.entries.push_back((id, hint));
        Some(id)
    }

    fn event(&mut self, event: LinkEvent, now: i64) {
        for (_, hint) in &mut self.entries {
            hint.event(event, now, self.last_output);
        }
        if event == LinkEvent::Output {
            self.last_output = now;
        }
    }
}

// Mudlet's TBuffer::processGBSequence, processBig5Sequence and
// processEUC_KRSequence restrict the byte ranges more than WHATWG does.
// Keep up to three undecided bytes across reads and SGR changes. The
// lead byte owns the format, including for a supplementary character.
#[derive(Default)]
struct PartialPair {
    bytes: Vec<u8>,
    format: TChar,
}

impl ParserState {
    fn finish_pair(&mut self) {
        for b in self.pair.bytes.drain(..) {
            self.line_text
                .push(if b.is_ascii_digit() { u16::from(b) } else { REPLACEMENT });
            self.line_format.push(self.pair.format);
        }
    }

    fn decode_pairs(&mut self, codec: &'static Encoding, bytes: &[u8], format: TChar) {
        let name = codec.name();
        let korean = name == "EUC-KR";
        let first = if korean { 0xa1 } else { 0x81 };
        let four = name == "gb18030";
        for &b in bytes {
            if !self.pair.bytes.is_empty() {
                let length = self.pair.bytes.len();
                let lead = (0x81..=0xfe).contains(&b);
                if four && ((length == 1 && b.is_ascii_digit()) || (length == 2 && lead)) {
                    self.pair.bytes.push(b);
                    continue;
                }
                let complete = match length {
                    3 => b.is_ascii_digit(),
                    2 => false,
                    _ if korean => (0xa1..=0xfe).contains(&b),
                    _ => (0x40..=0xfe).contains(&b) && b != 0x7f && !(name == "Big5" && (0x80..=0xa0).contains(&b)),
                };
                if complete {
                    self.pair.bytes.push(b);
                    let mut out = [0u16; 4];
                    let mut decoder = codec.new_decoder_without_bom_handling();
                    let (_, _, n, _) = decoder.decode_to_utf16(&self.pair.bytes, &mut out, true);
                    self.line_text.extend_from_slice(&out[..n]);
                    self.line_format.extend(std::iter::repeat_n(self.pair.format, n));
                    self.pair.bytes.clear();
                    continue;
                }
                // A digit from a short GB18030 sequence remains text. An
                // invalid ASCII trail is the beginning of the next run.
                self.finish_pair();
                if length == 1 && !b.is_ascii() {
                    continue;
                }
            }
            if (first..=0xfe).contains(&b) {
                self.pair.bytes.push(b);
                self.pair.format = format;
            } else {
                self.line_text.push(if b < 0x7f || (b == 0x7f && !korean) {
                    u16::from(b)
                } else {
                    REPLACEMENT
                });
                self.line_format.push(format);
            }
        }
    }
}

/// Escape latches and unconsumed bytes belong to one source of input.
pub struct ControlState {
    pending: Vec<u8>,
    pair: PartialPair,
    flags: [bool; 5],
}
impl TBuffer {
    pub fn take_control_state(&mut self) -> ControlState {
        let p = &mut self.parser;
        let state = ControlState {
            pending: std::mem::take(&mut p.incomplete),
            pair: std::mem::take(&mut p.pair),
            flags: [p.got_esc, p.got_esc_charset, p.got_csi, p.got_osc, p.got_string],
        };
        [p.got_esc, p.got_esc_charset, p.got_csi, p.got_osc, p.got_string] = [false; 5];
        state
    }
    /// Finish the local text before resuming the interrupted network stream.
    pub fn restore_control_state(&mut self, state: ControlState) {
        let p = &self.parser;
        if !(p.got_esc || p.got_esc_charset || p.got_csi || p.got_osc || p.got_string) && !p.incomplete.is_empty() {
            let tail = std::mem::take(&mut self.parser.incomplete);
            self.decode_text(&tail, false);
        }
        let p = &mut self.parser;
        p.finish_pair();
        p.pair = state.pair;
        p.incomplete = state.pending;
        [p.got_esc, p.got_esc_charset, p.got_csi, p.got_osc, p.got_string] = state.flags;
    }
    pub fn uri_hint(&self, id: u32) -> Option<&str> {
        self.link_hint(id)?.uri.as_deref()
    }

    /// The link a cell's `uri_hint` names, until the bounded store drops it.
    pub fn link_hint(&self, id: u32) -> Option<&LinkHint> {
        if id == 0 {
            return None;
        }
        let entries = &self.parser.hints.entries;
        entries.iter().rev().find(|(key, _)| *key == id).map(|(_, hint)| hint)
    }

    /// The store dropped this link while its text was withheld or could
    /// still become so. Its text stays private; other evicted links are text.
    pub fn link_evicted_private(&self, id: u32) -> bool {
        let hints = &self.parser.hints;
        id != 0
            && self.link_hint(id).is_none()
            && (id <= hints.private_floor || hints.evicted_private.binary_search(&id).is_ok())
    }

    /// A timed or one-shot link that is not on display now.
    pub fn link_hidden(&self, id: u32) -> bool {
        let now = (self.clock)();
        self.link_hint(id).is_some_and(|hint| hint.hidden(now))
    }

    /// Milliseconds until a timed link shows or hides.
    pub fn link_wait(&self) -> Option<u64> {
        let now = (self.clock)();
        let entries = &self.parser.hints.entries;
        let next = entries.iter().filter_map(|(_, hint)| hint.next_change(now)).min()?;
        u64::try_from(next - now).ok()
    }

    /// The user opened a spoiler or used a link. False for an unknown link.
    pub fn link_hint_click(&mut self, id: u32) -> bool {
        let now = (self.clock)();
        self.parser.hints.click(id, now)
    }

    /// Tells links that expire on user input about a sent line. Prompts and
    /// game text are noticed by the parser itself.
    pub fn link_hint_input(&mut self) {
        let now = (self.clock)();
        self.parser.hints.event(LinkEvent::Input, now);
    }

    pub fn allow_palette_changes(&mut self, allow: bool) {
        self.parser.allow_palette = allow;
    }

    pub fn take_palette_change(&mut self) -> Option<[crate::Color; 16]> {
        std::mem::take(&mut self.parser.palette_changed).then_some(self.palette.ansi)
    }

    fn osc_palette(&mut self, bytes: &[u8]) {
        if !self.parser.allow_palette {
            return;
        }
        match bytes {
            b"R" => self.palette.ansi = crate::Palette::default().ansi,
            [b'P', index, rgb @ ..] if rgb.len() == 6 && rgb.iter().all(u8::is_ascii_hexdigit) => {
                let Some(slot) = char::from(*index).to_digit(16) else {
                    return;
                };
                let channel =
                    |at: usize| u8::from_str_radix(std::str::from_utf8(&rgb[at..at + 2]).unwrap(), 16).unwrap();
                self.palette.ansi[slot as usize] = crate::Color::rgb(channel(0), channel(2), channel(4));
            }
            _ => return,
        }
        self.parser.palette_changed = true;
    }

    pub fn set_osc8_enabled(&mut self, enabled: bool) {
        self.parser.disable_osc8 = !enabled;
    }

    fn osc8(&mut self, payload: &[u8]) {
        let Some(separator) = payload.iter().position(|b| *b == b';') else {
            return;
        };
        let address = &payload[separator + 1..];
        if self.parser.disable_osc8 && !address.is_empty() {
            return;
        }
        if !address.starts_with(b"preset:") {
            self.parser.uri_hint = 0;
        }
        if self
            .sgr
            .flags()
            .intersects(crate::Attr::CONCEALED | crate::Attr::SILENCED)
        {
            return;
        }
        let Ok(uri) = std::str::from_utf8(address) else { return };
        let now = (self.clock)();
        let hints = &mut self.parser.hints;
        if let Some(crate::link_style::Parsed::Link(link)) = crate::link_style::parse(uri, &mut hints.presets) {
            self.parser.uri_hint = hints.add_link(link, now).unwrap_or_default();
        }
    }

    pub fn set_decoder(&mut self, decoder: TextDecoder) {
        // A partial UTF-8 character cannot be continued in a new encoding.
        // Leave incomplete terminal control sequences intact.
        if self.parser.incomplete.first().is_some_and(|b| *b >= 0x80) {
            self.parser.incomplete.clear();
        }
        self.parser.finish_pair();
        self.parser.decoder = decoder;
    }

    /// Text received for a line that has not ended yet.
    pub fn pending_line(&self) -> String {
        String::from_utf16_lossy(&self.parser.line_text)
    }

    /// Borrow the unfinished line for incremental terminal rendering.
    pub fn pending_units(&self) -> &[u16] {
        &self.parser.line_text
    }

    /// One format per UTF-16 unit of [`Self::pending_units`].
    pub fn pending_format(&self) -> &[TChar] {
        &self.parser.line_format
    }

    /// Takes data from the game (`from_server`) or locally made data in the
    /// same form (`feedTriggers`), interprets escape sequences and adds the
    /// lines to the buffer.
    pub fn feed(&mut self, data: &[u8], from_server: bool) {
        self.feed_with(data, from_server, &mut |_, _| {});
    }

    /// As `feed`. `on_line` is called for each new line, with its line number,
    /// before the line is wrapped: the place where triggers run.
    pub fn feed_with(&mut self, data: &[u8], from_server: bool, on_line: &mut dyn FnMut(&mut TBuffer, usize)) {
        self.parse_chunk(
            data,
            from_server,
            true,
            None,
            &mut crate::mxp::frames::Route::default(),
            &mut |b, ch| b.commit_line(ch, on_line),
        );
    }

    /// Telnet data after command decoding. An escaped IAC is a text byte,
    /// never a prompt. The transport sends GA/EOR separately via feed_with.
    pub fn feed_text_with(&mut self, data: &[u8], on_line: &mut dyn FnMut(&mut TBuffer, usize)) {
        self.parse_chunk(
            data,
            true,
            false,
            None,
            &mut crate::mxp::frames::Route::default(),
            &mut |b, ch| b.commit_line(ch, on_line),
        );
    }

    /// Decode one LF-terminated physical segment. Delay scrollback, wrapping
    /// and trigger dispatch until the host decides where the paragraph ends.
    pub fn decode_segment(&mut self, data: &[u8]) -> Option<Line> {
        assert!(data.ends_with(b"\n") && !data[..data.len() - 1].iter().any(|b| is_commit_char(*b, false)));
        let mut result = None;
        self.parse_chunk(
            data,
            true,
            false,
            None,
            &mut crate::mxp::frames::Route::default(),
            &mut |b, _| {
                result = Some(Line {
                    text: std::mem::take(&mut b.parser.line_text),
                    format: std::mem::take(&mut b.parser.line_format).into(),
                    time: (b.clock)(),
                    ..Line::default()
                });
            },
        );
        result
    }

    /// A new connection starts in UTF-8 with no partial character, pending
    /// escape sequence or active text attributes. Keep the scrollback and what
    /// the player set.
    pub fn reset_stream(&mut self) {
        self.parser = ParserState {
            disable_osc8: self.parser.disable_osc8,
            allow_palette: self.parser.allow_palette,
            ..ParserState::default()
        };
        self.sgr = crate::SgrState::new(&self.palette);
    }

    /// Collect all MXP breaks before handing the rows to the host, which
    /// releases the console borrow between successive Lua trigger callbacks.
    pub fn decode_mxp(&mut self, data: &[u8], prompt: bool, mxp: &mut crate::mxp::Mxp) -> Vec<(Line, bool)> {
        let mut rows = Vec::new();
        let mut route = crate::mxp::frames::Route::default();
        self.decode_routed(data, prompt, mxp, &mut route, &mut rows);
        rows
    }

    pub fn decode_mxp_frames(
        &mut self,
        data: &[u8],
        prompt: bool,
        mxp: &mut crate::mxp::Mxp,
        handler: &mut crate::mxp::frames::Handler<'_>,
    ) -> Vec<(Line, bool)> {
        let mut rows = Vec::new();
        let mut route = crate::mxp::frames::Route {
            handler: Some(handler),
            destination: mxp.destination.take(),
        };
        route.swap(
            &mut self.parser.line_text,
            &mut self.parser.line_format,
            &mut self.sgr,
            &self.palette,
        );
        self.decode_routed(data, prompt, mxp, &mut route, &mut rows);
        route.swap(
            &mut self.parser.line_text,
            &mut self.parser.line_format,
            &mut self.sgr,
            &self.palette,
        );
        mxp.destination = route.destination;
        rows
    }

    fn decode_routed(
        &mut self,
        data: &[u8],
        prompt: bool,
        mxp: &mut crate::mxp::Mxp,
        route: &mut crate::mxp::frames::Route<'_>,
        rows: &mut Vec<(Line, bool)>,
    ) {
        self.parse_chunk(data, true, prompt, Some(mxp), route, &mut |b, ch| {
            rows.push((
                Line {
                    text: std::mem::take(&mut b.parser.line_text),
                    format: std::mem::take(&mut b.parser.line_format).into(),
                    time: (b.clock)(),
                    prompt: ch == END_OF_FILE,
                    ..Line::default()
                },
                ch == b'\n',
            ));
        });
    }

    /// Retain visual attributes only. No link, command or partial tag survives.
    pub fn retain_mxp_style(&mut self, mxp: Option<&crate::mxp::Mxp>) {
        self.parser.retained_style = mxp.map(|m| m.style()).unwrap_or_default();
    }

    pub fn flush_mxp(&mut self, mxp: &mut crate::mxp::Mxp) {
        let mut cell = self.sgr.tchar();
        cell.uri_hint = self.parser.uri_hint;
        mxp.flush(&mut self.parser.line_text, &mut self.parser.line_format, cell);
    }

    fn parse_chunk(
        &mut self,
        data: &[u8],
        from_server: bool,
        markers: bool,
        mut mxp: Option<&mut crate::mxp::Mxp>,
        route: &mut crate::mxp::frames::Route<'_>,
        commit: &mut dyn FnMut(&mut TBuffer, u8),
    ) {
        let mut finish = |buffer: &mut TBuffer, route: &mut crate::mxp::frames::Route<'_>, ch| {
            if !route.line(&mut buffer.parser.line_text, &mut buffer.parser.line_format) {
                commit(buffer, ch);
            }
        };
        let mut buf = std::mem::take(&mut self.parser.incomplete);
        buf.extend_from_slice(data);
        if buf.is_empty() {
            return;
        }
        if from_server {
            let now = (self.clock)();
            self.parser.hints.event(LinkEvent::Output, now);
        }
        let len = buf.len();
        // Only the marker-aware API can supply a synthetic trailing CR.
        // Raw Telnet data must decode identically at every chunk boundary.
        let decodable = decodable_length(&buf, from_server && markers);
        let has_marker = decodable != len;
        let mut pos = 0;

        while pos < len {
            let ch = buf[pos];
            if ch == ESC && !self.parser.got_osc {
                if let Some(m) = mxp.as_deref_mut() {
                    self.flush_mxp(m);
                }
                self.parser.got_esc = true;
                self.parser.got_esc_charset = false;
                pos += 1;
                continue;
            }

            if (self.parser.got_esc || self.parser.got_esc_charset) && pos >= decodable {
                // Only the flush marker is left: keep the latch for the next
                // chunk and flush the line.
                finish(self, route, b'\r');
                return;
            }

            if self.parser.got_esc_charset {
                self.parser.got_esc_charset = false;
                if (0x30..=0x7e).contains(&ch) {
                    pos += 1;
                    continue;
                }
                // Not a character set name: the ESC was stray and this is text.
            }

            if self.parser.got_esc {
                if ch != b'[' {
                    self.parser.finish_pair();
                }
                self.parser.got_esc = false;
                match ch {
                    b'[' => {
                        self.parser.got_csi = true;
                        pos += 1;
                        continue;
                    }
                    b']' => {
                        self.parser.got_osc = true;
                        pos += 1;
                        continue;
                    }
                    b'P' | b'X' | b'^' | b'_' => {
                        // DCS, SOS, PM and APC carry nothing we use.
                        self.parser.got_osc = true;
                        self.parser.got_string = true;
                        pos += 1;
                        continue;
                    }
                    b'(' | b')' | b'*' | b'+' => {
                        // ISO 2022 character set designation; the next byte names the set.
                        self.parser.got_esc_charset = true;
                        pos += 1;
                        continue;
                    }
                    _ if SHORT_ESCAPES.contains(&ch) => {
                        pos += 1;
                        continue;
                    }
                    // Any other byte is text: a stray ESC must not swallow it.
                    _ => {}
                }
            }

            if self.parser.got_csi {
                let start = pos;
                let mut end = start;
                while end < len && csi_parameter_byte(buf[end]) {
                    end += 1;
                }
                let parameters_end = end;
                // Intermediate bytes, and parameter bytes a malformed sequence has after them.
                while end < len && (csi_intermediate_byte(buf[end]) || csi_parameter_byte(buf[end])) {
                    end += 1;
                }
                let has_intermediates = end != parameters_end;

                if end - start >= MAX_SEQUENCE_LENGTH {
                    self.parser.finish_pair();
                    // Far longer than any real CSI: drop it instead of buffering without bound.
                    pos = end + usize::from(end < len && csi_final_byte(buf[end]));
                    self.parser.got_csi = false;
                    continue;
                }
                if end >= decodable {
                    // The final byte has not arrived: keep what there is.
                    self.parser.incomplete.extend_from_slice(&buf[start..decodable]);
                    if has_marker {
                        finish(self, route, b'\r');
                    }
                    return;
                }
                self.parser.got_csi = false;
                let final_byte = buf[end];
                if !csi_final_byte(final_byte) {
                    // A control or line end cut the sequence short: drop the
                    // sequence and handle that byte as usual.
                    pos = end;
                    continue;
                }
                pos = end + 1;
                let private = start < parameters_end && (0x3c..=0x3f).contains(&buf[start]);
                if final_byte != b'm' || private || has_intermediates {
                    self.parser.finish_pair();
                }
                if private || has_intermediates {
                    continue;
                }
                // Parameter bytes are all ASCII.
                let parameters = std::str::from_utf8(&buf[start..parameters_end]).unwrap_or("");
                match final_byte {
                    b'm' => {
                        let palette = self.palette.clone();
                        self.sgr.decode(parameters, &palette);
                    }
                    b'C' => self.cursor_forward(parameters),
                    b'z' => {
                        if let Some(m) = mxp.as_deref_mut() {
                            m.mode(parameters);
                        }
                    }
                    _ => {}
                }
                continue;
            }

            if self.parser.got_osc {
                // Find the end: BEL, ESC \, or the end of the line.
                let start = pos;
                let mut end = start;
                let mut after = None;
                while end < len {
                    let b = buf[end];
                    if b == BEL {
                        after = Some(end + 1);
                        break;
                    }
                    if b == ESC {
                        if end + 1 >= len {
                            break;
                        }
                        // ESC \ is the string terminator; any other ESC
                        // abandons the sequence and starts a new one.
                        after = Some(if buf[end + 1] == b'\\' { end + 2 } else { end });
                        break;
                    }
                    if ends_string_sequence(b, markers) {
                        after = Some(end);
                        break;
                    }
                    if end - start >= MAX_SEQUENCE_LENGTH && !self.parser.got_string {
                        // Discard up to the real terminator. Keep neither
                        // the payload nor an actionable link from a prefix.
                        if let Some(payload) = buf[start..end].strip_prefix(b"8;") {
                            let preset = payload
                                .splitn(2, |b| *b == b';')
                                .nth(1)
                                .is_some_and(|address| address.starts_with(b"preset:"));
                            if !preset {
                                self.parser.uri_hint = 0;
                            }
                        }
                        self.parser.got_string = true;
                    }
                    end += 1;
                }
                match after {
                    Some(next) => {
                        if !self.parser.got_string {
                            if let Some(payload) = buf[start..end].strip_prefix(b"8;") {
                                if next > end {
                                    self.osc8(payload);
                                } else {
                                    self.parser.uri_hint = 0;
                                }
                            } else if next > end {
                                self.osc_palette(&buf[start..end]);
                            }
                        }
                        self.parser.got_osc = false;
                        self.parser.got_string = false;
                        pos = next;
                        continue;
                    }
                    None => {
                        let keep = if self.parser.got_string {
                            end.min(decodable)
                        } else {
                            start
                        };
                        self.parser.incomplete.extend_from_slice(&buf[keep..decodable]);
                        if has_marker {
                            finish(self, route, b'\r');
                        }
                        return;
                    }
                }
            }

            if is_commit_char(ch, markers) {
                self.parser.finish_pair();
                if let Some(m) = mxp.as_deref_mut() {
                    self.flush_mxp(m);
                    if m.end_line(ch, self.parser.line_text.len()) {
                        pos += 1;
                        continue;
                    }
                }
                if ch == END_OF_FILE && from_server {
                    let now = (self.clock)();
                    self.parser.hints.event(LinkEvent::Prompt, now);
                }
                finish(self, route, ch);
                pos += 1;
                continue;
            }

            // A run of text up to the next control byte.
            let run_end = buf[pos..decodable]
                .iter()
                .position(|b| *b == ESC || is_commit_char(*b, markers))
                .map_or(decodable, |i| pos + i);
            if run_end == pos {
                // Only reachable for the flush marker, handled above as a commit char.
                pos += 1;
                continue;
            }
            let at_end = run_end == decodable;
            let start = self.parser.line_text.len();
            let held = self.decode_text(&buf[pos..run_end], at_end && from_server);
            if let Some(m) = mxp.as_deref_mut() {
                if self.parser.line_format.len() > start {
                    let units = self.parser.line_text.split_off(start);
                    let cells = self.parser.line_format.split_off(start);
                    let mut reset = false;
                    for (unit, cell) in units.into_iter().zip(cells) {
                        let redirected = route.destination.is_some();
                        let cell = if reset { self.sgr.tchar() } else { cell };
                        let br = m.push(
                            unit,
                            &mut self.parser.line_text,
                            &mut self.parser.line_format,
                            cell,
                            &mut self.parser.hints,
                            route,
                        );
                        if redirected && route.destination.is_none() {
                            // Mudlet resets colours on </DEST>, including the
                            // rest of this already-decoded run.
                            self.sgr = crate::SgrState::new(&self.palette);
                            reset = true;
                        }
                        if route.destination.is_some() {
                            self.parser.line_text.truncate(65_536);
                            self.parser.line_format.truncate(65_536);
                        }
                        if br {
                            finish(self, route, END_OF_TRANSMISSION);
                            if let Some(width) = m.take_rule(self.wrap_at) {
                                // HR inserts a separate inert row, never a new action.
                                self.parser.line_text.resize(width, u16::from(b'-'));
                                self.parser.line_format.resize(width, cell);
                                finish(self, route, END_OF_TRANSMISSION);
                            }
                        }
                    }
                }
            }
            if held > 0 {
                // A character is split over two chunks: keep its first bytes.
                self.parser.incomplete.extend_from_slice(&buf[run_end - held..run_end]);
            }
            pos = run_end;
        }
    }

    /// `CSI n C`: the game moves the cursor right; shown as spaces.
    fn cursor_forward(&mut self, parameters: &str) {
        let n: usize = match parameters {
            "" => 1,
            p => p.parse().unwrap_or(0),
        };
        let room = 999usize.saturating_sub(self.parser.line_text.len());
        let background = self.palette.bg;
        let format = TChar::new(background, background, self.sgr.flags(), 0);
        for _ in 0..n.min(room) {
            self.parser.line_text.push(u16::from(b' '));
            self.parser.line_format.push(format);
        }
    }

    /// Decodes text bytes onto the pending line. Returns how many bytes at the
    /// end are the start of a character to hold for the next chunk (only when
    /// `may_hold`).
    fn decode_text(&mut self, bytes: &[u8], may_hold: bool) -> usize {
        let mut format = self.sgr.tchar();
        self.parser.retained_style.apply(&mut format);
        format.uri_hint = self.parser.uri_hint;
        if let TextDecoder::Other(decoder) = &self.parser.decoder {
            let codec = decoder.encoding();
            if matches!(codec.name(), "Big5" | "EUC-KR" | "GBK" | "gb18030") {
                self.parser.decode_pairs(codec, bytes, format);
                return 0;
            }
        }
        let before = self.parser.line_text.len();
        let mut held = 0;
        let parser = &mut self.parser;
        match &mut parser.decoder {
            TextDecoder::Ascii => {
                parser.line_text.extend(
                    bytes
                        .iter()
                        .map(|b| if *b < 0x80 { u16::from(*b) } else { REPLACEMENT }),
                );
            }
            TextDecoder::Latin1 => parser.line_text.extend(bytes.iter().map(|b| u16::from(*b))),
            TextDecoder::SingleByte(table) => parser.line_text.extend(bytes.iter().map(|&b| {
                if b < 0x80 {
                    u16::from(b)
                } else {
                    table[usize::from(b - 0x80)]
                }
            })),
            TextDecoder::Utf8 => {
                let mut rest = bytes;
                while !rest.is_empty() {
                    match std::str::from_utf8(rest) {
                        Ok(s) => {
                            push_str(&mut parser.line_text, s);
                            break;
                        }
                        Err(e) => {
                            let (valid, bad) = rest.split_at(e.valid_up_to());
                            // from_utf8 has just checked this part.
                            push_str(&mut parser.line_text, std::str::from_utf8(valid).unwrap_or(""));
                            match e.error_len() {
                                Some(n) => {
                                    parser.line_text.push(REPLACEMENT);
                                    rest = &bad[n..];
                                }
                                None if may_hold => {
                                    held = bad.len();
                                    break;
                                }
                                None => {
                                    parser.line_text.push(REPLACEMENT);
                                    break;
                                }
                            }
                        }
                    }
                }
            }
            TextDecoder::Other(decoder) => {
                // The decoder keeps the lead byte of a split character itself,
                // also across an SGR sequence between its bytes.
                let mut out = vec![
                    0u16;
                    decoder
                        .max_utf16_buffer_length(bytes.len())
                        .unwrap_or(bytes.len() * 2 + 4)
                ];
                let (_, _, written, _) = decoder.decode_to_utf16(bytes, &mut out, false);
                parser.line_text.extend_from_slice(&out[..written]);
            }
        }
        let added = parser.line_text.len() - before;
        parser.line_format.extend(std::iter::repeat_n(format, added));
        held
    }

    /// Ends the pending line: stores it, lets the caller's triggers see it,
    /// wraps it and opens the next line.
    fn commit_line(&mut self, ch: u8, on_line: &mut dyn FnMut(&mut TBuffer, usize)) {
        if ch == b'\r' && self.parser.line_text.is_empty() {
            return;
        }
        let row = Line {
            text: std::mem::take(&mut self.parser.line_text),
            format: std::mem::take(&mut self.parser.line_format).into(),
            time: (self.clock)(),
            prompt: ch == END_OF_FILE,
            ..Line::default()
        };
        self.commit_decoded(row, on_line);
    }

    /// Commit a decoded line, preserving its original arrival time.
    pub fn commit_decoded(&mut self, row: Line, on_line: &mut dyn FnMut(&mut TBuffer, usize)) {
        let Line {
            mut text,
            mut format,
            time,
            prompt,
            ..
        } = row;
        assert_eq!(text.len(), format.len());
        if text.is_empty() {
            match self.blank_line_behaviour {
                BlankLineBehaviour::Show => {}
                BlankLineBehaviour::Hide => return,
                BlankLineBehaviour::ReplaceWithSpace => {
                    let background = self.palette.bg;
                    text.push(u16::from(b' '));
                    format.push(TChar::new(background, background, self.sgr.flags(), 0));
                }
            }
        }
        if self.lines.is_empty() {
            self.append_empty_line();
        }
        let previous_len = self.lines.len();
        self.uncounted_units += text.len();
        // Repeated display rows often have identical styling, including ANSI runs.
        // Bound the cache to one modest row and never retain its text.
        if !format.is_empty() && format.len() <= 4096 {
            if format == self.last_format {
                format = self.last_format.clone();
            } else {
                self.last_format = format.clone();
            }
        }
        let last = self.lines.back_mut().expect("the buffer has a line");
        if last.is_empty() {
            last.trigger_row = crate::buffer::next_row();
            last.text = text;
            last.format = format;
            last.time = time;
            last.prompt = prompt;
        } else {
            self.lines.push_back(Line {
                text,
                format,
                time,
                prompt,
                wrap_gap: 0,
                trigger_row: crate::buffer::next_row(),
            });
        }
        let line_number = self.lines.len() - 1;
        self.cursor_y = line_number as i32;

        on_line(self, line_number);

        if self.defer_wrap && line_number < self.lines.len() {
            self.deferred_from.get_or_insert(self.lines[line_number].trigger_row);
        }
        let added = if !self.defer_wrap && line_number < self.lines.len() {
            self.wrap_line(
                line_number as i32,
                self.wrap_at,
                self.wrap_indent,
                self.wrap_hanging_indent,
            )
        } else {
            0
        };
        if let Some(last) = self.lines.back_mut() {
            if last.is_empty() && last.time == WRAPPED_TIMESTAMP {
                last.time = NO_TIMESTAMP;
            }
        }
        if added == 0 || self.lines.back().is_some_and(|l| !l.is_empty()) {
            self.lines.push_back(Line {
                trigger_row: crate::buffer::next_row(),
                time: NO_TIMESTAMP,
                ..Line::default()
            });
        }
        if self.lines.len() > self.lines_limit {
            self.shrink_after_append(previous_len);
        }
        self.trim_units();
    }
}

fn push_str(out: &mut Vec<u16>, s: &str) {
    out.extend(s.encode_utf16());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tchar::{Attr, Color};

    #[test]
    fn a_new_connection_keeps_the_link_and_palette_settings() {
        const LINK: &[u8] = b"\x1b]8;;https://example.test/\x1b\\link\x1b]8;;\x1b\\\n";
        const RED: &[u8] = b"\x1b]P1010203\x1b\\";
        for on in [false, true] {
            let mut b = TBuffer::new();
            b.set_osc8_enabled(on);
            b.allow_palette_changes(on);
            b.reset_stream();
            b.feed_with(LINK, false, &mut |_, _| {});
            b.feed_with(RED, false, &mut |_, _| {});
            assert_eq!(!b.parser.hints.entries.is_empty(), on);
            assert_eq!(b.take_palette_change().is_some(), on);
        }
    }

    #[test]
    fn text_without_a_width_is_bounded_too() {
        let units = |b: &TBuffer| b.lines.iter().map(Line::len).sum::<usize>();
        let limit = 4_000_000 + 4_000_000 / 16 + 100_000;
        let row = "\u{200b}".repeat(50_000);
        for defer in [false, true] {
            let mut b = TBuffer::new();
            b.wrap_at = 80;
            b.defer_wrap = defer;
            for n in 0..200 {
                b.feed_with(format!("{n}{row}\n").as_bytes(), false, &mut |_, _| {});
                assert!(units(&b) <= limit, "{}", units(&b));
            }
            // The newest text stays, and the display hears about the rest.
            let last = b.lines.len() - 2;
            assert!(b.lines[last].text_string().starts_with("199"));
            assert_eq!(b.cursor_y as usize, last);
            let gone: usize = b
                .take_events()
                .iter()
                .map(|crate::BufferEvent::Shrunk { count }| count)
                .sum();
            assert_eq!(gone + b.lines.len(), 201);
        }
        let mut b = TBuffer::new();
        b.wrap_at = 80;
        for _ in 0..200 {
            b.append_str(&format!("{row}\n"));
            assert!(units(&b) <= limit, "{}", units(&b));
        }
        // An ordinary full buffer is not touched.
        let mut b = TBuffer::new();
        let text = "x".repeat(120);
        for _ in 0..9_000 {
            b.append_str(&format!("{text}\n"));
        }
        assert_eq!(b.lines.len(), 9_001);
    }

    #[test]
    fn deferred_rows_are_wrapped_together_and_stop_before_a_pass_row() {
        let mut b = TBuffer::new();
        b.wrap_at = 5;
        b.defer_wrap = true;
        b.feed_with(b"aaaa bbbb\ncccc dddd\n", false, &mut |_, _| {});
        b.defer_wrap = false;
        let text = |b: &TBuffer| b.lines.iter().map(|l| l.text_string()).collect::<Vec<_>>();
        assert_eq!(text(&b), ["aaaa bbbb", "cccc dddd", ""]);
        let first = b.deferred_from.take().unwrap();
        assert_eq!(first, b.lines[0].trigger_row);
        b.pass_rows.push(b.lines[1].trigger_row);
        b.finish_wrap(0);
        assert_eq!(b.lines[b.lines.len() - 2].text_string(), "cccc dddd");
        b.pass_rows.clear();
        b.finish_wrap(0);
        assert!(b.lines.iter().all(|l| l.len() <= 5), "{:?}", text(&b));
    }

    #[test]
    fn web_hints_check_authority_and_evict_without_id_reuse() {
        let mut b = TBuffer::new();
        let first = b.parser.hints.add("https://example.org/").unwrap();
        for bad in [
            "javascript:bad",
            "http:///path",
            "https://user:pwd@host",
            "https://a\\b",
            "https://example.org:0",
            "https://example.org:65536",
            "https://127.1",
            "https://0x7f000001",
            "https://a..b/",
            "https://%65xample.org/",
            "https://example.org/bad target",
            "https://[::1]x",
        ] {
            assert!(b.parser.hints.add(bad).is_none(), "{bad}");
        }
        assert!(b
            .parser
            .hints
            .add(&format!("https://host/{}", "x".repeat(500)))
            .is_none());
        assert!(b.parser.hints.add("https://127.0.0.1:4000/").is_some());
        assert!(b.parser.hints.add("Http://[::1]:123").is_some());
        for _ in 0..253 {
            b.parser.hints.add("http://host/").unwrap();
        }
        assert_eq!(b.uri_hint(first), Some("https://example.org/"));
        let last = b.parser.hints.add("http://host/path?key=value#hash").unwrap();
        assert_ne!(first, last);
        assert_eq!(b.uri_hint(first), None);
        assert_eq!(b.uri_hint(last), Some("http://host/path?key=value#hash"));
    }

    fn buf() -> TBuffer {
        let mut b = TBuffer::new();
        b.clock = || 1000;
        b
    }

    fn hint_of(b: &TBuffer, line: usize, column: usize) -> u32 {
        b.lines[line].format[column].uri_hint
    }

    #[test]
    fn osc_palette_permission_and_overlong_link_across_packets() {
        let mut b = buf();
        let old = b.palette.ansi[1];
        b.feed(b"\x1b]P1010203\x07", true);
        assert_eq!(b.palette.ansi[1], old);
        b.allow_palette_changes(true);
        b.feed(b"\x1b]P1010203\x07", true);
        assert_eq!(b.palette.ansi[1], crate::Color::rgb(1, 2, 3));
        b.feed(b"before\x1b]8;;https://example.org/", true);
        b.feed(&[b'x'; 4500], true);
        b.feed(&[b'x'; 500], true);
        b.feed(b"\x1b\\after\n", true);
        assert_eq!(texts(&b)[0], "beforeafter");
    }

    #[test]
    fn osc8_config_styles_a_link_without_touching_the_cells() {
        let mut b = buf();
        b.feed(
            b"a\x1b]8;;https://game.example/map?config={\"style\":{\"color\":\"red\"},\"tooltip\":\"Map\"}&z=1\x1b\\b\x1b]8;;\x1b\\c\n",
            true,
        );
        assert_eq!(texts(&b)[0], "abc");
        let (plain, id) = (b.lines[0].format[0], hint_of(&b, 0, 1));
        assert_eq!((hint_of(&b, 0, 0), hint_of(&b, 0, 2)), (0, 0));
        // Scripts read the colours the game sent, not the link look.
        assert_eq!(
            (b.lines[0].format[1].fg, b.lines[0].format[1].flags),
            (plain.fg, plain.flags)
        );
        let hint = b.link_hint(id).unwrap();
        assert_eq!(hint.uri.as_deref(), Some("https://game.example/map?z=1"));
        assert_eq!(hint.tooltip(), Some("Map"));
        assert_eq!(hint.config.style.base.fg, Some(Color::rgb(255, 0, 0)));
    }

    #[test]
    fn osc8_commands_and_presets_never_become_lua_links() {
        let mut b = buf();
        b.feed(
            b"\x1b]8;;preset:exit?config={\"s\":{\"b\":true},\"sp\":true}\x1b\\x\x1b]8;;send:north?preset=exit\x1b\\N\x1b]8;;\x1b\\\n",
            true,
        );
        assert_eq!(hint_of(&b, 0, 0), 0, "a preset links nothing");
        let id = hint_of(&b, 0, 1);
        assert_eq!(b.lines[0].format[1].link_index, 0);
        let hint = b.link_hint(id).unwrap();
        assert_eq!(
            (hint.uri.as_deref(), hint.commands[0].command.as_str()),
            (None, "north")
        );
        assert!(hint.masked() && hint.config.style.base.bold == Some(true));
        assert!(b.link_hint_click(id) && !b.link_hint(id).unwrap().masked());
        assert!(!b.link_hint_click(0) && !b.link_hint_click(id + 1000));
    }

    #[test]
    fn osc8_menu_addresses_pass_the_same_checks() {
        let mut b = buf();
        b.feed(
            b"\x1b]8;;https://game.example/a?config={\"menu\":[{\"Ok\":\"https://game.example/b\"},{\"No\":\"https://0x7f.1/\"},{\"No\":\"http://a b/\"}]}\x1b\\x\x1b]8;;\x1b\\\n",
            true,
        );
        let commands = b.link_hint(hint_of(&b, 0, 0)).unwrap().choices();
        assert!(commands.iter().all(|c| c.web));
        assert_eq!(
            commands.iter().map(|c| c.command.as_str()).collect::<Vec<_>>(),
            ["https://game.example/a", "https://game.example/b"]
        );
    }

    #[test]
    fn osc8_selection_is_shared_by_group_and_value() {
        let mut b = buf();
        let add = |b: &mut TBuffer, value: &str, more: &str| {
            let line = b.lines.len() - 1;
            b.feed(
                format!("\x1b]8;;send:pick?config={{\"selection\":{{\"group\":\"g\",\"value\":\"{value}\"{more}}}}}\x1b\\x\x1b]8;;\x1b\\\n")
                    .as_bytes(),
                true,
            );
            hint_of(b, line, 0)
        };
        let on = |b: &TBuffer, id| b.link_hint(id).unwrap().config.selected;
        let (one, two, same) = (add(&mut b, "1", ""), add(&mut b, "2", ""), add(&mut b, "1", ""));
        assert!(b.link_hint_click(one));
        assert_eq!([one, two, same].map(|id| on(&b, id)), [true, false, true]);
        assert!(b.link_hint_click(two));
        assert_eq!([one, two, same].map(|id| on(&b, id)), [false, true, false]);
        assert!(b.link_hint_click(two));
        assert!(!on(&b, two), "a second use clears a toggle");
        // The game's newest link sets the state it names.
        let latest = add(&mut b, "1", ",\"selected\":true");
        assert!(on(&b, latest) && on(&b, one) && !on(&b, two));
        // Without `exclusive` the others stay as they are.
        let free = add(&mut b, "3", ",\"exclusive\":false,\"toggle\":false");
        assert!(b.link_hint_click(free) && b.link_hint_click(free));
        assert!(on(&b, free) && on(&b, one));
        // A spoiler opens before it can be selected.
        let line = b.lines.len() - 1;
        b.feed(
            b"\x1b]8;;send:p?config={\"spoiler\":true,\"selection\":{\"group\":\"h\"}}\x1b\\x\x1b]8;;\x1b\\\n",
            true,
        );
        let masked = hint_of(&b, line, 0);
        assert!(b.link_hint_click(masked) && !on(&b, masked));
        assert!(b.link_hint_click(masked) && on(&b, masked));
    }

    #[test]
    fn osc8_with_nothing_usable_is_no_hint() {
        let mut b = buf();
        for uri in [
            "javascript:alert(1)",
            "gmcp:Core.Ping",
            "telnet://host:23",
            "local:",
            "send:a%0Ab",
            "nonsense",
        ] {
            b.feed(format!("\x1b]8;;{uri}\x1b\\x\x1b]8;;\x1b\\\n").as_bytes(), true);
        }
        assert!(b.lines.iter().all(|l| l.format.iter().all(|c| c.uri_hint == 0)));
        // A refused address keeps the look and stays inert.
        b.feed(
            b"\x1b]8;;javascript:x?config={\"t\":\"tip\"}\x1b\\y\x1b]8;;\x1b\\\n",
            true,
        );
        let line = b.lines.len() - 2;
        let hint = b.link_hint(hint_of(&b, line, 0)).unwrap();
        assert!(hint.uri.is_none() && hint.commands.is_empty() && hint.tooltip() == Some("tip"));
    }

    #[test]
    fn links_expire_on_prompt_input_and_output() {
        use std::sync::atomic::{AtomicI64, Ordering};
        static NOW: AtomicI64 = AtomicI64::new(1000);
        let mut b = TBuffer::new();
        b.clock = || NOW.load(Ordering::Relaxed);
        let link = |expire: &str| {
            format!("\x1b]8;;send:x?config={{\"v\":{{\"action\":\"conceal\",\"expire\":{{\"{expire}\":true}}}}}}\x1b\\L\x1b]8;;\x1b\\")
        };
        b.feed(
            format!("{}{}{}\n", link("prompt"), link("input"), link("output")).as_bytes(),
            true,
        );
        let ids = [hint_of(&b, 0, 0), hint_of(&b, 0, 1), hint_of(&b, 0, 2)];
        let hidden = |b: &TBuffer| ids.map(|id| b.link_hint(id).unwrap().hidden(NOW.load(Ordering::Relaxed)));
        b.feed(b"> \xff", true);
        assert_eq!(hidden(&b), [false, false, false], "its own prompt does not count");
        b.feed(b"> \xff", true);
        assert_eq!(hidden(&b), [true, false, false]);
        b.link_hint_input();
        assert_eq!(hidden(&b), [true, true, false]);
        b.feed(b"echo\n", false);
        NOW.store(1600, Ordering::Relaxed);
        b.feed(b"local echo\n", false);
        assert_eq!(hidden(&b), [true, true, false], "script output is not game output");
        b.feed(b"more\n", true);
        assert_eq!(hidden(&b), [true, true, true]);
    }

    fn texts(b: &TBuffer) -> Vec<String> {
        b.lines.iter().map(Line::text_string).collect()
    }

    #[test]
    fn plain_lines() {
        let mut b = buf();
        b.feed(b"Hello\nWorld\n", true);
        assert_eq!(texts(&b), ["Hello", "World", ""]);
        assert_eq!(b.lines[0].time, 1000);
        assert_eq!(b.lines[2].time, NO_TIMESTAMP);
        assert!(!b.lines[0].prompt);
    }

    #[test]
    fn line_split_over_chunks_and_prompt() {
        let mut b = buf();
        b.feed(b"Hel", true);
        assert_eq!(texts(&b), [""]);
        assert_eq!(b.pending_line(), "Hel");
        b.feed(b"lo\nHP: 10>\xff", true);
        assert_eq!(texts(&b), ["Hello", "HP: 10>", ""]);
        assert!(b.lines[1].prompt);
    }

    #[test]
    fn raw_carriage_return_in_osc8_never_disappears_between_chunks() {
        let data = b"\x1b]8;;https://game.example/a\rb\x07X\x1b]8;;\x07\n";
        for size in 1..=data.len() {
            let mut b = buf();
            for part in data.chunks(size) {
                b.feed_text_with(part, &mut |_, _| {});
            }
            assert_eq!(texts(&b), ["X", ""], "chunk size {size}");
            assert_eq!(hint_of(&b, 0, 0), 0, "chunk size {size}");
        }
    }

    #[test]
    fn synthetic_carriage_return_keeps_split_utf8_for_next_line() {
        let mut b = buf();
        b.feed(b"a\xc3\r", true);
        assert_eq!(texts(&b), ["a", ""]);
        b.feed(b"\xa9\n", true);
        assert_eq!(texts(&b), ["a", "é", ""]);
    }

    #[test]
    fn flush_marker_ends_partial_line() {
        let mut b = buf();
        b.feed(b"Password: \r", true);
        assert_eq!(texts(&b), ["Password: ", ""]);
        // Not from the game, a CR is just a line end too; an empty one adds nothing.
        b.feed(b"\r", false);
        assert_eq!(texts(&b), ["Password: ", ""]);
    }

    #[test]
    fn sgr_colours_text() {
        let mut b = buf();
        b.feed(b"a\x1b[1;31mb\x1b[0mc\n", true);
        assert_eq!(texts(&b)[0], "abc");
        let f = &b.lines[0].format;
        assert_eq!(f[0], TChar::default());
        assert_eq!(f[1].fg, Color::rgb(255, 0, 0));
        assert_eq!(f[1].flags, Attr::BOLD_ASKED);
        assert_eq!(f[2], TChar::default());
    }

    #[test]
    fn sgr_split_over_chunks() {
        let mut b = buf();
        for chunk in [&b"a\x1b"[..], b"[3", b"8;5;1", b"96mb\n"] {
            b.feed(chunk, true);
        }
        assert_eq!(texts(&b)[0], "ab");
        assert_eq!(b.lines[0].format[1].fg, Color::rgb(255, 0, 0));
    }

    #[test]
    fn sgr_split_with_flush_marker_keeps_sequence() {
        let mut b = buf();
        b.feed(b"a\x1b[3\r", true);
        assert_eq!(texts(&b), ["a", ""]);
        b.feed(b"1mb\n", true);
        assert_eq!(texts(&b), ["a", "b", ""]);
        assert_eq!(b.lines[1].format[0].fg, Color::rgb(128, 0, 0));
    }

    #[test]
    fn other_sequences_are_swallowed() {
        let mut b = buf();
        b.feed(
            b"a\x1b[2Jb\x1b[?25lc\x1b(Bd\x1b7e\x1b]0;title\x07f\x1bPdata\x1b\\g\x1b]8;;http://x\x1b\\h\n",
            true,
        );
        assert_eq!(texts(&b)[0], "abcdefgh");
        // A stray ESC does not eat the byte after it.
        b.feed(b"x\x1bZy\n", true);
        assert_eq!(texts(&b)[1], "xZy");
    }

    #[test]
    fn osc_split_over_chunks_and_ended_by_newline() {
        let mut b = buf();
        b.feed(b"a\x1b]0;ti", true);
        b.feed(b"tle\x1b", true);
        b.feed(b"\\b\n", true);
        assert_eq!(texts(&b)[0], "ab");
        b.feed(b"c\x1b]0;never ended\nd\n", true);
        assert_eq!(texts(&b)[1..3], ["c", "d"]);
    }

    #[test]
    fn overlong_csi_is_dropped() {
        let mut b = buf();
        let mut data = b"a\x1b[".to_vec();
        data.extend(std::iter::repeat_n(b'1', 5000));
        data.extend_from_slice(b"mb\n");
        b.feed(&data, true);
        assert_eq!(texts(&b)[0], "ab");
    }

    #[test]
    fn cursor_forward_makes_spaces() {
        let mut b = buf();
        b.feed(b"a\x1b[3Cb\x1b[Cc\n", true);
        assert_eq!(texts(&b)[0], "a   b c");
        assert_eq!(b.lines[0].format[1].fg, Color::BLACK);
    }

    #[test]
    fn raw_carriage_return_ends_incomplete_utf8_in_any_chunk() {
        for size in 1..=5 {
            let mut b = buf();
            for part in b"a\xe9\rb\n".chunks(size) {
                b.feed_text_with(part, &mut |_, _| {});
            }
            assert_eq!(texts(&b), ["a�", "b", ""]);
        }
    }

    #[test]
    fn utf8_split_invalid_and_astral() {
        let mut b = buf();
        b.feed(b"caf\xc3", true);
        b.feed(b"\xa9 \xf0\x9f\x98\x80 \xff", true);
        // 0xff ended the line as a prompt.
        assert_eq!(texts(&b)[0], "café 😀 ");
        // An astral character is two UTF-16 units, each with a format.
        assert_eq!(b.lines[0].len(), 8);
        assert_eq!(b.lines[0].format.len(), 8);
        b.feed(b"a\xc3(b\xe2\x82\nc\xef\xbb\xbfd\n", true);
        assert_eq!(texts(&b)[1..3], ["a\u{fffd}(b\u{fffd}", "c\u{feff}d"]);
        // Local data cannot be continued later: no holding back.
        b.feed(b"x\xc3", false);
        assert_eq!(b.pending_line(), "x\u{fffd}");
    }

    #[test]
    fn other_encodings() {
        let mut b = buf();
        b.set_decoder(TextDecoder::Latin1);
        b.feed(b"caf\xe9\n", true);
        b.set_decoder(TextDecoder::Ascii);
        b.feed(b"caf\xe9\n", true);
        b.set_decoder(TextDecoder::for_label("GBK").unwrap());
        // "中文" with the second character split over chunks and an SGR inside it.
        b.feed(b"\xd6\xd0\xce", true);
        b.feed(b"\x1b[31m\xc4\n", true);
        b.set_decoder(TextDecoder::for_label("windows-1252").unwrap());
        b.feed(b"\x80\n", true);
        assert_eq!(texts(&b)[..4], ["café", "caf\u{fffd}", "中文", "€"]);
        assert!(TextDecoder::for_label("no-such-encoding").is_none());
    }

    #[test]
    fn blank_line_behaviour() {
        let mut b = buf();
        b.blank_line_behaviour = BlankLineBehaviour::Hide;
        b.feed(b"a\n\nb\n", true);
        assert_eq!(texts(&b), ["a", "b", ""]);
        b.blank_line_behaviour = BlankLineBehaviour::ReplaceWithSpace;
        b.feed(b"\nc\n", true);
        assert_eq!(texts(&b), ["a", "b", " ", "c", ""]);
    }

    #[test]
    fn on_line_sees_each_line_before_wrapping() {
        let mut b = buf();
        b.wrap_at = 5;
        let mut seen = Vec::new();
        b.feed_with(b"one two three\nx\n", true, &mut |buffer, n| {
            seen.push((n, buffer.line_text(n).unwrap()));
        });
        assert_eq!(seen, [(0, "one two three".to_string()), (3, "x".to_string())]);
        assert_eq!(texts(&b), ["one ", "two ", "three", "x", ""]);
    }
}
/// Private parser copy for bounded read-ahead. It never sees the live
/// scrollback, link store, clock, or trigger callbacks.
pub struct IngestPipeline(TBuffer);

pub struct Prediction {
    retained_style: crate::mxp::Style,
    before: crate::SgrState,
    after: crate::SgrState,
    palette: crate::Palette,
    row: Line,
}

impl TBuffer {
    fn aligned(&self) -> bool {
        let p = &self.parser;
        matches!(p.decoder, TextDecoder::Utf8)
            && p.incomplete.is_empty()
            && p.line_text.is_empty()
            && !p.got_esc
            && !p.got_esc_charset
            && !p.got_csi
            && !p.got_osc
            && !p.got_string
            && p.uri_hint == 0
    }

    pub fn ingest_pipeline(&self) -> Option<IngestPipeline> {
        if !self.aligned() {
            return None;
        }
        let mut copy = Self::new();
        copy.palette = self.palette.clone();
        copy.sgr = self.sgr.clone();
        copy.parser.retained_style = self.parser.retained_style;
        copy.clock = || 0;
        Some(IngestPipeline(copy))
    }

    /// Validate again after every trigger. A rejected prediction has no
    /// side effects and its bytes must go through the regular parser.
    pub fn accept_prediction(&mut self, prediction: Prediction) -> Option<Line> {
        if !self.aligned()
            || self.parser.retained_style != prediction.retained_style
            || self.palette != prediction.palette
            || self.sgr != prediction.before
        {
            return None;
        }
        self.sgr = prediction.after;
        let now = (self.clock)();
        self.parser.hints.event(LinkEvent::Output, now);
        let mut row = prediction.row;
        row.time = (self.clock)();
        Some(row)
    }
}

impl IngestPipeline {
    pub fn predict(&mut self, bytes: &[u8]) -> Option<Prediction> {
        // Only complete UTF-8 lines with ordinary text and CSI are eligible.
        // OSC, MXP, prompts and partial sequences stay on the session thread.
        let body = bytes.strip_suffix(b"\n")?;
        if body.len() > 8192
            || body.iter().any(|b| is_commit_char(*b, false))
            || body.split(|b| *b == ESC).skip(1).any(|s| !s.starts_with(b"["))
        {
            return None;
        }
        let before = self.0.sgr.clone();
        let row = self.0.decode_segment(bytes)?;
        if !self.0.aligned() {
            return None;
        }
        Some(Prediction {
            retained_style: self.0.parser.retained_style,
            before,
            after: self.0.sgr.clone(),
            palette: self.0.palette.clone(),
            row,
        })
    }
}

#[cfg(test)]
mod ingest_tests {
    use super::*;
    #[test]
    fn reject_stale_predictions_and_defer_link_sequences() {
        let mut b = TBuffer::new();
        let mut worker = b.ingest_pipeline().unwrap();
        let first = worker.predict(b"\x1b[31mred\n").unwrap();
        let second = worker.predict(b"still red\n").unwrap();
        let row = b.accept_prediction(first).unwrap();
        b.commit_decoded(row, &mut |b, _| b.feed(b"\x1b[32m", true));
        assert!(b.accept_prediction(second).is_none());
        assert!(worker.predict(b"\x1b]8;;send:n\x07north\n").is_none());
        b.feed(b"partial", true);
        assert!(b.ingest_pipeline().is_none());
    }
    #[test]
    fn rejected_frames_stay_literal_and_unknown_destinations_leave_text_in_main() {
        let mut b = TBuffer::default();
        let mut open = crate::mxp::Mxp::default();
        let rows = b.decode_mxp_frames(b"<FRAME tab>\n", false, &mut open, &mut |_| panic!("insecure frame"));
        assert_eq!(rows[0].0.text_string(), "<FRAME tab>");
        let mut secure = crate::mxp::Mxp::secure();
        let rows = b.decode_mxp_frames(b"<FRAME tab><DEST x>main</DEST>\n", false, &mut secure, &mut |_| false);
        assert_eq!(rows[0].0.text_string(), "<FRAME tab>main");
    }

    #[test]
    fn route_split_destinations_without_consuming_the_main_prompt() {
        let bytes = b"<FRAME tab>before<DEST tab>\x1b[31mone\ntwo</DEST>after\n";
        for chunk in [1, 7, bytes.len()] {
            let mut b = TBuffer::default();
            let mut m = crate::mxp::Mxp::secure();
            let mut main = Vec::new();
            let mut frame = Vec::<String>::new();
            for data in bytes.chunks(chunk) {
                main.extend(b.decode_mxp_frames(data, false, &mut m, &mut |request| {
                    if let crate::mxp::frames::Request::Line { name, text, cells } = request {
                        assert_eq!(name, "tab");
                        assert_eq!(cells.len(), text.len());
                        frame.push(String::from_utf16_lossy(&text));
                    }
                    true
                }));
            }
            assert_eq!(main.len(), 1);
            assert_eq!(main[0].0.text_string(), "beforeafter");
            assert_eq!(main[0].0.format[0].fg, main[0].0.format[6].fg);
            assert_eq!(frame, ["one", "two"]);
        }
    }
}
