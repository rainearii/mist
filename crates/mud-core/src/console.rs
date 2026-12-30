// Ported from Mudlet src/TConsoleModel.cpp (lines, moveCursor, moveCursorEnd,
// deleteLineAtCursor, clear, deselect, selectSection, selectSectionOnLine,
// selectCurrentLine, selectString) at e78d575.
// Copyright (C) 2008-2012 by Heiko Koehn, 2014-2022 by Stephen Lyons, 2026 by
// Vadim Peretokin. GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

//! A text window without its widget: a buffer plus the cursor, selection and
//! current format that scripts work with (Mudlet: `TConsoleModel`).
//!
//! Positions count UTF-16 code units, as Mudlet scripts expect.

use crate::buffer::{utf16, Line, Link, Point, TBuffer};
use crate::tchar::{Attr, Color, TChar};

/// Column new consoles wrap at (Mudlet: `Host::mWrapAt`).
pub const DEFAULT_WRAP_AT: i32 = 100;

const NEWLINE: u16 = b'\n' as u16;
const CARRIAGE_RETURN: u16 = b'\r' as u16;

/// Why [`Console::text_attributes`] has no format to report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoFormat {
    /// Nothing is selected and there is no character under the cursor.
    NoCharacter,
    /// The selection no longer points into the text.
    InvalidSelection,
}

/// The selected text of a console.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    pub text: String,
    pub start: i32,
    pub length: i32,
}

/// Mudlet background modes 1–5 are border, center, tile, style and cover.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Background {
    /// An image path, or a raw stylesheet fragment for mode 4.
    pub source: String,
    pub mode: i32,
}

/// Every console starts with this font. No page has it, so the browser shows its own fixed-width font.
pub const DEFAULT_FONT: &str = "Bitstream Vera Sans Mono";

pub struct Console {
    pub background: Option<Background>,
    pub scrolling_enabled: bool,
    pub show_timestamps: bool,
    pub scroll_bar: bool,
    /// The last requested buffer row, or None to follow new output.
    pub scroll_row: Option<usize>,
    pub scroll_revision: u64,
    held_scroll: Option<usize>,
    /// A buffer has no visible window and cannot have scrolling toggled.
    pub is_buffer: bool,
    pub buffer: TBuffer,
    /// Requested display font, in points (Mudlet: Host::Host).
    pub font_family: String,
    pub font_size: i32,
    /// Colours [`reset_format`](Self::reset_format) returns to.
    pub fg: Color,
    pub bg: Color,
    /// Format of the text that scripts write next.
    pub format: TChar,
    cursor: Point,
    begin: Point,
    end: Point,
}

impl Default for Console {
    fn default() -> Console {
        Console::new()
    }
}

impl Console {
    pub fn new() -> Console {
        let mut buffer = TBuffer::new();
        buffer.wrap_at = DEFAULT_WRAP_AT;
        let (fg, bg) = (Color::LIGHT_GRAY, Color::BLACK);
        Console {
            buffer,
            font_family: DEFAULT_FONT.into(),
            font_size: 14,
            background: None,
            scrolling_enabled: true,
            show_timestamps: false,
            scroll_bar: true,
            scroll_row: None,
            scroll_revision: 0,
            held_scroll: None,
            is_buffer: false,
            fg,
            bg,
            format: TChar::new(fg, bg, Attr::empty(), 0),
            cursor: Point::default(),
            begin: Point::default(),
            end: Point::default(),
        }
    }

    /// Consume trim notifications before dispatching callbacks that may
    /// move the cursor again. Coalesce a burst into one removed-line count.
    pub fn apply_trims(&mut self) -> usize {
        let count: usize = self
            .buffer
            .take_events()
            .into_iter()
            .map(|event| match event {
                crate::BufferEvent::Shrunk { count } => count,
            })
            .sum();
        if count == 0 {
            return 0;
        }
        let shift = i32::try_from(count).unwrap_or(i32::MAX);
        if self.cursor.y < shift {
            self.cursor = Point::default();
        } else {
            self.cursor.y -= shift;
        }
        if self.begin.y < shift || self.end.y < shift {
            self.deselect();
        } else {
            self.begin.y -= shift;
            self.end.y -= shift;
        }
        // The line the pane is scrolled back to moves up with the text.
        if let Some(row) = &mut self.scroll_row {
            *row = row.saturating_sub(count);
        }
        count
    }

    pub fn cursor(&self) -> Point {
        self.cursor
    }

    /// Start and end (exclusive) of the selection; equal when there is none.
    pub fn selected(&self) -> (Point, Point) {
        (self.begin, self.end)
    }

    fn line(&self, y: i32) -> Option<&Line> {
        self.buffer.lines.get(usize::try_from(y).ok()?)
    }

    fn line_len(&self, y: i32) -> Option<i32> {
        self.line(y).map(|line| line.len() as i32)
    }

    pub fn move_cursor(&mut self, x: i32, y: i32) -> bool {
        let to = Point::new(x, y);
        let moved = self.buffer.move_cursor(to);
        if moved {
            self.cursor = to;
        }
        moved
    }

    /// Puts the cursor on the last character of the last line.
    pub fn move_cursor_end(&mut self) -> bool {
        let y = self.buffer.last_line_number() as i32;
        let x = (self.line_len(y).unwrap_or(0) - 1).max(0);
        self.move_cursor(x, y)
    }

    /// Deletes the line the cursor is on. A selection on that line is
    /// dropped, one below it moves up with its text.
    pub fn delete_line_at_cursor(&mut self) -> bool {
        let y = self.cursor.y;
        if !self.buffer.delete_line(y) {
            return false;
        }
        if self.begin.y == y {
            self.deselect();
        } else if self.begin.y > y {
            self.begin.y -= 1;
            self.end.y -= 1;
        }
        true
    }

    // Match TNullConsoleFrontend::holdNewLinesAtEnd. During a packet
    // the pane stays one past the previous end, even across nested feeds.
    pub fn hold_scroll(&mut self) -> bool {
        if self.held_scroll.is_some() {
            return false;
        }
        self.held_scroll = Some(self.buffer.trimmed_total.saturating_add(self.buffer.len()));
        true
    }

    pub fn release_scroll(&mut self) {
        self.held_scroll = None;
    }

    pub fn follow_new_lines(&mut self) {
        if self.held_scroll.is_some() {
            self.held_scroll = Some(self.buffer.trimmed_total.saturating_add(self.buffer.len()));
        }
    }

    pub fn reported_scroll(&self) -> usize {
        let last = self.buffer.last_line_number();
        self.scroll_row
            .or_else(|| {
                self.held_scroll
                    .map(|row| row.saturating_sub(self.buffer.trimmed_total))
            })
            .unwrap_or(last)
            .min(last)
    }

    pub fn scroll_to(&mut self, row: Option<usize>) {
        if row.is_none() {
            self.follow_new_lines();
        }
        self.scroll_row = row;
        self.scroll_revision = self.scroll_revision.wrapping_add(1);
    }

    pub fn clear(&mut self) {
        self.buffer.clear();
        self.scroll_to(None);
        self.cursor = Point::default();
    }

    /// Keeps the text of a console whose scripts are gone above this one's.
    pub fn resume(&mut self, previous: &mut Console) {
        let moved = self.buffer.resume(std::mem::take(&mut previous.buffer)) as i32;
        let last = self.buffer.last_line_number() as i32;
        self.cursor.y = (self.cursor.y + moved).min(last);
        if self.begin != self.end {
            self.begin.y += moved;
            self.end.y += moved;
        }
        if let Some(row) = &mut self.scroll_row {
            *row += moved as usize;
        }
    }

    pub fn current_line(&self) -> Option<String> {
        let line = self.line(self.cursor.y)?;
        Some(String::from_utf16_lossy(
            &self.buffer.visible_units(line, (self.buffer.clock)()),
        ))
    }

    /// The text of the lines `from..to`, or of `from` down to just above
    /// `to` when `from > to`. Lines outside the buffer are left out.
    pub fn lines(&self, from: i32, to: i32) -> Vec<String> {
        let size = self.buffer.len() as i32;
        let now = (self.buffer.clock)();
        let text = |y: i32| {
            self.line(y)
                .map(|line| String::from_utf16_lossy(&self.buffer.visible_units(line, now)))
        };
        if from <= to {
            (from.max(0)..to.min(size)).filter_map(text).collect()
        } else {
            ((to.max(-1) + 1)..=from.min(size - 1)).rev().filter_map(text).collect()
        }
    }

    pub fn deselect(&mut self) {
        self.begin = Point::default();
        self.end = Point::default();
    }

    /// Selects `length` code units from `from` on the cursor's line.
    pub fn select_section(&mut self, from: i32, length: i32) -> bool {
        self.select_section_at(self.cursor.y, from, length)
    }

    /// Select a capture on an earlier row without moving the input cursor.
    pub fn select_section_at(&mut self, y: i32, from: i32, length: i32) -> bool {
        let Some(size) = self.line_len(y) else {
            return false;
        };
        if from < 0 || length < 0 || from > size || length > size - from {
            return false;
        }
        self.begin = Point::new(from, y);
        self.end = Point::new(from + length, y);
        true
    }

    pub fn select_current_line(&mut self) -> bool {
        let length = self.line_len(self.cursor.y).unwrap_or(0);
        self.select_section(0, length)
    }

    /// Selects the `occurrence`-th (from 1) `text` on the cursor's line and
    /// returns where it starts, or deselects and returns -1.
    pub fn select_string(&mut self, text: &str, occurrence: i32) -> i32 {
        let y = self.cursor.y;
        let needle = utf16(text);
        let found = self.line(y).filter(|line| !line.is_empty()).and_then(|line| {
            let units = self.buffer.visible_units(line, (self.buffer.clock)());
            let mut begin = None;
            for _ in 0..occurrence.max(0) {
                let from = begin.map_or(0, |b: usize| b + 1);
                begin = Some(find_from(&units, &needle, from)?);
            }
            begin
        });
        match found {
            Some(begin) => {
                let begin = begin as i32;
                self.begin = Point::new(begin, y);
                self.end = Point::new(begin + needle.len() as i32, y);
                begin
            }
            None => {
                self.deselect();
                -1
            }
        }
    }

    /// The selected text, or `None` when the selection no longer points
    /// into the text.
    pub fn selection(&self) -> Option<Selection> {
        let line = self.line(self.begin.y)?;
        let start = usize::try_from(self.begin.x)
            .ok()
            .filter(|start| *start <= line.len())?;
        let length = self.end.x - self.begin.x;
        let stop = match usize::try_from(length) {
            Ok(length) => (start + length).min(line.len()),
            Err(_) => line.len(),
        };
        let units = self.buffer.visible_units(line, (self.buffer.clock)());
        Some(Selection {
            text: String::from_utf16_lossy(&units[start..stop]),
            start: self.begin.x,
            length,
        })
    }

    fn format_at(&self, at: Point) -> Option<TChar> {
        let x = usize::try_from(at.x).ok()?;
        self.line(at.y)?.format.get(x).copied()
    }

    /// Combine the original SGR attributes with the hyperlink's current
    /// resting state. A visited or expired link may change after capture.
    pub fn displayed_format(&self, mut cell: TChar) -> TChar {
        use crate::link_style::Underline;
        let Some(hint) = self.buffer.link_hint(cell.uri_hint) else {
            return cell;
        };
        let style = hint.style(hint.resting(), self.bg);
        cell.fg = style.fg.unwrap_or(cell.fg);
        cell.bg = style.bg.unwrap_or(cell.bg);
        for (flag, value) in [
            (Attr::ITALIC, style.italic),
            (Attr::BOLD, style.bold),
            (Attr::OVERLINE, style.overline),
            (Attr::STRIKEOUT, style.strike),
        ] {
            if let Some(value) = value {
                cell.flags.set(flag, value);
            }
        }
        if let Some(underline) = style.underline {
            cell.flags |= match underline {
                Underline::Solid => Attr::UNDERLINE,
                Underline::Wavy => Attr::UNDERLINE_WAVY,
                Underline::Dashed => Attr::UNDERLINE_DASHED,
                Underline::Dotted => Attr::UNDERLINE_DOTTED,
                Underline::None => Attr::empty(),
            };
        }
        cell
    }

    /// Format of the first selected character, or of the one under the
    /// cursor when nothing is selected.
    pub fn text_attributes(&self) -> Result<TChar, NoFormat> {
        if self.begin == self.end {
            self.format_at(self.cursor).ok_or(NoFormat::NoCharacter)
        } else {
            self.format_at(self.begin).ok_or(NoFormat::InvalidSelection)
        }
        .map(|cell| self.displayed_format(cell))
    }

    /// Drops the selection and returns to the console's own colours.
    pub fn reset_format(&mut self) {
        self.deselect();
        self.format = TChar::new(self.fg, self.bg, Attr::empty(), 0);
    }

    /// Colours the selection and the text written next.
    pub fn set_fg_color(&mut self, color: Color) {
        self.format.fg = color;
        self.format.explicit_fg = true;
        self.buffer.apply_fg_color(self.begin, self.end, color);
    }

    pub fn set_bg_color(&mut self, color: Color) {
        self.format.bg = color;
        self.format.explicit_bg = true;
        self.buffer.apply_bg_color(self.begin, self.end, color);
    }

    pub fn set_attributes(&mut self, attributes: Attr, enabled: bool) {
        self.format.flags.set(attributes, enabled);
        self.buffer.apply_attribute(self.begin, self.end, attributes, enabled);
    }

    /// Makes the selection a link. False when nothing is selected.
    pub fn set_link(&mut self, link: Link) -> bool {
        self.buffer.apply_link(self.begin, self.end, link)
    }

    fn append(&mut self, text: &[u16], format: TChar, link_id: u16) {
        let mut cell = TChar::new(format.fg, format.bg, format.flags, link_id);
        cell.explicit_fg = format.explicit_fg;
        cell.explicit_bg = format.explicit_bg;
        self.buffer.append_styled(text, 0, text.len() as i64, cell);
    }

    /// Writes `text` at the end of the buffer in the current format.
    pub fn echo(&mut self, text: &str) {
        let text: Vec<u16> = text.encode_utf16().filter(|unit| *unit != CARRIAGE_RETURN).collect();
        self.buffer.echoing_text = true;
        self.append(&text, self.format, 0);
        self.buffer.echoing_text = false;
    }

    /// Mudlet's TConsoleModel::printCommand. A sent command joins the prompt
    /// it answers, else it gets a line of its own, in the command colours.
    pub fn print_command(&mut self, command: &str, fg: Color, bg: Color, in_trigger: bool) {
        let mut format = TChar::new(fg, bg, Attr::empty(), 0);
        format.explicit_fg = true;
        format.explicit_bg = true;
        let mut text = utf16(command);
        if in_trigger {
            text.push(NEWLINE);
            if self.buffer.lines.back().is_some_and(|line| !line.text.is_empty()) {
                text.insert(0, NEWLINE);
            }
            // Wrapped with the rest of the output when the trigger pass ends.
            self.buffer.append_line_styled(&text, 0, text.len() as i64, format);
            return;
        }
        // The last line is the open one, so a finished prompt is the one before it.
        let row = self.buffer.lines.len().wrapping_sub(2);
        if self.buffer.lines.get(row).is_some_and(|line| line.prompt) {
            let at = Point {
                x: self.buffer.lines[row].len() as i32,
                y: row as i32,
            };
            self.buffer.insert_in_line(at, &text, format);
            let (width, indent, hanging) = (
                self.buffer.wrap_at,
                self.buffer.wrap_indent,
                self.buffer.wrap_hanging_indent,
            );
            self.buffer.wrap_line(row as i32, width, indent, hanging);
            if let Some(line) = self.buffer.lines.get_mut(row) {
                line.prompt = false;
            }
            return;
        }
        text.push(NEWLINE);
        self.append(&text, format, 0);
    }

    /// Writes `text` at the end of the buffer as it is (Mudlet: `echo()` to
    /// a named window).
    pub fn append_text(&mut self, text: &str) {
        self.append(&utf16(text), self.format, 0);
    }

    /// Writes `text` at the end of the buffer as a link, in the current
    /// format or as the standard blue underlined link.
    pub fn echo_link(&mut self, text: &str, link: Link, use_current_format: bool) {
        let format = self.link_format(use_current_format);
        let id = self.buffer.links.add(link);
        self.buffer.echoing_text = true;
        self.append(&utf16(text), format, id);
        self.buffer.echoing_text = false;
        self.follow_new_lines();
        self.buffer.links.discard_unused(id);
    }

    fn link_format(&self, use_current_format: bool) -> TChar {
        if use_current_format {
            self.format
        } else {
            standard_link_format(self.bg)
        }
    }

    fn cursor_at_end(&self) -> bool {
        self.buffer.is_empty() || self.cursor == self.buffer.end_pos()
    }

    fn rewrap_from_cursor(&mut self) -> i32 {
        let (at, indent, hanging) = (
            self.buffer.wrap_at,
            self.buffer.wrap_indent,
            self.buffer.wrap_hanging_indent,
        );
        self.buffer.wrap_line(self.cursor.y, at, indent, hanging)
    }

    /// Writes `text` at the cursor in the current format.
    pub fn insert_text(&mut self, text: &str) {
        let text = utf16(text);
        if self.cursor_at_end() {
            self.append(&text, self.format, 0);
        } else if self.buffer.insert_in_line(self.cursor, &text, self.format) && text.contains(&NEWLINE) {
            self.rewrap_from_cursor();
        }
    }

    /// Writes `text` at the cursor as a link and moves the cursor behind
    /// it. False when the cursor is outside the text.
    pub fn insert_link(&mut self, text: &str, link: Link, use_current_format: bool) -> bool {
        self.insert_link_during(text, link, use_current_format, false)
    }

    /// Trigger callbacks insert into the existing row without advancing the
    /// user cursor. Deleting that row must not turn an insertion into an echo.
    pub fn insert_link_during(&mut self, text: &str, link: Link, use_current_format: bool, trigger: bool) -> bool {
        if !trigger && self.cursor_at_end() {
            self.echo_link(text, link, use_current_format);
            return true;
        }
        let start = self.cursor;
        if start.x < 0 || self.line(start.y).is_none() {
            return false;
        }
        // Inherit styling only. If apply_link cannot allocate an ID,
        // the inserted text must remain inert, just like echo_link.
        let format = TChar {
            link_index: 0,
            uri_hint: 0,
            mxp_send: 0,
            ..self.link_format(use_current_format)
        };
        self.pad_to_cursor();
        let text = utf16(text);
        let length = text.len() as i32;
        if !self.buffer.insert_in_line(start, &text, format) {
            return false;
        }
        self.buffer
            .apply_link(start, Point::new(start.x + length, start.y), link);
        if trigger {
            return true;
        }
        let (mut x, mut y) = (start.x + length, start.y);
        if let Some(last_newline) = text.iter().rposition(|unit| *unit == NEWLINE) {
            y += self.rewrap_from_cursor();
            x = (length - last_newline as i32 - 1).max(0);
        }
        self.move_cursor(x, y);
        true
    }

    /// Replaces the selection with `text` in the current format, or with
    /// the colours of the first replaced character.
    pub fn replace(&mut self, text: &str, keep_color: bool) -> bool {
        let mut format = self.format;
        if keep_color {
            if let Some(first) = self.format_at(self.begin) {
                format.fg = first.fg;
                format.bg = first.bg;
                format.explicit_fg = first.explicit_fg;
                format.explicit_bg = first.explicit_bg;
            }
        }
        self.buffer.replace_in_line(self.begin, self.end, &utf16(text), format)
    }

    /// Copies the selection, with its formats and links, into `clipboard`.
    pub fn copy_to(&self, clipboard: &mut TBuffer) {
        self.buffer.copy_into(self.begin, self.end, clipboard);
    }

    pub fn cut_to(&mut self, clipboard: &mut TBuffer) {
        self.buffer.cut_into(self.begin, self.end, clipboard);
    }

    /// Fills the gap before a cursor past its line's end in the console's
    /// own format, not in that of the text about to be inserted.
    fn pad_to_cursor(&mut self) {
        let Point { x, y } = self.cursor;
        let Some(length) = self.line(y).map(|line| line.len()) else {
            return;
        };
        let gap = usize::try_from(x).unwrap_or(0).saturating_sub(length);
        if gap > 0 {
            let pad = TChar {
                link_index: 0,
                uri_hint: 0,
                mxp_send: 0,
                ..self.format
            };
            self.buffer.expand_line(y as usize, gap, pad);
        }
    }

    /// Inserts `clipboard` at the cursor, or appends it when the cursor is
    /// on the last line.
    pub fn paste(&mut self, clipboard: &TBuffer) {
        if self.buffer.len() as i32 - 1 > self.cursor.y {
            if clipboard.lines.front().is_some_and(|line| !line.is_empty()) {
                self.pad_to_cursor();
            }
            self.buffer.paste(self.cursor, clipboard);
        } else {
            self.buffer.append_buffer(clipboard);
        }
        self.follow_new_lines();
    }
}

/// First position at or after `from` where `needle` starts in `text`.
fn find_from(text: &[u16], needle: &[u16], from: usize) -> Option<usize> {
    if from > text.len() {
        return None;
    }
    if needle.is_empty() {
        return Some(from);
    }
    text[from..]
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|at| at + from)
}

/// WCAG relative luminance of a colour.
fn relative_luminance(color: Color) -> f64 {
    let channel = |value: u8| {
        let v = f64::from(value) / 255.0;
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b)
}

/// WCAG contrast ratio of two colours, from 1 to 21.
pub fn contrast_ratio(a: Color, b: Color) -> f64 {
    let (a, b) = (relative_luminance(a), relative_luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Underlined blue on `background`: pure blue, or a lighter one where that
/// reads better (on dark backgrounds).
pub fn standard_link_format(background: Color) -> TChar {
    let blue = Color::rgb(0, 0, 255);
    let light_blue = Color::rgb(80, 160, 255);
    let color = if contrast_ratio(blue, background) >= contrast_ratio(light_blue, background) {
        blue
    } else {
        light_blue
    };
    TChar::new(color, background, Attr::UNDERLINE, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn console(text: &str) -> Console {
        let mut c = Console::new();
        c.echo(text);
        c
    }

    fn link(command: &str) -> Link {
        Link {
            commands: vec![command.into()],
            hints: vec![command.into()],
            ..Link::default()
        }
    }

    #[test]
    fn trimmed_cursor_and_selection_follow_their_text() {
        let mut c = console("zero\none\ntwo\nthree");
        c.buffer.set_buffer_size(100, 2);
        assert!(c.move_cursor(0, 2));
        assert!(c.select_string("two", 1) >= 0);
        c.buffer.shrink_buffer();
        assert_eq!(c.apply_trims(), 2);
        assert_eq!(c.cursor(), Point::new(0, 0));
        assert_eq!(c.selection().unwrap().text, "two");
        c.buffer.shrink_buffer();
        c.apply_trims();
        assert_eq!(c.selected(), (Point::default(), Point::default()));
    }

    #[test]
    fn the_scrolled_back_line_follows_its_text_through_a_trim() {
        let mut c = console("zero\none\ntwo\nthree");
        c.buffer.set_buffer_size(100, 2);
        // Not the last line: reported_scroll() would clamp to that anyway.
        c.scroll_to(Some(2));
        c.buffer.shrink_buffer();
        assert_eq!(c.apply_trims(), 2);
        assert_eq!(c.reported_scroll(), 0);
        c.scroll_to(Some(0));
        c.buffer.shrink_buffer();
        c.apply_trims();
        assert_eq!(c.reported_scroll(), 0);
    }

    #[test]
    fn echo_drops_carriage_returns_and_uses_the_format() {
        let mut c = Console::new();
        c.set_fg_color(Color::rgb(1, 2, 3));
        c.set_attributes(Attr::BOLD, true);
        c.echo("ab\r\ncd");
        assert_eq!(c.lines(0, 5), ["ab", "cd"]);
        let format = c.buffer.lines[0].format[0];
        assert_eq!(format.fg, Color::rgb(1, 2, 3));
        assert!(format.flags.contains(Attr::BOLD));
        assert!(!c.buffer.echoing_text);
    }

    #[test]
    fn cursor_moves_only_into_the_text() {
        let mut c = console("hello\nworld");
        assert!(c.move_cursor(2, 1));
        assert_eq!(c.cursor(), Point::new(2, 1));
        assert!(!c.move_cursor(0, 7));
        assert_eq!(c.cursor(), Point::new(2, 1));
        assert!(c.move_cursor_end());
        assert_eq!(c.cursor(), Point::new(4, 1));
    }

    #[test]
    fn lines_run_forwards_and_backwards() {
        let c = console("a\nb\nc");
        assert_eq!(c.lines(0, 2), ["a", "b"]);
        assert_eq!(c.lines(-5, 99), ["a", "b", "c"]);
        assert_eq!(c.lines(2, 0), ["c", "b"]);
        assert_eq!(c.lines(99, -9), ["c", "b", "a"]);
        assert!(c.lines(1, 1).is_empty());
    }

    #[test]
    fn select_section_stays_inside_the_line() {
        let mut c = console("hello");
        assert!(c.select_section(1, 3));
        assert_eq!(c.selection().unwrap().text, "ell");
        assert!(c.select_section(5, 0));
        assert!(!c.select_section(3, 3));
        assert!(!c.select_section(-1, 2));
        assert!(!c.select_section(0, -1));
        assert!(!c.select_section(i32::MAX, i32::MAX));
        assert!(c.select_current_line());
        assert_eq!(
            c.selection(),
            Some(Selection {
                text: "hello".into(),
                start: 0,
                length: 5
            })
        );
    }

    #[test]
    fn select_string_finds_the_nth_match() {
        let mut c = console("ab ab ab");
        assert_eq!(c.select_string("ab", 1), 0);
        assert_eq!(c.select_string("ab", 3), 6);
        assert_eq!(c.selected(), (Point::new(6, 0), Point::new(8, 0)));
        assert_eq!(c.select_string("ab", 4), -1);
        assert_eq!(c.selected(), (Point::default(), Point::default()));
        assert_eq!(c.select_string("ab", 0), -1);
        assert_eq!(c.select_string("ab", -3), -1);
        assert_eq!(c.select_string("zz", 1), -1);
    }

    #[test]
    fn selection_is_gone_once_its_text_is() {
        let mut c = console("one\ntwo");
        c.move_cursor(0, 1);
        assert!(c.select_section(1, 2));
        c.clear();
        assert_eq!(c.selection(), None);
        assert_eq!(c.cursor(), Point::default());
    }

    #[test]
    fn deleting_a_line_keeps_the_selection_on_its_text() {
        let mut c = console("one\ntwo\nthree");
        c.move_cursor(0, 2);
        c.select_section(0, 5);
        c.move_cursor(0, 0);
        assert!(c.delete_line_at_cursor());
        assert_eq!(c.selection().unwrap().text, "three");
        c.move_cursor(0, 1);
        assert!(c.delete_line_at_cursor());
        assert_eq!(c.selected(), (Point::default(), Point::default()));
    }

    #[test]
    fn text_attributes_come_from_selection_or_cursor() {
        let mut c = console("abc");
        c.select_section(1, 1);
        c.set_bg_color(Color::rgb(9, 9, 9));
        c.set_attributes(Attr::ITALIC, true);
        let format = c.text_attributes().unwrap();
        assert_eq!(format.bg, Color::rgb(9, 9, 9));
        assert!(format.flags.contains(Attr::ITALIC));
        c.deselect();
        assert_eq!(c.text_attributes().unwrap().bg, Color::BLACK);
        c.move_cursor(2, 0);
        c.buffer.lines[0].format.truncate(1);
        c.buffer.lines[0].text.truncate(1);
        assert_eq!(c.text_attributes(), Err(NoFormat::NoCharacter));
        c.begin = Point::new(4, 0);
        c.end = Point::new(5, 0);
        assert_eq!(c.text_attributes(), Err(NoFormat::InvalidSelection));
    }

    #[test]
    fn reset_format_returns_to_the_console_colours() {
        let mut c = console("abc");
        c.select_section(0, 1);
        c.set_fg_color(Color::rgb(1, 1, 1));
        c.set_attributes(Attr::BOLD | Attr::UNDERLINE, true);
        c.set_attributes(Attr::BOLD, false);
        assert_eq!(c.format.flags, Attr::UNDERLINE);
        c.reset_format();
        assert_eq!(c.format, TChar::new(Color::LIGHT_GRAY, Color::BLACK, Attr::empty(), 0));
        assert_eq!(c.selected(), (Point::default(), Point::default()));
    }

    #[test]
    fn echo_link_stores_the_link_with_the_text() {
        let mut c = console("go ");
        c.echo_link("north", link("n"), false);
        let format = c.buffer.lines[0].format[3];
        assert_eq!(c.buffer.links.get(format.link_index), Some(&link("n")));
        assert_eq!(format.fg, Color::rgb(80, 160, 255));
        assert!(format.flags.contains(Attr::UNDERLINE));
        assert_eq!(c.buffer.lines[0].format[0].link_index, 0);

        c.set_fg_color(Color::rgb(7, 7, 7));
        c.echo_link("!", link("x"), true);
        assert_eq!(c.buffer.lines[0].format[8].fg, Color::rgb(7, 7, 7));
    }

    #[test]
    fn standard_link_is_the_blue_that_reads_better() {
        assert_eq!(standard_link_format(Color::BLACK).fg, Color::rgb(80, 160, 255));
        assert_eq!(
            standard_link_format(Color::rgb(255, 255, 255)).fg,
            Color::rgb(0, 0, 255)
        );
        assert!((contrast_ratio(Color::BLACK, Color::rgb(255, 255, 255)) - 21.0).abs() < 1e-9);
    }

    #[test]
    fn insert_text_writes_at_the_cursor() {
        let mut c = console("hello\nworld");
        c.move_cursor(0, 0);
        c.insert_text(">> ");
        assert_eq!(c.lines(0, 2), [">> hello", "world"]);
        c.move_cursor_end();
        c.move_cursor(c.buffer.end_pos().x, c.buffer.end_pos().y);
        c.insert_text("!");
        assert_eq!(c.lines(1, 2), ["world!"]);
    }

    #[test]
    fn insert_link_moves_the_cursor_behind_it() {
        let mut c = console("ab\ncd");
        c.move_cursor(1, 0);
        assert!(c.insert_link("XY", link("x"), false));
        assert_eq!(c.lines(0, 1), ["aXYb"]);
        assert_eq!(c.cursor(), Point::new(3, 0));
        let formats = &c.buffer.lines[0].format;
        assert_eq!(formats[0].link_index, 0);
        assert_ne!(formats[1].link_index, 0);
        assert_eq!(formats[1].link_index, formats[2].link_index);
        assert_eq!(formats[3].link_index, 0);
        c.cursor = Point::new(-1, 0);
        assert!(!c.insert_link("no", link("x"), false));
        c.cursor = Point::new(0, 9);
        assert!(!c.insert_link("no", link("x"), false));
        assert_eq!(c.lines(0, 9), ["aXYb", "cd"]);
    }

    #[test]
    fn replace_can_keep_the_colours() {
        let mut c = Console::new();
        c.set_fg_color(Color::rgb(200, 0, 0));
        c.echo("red text");
        c.reset_format();
        c.select_section(0, 3);
        assert!(c.replace("blue", true));
        assert_eq!(c.lines(0, 1), ["blue text"]);
        assert_eq!(c.buffer.lines[0].format[0].fg, Color::rgb(200, 0, 0));
        c.select_section(0, 4);
        assert!(c.replace("grey", false));
        assert_eq!(c.buffer.lines[0].format[0].fg, Color::LIGHT_GRAY);
    }

    #[test]
    fn copy_and_paste_go_through_a_clipboard() {
        let mut c = console("one two\nlast");
        c.select_section(4, 3);
        let mut clipboard = TBuffer::new();
        c.copy_to(&mut clipboard);
        let mut other = console("x\ny");
        other.move_cursor(0, 0);
        other.paste(&clipboard);
        assert!(other.lines(0, 9).concat().contains("two"), "{:?}", other.lines(0, 9));
        c.cut_to(&mut clipboard);
        assert_eq!(c.lines(0, 1), ["one "]);
    }

    #[test]
    fn a_link_past_the_line_end_leaves_a_plain_gap() {
        let mut c = console("ab\ncd");
        assert!(c.move_cursor(5, 0));
        assert!(c.insert_link("x", link("go"), false));
        let line = c.line(0).unwrap();
        assert_eq!(line.len(), 6);
        for column in 2..5 {
            let cell = *line.format.get(column).unwrap();
            assert_eq!((cell.flags, cell.fg), (c.format.flags, c.format.fg));
            assert_eq!(cell.link_index, 0);
        }
    }

    #[test]
    fn a_paste_past_the_line_end_leaves_a_gap_in_the_console_format() {
        let mut source = Console::new();
        source.format.fg = Color::rgb(255, 0, 0);
        source.echo("x");
        let mut c = console("ab\ncd");
        assert!(c.move_cursor(5, 0));
        c.paste(&source.buffer);
        let line = c.line(0).unwrap();
        assert_eq!(line.len(), 6);
        for column in 2..5 {
            assert_eq!(line.format.get(column).unwrap().fg, c.format.fg);
        }
        assert_eq!(line.format.get(5).unwrap().fg, Color::rgb(255, 0, 0));
    }
}
