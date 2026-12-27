//! Server-provided SEND suggestions are text only. They never enter the
//! Lua link store, transport queue or command interpreter.
use crate::{Attr, TChar};
use std::{
    collections::VecDeque,
    sync::atomic::{AtomicU32, Ordering},
};

#[derive(Default)]
pub struct SendState {
    current: u32,
    pending: Option<(usize, Vec<String>)>,
    recent: VecDeque<(u32, Vec<String>)>,
}

impl SendState {
    pub(crate) fn tag(&mut self, raw: &str, secure: bool, text: &[u16], cells: &[TChar]) {
        if raw.starts_with('/') {
            self.finish_label(text, cells);
        }
        self.end_line();
        if !secure || raw.starts_with('/') || raw.ends_with('/') {
            return;
        }
        let Some(commands) = parse(raw) else { return };
        self.begin(commands, text.len());
    }

    pub(crate) fn begin(&mut self, commands: Vec<String>, start: usize) {
        static NEXT: AtomicU32 = AtomicU32::new(1);
        // Exhaustion disables new suggestions instead of reusing a live ID.
        let Ok(id) = NEXT.try_update(Ordering::Relaxed, Ordering::Relaxed, |i| i.checked_add(1)) else {
            return;
        };
        self.current = id;
        if commands.iter().any(|cmd| cmd.contains("&text;")) {
            self.pending = Some((start, commands));
        } else {
            self.remember(commands);
        }
    }

    fn remember(&mut self, commands: Vec<String>) {
        if self.recent.len() == 256 {
            self.recent.pop_front();
        }
        self.recent.push_back((self.current, commands));
    }

    // Resolve only a complete, visible label on this physical row. Never
    // include concealed cells, or reinterpret replacement text as choices.
    fn finish_label(&mut self, text: &[u16], cells: &[TChar]) {
        let Some((start, mut commands)) = self.pending.take() else {
            return;
        };
        if start >= text.len() || text.len() - start > 256 || cells[start..].iter().any(|c| c.mxp_send != self.current)
        {
            return;
        }
        let Ok(label) = String::from_utf16(&text[start..]) else {
            return;
        };
        if label.trim().is_empty() || label.contains('|') || !printable(&label) {
            return;
        }
        let mut bytes = 0;
        for cmd in &mut commands {
            *cmd = cmd.replace("&text;", &label);
            bytes += cmd.len();
            if cmd.len() > 256 || bytes > 1024 {
                return;
            }
        }
        self.remember(commands);
    }

    pub(crate) fn end_line(&mut self) {
        self.current = 0;
        self.pending = None;
    }

    pub(crate) fn apply(&self, cell: &mut TChar) {
        if !cell.flags.intersects(Attr::SILENCED | Attr::CONCEALED) {
            cell.mxp_send = self.current;
            if self.current != 0 {
                cell.flags |= Attr::UNDERLINE;
            }
        }
    }

    pub fn suggestions(&self, id: u32) -> Option<&[String]> {
        self.recent.iter().rev().find(|e| e.0 == id).map(|e| e.1.as_slice())
    }
}

pub(crate) fn value(input: &str) -> Option<(&str, &str)> {
    if let Some(quote @ ('\'' | '"')) = input.chars().next() {
        input[1..].split_once(quote)
    } else {
        Some(input.split_once(char::is_whitespace).unwrap_or((input, "")))
    }
}

pub(crate) fn printable(text: &str) -> bool {
    !text.contains(crate::hidden)
}

pub(crate) fn parse(raw: &str) -> Option<Vec<String>> {
    let (_, mut rest) = raw.split_once(char::is_whitespace).unwrap_or((raw, ""));
    let mut href = None;
    while !rest.trim_start().is_empty() {
        rest = rest.trim_start();
        let end = rest.find(['=', ' ', '\t', '\'', '"']).unwrap_or(rest.len());
        let name = &rest[..end];
        let tail = rest[end..].trim_start();
        if let Some(v) = tail.strip_prefix('=') {
            let (arg, next) = value(v.trim_start())?;
            // Grouped suggestions could go stale after EXPIRE. Keep
            // their captions inert, as for grouped anchor targets.
            if name.eq_ignore_ascii_case("expire") {
                return None;
            }
            if name.eq_ignore_ascii_case("href") && href.replace(arg).is_some() {
                return None;
            }
            rest = next;
        } else if name.eq_ignore_ascii_case("prompt") {
            rest = tail;
        } else if href.is_none() {
            let (arg, next) = value(rest)?;
            href = Some(arg);
            rest = next;
        } else {
            return None;
        }
    }
    let href = href.unwrap_or("&text;");
    if href.len() > 1024 || !printable(href) {
        return None;
    }
    let mut commands = Vec::new();
    for cmd in href.split('|').map(str::trim) {
        if commands.len() == 8 || cmd.is_empty() || cmd.len() > 256 {
            return None;
        }
        commands.push(cmd.to_owned());
    }
    Some(commands)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_suggestions_and_bounds_the_store() {
        assert_eq!(
            parse("SEND PROMPT HINT='go' HREF = 'Walk North|Swim'").unwrap(),
            ["Walk North", "Swim"]
        );
        assert_eq!(parse("send 'Inspect Map'").unwrap(), ["Inspect Map"]);
        assert_eq!(parse("send").unwrap(), ["&text;"]);
        for bad in [
            "send 'a||b'",
            "send 'a\nb'",
            "send 'x\u{202e}y'",
            "send href='a' href='b'",
            "send 'a|b|c|d|e|f|g|h|i'",
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
        let mut state = SendState::default();
        state.tag("send x", true, &[], &[]);
        let first = state.current;
        for _ in 0..256 {
            state.tag("send y", true, &[], &[]);
        }
        assert!(state.suggestions(first).is_none());
        assert_eq!(state.recent.len(), 256);
    }
}
