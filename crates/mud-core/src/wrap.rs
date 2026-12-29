// Ported from Mudlet src/TBuffer.cpp (fitsUnwrapped, getWrapInfo, wrapLine)
// at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2014-2025 by Stephen Lyons and
// other Mudlet authors. GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

use icu_properties::{
    props::{EastAsianWidth, GeneralCategory},
    CodePointMapData,
};
use unicode_linebreak::linebreaks;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthChar;

use crate::buffer::{Line, TBuffer, WRAPPED_TIMESTAMP};

const SPACE: u16 = b' ' as u16;
const NEWLINE: u16 = b'\n' as u16;

/// One screen line that a stored line is split into: `[first_char, last_char)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WrapInfo {
    /// Starts a line of its own (not the continuation of a wrapped one).
    pub is_newline: bool,
    pub needs_indent: bool,
    pub first_char: usize,
    pub last_char: usize,
}

/// Extra column for an ambiguous glyph that normally takes one cell.
/// unicode-width's CJK mode excludes some ambiguous letters, including Ω.
pub fn ambiguous_cell(c: char) -> bool {
    !c.is_ascii()
        // Private use stays at one cell in Mudlet whatever the setting.
        && !matches!(c, '\u{e000}'..='\u{f8ff}' | '\u{f0000}'..='\u{10ffff}')
        && c.width() == Some(1)
        && CodePointMapData::<EastAsianWidth>::new().get(c) == EastAsianWidth::Ambiguous
}

/// Cells for one code point as Mudlet's `codepointWidth` (TTextProperties.h)
/// counts it: unicode-width, plus where Mudlet's widechar_width table differs.
fn codepoint_width(c: char) -> usize {
    match c {
        '\u{2318}' | '\u{2764}' | '\u{3164}' | '\u{1f6e1}' => 2,
        '\u{17a4}' | '\u{17d8}' | '\u{d4e}' | '\u{a8fa}' | '\u{ffa0}' => 1,
        '\u{111c2}' | '\u{111c3}' | '\u{1193f}' | '\u{11941}' => 1,
        '\u{11a84}'..='\u{11a89}' | '\u{11d46}' | '\u{11f02}' | '\u{113d1}' => 1,
        // Noncharacters, format characters and two marks.
        '\u{fdd0}'..='\u{fdef}' => 0,
        _ if u32::from(c) & 0xfffe == 0xfffe => 0,
        '\u{600}'..='\u{605}' | '\u{6dd}' | '\u{70f}' | '\u{890}' | '\u{891}' | '\u{8e2}' => 0,
        '\u{2028}' | '\u{2029}' | '\u{fff9}'..='\u{fffb}' | '\u{110bd}' | '\u{110cd}' => 0,
        '\u{13430}'..='\u{1343f}' | '\u{2d7f}' | '\u{1171e}' => 0,
        // widechar_width counts spacing marks as combining.
        _ if CodePointMapData::<GeneralCategory>::new().get(c) == GeneralCategory::SpacingMark => 0,
        _ => c.width().unwrap_or(0),
    }
}

/// Mudlet's `hasEmojiForm`: bases that VS16 can turn into a two cell emoji.
fn has_emoji_form(c: char) -> bool {
    matches!(
        c,
        '\u{a9}' | '\u{ae}' | '\u{2000}'..='\u{2bff}' | '\u{3030}' | '\u{303d}'
            | '\u{3297}' | '\u{3299}' | '\u{1f000}'..='\u{10ffff}'
    )
}

/// Mudlet's `getGraphemeWidth`: the first code point decides, then VS16.
/// A flag keeps two cells, where Mudlet counts one: the interface's text
/// engine draws it that wide, and one cell would let text run off the pane.
fn cluster_width(glyph: &str, wide: bool) -> usize {
    // Tabs and other controls retain the console's zero-width behavior.
    let first = glyph.chars().next().unwrap();
    if first.is_control() {
        return 0;
    }
    let regional = |c: char| matches!(c, '\u{1f1e6}'..='\u{1f1ff}');
    if regional(first) && glyph.chars().filter(|&c| regional(c)).count() == 2 {
        return 2;
    }
    let width = codepoint_width(first);
    if wide && width == 1 && ambiguous_cell(first) {
        return 2;
    }
    // A keycap base needs the enclosing keycap as well as VS16.
    if width == 1 && glyph.contains('\u{fe0f}') && (has_emoji_form(first) || glyph.contains('\u{20e3}')) {
        return 2;
    }
    width
}

/// Display cells for console wrapping and Lua label measurements.
pub fn display_columns(text: &str, wide: bool) -> usize {
    text.graphemes(true).map(|g| cluster_width(g, wide)).sum()
}

/// Every unit is a printable ASCII character.
fn is_ascii(text: &[u16]) -> bool {
    // Whole blocks, which the compiler can compare at once.
    text.chunks(32)
        .all(|part| part.iter().fold(true, |all, u| all & (32..127).contains(u)))
}

fn columns(text: &[u16], wide: bool) -> i32 {
    if is_ascii(text) {
        return text.len() as i32;
    }
    display_columns(&String::from_utf16_lossy(text), wide) as i32
}

/// Whether the text needs no wrapping at all in `width` columns.
pub fn fits_unwrapped(text: &[u16], width: i32) -> bool {
    !text.contains(&NEWLINE) && columns(text, false) <= width
}

pub(crate) fn clamped_wrap_indent(indent: i32, max_width: i32) -> i32 {
    if indent > 0 && indent < max_width {
        indent.min(max_width / 2)
    } else {
        0
    }
}

/// Where to break a line. Empty when it fits as it is.
///
/// `is_newline`: the line starts a line of its own; `starts_indented`: it
/// already has its indent. `wrap_at` is the buffer's width, `max_width` the
/// one asked for.
pub fn get_wrap_info(
    text: &[u16],
    is_newline: bool,
    starts_indented: bool,
    max_width: i32,
    indent: i32,
    hanging_indent: i32,
    wrap_at: i32,
) -> Vec<WrapInfo> {
    wrap_info(
        text,
        is_newline,
        starts_indented,
        max_width,
        indent,
        hanging_indent,
        Metrics { wrap_at, wide: false },
    )
}

struct Metrics {
    wrap_at: i32,
    wide: bool,
}

fn wrap_info(
    text: &[u16],
    is_newline: bool,
    starts_indented: bool,
    max_width: i32,
    indent: i32,
    hanging_indent: i32,
    Metrics { wrap_at, wide }: Metrics,
) -> Vec<WrapInfo> {
    if text.is_empty() {
        return Vec::new();
    }
    let indent_to_come = is_newline && !starts_indented;
    let width_available = (if indent_to_come { max_width - indent } else { max_width }).min(wrap_at);
    let ascii = is_ascii(text);
    if !text.contains(&NEWLINE) && columns(text, wide) <= width_available {
        return Vec::new();
    }
    let breaks = if ascii { ascii_breaks } else { any_breaks };
    let mut output = breaks(
        text,
        is_newline,
        starts_indented,
        max_width,
        indent,
        hanging_indent,
        wide,
    );
    if !output.is_empty() && !text.contains(&NEWLINE) {
        // Only trailing spaces stick out: leave the line alone.
        let trimmed = text.iter().rposition(|u| *u != SPACE).map_or(0, |p| p + 1);
        if columns(&text[..trimmed], wide) <= wrap_at {
            output.clear();
        }
    }
    output
}

/// `any_breaks` for text of which every unit is one column, one character and no line end.
fn ascii_breaks(
    text: &[u16],
    mut is_newline: bool,
    starts_indented: bool,
    max_width: i32,
    indent: i32,
    hanging_indent: i32,
    _wide: bool,
) -> Vec<WrapInfo> {
    let mut output = Vec::new();
    let string: String = text.iter().map(|unit| char::from(*unit as u8)).collect();
    let mut opportunities = linebreaks(&string).map(|(at, _)| at).peekable();
    let mut needs_indent = is_newline && !starts_indented;
    let mut first_char = 0;
    let mut last_break = None;
    loop {
        if !output.is_empty() {
            first_char += text[first_char..].iter().take_while(|unit| **unit == SPACE).count();
        }
        let indentation_here = if is_newline { indent } else { hanging_indent };
        let room = max_width - if needs_indent { indentation_here } else { 0 };
        // The first character always fits, even on a one-column display.
        let full = first_char + room.max(1) as usize;
        if full >= text.len() {
            break;
        }
        while let Some(at) = opportunities.next_if(|at| *at <= full) {
            last_break = Some(at);
        }
        needs_indent |= is_newline && !starts_indented;
        let first_non_indent_char = first_char
            + if needs_indent {
                0
            } else {
                indentation_here.max(0) as usize
            };
        let last_char = last_break
            .filter(|at| text[full] != SPACE && *at > first_non_indent_char)
            .unwrap_or(full);
        output.push(WrapInfo {
            is_newline,
            needs_indent,
            first_char,
            last_char,
        });
        is_newline = false;
        needs_indent = true;
        first_char = last_char;
    }
    if !output.is_empty() {
        output.push(WrapInfo {
            is_newline,
            needs_indent: !is_newline,
            first_char,
            last_char: text.len(),
        });
    }
    output
}

fn any_breaks(
    text: &[u16],
    mut is_newline: bool,
    mut starts_indented: bool,
    max_width: i32,
    indent: i32,
    hanging_indent: i32,
    wide: bool,
) -> Vec<WrapInfo> {
    let mut output = Vec::new();
    // UAX #14 break opportunities are byte offsets. Only accept those
    // on a grapheme boundary, and return UTF-16 ranges to the buffer.
    let string = String::from_utf16_lossy(text);
    let mut opportunities = linebreaks(&string).map(|(at, _)| at).peekable();
    let mut x = 0;
    let mut first_char = 0;
    let mut needs_indent = is_newline && !starts_indented;
    let total = text.len();
    let mut i = 0;
    let mut glyphs = string.graphemes(true);
    let mut last_break = None;
    while let Some(glyph) = glyphs.next() {
        let byte = string.len() - glyphs.as_str().len() - glyph.len();
        let units = glyph.encode_utf16().count();
        if x == 0 && !is_newline && !output.is_empty() && glyph == " " {
            i += units;
            first_char = i;
            continue;
        }
        if glyph.ends_with('\n') {
            output.push(WrapInfo {
                is_newline,
                needs_indent,
                first_char,
                last_char: i + units - 1,
            });
            i += units;
            first_char = i;
            is_newline = true;
            starts_indented = false;
            needs_indent = false;
            last_break = None;
            x = 0;
            continue;
        }
        while opportunities.next_if(|at| *at < byte).is_some() {}
        if opportunities.peek() == Some(&byte) {
            last_break = Some((i, byte));
        }
        let width = cluster_width(glyph, wide) as i32;
        let indentation_here = if is_newline { indent } else { hanging_indent };
        // Always accept the first cluster, even on a one-column display.
        // Defer the break until the next glyph so a following newline
        // terminates this row without creating an extra blank one.
        if i > first_char && x + width > max_width - if needs_indent { indentation_here } else { 0 } {
            if is_newline && !starts_indented {
                needs_indent = true;
            }
            let first_non_indent_char = first_char
                + if needs_indent {
                    0
                } else {
                    indentation_here.max(0) as usize
                };
            let (offset, restart) = last_break
                .filter(|(pos, _)| glyph != " " && *pos > first_non_indent_char)
                .unwrap_or((i, byte));
            i = offset;
            glyphs = string[restart..].graphemes(true);
            output.push(WrapInfo {
                is_newline,
                needs_indent,
                first_char,
                last_char: i,
            });
            is_newline = false;
            needs_indent = true;
            last_break = None;
            x = 0;
            first_char = i;
            continue;
        }
        x += width;
        i += units;
    }
    // A continuation consumed entirely by dropped spaces is still the
    // destination of the next echo. Its timestamp stays blank.
    if !output.is_empty() {
        output.push(WrapInfo {
            is_newline,
            needs_indent: !is_newline,
            first_char,
            last_char: total,
        });
    }
    output
}

/// A row that wrap_line() broke up. The first piece keeps the row's marker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Split {
    pub row: u64,
    pub pieces: Vec<Piece>,
}

/// Units `start..end` of the old row, now behind `indent` spaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Piece {
    pub row: u64,
    pub start: usize,
    pub end: usize,
    pub indent: usize,
}

impl TBuffer {
    /// Wraps the lines from `start` to the end of the buffer to `max_width`
    /// columns. New lines of text are indented by `indent`, their
    /// continuation lines by `hanging_indent`. Returns the number of lines
    /// from `start` on, less one.
    pub fn wrap_line(&mut self, start: i32, max_width: i32, indent: i32, hanging_indent: i32) -> i32 {
        self.splits.clear();
        let total = self.lines.len();
        let Ok(start) = usize::try_from(start) else {
            return 0;
        };
        if total < start {
            return 0;
        }
        let indent = clamped_wrap_indent(indent, max_width);
        let hanging_indent = clamped_wrap_indent(hanging_indent, max_width);
        let wrap_at = self.wrap_at;
        let wide = self.wide_ambiguous;
        // A line that an earlier wrap already gave its indent.
        let carries_indent = |line: &Line| {
            indent > 0
                && i32::from(line.wrap_gap) >= indent
                && line.text.iter().take_while(|u| **u == SPACE).count() as i32 >= indent
        };
        let wrap_info = |line: &Line| {
            let is_newline = line.time != WRAPPED_TIMESTAMP;
            wrap_info(
                &line.text,
                is_newline,
                is_newline && carries_indent(line),
                max_width,
                indent,
                hanging_indent,
                Metrics { wrap_at, wide },
            )
        };

        let end = (start + 1..total)
            .find(|&y| self.pass_rows.contains(&self.lines[y].trigger_row))
            .unwrap_or(total);
        // Lines that fit stay as they are.
        let mut first = start;
        let mut first_breaks = Vec::new();
        while first < end {
            let line = &self.lines[first];
            if line.is_empty() {
                break;
            }
            first_breaks = wrap_info(line);
            if !first_breaks.is_empty() {
                break;
            }
            first += 1;
        }
        let kept = (first - start) as i32;
        if first >= end {
            return (kept - 1).max(0);
        }

        let tail = self.lines.split_off(end);
        let old: Vec<Line> = self.lines.drain(first..).collect();
        let mut rewrapped = 0;
        for (n, line) in old.into_iter().enumerate() {
            let breaks = if n == 0 {
                std::mem::take(&mut first_breaks)
            } else {
                wrap_info(&line)
            };
            if line.format.is_empty() {
                self.push_wrapped(Line { prompt: false, ..line });
                rewrapped += 1;
                continue;
            }
            if breaks.is_empty() {
                self.push_wrapped(line);
                rewrapped += 1;
                continue;
            }
            let size = line.format.len().min(line.text.len());
            let mut pos = 0;
            let mut previous_end: Option<usize> = None;
            let mut pieces = Vec::new();
            for w in breaks {
                pos = pos.max(w.first_char.min(size));
                let end = w.last_char.min(size).max(pos);
                let adds_indent = w.needs_indent && pos < size;
                let indent_here = if !adds_indent {
                    0
                } else if w.is_newline {
                    indent.max(0) as usize
                } else {
                    hanging_indent.max(0) as usize
                };
                let mut text = Vec::with_capacity(indent_here + end - pos);
                let mut format = Vec::with_capacity(indent_here + end - pos);
                if adds_indent {
                    text.resize(indent_here, SPACE);
                    format.resize(indent_here, line.format[pos]);
                }
                text.extend_from_slice(&line.text[pos..end]);
                format.extend_from_slice(&line.format[pos..end]);
                let mut segment = Line {
                    text,
                    format: format.into(),
                    trigger_row: if previous_end.is_none() {
                        line.trigger_row
                    } else {
                        crate::buffer::next_row()
                    },
                    prompt: line.prompt,
                    ..Line::default()
                };
                if !self.pass_rows.is_empty() {
                    pieces.push(Piece {
                        row: segment.trigger_row,
                        start: pos,
                        end,
                        indent: indent_here,
                    });
                }
                segment.time = if !w.is_newline {
                    WRAPPED_TIMESTAMP
                } else if previous_end.is_some() && line.time == WRAPPED_TIMESTAMP {
                    // A line of its own after an embedded line feed needs a time of its own.
                    (self.clock)()
                } else {
                    line.time
                };
                segment.wrap_gap = match (w.is_newline, previous_end) {
                    (false, None) => line.wrap_gap,
                    (false, Some(previous)) => u16::try_from(w.first_char.saturating_sub(previous)).unwrap_or(u16::MAX),
                    (true, _) if adds_indent => u16::try_from(indent).unwrap_or(u16::MAX),
                    (true, None) => line.wrap_gap,
                    (true, Some(_)) => 0,
                };
                pos = end;
                previous_end = Some(w.last_char);
                if !self.links.is_empty() {
                    for cell in &segment.format {
                        self.links.retain_cells(cell.link_index, 1);
                    }
                }
                self.push_wrapped(segment);
                rewrapped += 1;
            }
            self.links.release_cells(&line.format);
            if !pieces.is_empty() {
                self.splits.push(Split {
                    row: line.trigger_row,
                    pieces,
                });
            }
        }
        self.lines.extend(tail);
        (kept + rewrapped - 1).max(0)
    }

    fn push_wrapped(&mut self, line: Line) {
        if line.text.is_empty() {
            self.append_empty_line();
            self.lines.back_mut().unwrap().trigger_row = line.trigger_row;
            if line.time == WRAPPED_TIMESTAMP {
                let last = self.lines.back_mut().expect("a line was just added");
                last.time = WRAPPED_TIMESTAMP;
                last.wrap_gap = line.wrap_gap;
            }
        } else {
            self.lines.push_back(line);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::utf16;

    /// Text without anything special takes a quicker route, with the same result.
    #[test]
    fn ascii_text_breaks_at_the_same_places_on_both_routes() {
        let mut seed = 7u64;
        let mut next = |n: u64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        let mut broken = 0;
        for _ in 0..60_000 {
            let some = b"  aab-/.,(\"1%$!~";
            let text: Vec<u16> = (0..1 + next(40))
                .map(|_| u16::from(some[next(some.len() as u64) as usize]))
                .collect();
            let (newline, indented, wide) = (next(2) == 0, next(2) == 0, next(2) == 0);
            let width = next(14) as i32;
            let [indent, hanging] = [next(8) as i32, next(8) as i32].map(|n| clamped_wrap_indent(n, width));
            let quick = ascii_breaks(&text, newline, indented, width, indent, hanging, wide);
            assert_eq!(
                quick,
                any_breaks(&text, newline, indented, width, indent, hanging, wide),
                "{:?} newline {newline} indented {indented} width {width} indents {indent} {hanging}",
                String::from_utf16_lossy(&text)
            );
            broken += usize::from(quick.len() > 2);
        }
        assert!(broken > 20_000, "{broken}");
    }

    fn info(text: &str, width: i32, indent: i32, hanging: i32) -> Vec<(usize, usize, bool, bool)> {
        get_wrap_info(&utf16(text), true, false, width, indent, hanging, width)
            .iter()
            .map(|w| (w.first_char, w.last_char, w.is_newline, w.needs_indent))
            .collect()
    }

    fn wrapped(text: &str, width: i32, indent: i32, hanging: i32) -> TBuffer {
        let mut b = TBuffer::new();
        b.clock = || 7;
        b.wrap_at = width;
        b.wrap_indent = indent;
        b.wrap_hanging_indent = hanging;
        b.append_str(text);
        b
    }

    fn texts(b: &TBuffer) -> Vec<String> {
        b.lines.iter().map(Line::text_string).collect()
    }

    #[test]
    fn fits() {
        assert!(fits_unwrapped(&utf16("hello"), 5));
        assert!(!fits_unwrapped(&utf16("hello!"), 5));
        assert!(!fits_unwrapped(&utf16("a\nb"), 80));
        // Wide characters are two columns, an astral one is two units.
        assert!(!fits_unwrapped(&utf16("中文字"), 5));
        assert!(fits_unwrapped(&utf16("😀😀"), 4));
    }

    #[test]
    fn emoji_clusters_wrap_as_one_glyph_and_preserve_utf16_styles() {
        for glyph in ["👩‍🚀", "👋🏾", "🇨🇦", "❤️", "1️⃣"] {
            assert!(fits_unwrapped(&utf16(glyph), 2), "{glyph}");
            assert!(!fits_unwrapped(&utf16(glyph), 1), "{glyph}");
            let line = format!("{glyph}x");
            let end = glyph.encode_utf16().count();
            for width in [1, 2] {
                assert_eq!(
                    info(&line, width, 0, 0),
                    [(0, end, true, true), (end, end + 1, false, true)],
                    "{glyph}"
                );
                let b = wrapped(&line, width, 0, 0);
                assert_eq!(texts(&b), [glyph, "x"]);
                assert_eq!(b.lines[0].format.len(), end);
            }
        }
    }

    #[test]
    fn hard_wrap_keeps_combining_sequences_and_newlines() {
        assert_eq!(texts(&wrapped("e\u{301}xy", 1, 0, 0)), ["e\u{301}", "x", "y"]);
        assert_eq!(texts(&wrapped("👩‍🚀\n🇨🇦", 2, 0, 0)), ["👩‍🚀", "🇨🇦"]);
        assert_eq!(texts(&wrapped("👩‍🚀", 1, 0, 0)), ["👩‍🚀"]);
        assert_eq!(texts(&wrapped("👩‍🚀\nx", 1, 0, 0)), ["👩‍🚀", "x"]);
        assert_eq!(
            info("a \u{301}b", 1, 0, 0),
            [(0, 1, true, true), (1, 3, false, true), (3, 4, false, true)]
        );
    }

    #[test]
    fn breaks_at_words() {
        assert_eq!(info("short", 10, 0, 0), []);
        assert_eq!(
            info("one two three", 5, 0, 0),
            [(0, 4, true, true), (4, 8, false, true), (8, 13, false, true)]
        );
        // A word longer than the width is cut.
        assert_eq!(
            info("abcdefghij", 4, 0, 0),
            [(0, 4, true, true), (4, 8, false, true), (8, 10, false, true)]
        );
        // Only trailing spaces stick out: no wrap.
        assert_eq!(info("hello   ", 5, 0, 0), []);
    }

    #[test]
    fn embedded_newline() {
        assert_eq!(info("ab\ncd", 80, 0, 0), [(0, 2, true, true), (3, 5, true, false)]);
    }

    #[test]
    fn ambiguous_width_affects_fitting_and_breaks_without_changing_utf16_offsets() {
        let mut b = TBuffer::new();
        b.wrap_at = 4;
        assert!(ambiguous_cell('·'));
        assert!(!ambiguous_cell('\u{301}'));
        assert!(!ambiguous_cell('😀'));
        b.wide_ambiguous = true;
        b.append_str("Ω😀Ω");
        assert_eq!(texts(&b), ["Ω😀", "Ω"]);
        assert_eq!(b.lines[0].format.len(), 3);
        assert_eq!(texts(&wrapped("Ω😀Ω", 4, 0, 0)), ["Ω😀Ω"]);
    }

    #[test]
    fn wide_characters_wrap_by_columns() {
        assert_eq!(info("中文字符", 4, 0, 0), [(0, 2, true, true), (2, 4, false, true)]);
    }

    #[test]
    fn wrap_line_splits_and_marks_continuations() {
        let b = wrapped("one two three", 5, 0, 0);
        assert_eq!(texts(&b), ["one ", "two ", "three"]);
        assert_eq!(b.lines[0].time, 7);
        assert_eq!(b.lines[1].time, WRAPPED_TIMESTAMP);
        assert_eq!(b.lines[2].time, WRAPPED_TIMESTAMP);
        assert!(b.lines.iter().all(|l| l.text.len() == l.format.len()));
    }

    #[test]
    fn indent_and_hanging_indent() {
        let b = wrapped("aaa bbb ccc ddd", 8, 2, 1);
        assert_eq!(texts(&b), ["  aaa ", " bbb ccc", " ddd"]);
        assert_eq!(b.lines[0].wrap_gap, 2);
        // Wrapping again leaves it as it is.
        let mut again = b;
        let before = texts(&again);
        again.wrap_line(0, 8, 2, 1);
        assert_eq!(texts(&again), before);
    }

    #[test]
    fn narrower_rewrap_from_a_line() {
        let mut b = wrapped("one two three", 80, 0, 0);
        assert_eq!(texts(&b), ["one two three"]);
        b.wrap_at = 5;
        assert_eq!(b.wrap_line(0, 5, 0, 0), 2);
        assert_eq!(texts(&b), ["one ", "two ", "three"]);
        assert_eq!(b.wrap_line(9, 5, 0, 0), 0);
        assert_eq!(b.wrap_line(-1, 5, 0, 0), 0);
    }
}
