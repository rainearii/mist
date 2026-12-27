//! Streaming display subset of MXP. Interpret formatting after character
//! decoding. No tag can invoke Lua, send input, load files or open a URL.
use crate::{Attr, Color, TChar};

use std::borrow::Cow;

mod elements;
mod entities;
pub mod frames;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    Open,
    Secure,
    Locked,
}

/// Inert data for Lua. Never publish executable action strings.
pub struct Event {
    pub name: String,
    pub attrs: std::collections::BTreeMap<String, String>,
    pub text: String,
}

#[derive(Default)]
pub struct Mxp {
    pub events: Vec<Event>,
    caption: Option<(usize, std::collections::BTreeMap<String, String>)>,
    pub(crate) destination: Option<frames::Destination>,
    pub send: crate::mxp_send::SendState,
    // Some(0) suppresses any enclosing OSC 8 while an inert A label is shown.
    anchor: Option<u32>,
    custom_send: Option<(String, Option<usize>)>,
    entities: entities::Entities,
    elements: elements::Elements,
    mode: Mode,
    default_mode: Mode,
    secure_once: bool,
    temporary_underline: bool,
    local_text: bool,
    forced_wire: bool,
    horizontal_rule: bool,
    rule_units: usize,
    ignore_newline: bool,
    private_token: bool,
    private_input: bool,
    token: Vec<u16>,
    quote: Option<u16>,
    stack: Vec<(Cow<'static, str>, Style)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Style<C = Color> {
    flags: Attr,
    fg: Option<C>,
    bg: Option<C>,
}

impl<C> Default for Style<C> {
    fn default() -> Self {
        Self {
            flags: Attr::default(),
            fg: None,
            bg: None,
        }
    }
}

fn color(value: &str) -> Option<Color> {
    let rgb = match value {
        "black" => 0x000000,
        "white" => 0xffffff,
        "silver" => 0xc0c0c0,
        "red" => 0xff0000,
        "green" => 0x008000,
        "lime" => 0x00ff00,
        "blue" => 0x0000ff,
        "yellow" => 0xffff00,
        "orange" => 0xffa500,
        "cyan" | "aqua" => 0x00ffff,
        "magenta" | "fuchsia" => 0xff00ff,
        "purple" => 0x800080,
        "gray" | "grey" => 0x808080,
        "navy" => 0x000080,
        "olive" => 0x808000,
        "maroon" => 0x800000,
        "teal" => 0x008080,
        _ if matches!(value.len(), 4 | 7) => return Color::from_hex(value),
        _ => return None,
    };
    Some(Color::rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8))
}

fn numeric_entity(name: &str) -> Option<u32> {
    let digits = name.strip_prefix('#')?;
    if let Some(hex) = digits.strip_prefix('x') {
        u32::from_str_radix(hex, 16).ok()
    } else {
        digits.parse().ok()
    }
}

fn entity(name: &str) -> Option<char> {
    match name {
        "lt" => Some('<'),
        "gt" => Some('>'),
        "amp" => Some('&'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some('\u{a0}'),
        "copy" => Some('©'),
        "reg" => Some('®'),
        "newline" => Some('\n'),
        _ => char::from_u32(numeric_entity(name)?).filter(|c| !c.is_control()),
    }
}

fn valid_name(name: &str) -> bool {
    name.len() <= 31
        && name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.'))
}

fn reserved(name: &str) -> bool {
    matches!(
        name,
        "a" | "image"
            | "sound"
            | "music"
            | "version"
            | "support"
            | "user"
            | "password"
            | "hr"
            | "br"
            | "sbr"
            | "nobr"
            | "var"
            | "v"
            | "reset"
            | "send"
    )
}

impl Style {
    pub(crate) fn apply(self, cell: &mut TChar) {
        cell.flags |= self.flags;
        cell.explicit_fg |= self.fg.is_some();
        cell.explicit_bg |= self.bg.is_some();
        cell.fg = self.fg.unwrap_or(cell.fg);
        cell.bg = self.bg.unwrap_or(cell.bg);
    }
}

impl<C: Copy> Style<C> {
    fn overlay(&mut self, layer: Self) {
        self.flags |= layer.flags;
        self.fg = layer.fg.or(self.fg);
        self.bg = layer.bg.or(self.bg);
    }
}

// Keep ordinary server tags permissive, but reject unsupported attributes
// in a definition so a partial style cannot replace an earlier definition.
fn built_in_style<C>(
    body: &str,
    strict: bool,
    mut resolve: impl FnMut(&str) -> Option<C>,
) -> Option<(&'static str, Style<C>)> {
    let mut words = body.split_ascii_whitespace();
    let mut style = Style {
        flags: Attr::empty(),
        fg: None,
        bg: None,
    };
    let kind = words.next()?;
    let (name, flag) = match kind {
        "b" | "bold" | "strong" => ("b", Attr::BOLD),
        "i" | "italic" | "em" => ("i", Attr::ITALIC),
        "u" | "underline" => ("u", Attr::UNDERLINE),
        "s" | "strike" | "strikeout" => ("s", Attr::STRIKEOUT),
        "c" | "color" | "colour" | "font" => {
            let mut changed = false;
            let first = if kind == "font" { 2 } else { 0 };
            let args = body.strip_prefix(kind)?;
            for (i, (key, value)) in elements::arguments(args).enumerate() {
                let key = match key {
                    Some(key) => key,
                    None if i == first => "fore",
                    None if i == first + 1 => "back",
                    None if !strict => continue,
                    None => return None,
                };
                if let Some(c) = resolve(value) {
                    match key {
                        "fore" | "fg" | "color" | "colour" => style.fg = Some(c),
                        "back" | "bg" => style.bg = Some(c),
                        _ if strict => return None,
                        _ => continue,
                    }
                    changed = true;
                } else if strict {
                    return None;
                }
            }
            if strict && !changed {
                return None;
            }
            return Some(("color", style));
        }
        _ => return None,
    };
    if strict && words.next().is_some() {
        return None;
    }
    style.flags = flag;
    Some((name, style))
}

/// Only explicit targets are supported. No substitution from label text
/// or server entities. HINT is ignored so it cannot replace the real address.
fn anchor_target(raw: &str) -> Option<String> {
    let (_, mut rest) = raw.split_once(char::is_whitespace)?;
    let mut target = None;
    let mut hint = false;
    while !rest.trim_start().is_empty() {
        rest = rest.trim_start();
        let key_end = rest.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(rest.len());
        let key = &rest[..key_end];
        let is_hint = if let Some(next) = rest[key_end..].trim_start().strip_prefix('=') {
            rest = next.trim_start();
            if key.eq_ignore_ascii_case("hint") && !hint {
                hint = true;
                true
            } else if key.eq_ignore_ascii_case("href") {
                false
            } else {
                return None;
            }
        } else {
            false
        };
        let (value, next) = if let Some(quote @ ('\'' | '"')) = rest.chars().next() {
            let (value, tail) = rest[1..].split_once(quote)?;
            if !tail.is_empty() && !tail.starts_with(char::is_whitespace) {
                return None;
            }
            (value, tail)
        } else {
            rest.split_once(char::is_whitespace).unwrap_or((rest, ""))
        };
        if !is_hint && target.replace(value).is_some() {
            return None;
        }
        rest = next;
    }
    Some(target?.replace("&amp;", "&"))
}

impl Mxp {
    /// Start with secure markup enabled on every line (MXP mode 6).
    pub fn secure() -> Self {
        let mut processor = Self::default();
        processor.mode("6");
        processor
    }

    /// Forced markup in feedTriggers has its own parser. Local text can
    /// contain NOBR tags but must never request or consume a network join.
    pub fn secure_local() -> Self {
        Self {
            local_text: true,
            ..Self::secure()
        }
    }

    fn close_custom(&mut self) {
        if let Some((_, Some(depth))) = self.custom_send.take() {
            self.stack.truncate(depth);
        }
    }

    // Captions are inert metadata. A NOBR can join their text but never
    // extends a clickable action or hint across a physical boundary.
    fn caption(&mut self, raw: &str, text: &[u16], cells: &[TChar], base: TChar) {
        if !raw.starts_with('/') {
            self.caption = None;
            if !raw.ends_with('/') && !base.flags.intersects(Attr::SILENCED | Attr::CONCEALED) {
                let mut attrs = std::collections::BTreeMap::new();
                let args = raw.split_once(char::is_whitespace).map_or("", |(_, rest)| rest);
                for (name, value) in elements::arguments(args).take(16) {
                    if let Some(name) = name {
                        if name.eq_ignore_ascii_case("href") || name.eq_ignore_ascii_case("hint") {
                            attrs.insert(name.to_ascii_lowercase(), value.to_owned());
                        }
                    }
                }
                self.caption = Some((text.len(), attrs));
            }
            return;
        }
        let Some((start, mut attrs)) = self.caption.take() else {
            return;
        };
        if self.events.len() >= 128
            || start >= text.len()
            || text.len() - start > 256
            || cells[start..]
                .iter()
                .any(|cell| cell.flags.intersects(Attr::SILENCED | Attr::CONCEALED) || cell.uri_hint != 0)
        {
            return;
        }
        let Ok(label) = String::from_utf16(&text[start..]) else {
            return;
        };
        if !crate::mxp_send::printable(&label) {
            return;
        }
        for value in attrs.values_mut() {
            if value.matches("&text;").count().saturating_mul(label.len()) > 1024 {
                return;
            }
            *value = value.replace("&text;", &label);
        }
        self.events.push(Event {
            name: "send".into(),
            attrs,
            text: label,
        });
    }

    pub fn set_private_input(&mut self, private: bool) {
        self.private_input = private;
    }

    /// Never forward private input to MXP event handlers.
    pub fn discard_events(&mut self) {
        self.caption = None;
        self.events.clear();
    }

    fn end_action(&mut self) {
        self.caption = None;
        self.temporary_underline = false;
        self.anchor = None;
        self.close_custom();
        self.send.end_line();
    }

    fn lock(&mut self) {
        self.stack.clear();
        let underline = self.temporary_underline;
        let caption = self.caption.take();
        self.end_action();
        self.temporary_underline = underline;
        self.caption = caption;
    }

    /// Keep the negotiated mode until the game sends another mode switch.
    pub fn set_forced_wire(&mut self, forced: bool) {
        self.forced_wire = forced;
    }

    pub(crate) fn mode(&mut self, arg: &str) {
        // TBuffer applies ESC [ n z to server input alone. In particular,
        // a forced local feed cannot lock later feedTriggers calls.
        if self.local_text {
            return;
        }
        self.secure_once = arg == "4";
        match arg {
            "" | "0" | "5" => self.mode = Mode::Open,
            "1" | "6" => self.mode = Mode::Secure,
            "2" | "7" => self.mode = Mode::Locked,
            "3" => {
                self.ignore_newline = false;
                self.caption = None;
                // RESET changes only this line. Retain the negotiated default.
                self.mode = Mode::Open;
                self.entities.clear();
                self.elements.clear();
                self.stack.clear();
                self.end_action();
            }
            "4" => (),
            _ => return,
        }
        if matches!(arg, "5" | "6" | "7") {
            self.default_mode = self.mode;
        }
        if self.forced_wire && matches!(arg.as_bytes(), [b'0'..=b'7']) {
            self.default_mode = Mode::Secure;
        }
        if self.mode == Mode::Locked {
            self.lock();
        }
    }

    /// Return true to omit a physical LF. Prompt markers consume NOBR
    /// without joining, while synthetic CR flushes leave it pending.
    pub(crate) fn end_line(&mut self, ch: u8, pending_units: usize) -> bool {
        // Mudlet's TBuffer skips the commit but resets the line mode on
        // NOBR. Mist also stops joining once the pending text reaches 64K
        // UTF-16 units, so repeated joins cannot grow it indefinitely.
        const JOIN_LIMIT: usize = 65_536;
        let join = ch != b'\r' && std::mem::take(&mut self.ignore_newline) && ch == b'\n' && pending_units < JOIN_LIMIT;
        let secure = self.mode == Mode::Secure;
        self.mode = self.default_mode;
        self.secure_once = false;
        // Formatting may span a join. Anchor targets, SEND labels and
        // temporary secure mode always end at the physical boundary.
        let caption = self.caption.take();
        self.end_action();
        if join {
            self.caption = caption;
        } else {
            self.caption = None;
            if !secure {
                self.stack.clear();
            }
            self.entities.end_line();
            self.rule_units = 0;
        }
        join
    }

    /// Bound generated text across repeated HR tags until a physical break.
    pub(crate) fn take_rule(&mut self, wrap: i32) -> Option<usize> {
        if !std::mem::take(&mut self.horizontal_rule) {
            return None;
        }
        let width = wrap.clamp(40, 4096) as usize;
        if self.rule_units + width > 4096 {
            return None;
        }
        self.rule_units += width;
        Some(width)
    }

    pub(crate) fn style(&self) -> Style {
        self.stack.last().map(|(_, style)| *style).unwrap_or_default()
    }

    fn format(&self, mut cell: TChar) -> TChar {
        if let Some((_, style)) = self.stack.last() {
            style.apply(&mut cell);
        }
        if let Some(id) = self.anchor {
            cell.uri_hint = if cell.flags.intersects(Attr::CONCEALED | Attr::SILENCED) {
                0
            } else {
                cell.flags |= Attr::UNDERLINE;
                id
            };
        }
        if self.temporary_underline {
            cell.flags |= Attr::UNDERLINE;
        }
        self.send.apply(&mut cell);
        cell
    }

    // Return true for an explicit line break. Ignore actionable markup but
    // keep its label. Unknown tags stay literal so ordinary MUD prompts survive.
    fn tag(&mut self, content: &str, raw: &str, secure: bool, visible: bool) -> Option<bool> {
        let closing = content.starts_with('/');
        let body = content.trim_matches('/');
        let tag = body.split_ascii_whitespace().next()?;
        match tag {
            "var" | "v" if secure => return Some(false),
            "br" => return Some(!closing),
            "hr" => {
                self.horizontal_rule = !closing;
                return Some(!closing);
            }
            "!entity" | "!en" => {
                if secure && !closing {
                    let (_, args) = raw.split_once(char::is_whitespace)?;
                    if args.trim().is_empty() {
                        return None;
                    }
                    self.entities.define(args);
                }
                return Some(false);
            }
            "!element" | "!el" | "!attlist" | "!at" => {
                if secure && !closing {
                    if let Some((_, args)) = raw.split_once(char::is_whitespace) {
                        if matches!(tag, "!attlist" | "!at") {
                            self.elements.attach(args);
                        } else {
                            args.trim().split_once(char::is_whitespace)?;
                            self.elements.define(args);
                        }
                    }
                }
                return Some(false);
            }
            "expire" if secure && !closing && body.split_ascii_whitespace().nth(1).is_some() => return Some(false),
            "reset" => {
                self.end_action();
                self.stack.clear();
                return Some(false);
            }
            tag if reserved(tag) => return Some(false),
            _ => {}
        }
        if secure {
            let args = raw.split_once(char::is_whitespace).map_or("", |(_, rest)| rest);
            if let Some(event) = self.elements.flagged(tag, args) {
                if visible && !closing && self.events.len() < 128 {
                    self.events.push(event);
                }
                return Some(false);
            }
        }
        let builtin = built_in_style(body, false, color);
        if closing {
            // Close an active frame even after a redefinition or deletion.
            let name = builtin.map_or(tag, |(name, _)| name);
            if let Some(i) = self.stack.iter().rposition(|v| v.0 == name) {
                if matches!(self.custom_send, Some((_, Some(depth))) if depth >= i) {
                    self.end_action();
                }
                self.stack.truncate(i);
            } else if builtin.is_none() {
                self.elements.style(tag, secure, "")?;
            }
            return Some(false);
        }
        let (name, layer) = if let Some((name, style)) = builtin {
            (Cow::Borrowed(name), style)
        } else {
            let args = body.trim_start().strip_prefix(tag)?;
            let layer = self.elements.style(tag, secure, args)?;
            (Cow::Owned(tag.to_owned()), layer)
        };
        if !content.ends_with('/') && self.stack.len() < 32 {
            let mut style = self.stack.last().map(|v| v.1).unwrap_or_default();
            style.overlay(layer);
            self.stack.push((name, style));
        }
        Some(false)
    }

    pub(crate) fn flush(&mut self, text: &mut Vec<u16>, cells: &mut Vec<TChar>, base: TChar) {
        if self.token.first() == Some(&60) {
            self.secure_once = false;
        }
        cells.extend(std::iter::repeat_n(self.format(base), self.token.len()));
        text.append(&mut self.token);
        self.quote = None;
    }

    pub(crate) fn push(
        &mut self,
        u: u16,
        text: &mut Vec<u16>,
        cells: &mut Vec<TChar>,
        base: TChar,
        hints: &mut crate::parser::UriHints,
        route: &mut frames::Route<'_>,
    ) -> bool {
        let c = char::from_u32(u.into()).unwrap_or(char::REPLACEMENT_CHARACTER);
        let private = self.private_input || base.flags.intersects(Attr::CONCEALED | Attr::SILENCED);
        if let Some(first) = self.token.first() {
            self.private_token |= private;
            let tag = *first == 60;
            let done = if tag {
                c == '>' && self.quote.is_none()
            } else {
                c == ';'
            };
            if done {
                let raw = String::from_utf16_lossy(&self.token[1..]);
                let value = raw.to_ascii_lowercase();
                if tag {
                    let once = std::mem::take(&mut self.secure_once);
                    let secure = once || self.mode == Mode::Secure;
                    let tag_name = value.trim_matches('/').split_ascii_whitespace().next();
                    // An open line treats secure-only commands as literal
                    // text. Never create actions or answer VERSION here.
                    let result = if self.private_token
                        && matches!(
                            tag_name,
                            Some("send" | "a" | "!element" | "!el" | "!attlist" | "!at" | "!entity" | "!en")
                        ) {
                        self.end_action();
                        Some(false)
                    } else if !secure && matches!(tag_name, Some("send" | "version")) {
                        self.end_action();
                        None
                    } else if secure && matches!(tag_name, Some("frame" | "dest")) {
                        self.end_action();
                        let handled = route.tag(&raw, text, cells);
                        if handled.is_some() && tag_name == Some("dest") {
                            self.stack.clear();
                        }
                        handled
                    } else if tag_name == Some("nobr") && !raw.starts_with('/') {
                        self.ignore_newline = !self.local_text;
                        Some(false)
                    } else if tag_name == Some("sbr") && !raw.starts_with('/') {
                        text.push(u16::from(b' '));
                        cells.push(self.format(base));
                        Some(false)
                    } else if tag_name == Some("a")
                        && secure
                        && !raw.starts_with('/')
                        && raw.split_once(char::is_whitespace).is_some_and(|(_, args)| {
                            !args.trim().is_empty()
                                && elements::arguments(args)
                                    .all(|(k, _)| k.is_some_and(|name| name.eq_ignore_ascii_case("hint")))
                        })
                    {
                        self.end_action();
                        None
                    } else if tag_name == Some("a") {
                        self.end_action();
                        self.anchor = if raw.starts_with('/') {
                            None
                        } else if secure && !base.flags.intersects(Attr::CONCEALED | Attr::SILENCED) {
                            Some(anchor_target(&raw).and_then(|url| hints.add(&url)).unwrap_or_default())
                        } else {
                            Some(0)
                        };
                        Some(false)
                    } else if tag_name == Some("send") {
                        self.close_custom();
                        self.anchor = None;
                        self.temporary_underline = once && !raw.starts_with('/') && !raw.ends_with('/');
                        self.caption(&raw, text, cells, base);
                        self.send.tag(&raw, secure, text, cells);
                        Some(false)
                    } else if self
                        .custom_send
                        .as_ref()
                        .is_some_and(|(name, _)| value.strip_prefix('/') == Some(name.as_str()))
                    {
                        self.send.tag("/send", secure, text, cells);
                        self.close_custom();
                        Some(false)
                    } else if let Some((name, template)) = tag_name
                        .filter(|_| secure && !raw.starts_with('/'))
                        .and_then(|name| self.elements.suggestion(name).map(|t| (name, t)))
                    {
                        let expanded =
                            template.expand(raw.split_once(char::is_whitespace).map_or("", |(_, args)| args));
                        self.end_action();
                        if !raw.ends_with('/') && !base.flags.intersects(Attr::CONCEALED | Attr::SILENCED) {
                            let mut depth = None;
                            if let Some((commands, layer)) = expanded {
                                if let Some(layer) = layer.filter(|_| self.stack.len() < 32) {
                                    depth = Some(self.stack.len());
                                    let mut style = self.stack.last().map(|v| v.1).unwrap_or_default();
                                    style.overlay(layer);
                                    self.stack.push((Cow::Owned(name.to_owned()), style));
                                }
                                if layer.is_none() || depth.is_some() {
                                    self.send.begin(commands, text.len());
                                }
                            }
                            self.custom_send = Some((name.to_owned(), depth));
                        }
                        Some(false)
                    } else {
                        self.tag(&value, &raw, secure, !self.private_token)
                    };
                    if result == Some(true) {
                        self.end_action();
                    }
                    if once && self.mode == Mode::Locked {
                        self.lock();
                    }
                    if let Some(br) = result {
                        self.token.clear();
                        return br;
                    }
                } else if let Some(unit @ 0xd800..=0xdfff) = numeric_entity(&value) {
                    // A numeric MXP reference can represent one half of a
                    // UTF-16 pair. Preserve it until the complete line exists.
                    self.token.clear();
                    text.push(unit as u16);
                    cells.push(self.format(base));
                    return false;
                } else if let Some(ch) = entity(&value) {
                    self.token.clear();
                    if ch == '\n' {
                        self.end_action();
                        return true;
                    }
                    let mut buf = [0; 2];
                    let units = ch.encode_utf16(&mut buf);
                    cells.extend(std::iter::repeat_n(self.format(base), units.len()));
                    text.extend_from_slice(units);
                    return false;
                } else {
                    let format = self.format(base);
                    if let Some(units) = self.entities.expand(&value) {
                        self.token.clear();
                        cells.extend(std::iter::repeat_n(format, units.len()));
                        text.extend_from_slice(units);
                        return false;
                    }
                }
            }
            let invalid = if tag {
                self.token.len() >= 1024
                    || (c == '<' && self.quote.is_none())
                    || (self.token.len() == 1 && !c.is_ascii_alphabetic() && !matches!(c, '/' | '!'))
            } else {
                self.token.len() >= 32 || !(c.is_ascii_alphanumeric() || matches!(c, '#' | '_' | '-' | '.'))
            };
            if done || invalid {
                self.flush(text, cells, base);
            } else {
                if tag && matches!(c, '\'' | '"') {
                    if self.quote == Some(u) {
                        self.quote = None;
                    } else if self.quote.is_none() {
                        self.quote = Some(u);
                    }
                }
                self.token.push(u);
                return false;
            }
        }
        if (self.mode != Mode::Locked && matches!(c, '<' | '&')) || (self.secure_once && c == '<') {
            self.private_token = private;
            self.token.push(u);
        } else {
            text.push(u);
            cells.push(self.format(base));
        }
        false
    }
}
