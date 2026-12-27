//! Compile formatting definitions to one style. Never save a markup string
//! to be re-parsed when a server uses a custom tag.
use super::{built_in_style, color, reserved, valid_name, Color, Style};
use std::collections::HashMap;

const MAX_ELEMENTS: usize = 128;
const MAX_STYLES: usize = 8;
const MAX_ATTRIBUTES: usize = 16;
type Attributes = Vec<(String, Option<Color>)>;

#[derive(Clone, Copy)]
enum Paint {
    Fixed(Color),
    Attribute(usize),
}

struct Definition {
    open: bool,
    attributes: Attributes,
    style: Style<Paint>,
}

impl Definition {
    // A later ATTLIST can change both positional order and defaults. Resolve
    // by name before installing anything, keeping the active style on error.
    fn bind(&self, attributes: Attributes) -> Option<Self> {
        let mut style = self.style;
        for paint in [&mut style.fg, &mut style.bg] {
            if let Some(Paint::Attribute(i)) = paint {
                *i = attributes.iter().position(|(name, _)| *name == self.attributes[*i].0)?;
            }
        }
        Some(Self {
            open: self.open,
            attributes,
            style,
        })
    }

    fn render(&self, args: &str) -> Style {
        // Only colour values cross from the invocation to the compiled style.
        // In particular, quoted markup cannot become a second MXP tag.
        let mut values = [None; MAX_ATTRIBUTES];
        if !self.attributes.is_empty() {
            for (position, (name, value)) in arguments(args).enumerate() {
                let index = match name {
                    Some(key) => self.attributes.iter().position(|(n, _)| n == key),
                    None => Some(position),
                };
                if let Some(slot) = index.and_then(|i| values.get_mut(i)) {
                    *slot = color(value);
                }
            }
        }
        let resolve = |paint| match paint {
            Paint::Fixed(c) => Some(c),
            Paint::Attribute(i) => values[i].or(self.attributes[i].1),
        };
        Style {
            flags: self.style.flags,
            fg: self.style.fg.and_then(resolve),
            bg: self.style.bg.and_then(resolve),
        }
    }
}

// Each value is a single colour or a quoted list of attribute declarations.
// Keep quoted invalid values together so they cannot introduce extra keys.
pub(super) fn arguments(mut text: &str) -> impl Iterator<Item = (Option<&str>, &str)> {
    std::iter::from_fn(move || {
        text = text.trim_start();
        if text.is_empty() {
            return None;
        }
        let key_end = text.find(|c: char| c == '=' || c.is_whitespace()).unwrap_or(text.len());
        let key = &text[..key_end];
        let name = if text.starts_with(['\'', '"']) {
            None
        } else if let Some(rest) = text[key_end..].trim_start().strip_prefix('=') {
            text = rest.trim_start();
            Some(key)
        } else {
            None
        };
        let (value, tail) = if let Some(quote @ ('\'' | '"')) = text.chars().next() {
            text[1..].split_once(quote).unwrap_or(("", ""))
        } else {
            text.split_once(char::is_whitespace).unwrap_or((text, ""))
        };
        text = tail;
        Some((name, value))
    })
}

fn declarations(list: &str) -> Option<Attributes> {
    let mut attributes = Attributes::new();
    for (name, default) in arguments(list) {
        let (name, fallback) = match name {
            Some(key) => (key, Some(color(default)?)),
            None => (default, None),
        };
        if attributes.len() >= MAX_ATTRIBUTES || !valid_name(name) || attributes.iter().any(|(n, _)| n == name) {
            return None;
        }
        attributes.push((name.to_owned(), fallback));
    }
    (!attributes.is_empty()).then_some(attributes)
}

#[derive(Default)]
struct Entry {
    active: Option<Template>,
    // Secure ELEMENT and ATTLIST tags can arrive in different packets.
    // Keep at most one compiled candidate per name, never the raw markup.
    pending: Option<Template>,
}

enum Template {
    Style(Definition),
    Send(Suggestion),
    Event(Vec<(String, Option<String>)>),
    // Precompiled formatting plus at most one nested reference.
    Chain(Style, Option<String>),
}

#[derive(Default)]
pub(super) struct Elements {
    styles: HashMap<String, Entry>,
}

impl Elements {
    pub(super) fn clear(&mut self) {
        self.styles.clear();
    }

    pub(super) fn style(&self, name: &str, secure: bool, args: &str) -> Option<Style> {
        let mut next = name;
        let mut layer = Style::default();
        for depth in 0..MAX_STYLES {
            match self.styles.get(next).and_then(|entry| entry.active.as_ref()) {
                Some(Template::Style(definition)) if secure || definition.open => {
                    layer.overlay(definition.render(if depth == 0 { args } else { "" }));
                    return Some(layer);
                }
                Some(Template::Chain(style, target)) if secure => {
                    layer.overlay(*style);
                    let Some(target) = target else { break };
                    next = target;
                }
                _ if depth > 0 => break,
                _ => return None,
            }
        }
        Some(layer)
    }

    pub(super) fn suggestion(&self, name: &str) -> Option<&Suggestion> {
        let Template::Send(suggestion) = self.styles.get(name)?.active.as_ref()? else {
            return None;
        };
        Some(suggestion)
    }

    pub(super) fn attach(&mut self, args: &str) {
        let Some((name, list)) = args.trim().split_once(char::is_whitespace) else {
            return;
        };
        let Some(entry) = self.styles.get_mut(&name.to_ascii_lowercase()) else {
            return;
        };
        let list = list.trim();
        let list = match list.chars().next() {
            Some(q @ ('\'' | '"')) => match list[1..].strip_suffix(q) {
                Some(inner) => inner,
                None => return,
            },
            _ => list,
        };
        let Some(template) = entry.pending.as_mut().or(entry.active.as_mut()) else {
            return;
        };
        match template {
            Template::Event(_) | Template::Chain(..) => return,
            Template::Style(style) => {
                let Some(bound) = declarations(&list.to_ascii_lowercase()).and_then(|attrs| style.bind(attrs)) else {
                    return;
                };
                *style = bound;
            }
            Template::Send(suggestion) => {
                if !suggestion.bind(list) {
                    return;
                }
            }
        }
        if let Some(bound) = entry.pending.take() {
            entry.active = Some(bound);
        }
    }

    fn define_flag(&mut self, name: &str, rest: &str) {
        if self.styles.len() >= MAX_ELEMENTS && !self.styles.contains_key(name) {
            return;
        }
        let mut flag = false;
        let mut attributes = Vec::new();
        for (key, value) in arguments(rest) {
            match key.unwrap_or_default().to_ascii_lowercase().as_str() {
                "flag" if !value.is_empty() => flag = true,
                "att" => {
                    for (key, value) in arguments(value) {
                        let field = key.unwrap_or(value);
                        if !valid_name(field) || attributes.len() >= MAX_ATTRIBUTES {
                            return;
                        }
                        attributes.push((field.to_ascii_lowercase(), key.map(|_| value.to_owned())));
                    }
                }
                _ => return,
            }
        }
        if flag {
            self.styles.insert(
                name.to_owned(),
                Entry {
                    active: Some(Template::Event(attributes)),
                    pending: None,
                },
            );
        }
    }

    pub(super) fn flagged(&self, name: &str, args: &str) -> Option<super::Event> {
        let Template::Event(names) = self.styles.get(name)?.active.as_ref()? else {
            return None;
        };
        let mut attrs = std::collections::BTreeMap::new();
        let mut tokens = Vec::new();
        for (key, value) in arguments(args).take(MAX_ATTRIBUTES) {
            let token = key.unwrap_or(value);
            attrs.insert(
                token.to_ascii_lowercase(),
                if key.is_some() { value.to_owned() } else { String::new() },
            );
            tokens.push(token);
        }
        for (i, (key, default)) in names.iter().enumerate() {
            if let Some(value) = tokens.get(i).copied().or(default.as_deref()) {
                attrs.entry(key.clone()).or_insert_with(|| value.to_owned());
            }
        }
        Some(super::Event {
            name: name.to_owned(),
            attrs,
            text: String::new(),
        })
    }

    // Fold style names, but preserve the original command spelling.
    pub(super) fn define(&mut self, original: &str) {
        let Some((name, rest)) = original.trim().split_once(char::is_whitespace) else {
            return;
        };
        let name = name.to_ascii_lowercase();
        let name = name.as_str();
        if !valid_name(name) || reserved(name) || built_in_style(name, false, color).is_some() {
            return;
        }
        let rest = rest.trim();
        if rest.eq_ignore_ascii_case("delete") {
            self.styles.remove(name);
            return;
        }
        if !rest.starts_with(['\'', '"']) {
            self.define_flag(name, rest);
            return;
        }
        let Some(quote @ ('\'' | '"')) = rest.chars().next() else {
            return;
        };
        let Some((body, flags)) = rest[1..].split_once(quote) else {
            return;
        };
        if flags.trim().eq_ignore_ascii_case("delete") {
            self.styles.remove(name);
            return;
        }
        if self.styles.len() >= MAX_ELEMENTS && !self.styles.contains_key(name) {
            return;
        }
        let template = compile(&body.to_ascii_lowercase(), &flags.to_ascii_lowercase())
            .map(|(style, pending)| (Template::Style(style), pending))
            .or_else(|| {
                Suggestion::compile(body.trim(), flags).map(|suggestion| {
                    let pending = suggestion.keys.is_empty();
                    (Template::Send(suggestion), pending)
                })
            });
        // A rejected redefinition must never partially replace a working
        // template. Only display tags and plain names enter a chain.
        let template = template.or_else(|| {
            if !flags.trim().is_empty() || self.styles.contains_key(name) {
                return None;
            }
            let mut layer = Style::default();
            let mut target = None;
            let body = body.trim().to_ascii_lowercase();
            let mut rest = body.as_str();
            for _ in 0..MAX_STYLES {
                let (tag, tail) = rest.strip_prefix('<')?.split_once('>')?;
                if let Some(closing) = tag.strip_prefix('/') {
                    if !valid_name(closing) {
                        return None;
                    }
                } else if let Some((_, style)) = built_in_style(tag, true, color) {
                    layer.overlay(style);
                } else if valid_name(tag) && !reserved(tag) && target.is_none() {
                    target = Some(tag.to_owned());
                } else {
                    return None;
                }
                rest = tail.trim_start();
                if rest.is_empty() {
                    return Some((Template::Chain(layer, target), false));
                }
                if !rest.starts_with('<') {
                    rest = &rest[rest.find("</")?..];
                }
            }
            None
        });
        if let Some((template, pending)) = template {
            let entry = self.styles.entry(name.to_owned()).or_default();
            if pending {
                entry.pending = Some(template);
            } else {
                entry.active = Some(template);
                entry.pending = None;
            }
        }
    }
}

fn paint(value: &str, attributes: &mut Attributes, inline: bool) -> Option<Paint> {
    if let Some(c) = color(value) {
        return Some(Paint::Fixed(c));
    }
    let key = value.strip_prefix('&')?.strip_suffix(';')?;
    if let Some(index) = attributes.iter().position(|(name, _)| name == key) {
        return Some(Paint::Attribute(index));
    }
    if inline || !valid_name(key) || attributes.len() >= MAX_ATTRIBUTES {
        return None;
    }
    attributes.push((key.to_owned(), None));
    Some(Paint::Attribute(attributes.len() - 1))
}

fn compile(mut body: &str, flags: &str) -> Option<(Definition, bool)> {
    let mut open = false;
    let mut attributes = Attributes::new();
    for (key, value) in arguments(flags) {
        match (key, value) {
            (None, "open") if !open => open = true,
            (Some("att"), list) if attributes.is_empty() => attributes = declarations(list)?,
            _ => return None,
        }
    }
    let inline = !attributes.is_empty();
    let mut style = Style {
        flags: super::Attr::empty(),
        fg: None,
        bg: None,
    };
    for _ in 0..MAX_STYLES {
        let (tag, rest) = body.trim_start().strip_prefix('<')?.split_once('>')?;
        let (_, layer) = built_in_style(tag, true, |value| paint(value, &mut attributes, inline))?;
        style.overlay(layer);
        body = rest.trim_start();
        if body.is_empty() {
            let pending = !inline && !attributes.is_empty();
            return Some((
                Definition {
                    open,
                    attributes,
                    style,
                },
                pending,
            ));
        }
    }
    None
}

// Secure SEND definitions use a separate grammar from OPEN styles.
// Compile choices once. Values never become tags, options or extra choices.
pub(super) struct Suggestion {
    layer: Option<Style<Paint>>,
    colours: Attributes,
    keys: Vec<(String, Option<String>)>,
    choices: Vec<Vec<Part>>,
}

enum Part {
    Literal(String),
    Slot(String),
}

impl Suggestion {
    fn compile(mut body: &str, flags: &str) -> Option<Self> {
        // Keep colour references separate from positional command arguments.
        let mut colours = Attributes::new();
        let mut layer = None;
        let mut send = None;
        let mut count = 0;
        while !body.is_empty() {
            let (tag, rest) = body.strip_prefix('<')?.split_once('>')?;
            if tag.contains('<') {
                return None;
            }
            if tag.split_ascii_whitespace().next()?.eq_ignore_ascii_case("send") {
                if send.replace(tag).is_some() || tag.starts_with(char::is_whitespace) {
                    return None;
                }
            } else {
                count += 1;
                if count > MAX_STYLES {
                    return None;
                }
                let (_, style) = built_in_style(&tag.to_ascii_lowercase(), true, |v| paint(v, &mut colours, false))?;
                layer.get_or_insert_with(Style::default).overlay(style);
            }
            body = rest.trim_start();
        }
        let tag = send?;
        let mut choices = Vec::new();
        let mut used = !colours.is_empty();
        for choice in crate::mxp_send::parse(tag)? {
            let mut pieces = Vec::new();
            let mut tail = choice.as_str();
            while let Some((prefix, rest)) = tail.split_once('&') {
                let (key, next) = rest.split_once(';')?;
                pieces.push(Part::Literal(prefix.to_owned()));
                if key == "text" {
                    pieces.push(Part::Literal("&text;".to_owned()));
                } else {
                    let slot = key.to_ascii_lowercase();
                    if !valid_name(&slot) || slot == "text" {
                        return None;
                    }
                    pieces.push(Part::Slot(slot));
                    used = true;
                }
                tail = next;
            }
            pieces.push(Part::Literal(tail.to_owned()));
            choices.push(pieces);
        }
        if !used {
            return None;
        }
        let mut suggestion = Self {
            layer,
            colours,
            keys: Vec::new(),
            choices,
        };
        if !flags.trim().is_empty() {
            let mut opts = arguments(flags);
            let (Some(att), list) = opts.next()? else { return None };
            if !att.eq_ignore_ascii_case("att") || opts.next().is_some() || !suggestion.bind(list) {
                return None;
            }
        }
        Some(suggestion)
    }

    fn safe_value(value: &str) -> bool {
        !value.trim().is_empty() && !value.contains(['|', '&', '<', '>']) && crate::mxp_send::printable(value)
    }

    // Resolve slots by name so later declarations may change positional order.
    fn bind(&mut self, list: &str) -> bool {
        let mut keys = Vec::new();
        for (name, value) in arguments(list) {
            let key = name.unwrap_or(value).to_ascii_lowercase();
            if !valid_name(&key)
                || key == "text"
                || keys.len() >= MAX_ATTRIBUTES
                || keys.iter().any(|(k, _)| k == &key)
                || (name.is_some() && !Self::safe_value(value))
            {
                return false;
            }
            keys.push((key, name.map(|_| value.to_owned())));
        }
        for part in self.choices.iter().flatten() {
            if let Part::Slot(slot) = part {
                if !keys.iter().any(|(key, _)| key == slot) {
                    return false;
                }
            }
        }
        for (slot, _) in &self.colours {
            let Some((_, default)) = keys.iter().find(|(key, _)| key == slot) else {
                return false;
            };
            if default
                .as_ref()
                .is_some_and(|v| color(&v.to_ascii_lowercase()).is_none())
            {
                return false;
            }
        }
        self.keys = keys;
        true
    }

    pub(super) fn expand(&self, args: &str) -> Option<(Vec<String>, Option<Style>)> {
        let mut values = [None; MAX_ATTRIBUTES];
        for (position, (key, value)) in arguments(args).enumerate() {
            let i = match key {
                Some(name) => self.keys.iter().position(|(k, _)| k.eq_ignore_ascii_case(name))?,
                None => position,
            };
            if i >= self.keys.len() || values[i].replace(value).is_some() || !Self::safe_value(value) {
                return None;
            }
        }
        let resolve = |slot: &str| {
            let i = self.keys.iter().position(|(k, _)| k == slot)?;
            values[i].or(self.keys[i].1.as_deref())
        };
        let layer = if let Some(style) = self.layer {
            let mut paints = [None; MAX_ATTRIBUTES];
            for (i, (slot, _)) in self.colours.iter().enumerate() {
                paints[i] = Some(color(&resolve(slot)?.to_ascii_lowercase())?);
            }
            let resolve_paint = |paint| match paint {
                Paint::Fixed(c) => Some(c),
                Paint::Attribute(i) => paints[i],
            };
            Some(Style {
                flags: style.flags,
                fg: style.fg.and_then(resolve_paint),
                bg: style.bg.and_then(resolve_paint),
            })
        } else {
            None
        };
        let mut commands = Vec::new();
        let mut bytes = 0;
        for choice in &self.choices {
            let mut cmd = String::new();
            for part in choice {
                let s = match part {
                    Part::Literal(s) => s.as_str(),
                    Part::Slot(slot) => resolve(slot)?,
                };
                bytes += s.len();
                if bytes > 1024 || cmd.len() + s.len() > 256 {
                    return None;
                }
                cmd.push_str(s);
            }
            commands.push(cmd);
        }
        Some((commands, layer))
    }
}
