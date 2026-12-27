//! Console input is sampled on the same task as Telnet negotiation. Never
//! pass a draft across an echo transition, disconnect or login boundary.
use super::platform;
use crate::{preferences, Command};
use mud_client::Session;
use std::collections::VecDeque;
use std::io::{self, IsTerminal, Write};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;
use zeroize::Zeroize;

const LIMIT: usize = 8192;
const HISTORY: usize = 200;

#[derive(Default)]
struct Line {
    text: String,
    cursor: usize, // byte offset at an extended grapheme boundary
    overflow: bool,
    utf8: Vec<u8>,
    escape: Vec<u8>,
    history: VecDeque<String>,
    draft: String,
    index: Option<usize>,
}

impl Line {
    fn remember(&mut self, text: String) {
        if text.is_empty()
            || text.len() > LIMIT
            || text.chars().any(char::is_control)
            || self.history.back() == Some(&text)
        {
            return;
        }
        if self.history.len() == HISTORY {
            self.history.pop_front();
        }
        self.history.push_back(text);
    }

    fn clear(&mut self) {
        self.text.zeroize();
        self.cursor = 0;
        self.overflow = false;
        self.utf8.zeroize();
        self.escape.clear();
        self.index = None;
        self.draft.zeroize();
    }

    fn recall(&mut self, older: bool) {
        let n = self.history.len();
        let i = self.index.unwrap_or(n);
        if older && i == 0 || !older && i == n {
            return;
        }
        if i == n {
            self.draft.clone_from(&self.text)
        }
        let next = if older { i - 1 } else { i + 1 };
        self.index = (next < n).then_some(next);
        self.text.clone_from(self.history.get(next).unwrap_or(&self.draft));
        self.cursor = self.text.len();
    }

    fn left(&mut self) {
        if let Some((at, _)) = self.text[..self.cursor].grapheme_indices(true).next_back() {
            self.cursor = at;
        }
    }

    fn next_boundary(&self) -> usize {
        self.cursor + self.text[self.cursor..].graphemes(true).next().map_or(0, str::len)
    }

    // Inserting a joiner or deleting a separator can merge clusters on
    // either side of the edit. Keep the caret after the joined cluster.
    fn align_cursor(&mut self) {
        if self.cursor > 0 && self.cursor < self.text.len() {
            self.cursor = self
                .text
                .grapheme_indices(true)
                .map(|(i, _)| i)
                .find(|&i| i >= self.cursor)
                .unwrap_or(self.text.len());
        }
    }

    fn delete(&mut self) {
        if self.cursor < self.text.len() {
            self.text.replace_range(self.cursor..self.next_boundary(), "");
            self.align_cursor();
        }
    }

    fn edit(&mut self, b: u8, hidden: bool) {
        if !self.escape.is_empty() {
            self.escape.push(b);
            if self.escape.len() == 2 && matches!(b, b'[' | b'O') {
                return;
            }
            if self.escape.len() < 24 && !(0x40..=0x7e).contains(&b) {
                return;
            }
            match self.escape.as_slice() {
                b"\x1b[A" | b"\x1bOA" if !hidden => self.recall(true),
                b"\x1b[B" | b"\x1bOB" if !hidden => self.recall(false),
                b"\x1b[D" | b"\x1bOD" => self.left(),
                b"\x1b[C" | b"\x1bOC" => self.cursor = self.next_boundary(),
                b"\x1b[3~" => self.delete(),
                b"\x1b[H" | b"\x1bOH" | b"\x1b[1~" => self.cursor = 0,
                b"\x1b[F" | b"\x1bOF" | b"\x1b[4~" => self.cursor = self.text.len(),
                _ => {}
            }
            self.escape.clear();
            return;
        }
        if !(128..192).contains(&b) {
            self.utf8.clear()
        }
        match b {
            27 => self.escape.push(b),
            1 => self.cursor = 0,
            5 => self.cursor = self.text.len(),
            21 => self.clear(),
            11 => self.text.truncate(self.cursor),
            4 => self.delete(),
            8 | 127 if self.cursor > 0 => {
                self.left();
                self.delete();
            }
            0..=31 | 127 => {}
            _ => {
                self.utf8.push(b);
                match std::str::from_utf8(&self.utf8) {
                    Ok(s) => {
                        if self.text.len() + s.len() > LIMIT {
                            self.overflow = true;
                        } else if !s.chars().any(char::is_control) {
                            self.text.insert_str(self.cursor, s);
                            self.cursor += s.len();
                            self.align_cursor();
                        }
                        self.utf8.zeroize();
                    }
                    Err(e) if e.error_len().is_some() => self.utf8.zeroize(),
                    _ => {}
                }
            }
        }
    }

    // Keep the edited line on a single physical row, reserving the last
    // column to avoid wrapping. Scrolling never splits a grapheme cluster.
    fn paint(&self, output: &mut impl Write, cols: usize) -> io::Result<()> {
        let available = cols.saturating_sub(3);
        let mut remaining = available;
        let mut start = self.cursor;
        for (i, c) in self.text[..self.cursor].grapheme_indices(true).rev() {
            let Some(next) = remaining.checked_sub(c.width()) else {
                break;
            };
            remaining = next;
            start = i;
        }
        let mut end = self.cursor;
        let mut back = 0;
        for c in self.text[self.cursor..].graphemes(true) {
            let width = c.width();
            if back + width > remaining {
                break;
            }
            end += c.len();
            back += width;
        }
        write!(output, "\r\x1b[2K> {}", &self.text[start..end])?;
        if back > 0 {
            write!(output, "\x1b[{back}D")?
        }
        Ok(())
    }
}

pub struct Editor {
    device: platform::Device,
    line: Line,
    pending: VecDeque<u8>,
    hidden: bool,
    online: bool,
    partial: std::cell::Cell<bool>,
}

impl Editor {
    pub fn available() -> bool {
        // Rust can identify MinTTY pipes as terminals too. Native console
        // modes and input records require actual Windows console handles.
        #[cfg(windows)]
        if !platform::has_console_modes() {
            return false;
        }
        io::stdin().is_terminal() && io::stdout().is_terminal()
    }
    pub fn open() -> io::Result<Self> {
        Ok(Self {
            device: platform::Device::open()?,
            line: Line::default(),
            pending: VecDeque::new(),
            hidden: false,
            online: false,
            partial: std::cell::Cell::new(false),
        })
    }

    fn reset(&mut self) -> io::Result<()> {
        self.line.clear();
        self.pending.make_contiguous().zeroize();
        self.pending.clear();
        self.device.flush()
    }
    pub fn disconnect(&mut self) -> io::Result<()> {
        self.online = false;
        self.hidden = false;
        self.line.history.clear();
        self.reset()
    }
    pub fn sync(&mut self, session: &Session) -> io::Result<()> {
        if !self.online {
            self.reset()?;
            for command in preferences::snapshot(session).unwrap_or_default() {
                self.line.remember(command)
            }
            self.online = true;
        }
        if self.hidden != session.remote_echo {
            self.reset()?;
            self.hidden = session.remote_echo;
            let mut out = io::stdout().lock();
            if self.partial.replace(false) {
                writeln!(out)?;
            }
            write!(out, "\r\x1b[2K")?;
            if self.hidden {
                writeln!(out, "[Input hidden]")?
            }
            out.flush()?;
        }
        Ok(())
    }
    fn redraw(&self, out: &mut impl Write) -> io::Result<()> {
        let cols = platform::size().map(|s| s.0 as usize).unwrap_or(0);
        self.line.paint(out, if cols == 0 { 80 } else { cols })
    }
    pub fn display(&self, text: &str) -> io::Result<()> {
        let mut out = io::stdout().lock();
        if self.line.text.is_empty() || self.hidden {
            self.partial.set(!text.ends_with('\n'));
            write!(out, "{text}")?
        } else {
            write!(out, "\r\x1b[2K{text}")?;
            if !text.ends_with('\n') {
                writeln!(out)?;
            }
            self.redraw(&mut out)?;
        }
        out.flush()
    }

    pub async fn recv(&mut self) -> io::Result<Option<Command>> {
        loop {
            if self.pending.is_empty() && !self.device.read(&mut self.pending).await? {
                return Ok(Some(Command::Quit));
            }
            if self.online && !self.hidden && self.partial.replace(false) {
                writeln!(io::stdout().lock())?;
            }
            while let Some(byte) = self.pending.pop_front() {
                if byte == 3 || byte == 4 && self.line.text.is_empty() {
                    return Ok(Some(Command::Quit));
                }
                if !self.online {
                    continue;
                }
                if matches!(byte, b'\n' | b'\r') {
                    if self.line.overflow {
                        self.line.clear();
                        writeln!(
                            io::stdout().lock(),
                            "\r\x1b[2KInput exceeds {LIMIT} bytes. Command discarded."
                        )?;
                        continue;
                    }
                    let text = std::mem::take(&mut self.line.text);
                    self.line.clear();
                    if !self.hidden && !mud_client::auth::credential_command(&text) {
                        self.line.remember(text.clone());
                        writeln!(io::stdout().lock(), "\r\x1b[2K> {text}")?;
                    }
                    return Ok(Some(Command::Send {
                        text,
                        secret: self.hidden,
                        entry: !self.hidden,
                    }));
                }
                self.line.edit(byte, self.hidden);
            }
            if !self.hidden && self.online {
                let mut out = io::stdout().lock();
                self.redraw(&mut out)?;
                out.flush()?;
            }
        }
    }
}

impl Drop for Editor {
    fn drop(&mut self) {
        self.line.clear();
        self.pending.make_contiguous().zeroize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn type_keys(line: &mut Line, keys: &str) {
        for b in keys.bytes() {
            line.edit(b, false);
        }
    }

    #[test]
    fn arrows_backspace_and_delete_follow_whole_clusters() {
        let mut line = Line::default();
        type_keys(&mut line, "e\u{301}👩🏽‍💻🇨🇦\x1b[D\x1b[D");
        assert_eq!(line.cursor, "e\u{301}".len());
        type_keys(&mut line, "\x1b[C\x7f");
        assert_eq!(line.text, "e\u{301}🇨🇦");
        type_keys(&mut line, "\x1b[3~\x08");
        assert!(line.text.is_empty());
        assert_eq!(line.cursor, 0);
    }

    #[test]
    fn editing_between_clusters_can_join_them() {
        let mut line = Line::default();
        type_keys(&mut line, "👩💻\x1b[D\u{200d}");
        assert_eq!(line.cursor, line.text.len());
        type_keys(&mut line, "\x7f🇨x🇦\x1b[D\x7f");
        assert_eq!(line.text, "🇨🇦");
        assert_eq!(line.cursor, line.text.len());
    }

    #[test]
    fn viewport_clips_whole_clusters_and_positions_cursor_in_cells() {
        let mut line = Line::default();
        type_keys(&mut line, "a👩🏽‍💻e\u{301}🇨🇦\x1b[D\x1b[D");
        for (cols, expected) in [
            (4, "e\u{301}\x1b[1D"),
            (5, "👩🏽‍💻"),
            (7, "a👩🏽‍💻e\u{301}\x1b[1D"),
            (9, "a👩🏽‍💻e\u{301}🇨🇦\x1b[3D"),
        ] {
            let mut out = Vec::new();
            line.paint(&mut out, cols).unwrap();
            assert_eq!(String::from_utf8(out).unwrap(), format!("\r\x1b[2K> {expected}"));
        }
    }

    #[test]
    fn hidden_input_cannot_recall_history_or_inherit_the_draft() {
        let mut line = Line::default();
        line.remember("public".into());
        for &b in b"draft\x1b[A" {
            line.edit(b, false);
        }
        assert_eq!(line.text, "public");
        line.clear();
        for &b in b"\x1b[A\x1b[Bsecret" {
            line.edit(b, true);
        }
        assert_eq!(line.text, "secret");
        assert!(line.draft.is_empty());
        line.clear();
        line.recall(true);
        assert_eq!(line.text, "public");
    }

    #[test]
    fn oversized_paste_marks_entire_line_invalid_until_clear() {
        let mut line = Line::default();
        for _ in 0..=LIMIT {
            line.edit(b'a', false);
        }
        assert!(line.overflow);
        assert_eq!(line.text.len(), LIMIT);
        line.clear();
        assert!(!line.overflow);
        assert!(line.text.is_empty());
    }
}
