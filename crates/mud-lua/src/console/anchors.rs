//! Lua label readback, matching Mudlet TLabelModel's href-first anchors.
//! The widget keeps the original text. Browser links use their own filtered
//! presentation and activation path and never consume this generated markup.
use super::LabelAppearance;
use std::collections::{HashMap, VecDeque};

fn rewrite<'a>(text: &'a str, mut replace: impl FnMut(&'a str, &'a str, &'a str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((prefix, tail)) = rest.split_once("<a") {
        out.push_str(prefix);
        rest = tail;
        let Some(value) = tail
            .trim_start()
            .strip_prefix("href=")
            .filter(|_| tail.starts_with(char::is_whitespace))
        else {
            out.push_str("<a");
            continue;
        };
        let Some(quote) = value.chars().next().filter(|&c| matches!(c, '\'' | '"')) else {
            out.push_str("<a");
            continue;
        };
        let Some(end) = value[1..].find(quote) else {
            out.push_str("<a");
            break;
        };
        let (quoted, tail) = value.split_at(end + 2);
        let Some((attrs, after)) = tail.split_once('>') else {
            out.push_str("<a");
            break;
        };
        let original = &text[text.len() - rest.len() - 2..text.len() - after.len()];
        if let Some(new) = replace(original, quoted, attrs) {
            out.push_str(&new);
        } else {
            out.push_str(original);
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

fn without_style(mut attrs: &str) -> String {
    let mut out = String::new();
    while !attrs.is_empty() {
        let field = attrs.trim_start();
        let key = field
            .split(|c: char| c.is_whitespace() || matches!(c, '=' | '\'' | '"'))
            .next()
            .unwrap();
        if key.is_empty() {
            break;
        }
        let mut rest = &field[key.len()..];
        if let Some(value) = rest.trim_start().strip_prefix('=') {
            let value = value.trim_start();
            rest = match value.chars().next() {
                Some(q @ ('"' | '\'')) => {
                    let Some((_, tail)) = value[1..].split_once(q) else {
                        break;
                    };
                    tail
                }
                _ => value.trim_start_matches(|c: char| !c.is_whitespace() && !matches!(c, '\'' | '"')),
            };
        }
        if !key.eq_ignore_ascii_case("style") {
            out.push_str(&attrs[..attrs.len() - rest.len()]);
        }
        attrs = rest;
    }
    out.push_str(attrs);
    out
}

impl LabelAppearance {
    fn styled_anchor(&self, quoted: &str, attrs: &str) -> Option<String> {
        let (normal, visited, underline) = self.link_style.as_ref()?;
        if normal.is_empty() && visited.is_empty() {
            return None;
        }
        let url = &quoted[1..quoted.len() - 1];
        let color = if !visited.is_empty() && self.visited_links.contains(url) {
            visited
        } else {
            normal
        };
        let mut style = String::new();
        if !color.is_empty() {
            let safe = color
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
                .replace('"', "&quot;");
            style = format!("color: {safe};");
        }
        if !underline {
            if !style.is_empty() {
                style.push(' ')
            }
            style.push_str("text-decoration: none;");
        }
        (!style.is_empty()).then(|| format!(r#"<a href={quoted} style="{style}"{}>"#, without_style(attrs)))
    }

    pub(crate) fn read_text(&self, text: &str) -> String {
        rewrite(text, |_, href, attrs| self.styled_anchor(href, attrs))
    }

    pub(super) fn restore_anchors(&self, old: &str, text: String) -> String {
        if self.link_style.is_none() || !old.contains("<a") || !text.contains("<a") {
            return text;
        }
        // Consume each previously generated tag at most once, even if the
        // script reordered links or appended text before echoing it back.
        let mut originals: HashMap<String, VecDeque<&str>> = HashMap::new();
        rewrite(old, |raw, href, attrs| {
            if let Some(styled) = self.styled_anchor(href, attrs) {
                originals.entry(styled).or_default().push_back(raw);
            }
            None
        });
        rewrite(&text, |raw, _, _| {
            originals.get_mut(raw)?.pop_front().map(str::to_owned)
        })
    }
}
