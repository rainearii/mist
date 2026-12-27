// Ported from Mudlet src/TBuffer.cpp (looksLikeWrappedProse,
// segmentEndsSettledSentence, endsAtServerWrapColumn) at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2014 by Ahmed Charles, 2014-2018,
// 2020, 2022-2024, 2026 by Stephen Lyons. GPL-2.0-or-later upstream; this
// port GPL-3.0-or-later.

//! Reconstruct word-wrapped game prose before logging and running triggers.
//! Heuristics follow Mudlet TBuffer.cpp at e78d575. Keep the physical tail
//! separate from the paragraph so each fit decision uses the server's width.
use super::Session;
use mud_core::buffer::Line;
use std::time::{Duration, Instant};

pub(super) struct Held {
    pub(super) row: Line,
    tail: String,
    width: usize,
    since: Instant,
}

const LIMIT: usize = 8192;
const FINALS: &[char] = &['.', '!', '?', '\'', '"', ')'];

fn prose(text: &str) -> bool {
    let body = text.trim_end();
    let Some(last) = body.chars().next_back() else {
        return false;
    };
    let padding = text[body.len()..].chars().count();
    if padding > 2
        || (padding == 2 && !FINALS.contains(&last))
        || !(last.is_alphanumeric() || FINALS.contains(&last) || ",;:".contains(last))
    {
        return false;
    }
    let mut count = 0;
    let mut letters = 0;
    for c in body.chars().filter(|c| !c.is_whitespace()) {
        count += 1;
        letters += usize::from(c.is_alphanumeric());
    }
    letters * 10 >= count * 6
}

fn marker(text: &str) -> bool {
    let Some((token, _)) = text.trim_start().split_once(' ') else {
        return false;
    };
    if matches!(token, "*" | "+" | "•" | "·" | "●" | "◦") {
        return true;
    }
    let digits = if let Some(s) = token.strip_prefix('[') {
        s.strip_suffix(']')
    } else if let Some(s) = token.strip_prefix('(') {
        s.strip_suffix(')')
    } else {
        token.strip_suffix(['.', ')'])
    };
    digits.is_some_and(|n| {
        !n.is_empty() && (n.len() <= 3 || token.starts_with('[')) && n.bytes().all(|b| b.is_ascii_digit())
    })
}

impl Held {
    fn continues(&self, next: &str) -> bool {
        if next.chars().take_while(|c| c.is_whitespace()).take(2).count() > 1 || marker(next) {
            return false;
        }
        if self
            .tail
            .split_whitespace()
            .zip(next.split_whitespace())
            .take_while(|(a, b)| a == b)
            .take(2)
            .count()
            == 2
        {
            return false;
        }
        let first = next.split_whitespace().next().unwrap_or_default();
        let sep = usize::from(!self.tail.ends_with(char::is_whitespace) && !next.starts_with(char::is_whitespace));
        let indent = usize::from(next.starts_with(char::is_whitespace));
        self.tail.encode_utf16().count() + sep + indent + first.encode_utf16().count() + 8 > self.width
    }

    fn join(self, mut row: Line) -> Line {
        let mut prior = self.row;
        if !self.tail.ends_with(char::is_whitespace) && row.text.first() != Some(&32) {
            prior.text.push(32);
            let space = *prior.format.last().expect("held nonempty prose");
            prior.format.push(space);
        }
        prior.text.append(&mut row.text);
        prior.format.append(&mut row.format);
        prior
    }
}

impl Session {
    pub fn server_wrap_wait(&self) -> Option<Duration> {
        self.held
            .as_ref()
            .map(|held| Duration::from_millis(300).saturating_sub(held.since.elapsed()))
    }

    pub fn flush_server_wrap(&mut self) {
        self.preceding_row(|_| false);
    }

    pub(super) fn wrap_segment(&mut self, bytes: &[u8], width: usize) {
        let row = self.profile.windows.borrow_mut().main.buffer.decode_segment(bytes);
        if let Some(row) = row {
            self.wrap_row(row, width);
        }
    }

    pub(super) fn wrap_row(&mut self, mut row: Line, width: usize) {
        let len = row.text.len();
        if len > width || len == 0 || Self::msp_pending(&self.profile, &row.text) {
            self.flush_server_wrap();
            self.render_line(&[], false, Some(row));
            return;
        }
        let tail = row.text_string();
        let is_prose = prose(&tail);
        if let Some(held) = self.preceding_row(|held| {
            is_prose && held.width == width && held.continues(&tail) && held.row.text.len() + len < LIMIT
        }) {
            row = held.join(row);
        }
        if len + 15 >= width && is_prose && !tail.ends_with(FINALS) {
            let held = Some(Held {
                row,
                tail,
                width,
                since: Instant::now(),
            });
            if self.synthetic && !self.local_text {
                self.feed.offline_row.replace(held);
            } else {
                self.held = held;
            }
        } else {
            self.render_line(&[], false, Some(row));
        }
    }
}
