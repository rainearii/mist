// Follows Mudlet src/ctelnet.cpp (framing and decompression) at e78d575.
// Copyright (C) 2002-2005 by Tomas Mecir, 2008-2013 by Heiko Koehn, 2013-2026
// by Stephen Lyons, 2014-2017 by Ahmed Charles, 2015 by Florian Scheel, 2016 by
// Ian Adkins, 2017 by Michael Hupp, 2017 by Colton Rasbury, 2023-2025 by Lecker
// Kebap. GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

//! Connection-local Telnet framing and MCCP1/2 (Mudlet cTelnet). Independent
//! of sockets so the same decoder can be driven by other byte transports.
pub mod codes;
pub mod msdp;
pub mod mssp;
pub mod telnet;

use flate2::{Decompress, FlushDecompress, Status};
use std::io::{self, ErrorKind};
pub use telnet::{Event, Telnet};

/// Feed one network read at a time. On a decode error discard the connection.
#[derive(Default)]
pub struct Decoder {
    pub telnet: Telnet,
    inflater: Option<Decompress>,
    /// Compressed bytes of the current read that a step left for the next one.
    rest: Vec<u8>,
    /// The inflater may hold more output without needing more input.
    drain: bool,
    /// Bytes inflated so far from the current read.
    expanded: usize,
}

/// What one step may inflate, and the events after which it stops. Each line
/// and message costs far more to handle than to inflate.
const STEP_BYTES: usize = 64 * 1024;
const STEP_EVENTS: usize = 2048;

impl Decoder {
    pub fn compressed(&self) -> bool {
        self.inflater.is_some()
    }

    pub fn feed(&mut self, input: &[u8]) -> io::Result<Vec<Event>> {
        self.feed_observed(input, |_| {})
    }

    /// Observe Telnet bytes after MCCP inflation, including the original
    /// negotiation and any uncompressed tail in the same socket read.
    pub fn feed_observed(&mut self, input: &[u8], observe: impl FnMut(&[u8])) -> io::Result<Vec<Event>> {
        self.run(input, observe, false)
    }

    /// Like `feed_observed`, but stops after a bounded amount of inflated
    /// text. A few KiB can inflate to megabytes, and the caller must get to
    /// serve the player in between. While `pending`, call again with no input
    /// before reading more.
    pub fn feed_step(&mut self, input: &[u8], observe: impl FnMut(&[u8])) -> io::Result<Vec<Event>> {
        self.run(input, observe, true)
    }

    pub fn pending(&self) -> bool {
        self.drain || !self.rest.is_empty()
    }

    fn run(&mut self, input: &[u8], mut observe: impl FnMut(&[u8]), step: bool) -> io::Result<Vec<Event>> {
        if !self.pending() {
            self.expanded = 0;
        }
        let mut held = std::mem::take(&mut self.rest);
        let mut input = if held.is_empty() {
            input
        } else {
            held.extend_from_slice(input);
            &held
        };
        let mut drain = std::mem::take(&mut self.drain);
        let mut events = Vec::new();
        let mut output = [0; 16384];
        let start = self.expanded;
        while !input.is_empty() || drain {
            if step && (self.expanded - start >= STEP_BYTES || events.len() >= STEP_EVENTS) {
                self.rest = input.to_vec();
                self.drain = drain;
                break;
            }
            if events.len() > 65536 {
                return Err(io::Error::new(
                    ErrorKind::InvalidData,
                    "too many Telnet events in one read",
                ));
            }
            let Some(inflater) = &mut self.inflater else {
                let before = events.len();
                let n = self.telnet.feed(input, &mut events);
                observe(&input[..n]);
                input = &input[n..];
                if matches!(events[before..].last(), Some(Event::StartCompression)) {
                    self.inflater = Some(Decompress::new(true));
                }
                continue;
            };
            let (read, written) = (inflater.total_in(), inflater.total_out());
            let status = inflater
                .decompress(input, &mut output, FlushDecompress::None)
                .map_err(|e| io::Error::new(ErrorKind::InvalidData, e))?;
            let consumed = (inflater.total_in() - read) as usize;
            let produced = (inflater.total_out() - written) as usize;
            input = &input[consumed..];
            self.expanded += produced;
            if self.expanded > 8 * 1024 * 1024 {
                return Err(io::Error::new(ErrorKind::InvalidData, "MCCP read exceeded 8 MiB"));
            }
            let before = events.len();
            observe(&output[..produced]);
            self.telnet.feed(&output[..produced], &mut events);
            if matches!(events[before..].last(), Some(Event::StartCompression)) {
                return Err(io::Error::new(ErrorKind::InvalidData, "nested MCCP stream"));
            }
            drain = produced == output.len();
            if status == Status::StreamEnd {
                // The next byte can be plain Telnet in this very same read.
                self.inflater = None;
                drain = false;
            } else if consumed == 0 && produced == 0 && !input.is_empty() {
                return Err(io::Error::new(ErrorKind::InvalidData, "stalled MCCP stream"));
            }
        }
        Ok(events)
    }
}

/// Encode a command exactly once. A blank send is already represented as LF
/// by the Lua API. Raw GMCP frames bypass this function.
pub fn command_bytes(command: &str, unix: bool) -> Vec<u8> {
    command_payload(command.as_bytes(), unix)
}

/// Frame an already encoded command, escaping any literal IAC once.
pub fn command_payload(mut bytes: &[u8], unix: bool) -> Vec<u8> {
    while matches!(bytes.last(), Some(b'\r' | b'\n')) {
        bytes = &bytes[..bytes.len() - 1];
    }
    let mut out = telnet::escape_iac(bytes);
    if !unix {
        out.push(b'\r');
    }
    out.push(b'\n');
    out
}
