// Ported from Mudlet src/TBuffer.cpp (bufferToHtml) at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2014-2025 by Stephen Lyons and
// other Mudlet authors. GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

use std::fmt::Write;

use crate::buffer::{Line, TBuffer};
use crate::tchar::{Attr, Color};

impl TBuffer {
    /// One line as HTML, for logs and copy-as-HTML: a `<span>` per run of
    /// equal formatting, ended by `<br>`.
    ///
    /// `timestamp` is the already formatted time to put in front, if any.
    /// `end_column` -1 means the end of the line; `space_padding` spaces are
    /// put before the text.
    pub fn buffer_to_html(
        &self,
        timestamp: Option<&str>,
        row: i32,
        end_column: i32,
        start_column: i32,
        space_padding: usize,
    ) -> String {
        let Some(line) = usize::try_from(row).ok().and_then(|row| self.lines.get(row)) else {
            return String::new();
        };
        let mut html = line.html_fragment(self.palette.bg, timestamp, end_column, start_column, space_padding);
        html.push_str("<br>\n");
        html
    }
}

impl Line {
    /// Render a complete game row without inserting a break after a prompt.
    pub fn log_html(&self, bg: Color, timestamp: Option<&str>) -> String {
        self.html_fragment(bg, timestamp, -1, 0, 0)
    }

    fn html_fragment(
        &self,
        console_bg: Color,
        timestamp: Option<&str>,
        end_column: i32,
        start_column: i32,
        space_padding: usize,
    ) -> String {
        let line = self;
        let size = line.format.len().min(line.text.len());
        let start = usize::try_from(start_column).ok().filter(|p| *p < size).unwrap_or(0);
        let end = usize::try_from(end_column).ok().filter(|p| *p <= size).unwrap_or(size);
        let mut html = String::new();

        if let Some(timestamp) = timestamp {
            let _ = write!(
                html,
                "<span style=\"color: rgb(200,150,0); background: #{:02x}{:02x}{:02x}; \">",
                console_bg.r, console_bg.g, console_bg.b
            );
            push_escaped(&mut html, timestamp);
            html.push_str("</span>");
        }
        if space_padding > 0 {
            html.push_str("<span>");
            html.extend(std::iter::repeat_n(' ', space_padding));
            html.push_str("</span>");
        }

        let mut current: Option<(Color, Color, Attr, u16)> = None;
        let mut pos = start;
        while pos < end {
            let f = &line.format[pos];
            let key = (f.fg, f.bg, f.flags & Attr::TEST_MASK, f.link_index);
            if current != Some(key) {
                if current.is_some() {
                    html.push_str("</span>");
                }
                current = Some(key);
                let (fg, bg, flags, _) = key;
                let bg = if bg.a == 0 { console_bg } else { bg };
                let (fg, bg) = if flags.contains(Attr::REVERSE) {
                    (bg, fg)
                } else {
                    (fg, bg)
                };
                html.push_str("<span");
                if flags.contains(Attr::FAST_BLINK) {
                    html.push_str(" class='blink-fast'");
                } else if flags.contains(Attr::BLINK) {
                    html.push_str(" class='blink-slow'");
                }
                let _ = write!(
                    html,
                    " style=\"color: rgb({},{},{}); background: rgb({},{},{});",
                    fg.r, fg.g, fg.b, bg.r, bg.g, bg.b
                );
                if flags.contains(Attr::BOLD) {
                    html.push_str(" font-weight: bold;");
                }
                if flags.contains(Attr::ITALIC) {
                    html.push_str(" font-style: italic;");
                }
                if flags.intersects(Attr::UNDERLINE | Attr::STRIKEOUT | Attr::OVERLINE) {
                    html.push_str(" text-decoration:");
                    for (flag, name) in [
                        (Attr::UNDERLINE, " underline"),
                        (Attr::STRIKEOUT, " line-through"),
                        (Attr::OVERLINE, " overline"),
                    ] {
                        if flags.contains(flag) {
                            html.push_str(name);
                        }
                    }
                    html.push(';');
                }
                html.push_str("\">");
            }
            // Take the run of units with this format and escape it as text.
            let run_end = (pos..end)
                .find(|i| {
                    let g = &line.format[*i];
                    (g.fg, g.bg, g.flags & Attr::TEST_MASK, g.link_index) != key
                })
                .unwrap_or(end);
            if f.flags.contains(Attr::CONCEALED) {
                html.extend(std::iter::repeat_n(' ', run_end - pos));
            } else {
                push_escaped(&mut html, &String::from_utf16_lossy(&line.text[pos..run_end]));
            }
            pos = run_end;
        }
        if current.is_some() {
            html.push_str("</span>");
        }
        html
    }
}

/// Escape text content, never markup or attributes.
pub fn push_escaped(html: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '<' => html.push_str("&lt;"),
            '>' => html.push_str("&gt;"),
            '&' => html.push_str("&amp;"),
            c => html.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_per_format_run() {
        let mut b = TBuffer::new();
        b.feed(b"a<b\x1b[1;4;31m&c\x1b[0;7md\n", true);
        assert_eq!(
            b.buffer_to_html(None, 0, -1, 0, 0),
            "<span style=\"color: rgb(192,192,192); background: rgb(0,0,0);\">a&lt;b</span>\
             <span style=\"color: rgb(255,0,0); background: rgb(0,0,0); text-decoration: underline;\">&amp;c</span>\
             <span style=\"color: rgb(0,0,0); background: rgb(192,192,192);\">d</span><br>\n"
        );
    }

    #[test]
    fn columns_timestamp_padding_and_bad_row() {
        let mut b = TBuffer::new();
        b.feed(b"hello\n", true);
        assert_eq!(b.buffer_to_html(None, 5, -1, 0, 0), "");
        assert_eq!(b.buffer_to_html(None, -1, -1, 0, 0), "");
        assert_eq!(
            b.buffer_to_html(Some("12:00 "), 0, 3, 1, 2),
            "<span style=\"color: rgb(200,150,0); background: #000000; \">12:00 </span><span>  </span>\
             <span style=\"color: rgb(192,192,192); background: rgb(0,0,0);\">el</span><br>\n"
        );
        // The empty last line is just a line break.
        assert_eq!(b.buffer_to_html(None, 1, -1, 0, 0), "<br>\n");
    }
}
