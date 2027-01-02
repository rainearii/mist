// Ported from Mudlet src/TBuffer.cpp (decodeOSC, parseUriQueryParameters,
// expandJsonShorthands, parseJsonHyperlinkConfig, parseJsonStateStyle,
// parseJsonSelectionConfig, parseVisibilityFromJson,
// parseJsonStyleToHyperlinkStyling, getEffectiveHyperlinkStyling),
// src/THyperlinkCompactManager.cpp (registerBuiltInFeatures, mergeConfigs) at
// e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2014 by Ahmed Charles, 2014-2018,
// 2020, 2022-2024, 2026 by Stephen Lyons, 2025 by Mike Conley.
// GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

//! What a game attaches to an OSC 8 hyperlink besides its address: looks per
//! pointer state, a tooltip, a menu, spoilers and timed visibility. After
//! Mudlet's `TBuffer::decodeOSC` and `THyperlinkCompactManager`, with two
//! differences: every game-supplied value is bounded here, and a link never
//! runs anything. Commands are handed to the UI as text to review.

use crate::Color;
use serde_json::{Map, Value};
use std::collections::VecDeque;

const MAX_TEXT: usize = 256;
const MAX_MENU: usize = 16;
const MAX_PRESETS: usize = 64;
const MAX_NAME: usize = 64;
const MAX_DEPTH: usize = 8;
const MAX_DELAY_MS: u32 = 86_400_000;
const DEFAULT_OUTPUT_DELAY_MS: u32 = 500;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Underline {
    #[default]
    None,
    Solid,
    Wavy,
    Dotted,
    Dashed,
}

/// One layer of a link's look. `None` leaves what is underneath.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StateStyle {
    pub fg: Option<Color>,
    pub bg: Option<Color>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub overline: Option<bool>,
    pub strike: Option<bool>,
    pub underline: Option<Underline>,
    pub decoration: Option<Color>,
}

impl StateStyle {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    fn apply(&mut self, over: &StateStyle) {
        self.fg = over.fg.or(self.fg);
        self.bg = over.bg.or(self.bg);
        self.bold = over.bold.or(self.bold);
        self.italic = over.italic.or(self.italic);
        self.overline = over.overline.or(self.overline);
        self.strike = over.strike.or(self.strike);
        self.underline = over.underline.or(self.underline);
        self.decoration = over.decoration.or(self.decoration);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkState {
    Default,
    Visited,
    Hover,
    Active,
    Focus,
    FocusVisible,
    Selected,
    Disabled,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinkStyle {
    pub base: StateStyle,
    pub link: Option<StateStyle>,
    pub visited: Option<StateStyle>,
    pub hover: Option<StateStyle>,
    pub active: Option<StateStyle>,
    pub focus: Option<StateStyle>,
    pub focus_visible: Option<StateStyle>,
    pub any_link: Option<StateStyle>,
    pub selected: Option<StateStyle>,
    pub disabled: Option<StateStyle>,
}

impl LinkStyle {
    /// `TBuffer::getEffectiveStyle`: the base look, then `any-link`, then the
    /// one layer of the state.
    pub fn effective(&self, state: LinkState) -> StateStyle {
        let mut out = self.base;
        if let Some(layer) = &self.any_link {
            out.apply(layer);
        }
        let layer = match state {
            LinkState::Default => self.link,
            LinkState::Visited => self.visited,
            LinkState::Hover => self.hover,
            LinkState::Active => self.active,
            LinkState::Focus => self.focus,
            LinkState::FocusVisible => self.focus_visible.or(self.focus),
            LinkState::Selected => self.selected,
            LinkState::Disabled => self.disabled,
        };
        match layer {
            Some(layer) => out.apply(&layer),
            // Keyboard focus must stay visible when the game styled none.
            None if state == LinkState::FocusVisible => {
                if let Some(rest) = &self.link {
                    out.apply(rest);
                }
                out.underline = Some(Underline::Solid);
                out.decoration = Some(Color::rgb(0, 120, 215));
            }
            None => {}
        }
        out
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VisibilityAction {
    /// Shown, hidden once clicked or expired.
    Conceal,
    /// Hidden, shown after the delay or expiry.
    Reveal,
    /// Hidden, shown after the delay or expiry, hidden again once clicked.
    RevealThenConceal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Visibility {
    pub action: VisibilityAction,
    pub delay_ms: u32,
    pub whole_line: bool,
    pub expire_input: bool,
    pub expire_prompt: bool,
    pub expire_output: bool,
    pub output_delay_ms: u32,
}

/// Something a link offers for review. `label` is the game's name for it;
/// only `command` is ever put in the input field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub label: String,
    pub command: String,
    /// `command` is a web address, to review as one and never to send.
    pub web: bool,
    /// The game drew a line above this entry of its menu.
    pub divided: bool,
}

/// `HyperlinkStyling::SelectionSettings`. Links with the same group and value
/// share one state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    pub group: String,
    pub value: String,
    /// Using the link again clears it.
    pub toggle: bool,
    /// Selecting one value clears the others in the group.
    pub exclusive: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinkConfig {
    pub style: LinkStyle,
    pub tooltip: Option<String>,
    pub title: Option<String>,
    pub title_style: StateStyle,
    pub menu: Vec<Choice>,
    pub spoiler: bool,
    pub disabled: bool,
    pub selected: bool,
    pub selection: Option<Selection>,
    pub visibility: Option<Visibility>,
}

impl LinkConfig {
    /// Drops the menu's web addresses that `allowed` refuses. A line above a
    /// dropped entry moves to the next one.
    pub fn retain_web(&mut self, allowed: impl Fn(&str) -> bool) {
        let mut divided = false;
        let mut first = true;
        self.menu.retain_mut(|choice| {
            divided |= choice.divided;
            if choice.web && !allowed(&choice.command) {
                return false;
            }
            let line = std::mem::take(&mut divided);
            choice.divided = line && !first;
            first = false;
            true
        });
    }
}

/// What clicking the link text itself offers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Target {
    /// `local:` links, and schemes this client does not act on.
    #[default]
    None,
    /// An address with the `config` and `preset` parameters removed. Not yet
    /// checked: the hint store decides whether it may be shown.
    Web(String),
    /// `send:` and `prompt:`. Both only fill the command line.
    Command(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OscLink {
    pub target: Target,
    pub config: LinkConfig,
}

// Returned once per OSC 8 sequence and consumed at once, so boxing buys nothing.
#[allow(clippy::large_enum_variant)]
pub enum Parsed {
    /// `preset:NAME?config=…` stored a preset; nothing is linked.
    Preset,
    Link(OscLink),
}

/// Named configs a game registers once and refers to from later links.
#[derive(Debug, Default)]
pub struct Presets(VecDeque<(String, Value)>);

impl Presets {
    fn get(&self, name: &str) -> Option<&Value> {
        self.0.iter().find(|p| p.0 == name).map(|p| &p.1)
    }

    fn set(&mut self, name: &str, config: Value) {
        if name.is_empty() || name.len() > MAX_NAME || name.chars().any(char::is_control) {
            return;
        }
        self.0.retain(|p| p.0 != name);
        if self.0.len() >= MAX_PRESETS {
            self.0.pop_front();
        }
        self.0.push_back((name.to_owned(), config));
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Reads the address part of `OSC 8 ; params ; address`.
pub fn parse(raw: &str, presets: &mut Presets) -> Option<Parsed> {
    let (address, query) = raw.split_once('?').unwrap_or((raw, ""));
    let mut config = None;
    let mut preset = None;
    let mut kept = Vec::new();
    for part in split_query(query) {
        let (key, value) = split_parameter(part);
        match key {
            "config" => config = json_object(&percent_decode(value)),
            "preset" => preset = Some(percent_decode(value)),
            _ => kept.push(part),
        }
    }
    let (scheme, rest) = address.split_once(':')?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme == "preset" {
        presets.set(&percent_decode(rest), expand(config?, 0));
        return Some(Parsed::Preset);
    }
    let mut merged = preset.and_then(|name| presets.get(&name).cloned());
    if let Some(over) = config {
        let over = expand(over, 0);
        match &mut merged {
            Some(base) => merge(base, over, 0),
            None => merged = Some(over),
        }
    }
    let config = merged
        .as_ref()
        .and_then(Value::as_object)
        .map(link_config)
        .unwrap_or_default();
    let target = match scheme.as_str() {
        "send" | "prompt" => command(&percent_decode(rest)).map_or(Target::None, Target::Command),
        "http" | "https" | "file" => {
            let mut url = address.to_owned();
            if !kept.is_empty() {
                url.push('?');
                url.push_str(&kept.join("&"));
            }
            Target::Web(url)
        }
        _ => Target::None,
    };
    Some(Parsed::Link(OscLink { target, config }))
}

/// `splitOscQueryParameters`: split at `&`, but keep a raw `{…}` value whole.
fn split_query(query: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut start, mut depth, mut string, mut escaped) = (0, 0usize, false, false);
    for (at, b) in query.bytes().enumerate() {
        if string {
            match b {
                _ if escaped => escaped = false,
                b'\\' => escaped = true,
                b'"' => string = false,
                _ => {}
            }
            continue;
        }
        match b {
            b'"' if depth > 0 => string = true,
            b'{' | b'[' => depth += 1,
            b'}' | b']' => depth = depth.saturating_sub(1),
            b'&' if depth == 0 => {
                parts.push(&query[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    parts.push(&query[start..]);
    parts.retain(|p| !p.is_empty());
    parts
}

fn split_parameter(part: &str) -> (&str, &str) {
    let plain = part.find('=').map(|at| (at, 1));
    let coded = part.find("%3D").or_else(|| part.find("%3d")).map(|at| (at, 3));
    let cut = match (plain, coded) {
        (Some(a), Some(b)) => Some(if a.0 < b.0 { a } else { b }),
        (a, b) => a.or(b),
    };
    cut.map_or((part, ""), |(at, width)| (&part[..at], &part[at + width..]))
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = |b: u8| char::from(b).to_digit(16);
        match (bytes[at], bytes.get(at + 1), bytes.get(at + 2)) {
            (b'%', Some(&a), Some(&b)) if hex(a).is_some() && hex(b).is_some() => {
                out.push((hex(a).unwrap() * 16 + hex(b).unwrap()) as u8);
                at += 3;
            }
            (b, ..) => {
                out.push(b);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn json_object(text: &str) -> Option<Value> {
    // The escape sequence is already capped; serde_json caps nesting itself.
    text.starts_with('{')
        .then(|| serde_json::from_str::<Value>(text).ok())
        .flatten()
        .filter(Value::is_object)
}

fn full_name(key: &str) -> &str {
    match key {
        "s" => "style",
        "c" => "color",
        "b" => "bold",
        "i" => "italic",
        "u" => "underline",
        "o" => "overline",
        "st" => "strikethrough",
        "tdc" => "text-decoration-color",
        "h" => "hover",
        "a" => "active",
        "f" => "focus",
        "fv" => "focus-visible",
        "vi" => "visited",
        "l" => "link",
        "al" => "any-link",
        "sl" => "selected",
        "m" => "menu",
        "t" => "tooltip",
        "v" => "visibility",
        "sel" => "selection",
        "sp" => "spoiler",
        "d" => "disabled",
        "ti" => "title",
        other => other,
    }
}

/// `expandJsonShorthands`: object keys at every level, never inside arrays
/// (a menu's keys are labels).
fn expand(value: Value, depth: usize) -> Value {
    match value {
        Value::Object(map) if depth < MAX_DEPTH => Value::Object(
            map.into_iter()
                .map(|(key, value)| (full_name(&key).to_owned(), expand(value, depth + 1)))
                .collect(),
        ),
        other => other,
    }
}

/// `mergeConfigs`: the overlay wins, objects merge, everything else replaces.
fn merge(base: &mut Value, over: Value, depth: usize) {
    match (base, over) {
        (Value::Object(base), Value::Object(over)) if depth < MAX_DEPTH => {
            for (key, value) in over {
                match base.get_mut(&key) {
                    Some(slot) => merge(slot, value, depth + 1),
                    None => {
                        base.insert(key, value);
                    }
                }
            }
        }
        (slot, over) => *slot = over,
    }
}

/// Game text shown by the UI, bounded: no control characters and none that
/// hide text or change its direction.
fn text(value: &Value, limit: usize) -> Option<String> {
    let clean: String = value
        .as_str()?
        .chars()
        .filter(|&c| !crate::hidden(c))
        .take(limit)
        .collect();
    (!clean.trim().is_empty()).then_some(clean)
}

/// A command for the input field: one bounded line or nothing. The player
/// approves what they read, so it has no invisible or reordered text.
fn command(text: &str) -> Option<String> {
    (!text.is_empty() && text.len() <= MAX_TEXT && crate::mxp_send::printable(text)).then(|| text.to_owned())
}

/// `jsonBoolValue`
fn boolean(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(b) => Some(*b),
        Value::Number(n) => match n.as_f64() {
            Some(0.0) => Some(false),
            Some(1.0) => Some(true),
            _ => None,
        },
        Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
            "true" | "1" => Some(true),
            "false" | "0" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

fn delay(value: Option<&Value>, default: u32) -> u32 {
    value
        .and_then(Value::as_f64)
        .map_or(default, |ms| ms.clamp(0.0, f64::from(MAX_DELAY_MS)) as u32)
}

fn link_config(root: &Map<String, Value>) -> LinkConfig {
    let mut config = LinkConfig {
        style: root
            .get("style")
            .and_then(Value::as_object)
            .map(link_style)
            .unwrap_or_default(),
        tooltip: root.get("tooltip").and_then(|v| text(v, MAX_TEXT)),
        title: root
            .get("title")
            .and_then(|v| text(v.get("text").unwrap_or(v), MAX_NAME)),
        title_style: root
            .get("title")
            .and_then(|v| v.get("style"))
            .and_then(Value::as_object)
            .map(state_style)
            .unwrap_or_default(),
        spoiler: root.get("spoiler").and_then(boolean).unwrap_or(false),
        disabled: root.get("disabled").and_then(boolean).unwrap_or(false),
        visibility: root.get("visibility").and_then(Value::as_object).and_then(visibility),
        ..LinkConfig::default()
    };
    let mut divided = false;
    for item in root.get("menu").and_then(Value::as_array).into_iter().flatten() {
        divided |= item.as_str() == Some("-");
        for (label, action) in item.as_object().into_iter().flatten() {
            if config.menu.len() >= MAX_MENU {
                break;
            }
            let Some(label) = text(&Value::String(label.clone()), MAX_NAME) else {
                continue;
            };
            let action = action.as_str().unwrap_or_default();
            if action == "-" {
                divided = true;
                continue;
            }
            // Mudlet sends an entry without a scheme. The hint store checks
            // web addresses. Other schemes act without review there and are
            // left out here.
            let scheme = action.split_once(':').map(|(scheme, _)| scheme.to_ascii_lowercase());
            let (command, web) = match scheme.as_deref() {
                Some("send" | "prompt") => (
                    command(&percent_decode(action.split_once(':').map_or("", |(_, rest)| rest))),
                    false,
                ),
                Some("http" | "https") => (Some(action.to_owned()), true),
                Some("gmcp" | "local" | "mailto" | "telnet" | "telnets") => (None, false),
                _ => (command(action), false),
            };
            if let Some(command) = command {
                // As in a desktop menu, a line only stands between two entries.
                let divided = std::mem::take(&mut divided) && !config.menu.is_empty();
                config.menu.push(Choice {
                    label,
                    command,
                    web,
                    divided,
                });
            }
        }
    }
    if let Some(selection) = root.get("selection").and_then(Value::as_object) {
        config.selected = selection.get("selected").and_then(boolean).unwrap_or(false);
        config.disabled |= selection.get("disabled").and_then(boolean).unwrap_or(false);
        // A name too long to keep would merge with others once cut, so it
        // leaves the link without a group.
        let name = |key: &str| selection.get(key).and_then(Value::as_str);
        let flag = |key: &str| selection.get(key).and_then(boolean).unwrap_or(true);
        let value = name("value").unwrap_or_default();
        config.selection = name("group")
            .filter(|group| group.len() <= MAX_TEXT && value.len() <= MAX_TEXT)
            .map(|group| Selection {
                group: group.to_owned(),
                value: value.to_owned(),
                toggle: flag("toggle"),
                exclusive: flag("exclusive"),
            });
    }
    config
}

/// `addSelectedParameter`: tells the game the state a link is changing to.
fn with_selected(command: &str, selected: bool) -> String {
    let (base, query) = command.split_once('?').unwrap_or((command, ""));
    let mut out = format!("{base}?");
    for part in query.split('&') {
        if part.is_empty() || part.split('=').next() == Some("selected") {
            continue;
        }
        // As `QUrl::FullyEncoded` writes a query.
        for c in part.chars() {
            if c.is_ascii_graphic() && !"\"#<>\\^`{|}".contains(c) {
                out.push(c);
            } else {
                for byte in c.encode_utf8(&mut [0; 4]).bytes() {
                    out.push_str(&format!("%{byte:02X}"));
                }
            }
        }
        out.push('&');
    }
    out.push_str(if selected { "selected=true" } else { "selected=false" });
    out
}

/// `parseJsonStyleToHyperlinkStyling`
fn link_style(style: &Map<String, Value>) -> LinkStyle {
    let layer = |name: &str| style.get(name).and_then(Value::as_object).map(state_style);
    LinkStyle {
        base: state_style(style),
        link: layer("link"),
        visited: layer("visited"),
        hover: layer("hover"),
        active: layer("active"),
        focus: layer("focus"),
        focus_visible: layer("focus-visible"),
        any_link: layer("any-link"),
        selected: layer("selected"),
        disabled: layer("disabled"),
    }
}

/// `parseJsonStateStyle`
fn state_style(style: &Map<String, Value>) -> StateStyle {
    let colour = |name: &str| style.get(name).and_then(Value::as_str).and_then(parse_color);
    // A line style given as text also turns the decoration on.
    let flag = |name: &str| {
        style
            .get(name)
            .and_then(|v| if v.is_string() { Some(true) } else { v.as_bool() })
    };
    StateStyle {
        fg: colour("color"),
        bg: colour("bg").or_else(|| colour("background-color")),
        bold: style.get("bold").and_then(Value::as_bool),
        italic: style.get("italic").and_then(Value::as_bool),
        overline: flag("overline"),
        strike: flag("strikethrough"),
        underline: style.get("underline").and_then(|v| match v {
            Value::Bool(on) => Some(if *on { Underline::Solid } else { Underline::None }),
            Value::String(kind) => Some(match kind.as_str() {
                "wavy" => Underline::Wavy,
                "dotted" => Underline::Dotted,
                "dashed" => Underline::Dashed,
                _ => Underline::Solid,
            }),
            _ => None,
        }),
        decoration: colour("text-decoration-color"),
    }
}

/// `parseVisibilityFromJson`. An unknown action drops only the visibility.
fn visibility(config: &Map<String, Value>) -> Option<Visibility> {
    let action = match config.get("action")? {
        Value::String(name) => match name.to_ascii_lowercase().as_str() {
            "conceal" => VisibilityAction::Conceal,
            "reveal" => VisibilityAction::Reveal,
            "revealthenconceal" | "reveal-then-conceal" => VisibilityAction::RevealThenConceal,
            _ => return None,
        },
        Value::Array(steps) => {
            let steps: Vec<_> = steps
                .iter()
                .map(|s| s.as_str().unwrap_or_default().to_ascii_lowercase())
                .collect();
            if steps != ["reveal", "conceal"] {
                return None;
            }
            VisibilityAction::RevealThenConceal
        }
        _ => return None,
    };
    let expire = config.get("expire").and_then(Value::as_object);
    let on = |name: &str| expire.and_then(|e| e.get(name)).and_then(boolean).unwrap_or(false);
    Some(Visibility {
        action,
        delay_ms: delay(config.get("delay"), 0),
        whole_line: config.get("wholeline").and_then(boolean).unwrap_or(false),
        expire_input: on("input"),
        expire_prompt: on("prompt"),
        expire_output: on("output"),
        output_delay_ms: delay(expire.and_then(|e| e.get("outputDelay")), DEFAULT_OUTPUT_DELAY_MS),
    })
}

/// `parseColorValue`: `#hex`, a CSS colour name, or `rgb(r, g, b)` with
/// numbers or percentages.
pub fn parse_color(value: &str) -> Option<Color> {
    let value = value.trim().to_ascii_lowercase();
    if value.starts_with('#') {
        return Color::from_hex(&value);
    }
    if let Some(inner) = value.strip_prefix("rgb(").and_then(|v| v.strip_suffix(')')) {
        let mut channels = inner.split(',').map(|part| {
            let part = part.trim();
            match part.strip_suffix('%') {
                Some(percent) => percent
                    .trim()
                    .parse::<f64>()
                    .ok()
                    .filter(|p| (0.0..=100.0).contains(p))
                    .map(|p| (p * 2.55).round() as u8),
                None => part.parse::<u8>().ok(),
            }
        });
        let color = Color::rgb(channels.next()??, channels.next()??, channels.next()??);
        return channels.next().is_none().then_some(color);
    }
    let at = NAMED.binary_search_by(|entry| entry.0.cmp(value.as_str())).ok()?;
    let rgb = NAMED[at].1;
    Some(Color::rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8))
}

/// The background Mudlet gives a spoiler that names none: a shade off the
/// console's own, so the hidden stretch is visible.
pub fn spoiler_background(console: Color) -> Color {
    let luminance =
        (0.2126 * f64::from(console.r) + 0.7152 * f64::from(console.g) + 0.0722 * f64::from(console.b)) / 255.0;
    let scale = |factor: f64| {
        let channel = |v: u8| (f64::from(v) * factor).round().min(255.0) as u8;
        Color::rgb(channel(console.r), channel(console.g), channel(console.b))
    };
    if luminance < 0.1 {
        Color::rgb(40, 40, 40)
    } else if luminance < 0.5 {
        scale(1.4)
    } else {
        scale(1.0 / 1.4)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkEvent {
    /// The user sent a line.
    Input,
    /// The game sent a prompt.
    Prompt,
    /// The game sent text.
    Output,
}

/// A link the game suggested, with what happened to it since. Kept apart
/// from the buffer text: hiding or masking a link changes what is displayed,
/// never the line scripts and logs see.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinkHint {
    /// A checked web address to show for review.
    pub uri: Option<String>,
    /// Commands to review: the link's own first, then its menu.
    pub commands: Vec<Choice>,
    pub config: LinkConfig,
    revealed: bool,
    visited: bool,
    created: i64,
    used: Option<i64>,
    expired: bool,
    skip_prompt: bool,
}

impl LinkHint {
    pub fn web(uri: String) -> Self {
        Self {
            uri: Some(uri),
            ..Self::default()
        }
    }

    /// `uri` is the target's address if it passed the caller's checks.
    pub fn new(link: OscLink, uri: Option<String>, now: i64) -> Self {
        let mut config = link.config;
        let mut commands = Vec::new();
        match (link.target, &uri) {
            (Target::Command(command), _) => commands.push(Choice {
                label: command.clone(),
                command,
                web: false,
                divided: false,
            }),
            // Beside a menu, the link's own address is one more choice.
            (Target::Web(_), Some(uri)) if !config.menu.is_empty() => commands.push(Choice {
                label: uri.clone(),
                command: uri.clone(),
                web: true,
                divided: false,
            }),
            _ => {}
        }
        commands.append(&mut config.menu);
        commands.truncate(MAX_MENU);
        Self {
            uri,
            commands,
            skip_prompt: config.visibility.is_some_and(|v| v.expire_prompt),
            config,
            created: now,
            ..Self::default()
        }
    }

    /// What to offer for review now. A link that is one command and can be
    /// selected tells the game its new state, as in Mudlet.
    pub fn choices(&self) -> Vec<Choice> {
        let mut choices = self.commands.clone();
        if let (Some(selection), [only]) = (&self.config.selection, choices.as_mut_slice()) {
            // A menu's only entry has a label of its own.
            if !only.web && only.label == only.command {
                only.command = with_selected(&only.command, !(selection.toggle && self.config.selected));
                only.label.clone_from(&only.command);
            }
        }
        choices
    }

    pub fn is_plain(&self) -> bool {
        self.commands.is_empty() && self.config == LinkConfig::default()
    }

    /// A spoiler nobody has opened: its text must not be displayed.
    pub fn masked(&self) -> bool {
        self.config.spoiler && !self.revealed
    }

    /// Eviction drops the state that decides visibility. Only a link that is
    /// shown for good keeps its text afterwards.
    pub fn private_once_evicted(&self, now: i64) -> bool {
        self.masked()
            || self
                .config
                .visibility
                .is_some_and(|v| v.action != VisibilityAction::Reveal || self.hidden(now))
    }

    /// `THyperlinkVisibilityManager`, as a function of the time instead of
    /// timers that rewrite the buffer.
    pub fn hidden(&self, now: i64) -> bool {
        let Some(v) = self.config.visibility else { return false };
        let waits = v.delay_ms > 0 || v.expire_input || v.expire_prompt || v.expire_output;
        let shown = !waits || self.expired || (v.delay_ms > 0 && now - self.created >= i64::from(v.delay_ms));
        match v.action {
            VisibilityAction::Conceal => self.expired || self.used.is_some_and(|at| now - at >= i64::from(v.delay_ms)),
            VisibilityAction::Reveal => !shown,
            VisibilityAction::RevealThenConceal => !shown || self.used.is_some(),
        }
    }

    /// When `hidden` next changes with nothing else happening.
    pub fn next_change(&self, now: i64) -> Option<i64> {
        let v = self.config.visibility.filter(|v| v.delay_ms > 0)?;
        let start = match v.action {
            VisibilityAction::Conceal => self.used?,
            _ if self.expired => return None,
            _ => self.created,
        };
        Some(start + i64::from(v.delay_ms)).filter(|at| *at > now)
    }

    pub fn whole_line(&self) -> bool {
        self.config.visibility.is_some_and(|v| v.whole_line)
    }

    /// The user clicked the link: a spoiler opens; any other link counts as
    /// used, which is what a one-shot link hides itself on. True if it was
    /// used.
    pub fn click(&mut self, now: i64) -> bool {
        if self.hidden(now) || self.config.disabled {
            return false;
        }
        if self.masked() {
            self.revealed = true;
            return false;
        }
        self.visited = true;
        self.used.get_or_insert(now);
        true
    }

    /// Follows a change of `selection` to `selected`, made by this link or by
    /// another one in its group.
    pub fn follow(&mut self, selection: &Selection, selected: bool) {
        let Some(own) = self
            .config
            .selection
            .as_ref()
            .filter(|own| own.group == selection.group)
        else {
            return;
        };
        if own.value == selection.value {
            self.config.selected = selected;
        } else if selected && selection.exclusive {
            self.config.selected = false;
        }
    }

    /// `processExpireTriggeredLinks`. `last_output` is when game text last
    /// arrived before this event.
    pub fn event(&mut self, event: LinkEvent, now: i64, last_output: i64) {
        let Some(v) = self.config.visibility else { return };
        if event == LinkEvent::Prompt && self.skip_prompt {
            // The prompt that follows the link's own text.
            self.skip_prompt = false;
            return;
        }
        self.expired |= match event {
            LinkEvent::Input => v.expire_input,
            LinkEvent::Prompt => v.expire_prompt,
            LinkEvent::Output => v.expire_output && now - last_output.max(self.created) >= i64::from(v.output_delay_ms),
        };
    }

    /// The state with no pointer or keyboard on the link.
    pub fn resting(&self) -> LinkState {
        if self.config.disabled {
            LinkState::Disabled
        } else if self.config.selected {
            LinkState::Selected
        } else if self.visited {
            LinkState::Visited
        } else {
            LinkState::Default
        }
    }

    /// The look in a state. A closed spoiler keeps one background throughout.
    pub fn style(&self, state: LinkState, console: Color) -> StateStyle {
        let mut style = self.config.style.effective(state);
        if self.masked() {
            style.bg = Some(self.config.style.base.bg.unwrap_or_else(|| spoiler_background(console)));
        }
        style
    }

    pub fn tooltip(&self) -> Option<&str> {
        match &self.config.tooltip {
            Some(text) => Some(text),
            None if self.masked() => Some("Click to reveal"),
            None => None,
        }
    }
}

/// CSS/SVG colour names, as `QColor` knows them. Sorted for the search.
const NAMED: &[(&str, u32)] = &[
    ("aliceblue", 0xf0f8ff),
    ("antiquewhite", 0xfaebd7),
    ("aqua", 0x00ffff),
    ("aquamarine", 0x7fffd4),
    ("azure", 0xf0ffff),
    ("beige", 0xf5f5dc),
    ("bisque", 0xffe4c4),
    ("black", 0x000000),
    ("blanchedalmond", 0xffebcd),
    ("blue", 0x0000ff),
    ("blueviolet", 0x8a2be2),
    ("brown", 0xa52a2a),
    ("burlywood", 0xdeb887),
    ("cadetblue", 0x5f9ea0),
    ("chartreuse", 0x7fff00),
    ("chocolate", 0xd2691e),
    ("coral", 0xff7f50),
    ("cornflowerblue", 0x6495ed),
    ("cornsilk", 0xfff8dc),
    ("crimson", 0xdc143c),
    ("cyan", 0x00ffff),
    ("darkblue", 0x00008b),
    ("darkcyan", 0x008b8b),
    ("darkgoldenrod", 0xb8860b),
    ("darkgray", 0xa9a9a9),
    ("darkgreen", 0x006400),
    ("darkgrey", 0xa9a9a9),
    ("darkkhaki", 0xbdb76b),
    ("darkmagenta", 0x8b008b),
    ("darkolivegreen", 0x556b2f),
    ("darkorange", 0xff8c00),
    ("darkorchid", 0x9932cc),
    ("darkred", 0x8b0000),
    ("darksalmon", 0xe9967a),
    ("darkseagreen", 0x8fbc8f),
    ("darkslateblue", 0x483d8b),
    ("darkslategray", 0x2f4f4f),
    ("darkslategrey", 0x2f4f4f),
    ("darkturquoise", 0x00ced1),
    ("darkviolet", 0x9400d3),
    ("deeppink", 0xff1493),
    ("deepskyblue", 0x00bfff),
    ("dimgray", 0x696969),
    ("dimgrey", 0x696969),
    ("dodgerblue", 0x1e90ff),
    ("firebrick", 0xb22222),
    ("floralwhite", 0xfffaf0),
    ("forestgreen", 0x228b22),
    ("fuchsia", 0xff00ff),
    ("gainsboro", 0xdcdcdc),
    ("ghostwhite", 0xf8f8ff),
    ("gold", 0xffd700),
    ("goldenrod", 0xdaa520),
    ("gray", 0x808080),
    ("green", 0x008000),
    ("greenyellow", 0xadff2f),
    ("grey", 0x808080),
    ("honeydew", 0xf0fff0),
    ("hotpink", 0xff69b4),
    ("indianred", 0xcd5c5c),
    ("indigo", 0x4b0082),
    ("ivory", 0xfffff0),
    ("khaki", 0xf0e68c),
    ("lavender", 0xe6e6fa),
    ("lavenderblush", 0xfff0f5),
    ("lawngreen", 0x7cfc00),
    ("lemonchiffon", 0xfffacd),
    ("lightblue", 0xadd8e6),
    ("lightcoral", 0xf08080),
    ("lightcyan", 0xe0ffff),
    ("lightgoldenrodyellow", 0xfafad2),
    ("lightgray", 0xd3d3d3),
    ("lightgreen", 0x90ee90),
    ("lightgrey", 0xd3d3d3),
    ("lightpink", 0xffb6c1),
    ("lightsalmon", 0xffa07a),
    ("lightseagreen", 0x20b2aa),
    ("lightskyblue", 0x87cefa),
    ("lightslategray", 0x778899),
    ("lightslategrey", 0x778899),
    ("lightsteelblue", 0xb0c4de),
    ("lightyellow", 0xffffe0),
    ("lime", 0x00ff00),
    ("limegreen", 0x32cd32),
    ("linen", 0xfaf0e6),
    ("magenta", 0xff00ff),
    ("maroon", 0x800000),
    ("mediumaquamarine", 0x66cdaa),
    ("mediumblue", 0x0000cd),
    ("mediumorchid", 0xba55d3),
    ("mediumpurple", 0x9370db),
    ("mediumseagreen", 0x3cb371),
    ("mediumslateblue", 0x7b68ee),
    ("mediumspringgreen", 0x00fa9a),
    ("mediumturquoise", 0x48d1cc),
    ("mediumvioletred", 0xc71585),
    ("midnightblue", 0x191970),
    ("mintcream", 0xf5fffa),
    ("mistyrose", 0xffe4e1),
    ("moccasin", 0xffe4b5),
    ("navajowhite", 0xffdead),
    ("navy", 0x000080),
    ("oldlace", 0xfdf5e6),
    ("olive", 0x808000),
    ("olivedrab", 0x6b8e23),
    ("orange", 0xffa500),
    ("orangered", 0xff4500),
    ("orchid", 0xda70d6),
    ("palegoldenrod", 0xeee8aa),
    ("palegreen", 0x98fb98),
    ("paleturquoise", 0xafeeee),
    ("palevioletred", 0xdb7093),
    ("papayawhip", 0xffefd5),
    ("peachpuff", 0xffdab9),
    ("peru", 0xcd853f),
    ("pink", 0xffc0cb),
    ("plum", 0xdda0dd),
    ("powderblue", 0xb0e0e6),
    ("purple", 0x800080),
    ("red", 0xff0000),
    ("rosybrown", 0xbc8f8f),
    ("royalblue", 0x4169e1),
    ("saddlebrown", 0x8b4513),
    ("salmon", 0xfa8072),
    ("sandybrown", 0xf4a460),
    ("seagreen", 0x2e8b57),
    ("seashell", 0xfff5ee),
    ("sienna", 0xa0522d),
    ("silver", 0xc0c0c0),
    ("skyblue", 0x87ceeb),
    ("slateblue", 0x6a5acd),
    ("slategray", 0x708090),
    ("slategrey", 0x708090),
    ("snow", 0xfffafa),
    ("springgreen", 0x00ff7f),
    ("steelblue", 0x4682b4),
    ("tan", 0xd2b48c),
    ("teal", 0x008080),
    ("thistle", 0xd8bfd8),
    ("tomato", 0xff6347),
    ("turquoise", 0x40e0d0),
    ("violet", 0xee82ee),
    ("wheat", 0xf5deb3),
    ("white", 0xffffff),
    ("whitesmoke", 0xf5f5f5),
    ("yellow", 0xffff00),
    ("yellowgreen", 0x9acd32),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn link(raw: &str, presets: &mut Presets) -> OscLink {
        match parse(raw, presets) {
            Some(Parsed::Link(link)) => link,
            _ => panic!("no link from {raw}"),
        }
    }

    #[test]
    fn colour_names_are_sorted_and_colours_parse() {
        assert!(NAMED.windows(2).all(|pair| pair[0].0 < pair[1].0));
        assert_eq!(parse_color(" Red "), Some(Color::rgb(255, 0, 0)));
        assert_eq!(parse_color("#0f0"), Some(Color::rgb(0, 255, 0)));
        assert_eq!(parse_color("rgb(1, 2,3)"), Some(Color::rgb(1, 2, 3)));
        assert_eq!(parse_color("rgb(100%,0%,50%)"), Some(Color::rgb(255, 0, 127)));
        for bad in [
            "rgb(1,2)",
            "rgb(1,2,3,4)",
            "rgb(256,0,0)",
            "rgb(101%,0%,0%)",
            "nocolour",
            "",
        ] {
            assert_eq!(parse_color(bad), None, "{bad}");
        }
    }

    #[test]
    fn config_styles_states_and_keeps_other_query_parameters() {
        let mut presets = Presets::default();
        let l = link(
            r##"https://game.example/map?x=1&config={"style":{"color":"red","underline":"wavy","hover":{"bg":"#000080","bold":true}},"tooltip":"Open & see"}&y=2"##,
            &mut presets,
        );
        assert_eq!(l.target, Target::Web("https://game.example/map?x=1&y=2".into()));
        assert_eq!(l.config.tooltip.as_deref(), Some("Open & see"));
        let rest = l.config.style.effective(LinkState::Default);
        assert_eq!(
            (rest.fg, rest.underline, rest.bg),
            (Some(Color::rgb(255, 0, 0)), Some(Underline::Wavy), None)
        );
        let hover = l.config.style.effective(LinkState::Hover);
        assert_eq!(
            (hover.fg, hover.bg, hover.bold),
            (Some(Color::rgb(255, 0, 0)), Some(Color::rgb(0, 0, 128)), Some(true))
        );
    }

    #[test]
    fn shorthands_and_percent_encoding() {
        let mut presets = Presets::default();
        let l = link(
            "send:look%20north?config=%7B%22s%22%3A%7B%22c%22%3A%22blue%22%2C%22h%22%3A%7B%22u%22%3Atrue%7D%7D%2C%22sp%22%3A1%2C%22t%22%3A%22hi%22%7D",
            &mut presets,
        );
        assert_eq!(l.target, Target::Command("look north".into()));
        assert!(l.config.spoiler);
        assert_eq!(l.config.tooltip.as_deref(), Some("hi"));
        assert_eq!(l.config.style.base.fg, Some(Color::rgb(0, 0, 255)));
        assert_eq!(l.config.style.hover.unwrap().underline, Some(Underline::Solid));
    }

    #[test]
    fn presets_merge_under_the_link_config() {
        let mut presets = Presets::default();
        assert!(matches!(
            parse(
                r#"preset:exit?config={"s":{"c":"green","b":true},"t":"Go","d":true}"#,
                &mut presets
            ),
            Some(Parsed::Preset)
        ));
        let l = link(
            r#"send:north?preset=exit&config={"s":{"c":"red"},"d":false}"#,
            &mut presets,
        );
        assert_eq!(l.config.style.base.fg, Some(Color::rgb(255, 0, 0)));
        assert_eq!(l.config.style.base.bold, Some(true));
        assert_eq!(l.config.tooltip.as_deref(), Some("Go"));
        assert!(!l.config.disabled);
        // An unknown preset is no error; the link stands without it.
        assert_eq!(link("send:n?preset=nope", &mut presets).config, LinkConfig::default());
    }

    #[test]
    fn presets_are_bounded() {
        let mut presets = Presets::default();
        for n in 0..MAX_PRESETS + 10 {
            parse(&format!(r#"preset:p{n}?config={{"t":"x"}}"#), &mut presets);
        }
        assert_eq!(presets.len(), MAX_PRESETS);
        assert!(presets.get("p0").is_none() && presets.get("p73").is_some());
        parse(
            &format!(r#"preset:{}?config={{"t":"x"}}"#, "n".repeat(MAX_NAME + 1)),
            &mut presets,
        );
        assert_eq!(presets.len(), MAX_PRESETS);
    }

    #[test]
    fn menu_keeps_only_reviewable_commands() {
        let mut presets = Presets::default();
        let l = link(
            r#"local:?config={"menu":[{"Look":"send:look"},"-",{"Say":"prompt:say%20"},{"Raw":"smile"},{"Web":"https://x.example/"},{"G":"gmcp:Core.Ping"},{"T":"telnet://x.example"},{"Bad":"send:a\nb"},{"s":"send:score"}]}"#,
            &mut presets,
        );
        assert_eq!(l.target, Target::None);
        let menu: Vec<_> = l
            .config
            .menu
            .iter()
            .map(|c| (c.label.as_str(), c.command.as_str(), c.web))
            .collect();
        assert_eq!(
            menu,
            [
                ("Look", "look", false),
                ("Say", "say ", false),
                ("Raw", "smile", false),
                ("Web", "https://x.example/", true),
                ("s", "score", false)
            ]
        );
    }

    #[test]
    fn menu_lines_stand_only_between_entries() {
        let menu = |json: &str| {
            let mut config = link(
                &format!(r#"send:own?config={{"menu":{json}}}"#),
                &mut Presets::default(),
            )
            .config;
            config.retain_web(|uri| !uri.contains("bad"));
            let entries = config.menu.iter();
            entries
                .map(|c| format!("{}{}", if c.divided { "-" } else { "" }, c.command))
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert_eq!(menu(r#"[{"A":"a"},"-",{"B":"b"},{"C":"c"}]"#), "a -b c");
        assert_eq!(menu(r#"[{"A":"a"},{"Line":"-"},{"B":"b"}]"#), "a -b");
        assert_eq!(menu(r#"["-",{"A":"a"},"-","-",{"B":"b"},"-"]"#), "a -b");
        // The entry under the line is left out.
        assert_eq!(menu(r#"[{"A":"a"},"-",{"G":"gmcp:x"},{"B":"b"}]"#), "a -b");
        assert_eq!(menu(r#"[{"A":"a"},"-",{"W":"https://bad/"},{"B":"b"}]"#), "a -b");
        assert_eq!(menu(r#"[{"W":"https://bad/"},"-",{"B":"b"},{"C":"c"}]"#), "b c");
        assert_eq!(menu(r#"["-"]"#), "");
    }

    #[test]
    fn title_is_text_with_an_optional_style() {
        let title = |json: &str| {
            let config = hint(json).config;
            (config.title, config.title_style)
        };
        assert_eq!(
            title(r#"{"title":"Gate"}"#),
            (Some("Gate".into()), StateStyle::default())
        );
        let (text, style) = title(r#"{"title":{"text":"Gate","style":{"color":"red","bold":true}}}"#);
        assert_eq!(text.as_deref(), Some("Gate"));
        assert_eq!((style.fg, style.bold), (Some(Color::rgb(255, 0, 0)), Some(true)));
    }

    #[test]
    fn a_selectable_command_names_its_next_state() {
        let command = |json: &str| hint(json).choices().last().unwrap().command.clone();
        assert_eq!(command(r#"{"selection":{"selected":true}}"#), "look", "no group");
        assert_eq!(command(r#"{"selection":{"group":"g"}}"#), "look?selected=true");
        assert_eq!(
            command(r#"{"selection":{"group":"g","selected":true}}"#),
            "look?selected=false"
        );
        assert_eq!(
            command(r#"{"selection":{"group":"g","selected":true,"toggle":false}}"#),
            "look?selected=true"
        );
        // A menu entry is sent as the game wrote it.
        assert_eq!(command(r#"{"selection":{"group":"g"},"menu":[{"N":"send:n"}]}"#), "n");
        let long = "x".repeat(MAX_TEXT + 1);
        assert_eq!(command(&format!(r#"{{"selection":{{"group":"{long}"}}}}"#)), "look");
        assert_eq!(
            with_selected("ask #1?a=b c&selected=true&é", false),
            "ask #1?a=b%20c&%C3%A9&selected=false"
        );
    }

    #[test]
    fn game_text_is_bounded_and_single_line() {
        let mut presets = Presets::default();
        let long = "x".repeat(MAX_TEXT + 50);
        let l = link(
            &format!(r#"send:{long}?config={{"t":"a\u0007\nb{long}"}}"#),
            &mut presets,
        );
        assert_eq!(l.target, Target::None);
        let tip = l.config.tooltip.unwrap();
        assert!(tip.starts_with("abx") && tip.chars().count() == MAX_TEXT);
        assert_eq!(link("send:a%0Ab", &mut presets).target, Target::None);
        // Shown as another command than the one it sends.
        for hidden in ["%E2%80%AE", "%E2%80%8B", "%E2%81%A6", "%D8%9C", "%EF%BB%BF"] {
            for scheme in ["send", "prompt"] {
                let address = format!("{scheme}:give {hidden}yatip ot dlog 001");
                assert_eq!(link(&address, &mut presets).target, Target::None, "{address}");
            }
        }
        let menu = link(
            "send:look?config={\"tooltip\":\"a\u{202e}b\",\"menu\":[{\"N\u{202e}orth\":\"send:n\"},{\"South\":\"send:s\u{202e}x\"},{\"East\":\"e\u{200b}\"}]}",
            &mut presets,
        );
        assert_eq!(menu.config.tooltip.as_deref(), Some("ab"));
        assert_eq!(menu.config.menu.len(), 1);
        assert_eq!(
            (&*menu.config.menu[0].label, &*menu.config.menu[0].command),
            ("North", "n")
        );
    }

    #[test]
    fn visibility_reads_actions_delays_and_expiry() {
        let mut presets = Presets::default();
        let mut v = |json: &str| link(&format!("local:?config={json}"), &mut presets).config.visibility;
        let shown =
            v(r#"{"v":{"action":"conceal","delay":1e12,"wholeline":"true","expire":{"input":1,"outputDelay":-5}}}"#)
                .unwrap();
        assert_eq!(shown.action, VisibilityAction::Conceal);
        assert_eq!((shown.delay_ms, shown.output_delay_ms), (MAX_DELAY_MS, 0));
        assert!(shown.whole_line && shown.expire_input && !shown.expire_prompt && !shown.expire_output);
        let both = v(r#"{"visibility":{"action":["reveal","conceal"]}}"#).unwrap();
        assert_eq!(
            (both.action, both.output_delay_ms),
            (VisibilityAction::RevealThenConceal, 500)
        );
        assert_eq!(
            v(r#"{"visibility":{"action":"Reveal-Then-Conceal"}}"#).unwrap().action,
            VisibilityAction::RevealThenConceal
        );
        assert_eq!(v(r#"{"visibility":{"action":"vanish"},"tooltip":"kept"}"#), None);
    }

    #[test]
    fn states_layer_as_in_mudlet() {
        let mut presets = Presets::default();
        let style = link(
            r#"local:?config={"style":{"color":"white","any-link":{"italic":true},"link":{"color":"blue"},"focus":{"bg":"gray"},"selected":{"strikethrough":"line"},"disabled":{"color":"gray","italic":false}}}"#,
            &mut presets,
        )
        .config
        .style;
        assert_eq!(style.effective(LinkState::Default).fg, Some(Color::rgb(0, 0, 255)));
        let visited = style.effective(LinkState::Visited);
        assert_eq!(
            (visited.fg, visited.italic),
            (Some(Color::rgb(255, 255, 255)), Some(true))
        );
        assert_eq!(
            style.effective(LinkState::FocusVisible).bg,
            Some(Color::rgb(128, 128, 128))
        );
        assert_eq!(style.effective(LinkState::Selected).strike, Some(true));
        assert_eq!(style.effective(LinkState::Disabled).italic, Some(false));
        // No focus look at all: a visible default.
        let plain = LinkStyle::default().effective(LinkState::FocusVisible);
        assert_eq!(
            (plain.underline, plain.decoration),
            (Some(Underline::Solid), Some(Color::rgb(0, 120, 215)))
        );
    }

    #[test]
    fn malformed_configs_leave_a_plain_link() {
        let mut presets = Presets::default();
        for raw in [
            "send:look?config=[1]",
            "send:look?config={",
            r#"send:look?config={"style":7,"menu":{"a":1},"tooltip":[],"visibility":"x","spoiler":"maybe"}"#,
            "send:look?config",
        ] {
            let l = link(raw, &mut presets);
            assert_eq!(l.target, Target::Command("look".into()), "{raw}");
            assert_eq!(l.config, LinkConfig::default(), "{raw}");
        }
        let deep = format!("send:look?config={}{}", r#"{"s":"#.repeat(400), "}".repeat(400));
        assert_eq!(link(&deep, &mut presets).target, Target::Command("look".into()));
        assert!(parse("no scheme", &mut presets).is_none());
    }

    #[test]
    fn spoiler_background_follows_console_brightness() {
        assert_eq!(spoiler_background(Color::BLACK), Color::rgb(40, 40, 40));
        assert_eq!(spoiler_background(Color::rgb(100, 100, 100)), Color::rgb(140, 140, 140));
        assert_eq!(spoiler_background(Color::rgb(210, 210, 210)), Color::rgb(150, 150, 150));
    }

    fn hint(json: &str) -> LinkHint {
        let mut presets = Presets::default();
        LinkHint::new(link(&format!("send:look?config={json}"), &mut presets), None, 1000)
    }

    #[test]
    fn spoiler_opens_on_the_first_click_only() {
        let mut h = hint(r#"{"spoiler":true}"#);
        assert!(h.masked());
        assert_eq!(h.tooltip(), Some("Click to reveal"));
        let closed = h.style(LinkState::Hover, Color::BLACK).bg;
        assert_eq!(closed, Some(Color::rgb(40, 40, 40)));
        h.click(1001);
        assert!(!h.masked() && h.resting() == LinkState::Default && h.tooltip().is_none());
        assert_eq!(h.style(LinkState::Hover, Color::BLACK).bg, None);
        h.click(1002);
        assert_eq!(h.resting(), LinkState::Visited);
        assert_eq!(
            hint(r#"{"spoiler":true,"style":{"bg":"red"}}"#)
                .style(LinkState::Default, Color::BLACK)
                .bg,
            Some(Color::rgb(255, 0, 0))
        );
        let mut off = hint(r#"{"spoiler":true,"disabled":true}"#);
        off.click(1001);
        assert!(off.masked() && off.resting() == LinkState::Disabled);
    }

    #[test]
    fn conceal_hides_after_use_or_expiry() {
        let mut once = hint(r#"{"v":{"action":"conceal"}}"#);
        assert!(!once.hidden(1000));
        once.click(1500);
        assert!(once.hidden(1500));

        let mut later = hint(r#"{"v":{"action":"conceal","delay":200}}"#);
        assert!(!later.hidden(99_999));
        later.click(2000);
        later.click(2100);
        assert!(!later.hidden(2199) && later.hidden(2200));

        let mut input = hint(r#"{"v":{"action":"conceal","expire":{"input":true}}}"#);
        input.event(LinkEvent::Prompt, 1100, 1000);
        input.event(LinkEvent::Output, 9000, 1000);
        assert!(!input.hidden(9000));
        input.event(LinkEvent::Input, 9001, 9000);
        assert!(input.hidden(9001));
    }

    #[test]
    fn reveal_waits_for_its_delay_or_expiry() {
        assert!(!hint(r#"{"v":{"action":"reveal"}}"#).hidden(1000));
        let timed = hint(r#"{"v":{"action":"reveal","delay":300}}"#);
        assert!(timed.hidden(1299) && !timed.hidden(1300));

        // The first prompt belongs to the link's own output.
        let mut prompt = hint(r#"{"v":{"action":"reveal","expire":{"prompt":true}}}"#);
        prompt.click(1001);
        prompt.event(LinkEvent::Prompt, 1100, 1000);
        assert!(prompt.hidden(99_999));
        prompt.event(LinkEvent::Prompt, 1200, 1000);
        assert!(!prompt.hidden(1200) && prompt.resting() == LinkState::Default);

        // Output counts once the game was quiet for the delay.
        let mut output = hint(r#"{"v":{"action":"reveal","expire":{"output":true}}}"#);
        output.event(LinkEvent::Output, 1400, 900);
        assert!(output.hidden(1400));
        output.event(LinkEvent::Output, 2000, 1600);
        assert!(output.hidden(2000));
        output.event(LinkEvent::Output, 2100, 1600);
        assert!(!output.hidden(2100));
    }

    #[test]
    fn reveal_then_conceal_hides_for_good_once_used() {
        let mut both = hint(r#"{"v":{"action":["reveal","conceal"],"delay":100,"wholeline":true}}"#);
        assert!(both.whole_line() && both.hidden(1099));
        both.click(1050);
        assert!(!both.hidden(1100));
        both.click(1100);
        assert!(both.hidden(1100) && both.hidden(99_999));
        let mut plain = hint(r#"{"v":{"action":"revealthenconceal"}}"#);
        assert!(!plain.hidden(1000));
        plain.click(1000);
        assert!(plain.hidden(1000));
    }

    #[test]
    fn commands_are_the_target_then_the_menu() {
        let h = hint(r#"{"menu":[{"North":"send:n"}]}"#);
        let commands: Vec<_> = h
            .commands
            .iter()
            .map(|c| (c.label.as_str(), c.command.as_str()))
            .collect();
        assert_eq!(commands, [("look", "look"), ("North", "n")]);
        assert!(h.config.menu.is_empty() && !h.is_plain());
        assert!(LinkHint::web("https://x.example/".into()).is_plain());
    }
}
