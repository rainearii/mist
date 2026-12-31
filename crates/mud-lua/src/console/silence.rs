// Ported from Mudlet src/TLuaInterpreterUI.cpp (silenceLine, silenceText),
// src/TBuffer.cpp (silenceLine, silenceText) at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2013-2024, 2026 by Stephen Lyons,
// 2014-2017 by Ahmed Charles, 2016 by Eric Wallace, 2016 by Chris Leacy,
// 2016-2018 by Ian Adkins, 2017 by Chris Reid, 2022-2023 by Lecker Kebap.
// GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

//! Screen reader announcements (Mudlet TLuaInterpreterUI, TBuffer and TTextEdit).
use super::*;

impl Windows {
    fn affected_rows(&self) -> Vec<usize> {
        match &self.active_line {
            Some(layout) => layout.positions(&self.main.buffer),
            None => vec![self.main.cursor().y as usize],
        }
    }

    fn silence(&mut self, text: Option<&str>) {
        for index in self.affected_rows() {
            let Some(row) = self.main.buffer.lines.get_mut(index) else {
                continue;
            };
            if let Some(text) = text {
                if text.is_empty() {
                    return;
                }
                // Advance by one scalar to include overlapping occurrences.
                let line = row.text_string();
                let len = text.encode_utf16().count();
                let mut offset = 0;
                let mut rest = line.as_str();
                let mut marked = 0;
                while let Some(i) = rest.find(text) {
                    offset += rest[..i].encode_utf16().count();
                    for cell in &mut row.format[offset.max(marked)..offset + len] {
                        cell.flags.insert(Attr::SILENCED);
                    }
                    marked = offset + len;
                    let ch = rest[i..].chars().next().unwrap();
                    offset += ch.len_utf16();
                    rest = &rest[i + ch.len_utf8()..];
                }
            } else {
                for cell in &mut row.format {
                    cell.flags.insert(Attr::SILENCED);
                }
            }
        }
    }

    pub fn queue_announcement(&mut self, text: &str, urgent: bool, kind: &'static str) {
        if text.trim().is_empty() {
            return;
        }
        let end = match text.len() {
            0..=2048 => text.len(),
            _ => text.char_indices().nth(2048).map_or(text.len(), |(at, _)| at),
        };
        self.announcement_id = self.announcement_id.wrapping_add(1);
        // In a burst most are never read out: the new one takes the room of the oldest.
        let limit = if self.reader { 256 } else { 32 };
        let mut kept = String::new();
        while self.announcements.len() >= limit {
            kept = self.announcements.pop_front().map(|old| old.2).unwrap_or_default();
        }
        kept.clear();
        kept.push_str(&text[..end]);
        self.announcements.push_back((self.announcement_id, urgent, kept, kind));
    }

    pub(crate) fn finish_announcements(&mut self) {
        if self.silence_incoming {
            self.silence(None);
            return;
        }
        let (mut audible, mut text) = std::mem::take(&mut self.speech);
        let buffer = &self.main.buffer;
        let mut now = None;
        'rows: for index in self.affected_rows() {
            let row = &buffer.lines[index];
            let checkpoint = audible.len();
            let plain =
                |cell: &mud_core::TChar| cell.uri_hint == 0 && !cell.flags.intersects(Attr::CONCEALED | Attr::SILENCED);
            if row.format.all(plain) {
                audible.reserve(row.text.len().min(4096 - audible.len()) + 1);
                audible.extend(row.text.iter().take(4096 - audible.len()));
                if audible.len() >= 4096 {
                    break;
                }
                audible.push(32);
                continue;
            }
            let mut units = row.text.as_slice();
            // A local link can overlap a server label without removing its
            // visibility rules. Check the entire row even at the speech limit.
            for run in row.format.as_slice().chunk_by(|a, b| a.uri_hint == b.uri_hint) {
                let (part, rest) = units.split_at(run.len().min(units.len()));
                units = rest;
                if run[0].uri_hint != 0 {
                    if let Some(hint) = buffer.link_hint(run[0].uri_hint) {
                        let hidden = hint.hidden(*now.get_or_insert_with(|| (buffer.clock)()));
                        if hidden && hint.whole_line() {
                            audible.truncate(checkpoint);
                            continue 'rows;
                        }
                        if hidden || hint.masked() {
                            continue;
                        }
                    } else if buffer.link_evicted_private(run[0].uri_hint) {
                        // Evicted metadata had masked this label.
                        continue;
                    }
                }
                audible.reserve(part.len().min(4096 - audible.len()) + 1);
                audible.extend(
                    part.iter()
                        .zip(run)
                        .filter_map(|(&unit, cell)| {
                            (!cell.flags.intersects(Attr::CONCEALED | Attr::SILENCED)).then_some(unit)
                        })
                        .take(4096 - audible.len()),
                );
            }
            if audible.len() >= 4096 {
                break;
            }
            audible.push(32);
        }
        mud_core::buffer::push_utf16(&mut text, &audible);
        let kind = if self.processing_prompt { "prompt" } else { "line" };
        self.queue_announcement(text.trim(), false, kind);
        audible.clear();
        text.clear();
        self.speech = (audible, text);
    }
}

pub(super) fn control(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    match a.func() {
        "getLineSilencing" => {
            if !a.is_empty() {
                return Err(a.raise("no arguments expected!"));
            }
            return ret(lua, w.silence_incoming);
        }
        "silenceText" => {
            if a.len() != 1 {
                return Err(a.raise(format!("exactly one argument expected, got {}!", a.len())));
            }
            w.silence(Some(&a.string(1, "text")?));
        }
        _ => {
            if a.len() > 1 {
                return Err(a.raise(format!("at most one argument expected, got {}!", a.len())));
            }
            if !matches!(a.get(1), None | Some(Value::Nil)) {
                match a.string(1, "silencing mode")?.as_str() {
                    "on" => w.silence_incoming = true,
                    "off" => {
                        w.silence_incoming = false;
                        return nothing();
                    }
                    _ => return warn(lua, "expected 'on' or 'off'"),
                }
            }
            w.silence(None);
        }
    }
    nothing()
}

pub(super) fn announce(_: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let text = a.string(1, "text to announce")?;
    let urgent = if a.len() > 1 {
        match a.string(2, "processing style")?.as_str() {
            "importantall" | "importantmostrecent" => true,
            "all" | "mostrecent" | "currentthenmostrecent" => false,
            style => return Err(a.raise(format!(
                "bad argument #2 type (processing should be one of importantall, importantmostrecent, all, mostrecent, currentthenmostrecent, got {style}!)"
            ))),
        }
    } else {
        false
    };
    w.queue_announcement(&text, urgent, "say");
    nothing()
}
