//! A bounded view of the main console. Text is plain data, never HTML.
use crate::Session;
use mud_core::link_style::{LinkHint, LinkState, StateStyle, Underline};
use mud_core::{Attr, Color, TChar};
use serde::Serialize;

pub struct ControlPictures(pub bool);

fn control_pictures(session: &Session) -> bool {
    session.lua.app_data_ref::<ControlPictures>().is_some_and(|p| p.0)
}

pub const MAX_ROWS: usize = 200;
const MAX_UNITS: usize = 65536;
const MAX_SPANS: usize = 4096;
/// Below this many rows a page can use all its spans. Further rows of very
/// colourful text only come while the page has fewer than half of them.
const FULL_ROWS: usize = 80;
// Enough for a quarter of a very tall window.
const TAIL_ROWS: usize = 40;
const TAIL_UNITS: usize = 16_384;
const TAIL_SPANS: usize = 1024;

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Span {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub timestamp: bool,
    /// First rendered span only. Buffer row, UTF-16 offset (negative for
    /// timestamp prefixes), and line identity for stale mouse selections.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<(usize, i64, u64)>,
    pub text: String,
    pub fg: String,
    pub bg: String,
    #[serde(rename = "defaultFg")]
    pub default_fg: bool,
    #[serde(rename = "defaultBg")]
    pub default_bg: bool,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// `slow` or `fast`. The page paces it and stops it for reduced motion.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blink: Option<&'static str>,
    #[serde(skip)]
    pub link_index: u16,
    #[serde(skip)]
    pub suggestion_id: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<(u32, Vec<String>)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uri: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<LinkView>,
    /// How the game asked an OSC 8 link to look. Display only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub look: Option<LinkLook>,
    /// A link took its whole line off display.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub gone: bool,
}

/// One state of a link's look. Absent values keep the text's own style.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Look {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fg: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bg: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decoration: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bold: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub italic: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overline: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strike: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub underline: Option<&'static str>,
}

impl From<StateStyle> for Look {
    fn from(style: StateStyle) -> Self {
        Self {
            fg: style.fg.map(|c| c.hex_rgb()),
            bg: style.bg.map(|c| c.hex_rgb()),
            decoration: style.decoration.map(|c| c.hex_rgb()),
            bold: style.bold,
            italic: style.italic,
            overline: style.overline,
            strike: style.strike,
            underline: style.underline.map(|u| match u {
                Underline::None => "none",
                Underline::Solid => "solid",
                Underline::Wavy => "wavy",
                Underline::Dotted => "dotted",
                Underline::Dashed => "dashed",
            }),
        }
    }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct LinkLook {
    /// Names the link in a `linkclick` command.
    pub id: u32,
    pub rest: Look,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hover: Option<Look>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active: Option<Look>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub focus: Option<Look>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tooltip: Option<String>,
    /// The text is withheld until the user opens it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub spoiler: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub disabled: bool,
    /// Whether a link that can be selected is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected: Option<bool>,
    /// The game's heading for the commands.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<(String, Look)>,
    /// What the game suggests, to review.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<LookChoice>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct LookChoice {
    pub text: String,
    /// The game's name for it, if it gave one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// `text` is an address to review, not a command.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub web: bool,
    /// The game drew a line above it in its menu.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub divided: bool,
}

fn link_look(hint: &LinkHint, id: u32, console: Color, remaining: &mut usize) -> Option<LinkLook> {
    let (spoiler, disabled) = (hint.masked(), hint.config.disabled);
    let choices = if spoiler || disabled {
        Vec::new()
    } else {
        hint.choices()
    };
    let commands: Vec<LookChoice> = choices
        .into_iter()
        .map(|c| LookChoice {
            label: Some(c.label).filter(|label| *label != c.command),
            text: c.command,
            web: c.web,
            divided: c.divided,
        })
        .collect();
    let title = hint.config.title.clone().filter(|_| !commands.is_empty());
    let title = title.map(|text| (text, Look::from(hint.config.title_style)));
    let tooltip = hint.tooltip().map(str::to_owned);
    let cost = 96
        + tooltip.as_ref().map_or(0, String::len)
        + title.as_ref().map_or(0, |(text, _)| text.len() + 64)
        + commands
            .iter()
            .map(|c| c.text.len() + c.label.as_ref().map_or(0, String::len) + 32)
            .sum::<usize>();
    *remaining = remaining.checked_sub(cost)?;
    let rest = Look::from(hint.style(hint.resting(), console));
    let state = |state| Some(Look::from(hint.style(state, console))).filter(|look| !disabled && *look != rest);
    Some(LinkLook {
        id,
        hover: state(LinkState::Hover),
        active: state(LinkState::Active),
        focus: state(LinkState::FocusVisible),
        rest,
        tooltip,
        spoiler,
        disabled,
        selected: hint.config.selection.is_some().then_some(hint.config.selected),
        title,
        commands,
    })
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct LinkView {
    pub id: String,
    pub hint: String,
    pub popup: bool,
    pub actions: Vec<String>,
}

#[derive(PartialEq, Eq)]
struct Style(Color, Color, Attr, u16, Hint, u32, bool, bool);

/// Keep the source identity even when a local link or MXP suggestion
/// takes priority over the game's URL. Visibility still applies.
#[derive(PartialEq, Eq)]
struct Hint {
    id: u32,
    interactive: bool,
}

struct Visibility<'a> {
    hint: Option<&'a LinkHint>,
    hidden: bool,
}

impl<'a> Visibility<'a> {
    fn new(buffer: &'a mud_core::TBuffer, id: u32) -> Self {
        let hint = buffer.link_hint(id);
        // Eviction loses the visibility policy, so a label that was or could
        // become private stays private even under a local action.
        let hidden = hint.map_or(buffer.link_evicted_private(id), |h| h.hidden((buffer.clock)()));
        Self { hint, hidden }
    }

    fn withheld(&self) -> bool {
        self.hidden || self.hint.is_some_and(LinkHint::masked)
    }

    fn gone(&self) -> bool {
        self.hidden && self.hint.is_some_and(LinkHint::whole_line)
    }
}

impl Style {
    fn new(cell: TChar, palette: &mud_core::Palette, link: u16) -> Self {
        let bg = if cell.bg.a == 0 { palette.bg } else { cell.bg };
        // Reversed spans already carry swapped RGB values. Replacing either
        // with the same-side display preference would undo reverse video.
        let normal = !cell.flags.contains(Attr::REVERSE);
        let default_fg = normal && !cell.explicit_fg && cell.fg == palette.fg;
        let default_bg = normal && !cell.explicit_bg && bg == palette.bg;
        let (fg, bg) = if cell.flags.contains(Attr::REVERSE) {
            (bg, cell.fg)
        } else {
            (cell.fg, bg)
        };
        let shown = Attr::BOLD | Attr::ITALIC | Attr::UNDERLINE | Attr::STRIKEOUT | Attr::BLINK | Attr::FAST_BLINK;
        let flags = cell.flags & shown;
        let uri = Hint {
            id: cell.uri_hint,
            interactive: cell.uri_hint != 0 && !cell.flags.intersects(Attr::CONCEALED | Attr::SILENCED),
        };
        let suggestion = if link == 0 && !cell.flags.intersects(Attr::CONCEALED | Attr::SILENCED) {
            cell.mxp_send
        } else {
            0
        };
        Self(fg, bg, flags, link, uri, suggestion, default_fg, default_bg)
    }

    fn span(
        self,
        text: &[u16],
        format: &[TChar],
        buffer: &mud_core::TBuffer,
        remaining: &mut usize,
        pictures: bool,
    ) -> Span {
        // Resolve visibility before choosing actions or spending metadata budget.
        let visibility = Visibility::new(buffer, self.4.id);
        let withheld = visibility.withheld();
        let hint = visibility
            .hint
            .filter(|_| self.4.interactive && (withheld || (self.3 == 0 && self.5 == 0)));
        let usable = hint.filter(|hint| !withheld && !hint.config.disabled);
        let uri = usable
            .and_then(|hint| hint.uri.as_deref())
            .filter(|url| url.len() <= *remaining)
            .map(|url| {
                *remaining -= url.len();
                url.to_owned()
            });
        let look = hint
            .filter(|hint| !visibility.hidden && !hint.is_plain())
            .and_then(|hint| link_look(hint, self.4.id, buffer.palette.bg, remaining));
        let text = if withheld {
            " ".repeat(text.len())
        } else {
            visible_text(text, format, pictures)
        };
        Span {
            timestamp: false,
            origin: None,
            text,
            fg: self.0.hex_rgb(),
            bg: self.1.hex_rgb(),
            default_fg: self.6,
            default_bg: self.7,
            bold: self.2.contains(Attr::BOLD),
            italic: self.2.contains(Attr::ITALIC),
            underline: self.2.contains(Attr::UNDERLINE),
            strike: self.2.contains(Attr::STRIKEOUT),
            blink: if self.2.contains(Attr::FAST_BLINK) {
                Some("fast")
            } else {
                self.2.contains(Attr::BLINK).then_some("slow")
            },
            link_index: if withheld { 0 } else { self.3 },
            suggestion_id: if withheld { 0 } else { self.5 },
            suggestion: None,
            uri,
            link: None,
            look,
            gone: visibility.gone(),
        }
    }
}

fn visible_text(text: &[u16], format: &[TChar], pictures: bool) -> String {
    // Never send the original concealed text across the UI boundary.
    let mut column = 0;
    char::decode_utf16(text.iter().copied())
        .map(|value| {
            let ch = value.unwrap_or(char::REPLACEMENT_CHARACTER);
            let width = ch.len_utf16();
            let hidden = format[column..column + width]
                .iter()
                .any(|c| c.flags.intersects(Attr::CONCEALED));
            column += width;
            match ch {
                _ if hidden => ' ',
                '\t' => ch,
                '\0'..='\x1f' if pictures => char::from_u32(0x2400 + ch as u32).unwrap(),
                '\x7f' if pictures => '\u{2421}',
                _ if ch.is_control() => ' ',
                _ => ch,
            }
        })
        .collect()
}

/// Read-only search pages never acquire link handles or change a script's scroll position.
pub fn earlier(session: &Session, revision: u64, before: usize) -> Option<Vec<String>> {
    let windows = session.profile.windows.borrow();
    let c = &windows.main;
    if session.remote_echo || c.scroll_revision != revision || before == 0 || before > c.buffer.lines.len() {
        return None;
    }
    let pictures = control_pictures(session);
    let mut remaining = MAX_UNITS;
    let mut rows = Vec::new();
    for line in c.buffer.lines.range(..before).rev().take(MAX_ROWS) {
        let end = line.text.len().min(line.format.len());
        let mut row = if c.show_timestamps {
            mud_lua::console::timestamp(line.time).unwrap_or_default()
        } else {
            String::new()
        };
        if end + row.len() > remaining && !rows.is_empty() {
            break;
        }
        remaining -= row.len();
        let mut start = end.saturating_sub(remaining);
        if start > 0 && start < end && (0xdc00..=0xdfff).contains(&line.text[start]) {
            start += 1;
        }
        let mut at = start;
        for run in line.format[start..end].chunk_by(|a, b| a.uri_hint == b.uri_hint) {
            let visibility = Visibility::new(&c.buffer, run[0].uri_hint);
            if visibility.gone() {
                row.clear();
                break;
            }
            let next = at + run.len();
            if visibility.withheld() {
                row.extend(std::iter::repeat_n(' ', run.len()));
            } else {
                row.push_str(&visible_text(&line.text[at..next], run, pictures));
            }
            at = next;
        }
        rows.push(row);
        remaining -= end - start;
        if remaining == 0 {
            break;
        }
    }
    rows.reverse();
    Some(rows)
}

/// The text of a line that the game has not ended yet, such as a login prompt, as far as it is shown.
pub fn open_line(session: &Session) -> Option<String> {
    let windows = session.profile.windows.borrow();
    let buffer = &windows.main.buffer;
    let units = buffer.pending_units();
    if units.is_empty() || windows.silence_incoming || !show_pending(session, &windows.main) {
        return None;
    }
    let format = buffer.pending_format();
    let end = units.len().min(format.len()).min(4096);
    let mut text = String::new();
    let mut at = 0;
    for run in format[..end].chunk_by(|a, b| a.uri_hint == b.uri_hint) {
        let visibility = Visibility::new(buffer, run[0].uri_hint);
        if visibility.gone() {
            return None;
        }
        let next = at + run.len();
        if !visibility.withheld() {
            text.push_str(&visible_text(&units[at..next], run, false));
        }
        at = next;
    }
    let text = text.trim();
    (!text.is_empty()).then(|| text.chars().take(2048).collect())
}

fn show_pending(session: &Session, console: &mud_core::Console) -> bool {
    session.held.is_none() && !Session::msp_pending(&session.profile, console.buffer.pending_units())
}

fn stored_end(console: &mud_core::Console, scroll_row: Option<usize>) -> usize {
    let lines = &console.buffer.lines;
    let end = scroll_row.map_or(lines.len(), |line| line.saturating_add(1).min(lines.len()));
    end - usize::from(end == lines.len() && lines.back().is_some_and(|l| l.is_empty()))
}

/// Exclusive buffer row at the bottom of the displayed main snapshot.
pub fn main_end(session: &Session) -> usize {
    let windows = session.profile.windows.borrow();
    let c = &windows.main;
    console_end(c, show_pending(session, c))
}

/// Exclusive buffer row including a visible partial line.
pub fn console_end(c: &mud_core::Console, show_pending: bool) -> usize {
    stored_end(c, c.scroll_row)
        + usize::from(show_pending && c.scroll_row.is_none() && !c.buffer.pending_units().is_empty())
}

/// End of the largest page from `start` guaranteed to fit the snapshot budgets.
/// Counting every cell-format change overestimates spans when styles collapse.
pub fn page_end(console: &mud_core::Console, start: usize) -> usize {
    let stamps = usize::from(console.show_timestamps);
    let mut units = 0;
    let mut spans = 0;
    let mut end = start;
    for line in console.buffer.lines.range(start..).take(MAX_ROWS) {
        units += line.text.len() + stamps * 13;
        spans += stamps + 1 + line.format.windows(2).take(MAX_UNITS).filter(|p| p[0] != p[1]).count();
        // A single oversized line still advances by one, showing its tail.
        let most = if end - start < FULL_ROWS {
            MAX_SPANS
        } else {
            MAX_SPANS / 2
        };
        if end > start && (units > MAX_UNITS || spans > most) {
            break;
        }
        end += 1;
    }
    end
}

/// Newest screen rows, oldest first. Count from the right so even an
/// oversized, rapidly changing line keeps its most recent text and prompt.
pub fn lines(session: &Session) -> Vec<Vec<Span>> {
    let scroll_row = session.profile.windows.borrow().main.scroll_row;
    main_rows(session, scroll_row, [MAX_ROWS, MAX_UNITS, MAX_SPANS])
}

/// The newest rows, for the pane below a page that holds older ones. `None`
/// while the page follows live output.
pub fn tail(session: &Session) -> Option<Vec<Vec<Span>>> {
    let pinned = session.profile.windows.borrow().main.scroll_row.is_some();
    pinned.then(|| main_rows(session, None, [TAIL_ROWS, TAIL_UNITS, TAIL_SPANS]))
}

fn main_rows(session: &Session, scroll_row: Option<usize>, [rows, units, spans]: [usize; 3]) -> Vec<Vec<Span>> {
    let windows = session.profile.windows.borrow();
    let mut rows = render_rows(
        &windows.main,
        scroll_row,
        rows,
        units,
        spans,
        !windows.mouse_actions.is_empty(),
        show_pending(session, &windows.main),
        control_pictures(session),
    );
    let connected = session.profile.automation.borrow().connected;
    if session.remote_echo || !connected {
        // Nothing the game suggested goes near a password or a closed session.
        for span in rows.iter_mut().flatten() {
            if session.remote_echo {
                span.uri = None;
            }
            if let Some(look) = &mut span.look {
                look.commands.clear();
                look.title = None;
            }
        }
    }
    if !session.remote_echo && connected && session.profile.config.borrow().switch("enableMXP") == Some(true) {
        if let Some(mxp) = session.feed.mxp.borrow().as_ref() {
            let mut budget = 32_768usize;
            for span in rows.iter_mut().rev().flatten().filter(|s| s.suggestion_id != 0) {
                if let Some(commands) = mxp.send.suggestions(span.suggestion_id) {
                    let cost = commands.iter().map(|s| s.len() + 4).sum::<usize>() + 16;
                    let Some(left) = budget.checked_sub(cost) else { break };
                    budget = left;
                    span.suggestion = Some((span.suggestion_id, commands.to_vec()));
                }
            }
        }
    }
    rows
}

/// A bounded tail for either the main console or a Geyser mini console.
pub fn console_lines(console: &mud_core::Console, max_rows: usize, units: usize, spans: usize) -> Vec<Vec<Span>> {
    console_rows(console, max_rows, units, spans, false, true)
}
pub fn console_rows(
    console: &mud_core::Console,
    max_rows: usize,
    units: usize,
    spans: usize,
    mouse: bool,
    show_pending: bool,
) -> Vec<Vec<Span>> {
    render_rows(
        console,
        console.scroll_row,
        max_rows,
        units,
        spans,
        mouse,
        show_pending,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
fn render_rows(
    console: &mud_core::Console,
    scroll_row: Option<usize>,
    max_rows: usize,
    mut units: usize,
    mut spans: usize,
    mouse: bool,
    show_pending: bool,
    pictures: bool,
) -> Vec<Vec<Span>> {
    if units == 0 || spans == 0 {
        return Vec::new();
    }
    let buffer = &console.buffer;
    let pending = (show_pending && scroll_row.is_none() && !buffer.pending_units().is_empty()).then(|| {
        (
            buffer.pending_units(),
            buffer.pending_format(),
            mud_core::buffer::NO_TIMESTAMP,
        )
    });
    // Preserve the script's chosen row even outside the normal snapshot tail.
    let end = stored_end(console, scroll_row);
    let stored = buffer
        .lines
        .range(..end)
        .rev()
        .map(|line| (line.text.as_slice(), line.format.as_slice(), line.time));
    let mut rows = Vec::new();
    let mut remaining = 32768;
    let origin_end = end + usize::from(pending.is_some());
    let half = spans / 2;
    for (text, format, time) in pending.into_iter().chain(stored).take(max_rows) {
        if rows.len() >= FULL_ROWS && spans <= half {
            break;
        }
        let mut row = Vec::new();
        let mut end = text.len().min(format.len());
        let mut start = end;
        let mut run = None;
        while start > 0 {
            let mut index = start - 1;
            if index > 0 && (0xdc00..=0xdfff).contains(&text[index]) && (0xd800..=0xdbff).contains(&text[index - 1]) {
                index -= 1;
            }
            if start - index > units {
                units = 0;
                break;
            }
            let link = format[index].link_index;
            let link = if link != 0
                && format[index..start]
                    .iter()
                    .any(|c| c.link_index != link || c.flags.intersects(Attr::CONCEALED))
            {
                0
            } else {
                link
            };
            let style = Style::new(format[index], &buffer.palette, link);
            if run.as_ref() != Some(&style) {
                if let Some(previous) = run.replace(style) {
                    row.push(previous.span(&text[start..end], &format[start..end], buffer, &mut remaining, pictures));
                    end = start;
                    spans -= 1;
                    if spans == 0 {
                        run = None;
                        break;
                    }
                }
            }
            units -= start - index;
            start = index;
        }
        if let Some(style) = run {
            row.push(style.span(&text[start..end], &format[start..end], buffer, &mut remaining, pictures));
            spans -= 1;
        }
        let mut offset = start as i64;
        if console.show_timestamps && spans > 0 && units >= 13 {
            if let Some(text) = mud_lua::console::timestamp(time).filter(|s| !s.is_empty()) {
                offset -= text.encode_utf16().count() as i64;
                units -= text.len();
                spans -= 1;
                row.push(Span {
                    timestamp: true,
                    origin: None,
                    text,
                    fg: "#90a9b8".into(),
                    bg: buffer.palette.bg.hex_rgb(),
                    default_fg: false,
                    default_bg: true,
                    bold: false,
                    italic: false,
                    underline: false,
                    strike: false,
                    blink: None,
                    link_index: 0,
                    suggestion_id: 0,
                    suggestion: None,
                    uri: None,
                    link: None,
                    look: None,
                    gone: false,
                });
            }
        }
        if row.iter().any(|span| span.gone) {
            // Keep the row so offsets into the buffer still line up.
            for span in &mut row {
                span.text.clear();
                (span.gone, span.link_index, span.suggestion_id) = (true, 0, 0);
                (span.uri, span.look) = (None, None);
            }
        }
        if mouse && (pending.is_none() || !rows.is_empty()) {
            let y = origin_end - rows.len() - 1;
            if let Some(first) = row.last_mut() {
                first.origin = Some((y, offset, buffer.lines[y].trigger_row));
            }
        }
        row.reverse();
        rows.push(row);
        if units == 0 || spans == 0 {
            break;
        }
    }
    rows.reverse();
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    fn session() -> Session {
        let mut s = Session::new("snapshot", ".".as_ref()).unwrap();
        s.connect("localhost", 4000);
        s
    }
    #[test]
    fn private_search_pages_validate_bounds_and_redact_text() {
        let mut s = session();
        s.receive("one\n\x1b[8mhidden🌊\x1b[0mTwo\nthree\n".as_bytes()).unwrap();
        let revision = s.profile.windows.borrow().main.scroll_revision;
        assert_eq!(earlier(&s, revision, 2).unwrap(), ["one", "       Two"]);
        assert!(earlier(&s, revision + 1, 2).is_none());
        assert!(earlier(&s, revision, usize::MAX).is_none());
        assert_eq!(main_end(&s), 3);
        s.receive("x\n".repeat(MAX_ROWS).as_bytes()).unwrap();
        assert_eq!(earlier(&s, revision, MAX_ROWS + 3).unwrap().len(), MAX_ROWS);
        s.mark_remote_echo(true);
        assert!(earlier(&s, revision, 2).is_none());
    }

    #[test]
    fn osc8_is_only_an_inert_hint_even_when_fragmented() {
        let bytes = b"A\x1b]8;id=3;https://game.example/map\x1b\\Port\x1b]8;;\x07B\n";
        for n in [1, 3, bytes.len()] {
            let mut session = session();
            for chunk in bytes.chunks(n) {
                session.receive(chunk).unwrap();
            }
            let rows = lines(&session);
            assert_eq!(rows[0].len(), 3);
            assert_eq!(rows[0][1].text, "Port");
            assert_eq!(rows[0][1].uri.as_deref(), Some("https://game.example/map"));
            assert!(rows[0][0].uri.is_none() && rows[0][2].uri.is_none());
            assert!(rows[0].iter().all(|s| s.link_index == 0 && s.link.is_none()));
        }
        let mut session = session();
        session
            .receive(b"\x1b]8;;javascript:alert(1)\x07bad\x1b]8;;https://example.org\x07\x1b[8mhidden\n")
            .unwrap();
        assert!(lines(&session).iter().flatten().all(|s| s.uri.is_none()));
        session.disconnect();
        session.connect("localhost", 4000);
        session.receive(b"plain\n").unwrap();
        assert!(lines(&session).iter().flatten().all(|s| s.uri.is_none()));
    }

    fn looks(session: &Session) -> Vec<Span> {
        lines(session).into_iter().flatten().collect()
    }

    #[test]
    fn osc8_looks_are_display_data_and_commands_stay_reviewable_text() {
        let mut s = session();
        s.receive(
            b"\x1b]8;;send:north?config={\"style\":{\"color\":\"red\",\"hover\":{\"underline\":\"wavy\"}},\"tooltip\":\"Go\",\"title\":{\"text\":\"Gate\",\"style\":{\"bold\":true}},\"menu\":[{\"Look\":\"send:look\"},{\"Map\":\"https://game.example/\"},{\"Bad\":\"gmcp:x\"}]}\x1b\\N\x1b]8;;\x07 x\n",
        )
        .unwrap();
        let spans = looks(&s);
        let look = spans[0].look.as_ref().unwrap();
        assert_eq!(
            (spans[0].text.as_str(), spans[0].link_index, &spans[0].link),
            ("N", 0, &None)
        );
        let commands: Vec<_> = look
            .commands
            .iter()
            .map(|c| (c.text.as_str(), c.label.as_deref(), c.web))
            .collect();
        assert_eq!(
            commands,
            [
                ("north", None, false),
                ("look", Some("Look"), false),
                ("https://game.example/", Some("Map"), true)
            ]
        );
        let title = look.title.as_ref().unwrap();
        assert_eq!((title.0.as_str(), title.1.bold), ("Gate", Some(true)));
        assert_eq!(
            (look.rest.fg.as_deref(), look.tooltip.as_deref()),
            (Some("#ff0000"), Some("Go"))
        );
        assert_eq!(look.hover.as_ref().unwrap().underline, Some("wavy"));
        assert!(look.active.is_none() && look.focus.is_some() && spans[1].look.is_none());
        // The cell keeps the colour the game's SGR gave it.
        assert_ne!(spans[0].fg, "#ff0000");
        let json = serde_json::to_value(&spans[0]).unwrap();
        assert_eq!(json["look"]["commands"][0], serde_json::json!({"text":"north"}));
        assert!(json.get("gone").is_none() && json["look"].get("spoiler").is_none());
        s.mark_remote_echo(true);
        let withheld = looks(&s);
        let withheld = withheld[0].look.as_ref().unwrap();
        assert!(withheld.commands.is_empty() && withheld.title.is_none());
        s.mark_remote_echo(false);
        s.disconnect();
        assert!(looks(&s)
            .iter()
            .all(|span| span.look.as_ref().is_none_or(|l| l.commands.is_empty())));
    }

    fn lua_visibility_fixture() -> (Session, u32) {
        let mut s = session();
        s.receive(
            "a\x1b]8;;send:u?config={\"spoiler\":true}\x07s🌊t\x1b]8;;\x07b\n\
             keep\x1b]8;;send:x?config={\"visibility\":{\"action\":\"conceal\"}}\x07once\x1b]8;;\x07\n\
             all\x1b]8;;send:y?config={\"visibility\":{\"action\":\"conceal\",\"wholeline\":true}}\x07gone\x1b]8;;\x07\n"
                .as_bytes(),
        )
        .unwrap();
        let rows = lines(&s);
        let id = |n: usize| rows[n][1].look.as_ref().unwrap().id;
        for n in [1, 2] {
            assert!(s.profile.windows.borrow_mut().main.buffer.link_hint_click(id(n)));
        }
        (s, id(0))
    }

    #[test]
    fn lua_visibility_lines_preserve_utf16_positions_until_reveal() {
        let (s, spoiler) = lua_visibility_fixture();
        s.lua
            .load(
                r#"
            moveCursor(0, 0)
            assert(getCurrentLine() == "a    b")
            assert(table.concat(getLines(0, 3), "|") == "a    b|keep    |       ")
            assert(table.concat(getLines(2, -1), "|") == "       |keep    |a    b")
            assert(selectString("b", 1) == 5)
        "#,
            )
            .exec()
            .unwrap();
        assert!(s.profile.windows.borrow_mut().main.buffer.link_hint_click(spoiler));
        s.lua
            .load(r#"assert(getCurrentLine() == "as🌊tb" and selectString("s🌊t", 1) == 1)"#)
            .exec()
            .unwrap();
    }

    #[test]
    fn lua_visibility_selection_checks_the_entire_row_and_hides_matches() {
        let (s, _) = lua_visibility_fixture();
        s.lua
            .load(
                r#"
            for i, word in ipairs({"s🌊t", "once", "all"}) do
                moveCursor(0, i-1)
                assert(selectString(word, 1) == -1)
            end
            assert(selectSection(0, 3))
            local value, start, size = getSelection()
            assert(value == "   " and start == 0 and size == 3)
            moveCursor(0, 0)
            assert(selectSection(1, 4))
            assert(getSelection() == "    ")
        "#,
            )
            .exec()
            .unwrap();
    }

    #[test]
    fn lua_visibility_clipboard_scrubs_overlapping_actions_before_paste_or_cut() {
        let (s, _) = lua_visibility_fixture();
        s.lua
            .load(
                r#"
            moveCursor(0, 0)
            assert(selectSection(1, 4))
            assert(setLink("clicked=true", "local action"))
            assert(selectSection(0, 6))
            copy()
            assert(createBuffer("stash"))
            paste("stash")
            assert(getLines("stash", 0, 1)[1] == "a    b")
            moveCursor(0, 1)
            assert(selectSection(0, 8))
            assert(cut())
            assert(createBuffer("other"))
            assert(pasteWindow("other"))
            assert(getLines("other", 0, 1)[1] == "keep    ")
            moveCursor(0, 2)
            assert(selectSection(0, 3))
            copy()
            assert(createBuffer("third"))
            appendBuffer("third")
            assert(getLines("third", 0, 1)[1] == "   ")
        "#,
            )
            .exec()
            .unwrap();
        let windows = s.profile.windows.borrow();
        let row = &windows.consoles["stash"].buffer.lines[0];
        assert!(row.format.iter().all(|cell| cell.link_index == 0));
    }

    fn evict_private_hints() -> Session {
        let mut s = session();
        s.profile.windows.borrow_mut().main.buffer.clock = || 100;
        // Keep the line open until both private hints are evicted, so that
        // speech also has to resolve the missing IDs when the line commits.
        let mut input = b"a\x1b]8;;send:u?config={\"spoiler\":true}\x07secret\x1b]8;;\x07b\
            \x1b]8;;send:x?config={\"visibility\":{\"action\":\"reveal\",\"delay\":120}}\x07later\x1b]8;;\x07c"
            .to_vec();
        for _ in 0..256 {
            input.extend_from_slice(b"\x1b]8;;send:n?config={\"tooltip\":\"Go\"}\x07N\x1b]8;;\x07");
        }
        input.push(b'\n');
        s.receive(&input).unwrap();
        {
            let windows = s.profile.windows.borrow();
            let buffer = &windows.main.buffer;
            for at in [1, 8] {
                let id = buffer.lines[0].format[at].uri_hint;
                assert_ne!(id, 0);
                assert!(buffer.link_hint(id).is_none());
            }
        }
        s
    }

    #[test]
    fn lua_visibility_evicted_hints_stay_private_in_copies() {
        let s = evict_private_hints();
        s.lua
            .load(
                r#"
            moveCursor(0, 0)
            assert(getCurrentLine():sub(1, 15) == "a      b     cN")
            assert(selectSection(0, 15))
            copy()
            assert(createBuffer("stash"))
            paste("stash")
            assert(getLines("stash", 0, 1)[1] == "a      b     cN")
        "#,
            )
            .exec()
            .unwrap();
    }

    #[test]
    fn evicted_plain_links_keep_their_text() {
        let mut s = session();
        let mut input = Vec::new();
        for _ in 0..300 {
            input.extend_from_slice(b"\x1b]8;;send:n?config={\"tooltip\":\"Go\"}\x07N\x1b]8;;\x07");
        }
        input.push(b'\n');
        s.receive(&input).unwrap();
        {
            let windows = s.profile.windows.borrow();
            let buffer = &windows.main.buffer;
            let id = buffer.lines[0].format[0].uri_hint;
            assert_ne!(id, 0);
            assert!(buffer.link_hint(id).is_none() && !buffer.link_evicted_private(id));
            assert!(windows.announcements[0].2.starts_with("NNNN"));
        }
        s.lua
            .load(r#"moveCursor(0, 0) assert(getCurrentLine():sub(1, 44) == string.rep("N", 44))"#)
            .exec()
            .unwrap();
        let shown: String = lines(&s)[0].iter().map(|span| span.text.as_str()).collect();
        assert!(shown.starts_with("NNNN") && !shown.contains(' '), "{shown}");
    }

    #[test]
    fn evicted_hints_stay_private_in_snapshots() {
        let s = evict_private_hints();
        let rows = lines(&s);
        let json = serde_json::to_string(&rows).unwrap();
        assert!(!json.contains("secret") && !json.contains("later"));
        assert!(rows[0].iter().any(|span| span.text == "N" && span.look.is_some()));
    }

    #[test]
    fn evicted_hints_stay_private_in_search() {
        let s = evict_private_hints();
        let revision = s.profile.windows.borrow().main.scroll_revision;
        assert!(earlier(&s, revision, 1).unwrap()[0].starts_with("a      b     cN"));
    }

    #[test]
    fn evicted_hints_stay_private_in_announcements() {
        let s = evict_private_hints();
        let windows = s.profile.windows.borrow();
        assert!(windows.announcements[0].2.starts_with("abcN"));
    }

    #[test]
    fn overlay_search_withholds_masked_hidden_and_whole_line_labels() {
        let mut s = session();
        s.receive(
            b"a\x1b]8;;send:u?config={\"spoiler\":true}\x07secret\x1b]8;;\x07b\n\
              keep\x1b]8;;send:x?config={\"visibility\":{\"action\":\"conceal\"}}\x07once\x1b]8;;\x07\n\
              all\x1b]8;;send:y?config={\"visibility\":{\"action\":\"conceal\",\"wholeline\":true}}\x07gone\x1b]8;;\x07\n",
        ).unwrap();
        let revision = s.profile.windows.borrow().main.scroll_revision;
        let rows = lines(&s);
        let id = |n: usize| rows[n][1].look.as_ref().unwrap().id;
        for n in [1, 2] {
            assert!(s.profile.windows.borrow_mut().main.buffer.link_hint_click(id(n)));
        }
        assert_eq!(earlier(&s, revision, 3).unwrap(), ["a      b", "keep    ", ""]);
        assert!(s.profile.windows.borrow_mut().main.buffer.link_hint_click(id(0)));
        assert_eq!(earlier(&s, revision, 3).unwrap()[0], "asecretb");
    }

    #[test]
    fn spoilers_and_hidden_links_withhold_their_text() {
        let mut s = session();
        s.receive(
            b"a\x1b]8;;https://game.example/x?config={\"spoiler\":true}\x1b\\secret\x1b]8;;\x07b\n\
              keep\x1b]8;;send:x?config={\"visibility\":{\"action\":\"conceal\"}}\x1b\\once\x1b]8;;\x07\n\
              all\x1b]8;;send:y?config={\"visibility\":{\"action\":\"conceal\",\"wholeline\":true}}\x1b\\gone\x1b]8;;\x07\n",
        )
        .unwrap();
        let rows = lines(&s);
        let spoiler = &rows[0][1];
        let id = spoiler.look.as_ref().unwrap().id;
        assert_eq!((spoiler.text.as_str(), &spoiler.uri), ("      ", &None));
        let look = spoiler.look.as_ref().unwrap();
        assert!(look.spoiler && look.rest.bg.is_some() && look.tooltip.as_deref() == Some("Click to reveal"));
        assert!(!serde_json::to_string(&rows).unwrap().contains("secret"));
        let click = |s: &Session, id| s.profile.windows.borrow_mut().main.buffer.link_hint_click(id);
        assert!(click(&s, id));
        let rows = lines(&s);
        assert_eq!(rows[0][1].text, "secret");
        assert_eq!(rows[0][1].uri.as_deref(), Some("https://game.example/x"));
        assert!(!rows[0][1].look.as_ref().unwrap().spoiler);

        let (once, line) = (
            rows[1][1].look.as_ref().unwrap().id,
            rows[2][1].look.as_ref().unwrap().id,
        );
        assert_eq!((rows[1][1].text.as_str(), rows[2][1].text.as_str()), ("once", "gone"));
        assert!(click(&s, once) && click(&s, line));
        let rows = lines(&s);
        assert_eq!(rows.len(), 3, "a hidden line keeps its row");
        assert_eq!((rows[1][0].text.as_str(), rows[1][1].text.as_str()), ("keep", "    "));
        assert!(rows[1][1].look.is_none() && !rows[1][1].gone);
        assert!(rows[2]
            .iter()
            .all(|span| span.gone && span.text.is_empty() && span.look.is_none()));
        // Scripts and logs still read the line the game sent.
        let windows = s.profile.windows.borrow();
        assert_eq!(String::from_utf16_lossy(&windows.main.buffer.lines[2].text), "allgone");
    }

    #[test]
    fn explicit_palette_matches_stay_distinct_from_default_runs() {
        let mut s = session();
        s.receive(b"A\x1b[40mB\x1b[37mC\x1b[39mD\x1b[49mE\x1b[48;5;0mF\x1b[0mG")
            .unwrap();
        let rows = lines(&s);
        let origins: Vec<_> = rows[0].iter().map(|span| (span.default_fg, span.default_bg)).collect();
        assert_eq!(
            origins,
            [
                (true, true),
                (true, false),
                (false, false),
                (true, false),
                (true, true),
                (true, false),
                (true, true)
            ]
        );
        let json = serde_json::to_value(&rows).unwrap();
        assert_eq!(json[0][1]["defaultFg"], true);
        assert_eq!(json[0][1]["defaultBg"], false);
        s.receive(b"\n\x1b[38;2;192;192;192;48:2::0:0:0mX").unwrap();
        let rows = lines(&s);
        assert!(!rows[1][0].default_fg && !rows[1][0].default_bg);
    }

    #[test]
    fn blink_speeds_reach_the_page() {
        let mut s = session();
        s.receive(b"\x1b[5mslow\x1b[0m-\x1b[6mfast\x1b[0m-").unwrap();
        let rows = lines(&s);
        let speeds: Vec<_> = rows[0].iter().map(|span| (span.text.as_str(), span.blink)).collect();
        assert_eq!(
            speeds,
            [("slow", Some("slow")), ("-", None), ("fast", Some("fast")), ("-", None)]
        );
    }

    #[test]
    fn control_pictures_preserve_tabs_and_mask_concealed_cells() {
        let s = session();
        let mut styles = [s.profile.windows.borrow().main.buffer.default_format(); 4];
        styles[2].flags.insert(Attr::CONCEALED);
        let text = [1, 9, 2, 127];
        assert_eq!(visible_text(&text, &styles, false), " \t  ");
        assert_eq!(visible_text(&text, &styles, true), "␁\t ␡");
    }

    #[test]
    fn live_prompt_masks_concealment_and_survives_ga() {
        let mut s = session();
        s.receive(b"first\n\x1b[7;3;4;9mHP\x1b[8msecret").unwrap();
        let before = lines(&s);
        assert_eq!(before.len(), 2);
        assert_eq!(before[0][0].text, "first");
        let prompt = &before[1][0];
        assert_eq!(prompt.text, "HP      ");
        assert_eq!(prompt.fg, "#000000");
        assert!(!prompt.default_fg && !prompt.default_bg);
        assert_eq!(prompt.bg, "#c0c0c0");
        assert!(prompt.italic && prompt.underline && prompt.strike);
        s.receive(b"\xff\xf9").unwrap();
        assert_eq!(lines(&s), before);
    }
    #[test]
    fn unicode_lua_echo_and_ansi_are_styled() {
        let mut s = session();
        s.lua
            .load(r#"cecho("<red:blue><b>Hi 😀</b><reset>!\n")"#)
            .exec()
            .unwrap();
        s.receive(b"\x1b[38;2;1;2;3mA\x1b[38;2;1;2;3mB").unwrap();
        let rows = lines(&s);
        assert_eq!(rows[0][0].text, "Hi 😀");
        assert!(rows[0][0].bold);
        assert_eq!(rows[0][0].fg, "#ff0000");
        assert_eq!(rows[0][1].text, "!");
        assert_eq!(rows[1][0].text, "AB");
        assert_eq!(rows[1][0].fg, "#010203");
    }
    #[test]
    fn very_colourful_rows_make_a_shorter_page() {
        let mut s = session();
        let row = |runs: usize| "\x1b[31ma\x1b[32mb".repeat(runs / 2) + "\n";
        s.receive(row(20).repeat(MAX_ROWS).as_bytes()).unwrap();
        assert_eq!(lines(&s).len(), MAX_SPANS / 2 / 20 + 1);
        let page = page_end(&s.profile.windows.borrow().main, 0);
        assert!((FULL_ROWS..=lines(&s).len()).contains(&page));
        // A screenful comes even so.
        s.receive(row(40).repeat(MAX_ROWS).as_bytes()).unwrap();
        assert_eq!(lines(&s).len(), FULL_ROWS);
    }

    #[test]
    fn limits_prefer_newest_data_without_splitting_surrogates() {
        let mut s = session();
        s.receive("x\n".repeat(MAX_ROWS + 1).as_bytes()).unwrap();
        assert_eq!(lines(&s).len(), MAX_ROWS);
        s.receive(format!("😀{}", "y".repeat(MAX_UNITS - 1)).as_bytes())
            .unwrap();
        let rows = lines(&s);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0][0].text, "y".repeat(MAX_UNITS - 1));
        s.receive("\x1b[31ma\x1b[32mb".repeat(MAX_SPANS).as_bytes()).unwrap();
        let rows = lines(&s);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].len(), MAX_SPANS);
        assert_eq!(rows[0].last().unwrap().text, "b");
    }
}
