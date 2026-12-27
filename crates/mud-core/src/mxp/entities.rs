//! Connection-local display entities. Values are emitted directly as UTF-16
//! cells and never loop back through the markup or terminal parsers.
use std::collections::HashMap;

const MAX_NAMES: usize = 128;
const MAX_UNITS: usize = 256;
const MAX_EXPANSION: usize = 4096;

#[derive(Default)]
pub(super) struct Entities {
    values: HashMap<String, Vec<u16>>,
    expanded: usize,
}

impl Entities {
    pub(super) fn clear(&mut self) {
        // Reset definitions without replenishing the joined line budget.
        self.values.clear();
    }

    pub(super) fn end_line(&mut self) {
        self.expanded = 0;
    }

    pub(super) fn expand(&mut self, name: &str) -> Option<&[u16]> {
        let units = self.values.get(name)?;
        if self.expanded + units.len() > MAX_EXPANSION {
            return None;
        }
        self.expanded += units.len();
        Some(units)
    }

    /// Quoting distinguishes a literal such as 'delete' from an operation.
    pub(super) fn define(&mut self, raw: &str) {
        let raw = raw.trim();
        let (name, rest) = raw.split_once(char::is_whitespace).unwrap_or((raw, ""));
        if !super::valid_name(name) {
            return;
        }
        let name = name.to_ascii_lowercase();
        if super::entity(&name).is_some() || name == "text" {
            return;
        }
        let rest = rest.trim();
        let (value, flag) = match rest.chars().next() {
            Some(quote @ ('\'' | '"')) => {
                let Some((value, flags)) = rest[1..].split_once(quote) else {
                    return;
                };
                (value, flags.trim())
            }
            _ if ["add", "remove", "delete", "private", "publish"]
                .iter()
                .any(|flag| rest.eq_ignore_ascii_case(flag)) =>
            {
                ("", rest)
            }
            _ => rest
                .split_once(char::is_whitespace)
                .map_or((rest, ""), |(value, flags)| (value, flags.trim())),
        };
        if flag.eq_ignore_ascii_case("delete") {
            self.values.remove(&name);
            return;
        }
        if value.chars().any(char::is_control)
            || value.encode_utf16().count() > MAX_UNITS
            || (self.values.len() >= MAX_NAMES && !self.values.contains_key(&name))
        {
            return;
        }

        // Lists share the scalar representation. An existing "a|b" is
        // already a two-item list, while an empty entity has no items.
        let units: Vec<_> = value.encode_utf16().collect();
        const PIPE: u16 = b'|' as u16;
        match flag.to_ascii_lowercase().as_str() {
            "publish" if units.is_empty() => {
                // Allow an empty list seed without exporting any data.
                self.values.entry(name).or_default();
            }
            "" | "private" => {
                self.values.insert(name, units);
            }
            "add" if !units.is_empty() => {
                let list = self.values.entry(name).or_default();
                if list.is_empty() {
                    *list = units;
                } else if list.len() + 1 + units.len() <= MAX_UNITS {
                    list.push(PIPE);
                    list.extend(units);
                }
            }
            "remove" if !units.is_empty() => {
                let Some(list) = self.values.get_mut(&name) else { return };
                let mut items: Vec<_> = list.split(|u| *u == PIPE).collect();
                if let Some(index) = items.iter().position(|item| *item == units) {
                    items.remove(index);
                    *list = items.join(&PIPE);
                }
            }
            _ => {}
        }
    }
}
