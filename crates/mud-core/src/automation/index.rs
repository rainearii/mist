//! Finds the triggers that a line can match without trying every pattern.
//!
//! Text that a pattern cannot match without is filed under four of its bytes.
//! A trigger with any pattern that has no such text is tried on every line.
use super::{ItemId, Pattern, Trigger, Triggers};
use std::collections::{HashMap, HashSet};
use std::iter::Peekable;
use std::str::Chars;

const GRAM: usize = 4;
type Gram = [u8; GRAM];

/// Catches up with the store on [`TriggerIndex::sync`]. This relies on ids that
/// only go up, and on patterns and parents that stay as they were added.
#[derive(Debug, Default)]
pub struct TriggerIndex {
    grams: HashMap<Gram, Vec<ItemId>>,
    /// Tried on every line, by parent, in rising order.
    always: HashMap<Option<ItemId>, Vec<ItemId>>,
    newest: ItemId,
    filed: usize,
}

impl TriggerIndex {
    pub fn sync(&mut self, triggers: &Triggers) {
        // Removed triggers stay filed, which costs time but changes nothing.
        if self.filed > 2 * triggers.len() + 256 {
            *self = Self::default();
            let mut ids: Vec<_> = triggers.ids().collect();
            ids.sort_unstable();
            for id in ids {
                self.file(triggers, id);
            }
        } else {
            for id in self.newest + 1..=triggers.last_id {
                self.file(triggers, id);
            }
        }
        self.newest = triggers.last_id;
    }

    /// The newest trigger that was there at the last sync.
    pub fn newest(&self) -> ItemId {
        self.newest
    }

    pub fn always(&self, parent: Option<ItemId>) -> &[ItemId] {
        self.always.get(&parent).map_or(&[], Vec::as_slice)
    }

    /// Triggers that `text` may match, besides the ones that are always tried.
    /// Some may be gone, and an id can come more than once.
    pub fn candidates(&self, text: &str) -> Vec<ItemId> {
        let mut found = Vec::new();
        if self.grams.is_empty() {
            return found;
        }
        let mut seen = HashSet::new();
        for gram in text.as_bytes().windows(GRAM) {
            if let Some((gram, ids)) = self.grams.get_key_value(gram) {
                if seen.insert(gram) {
                    found.extend(ids);
                }
            }
        }
        found
    }

    fn file(&mut self, triggers: &Triggers, id: ItemId) {
        let Some(item) = triggers.get(id) else { return };
        self.filed += 1;
        let Some(needed) = needed(&item.data) else {
            self.always.entry(item.parent).or_default().push(id);
            return;
        };
        for text in needed {
            let gram = text
                .as_bytes()
                .windows(GRAM)
                .map(|gram| <Gram>::try_from(gram).unwrap())
                .min_by_key(|gram| self.grams.get(gram).map_or(0, Vec::len));
            self.grams.entry(gram.unwrap()).or_default().push(id);
        }
    }
}

/// For each pattern, text of at least [`GRAM`] bytes that has to be in the line.
/// None when a pattern has none, or when there are no patterns.
fn needed(trigger: &Trigger) -> Option<Vec<String>> {
    let texts = trigger
        .conditions()
        .map(|pattern| {
            let text = match pattern {
                Pattern::Substring(text) | Pattern::BeginOfLine(text) | Pattern::Exact(text) => text.clone(),
                Pattern::Regex(regex) => regex_text(regex.as_str())?,
                Pattern::Spacer(_) | Pattern::LuaCondition(_) | Pattern::Color(..) | Pattern::Prompt => return None,
            };
            (text.len() >= GRAM).then_some(text)
        })
        .collect::<Option<Vec<_>>>()?;
    (!texts.is_empty()).then_some(texts)
}

/// The longest text found that is in every match of a PCRE2 pattern. Gives up
/// on anything that it does not know, so None only means "not known".
fn regex_text(pattern: &str) -> Option<String> {
    let mut chars = pattern.chars().peekable();
    let text = sequence(&mut chars, false)?;
    chars.next().is_none().then_some(text)
}

/// Reads up to the end or, in a group, past its closing bracket. The text is
/// empty when nothing is certain; None gives up on the whole pattern.
fn sequence(chars: &mut Peekable<Chars>, group: bool) -> Option<String> {
    let mut best = String::new();
    let mut run = String::new();
    let mut choice = false;
    let mut keep = |text: &mut String| {
        let text = std::mem::take(text);
        if text.len() > best.len() {
            best = text;
        }
    };
    loop {
        match chars.next() {
            None if group => return None,
            None => break,
            Some(')') if group => break,
            Some(')') => return None,
            Some('|') => {
                choice = true;
                keep(&mut run);
            }
            Some('(') => {
                keep(&mut run);
                let mut inner = bracket(chars)?;
                // May be left out altogether. The quantifier itself is read next.
                if !matches!(chars.peek(), Some('?' | '*' | '{')) {
                    keep(&mut inner);
                }
            }
            Some('[') => {
                keep(&mut run);
                class(chars)?;
            }
            Some('\\') => match chars.next()? {
                'd' | 'D' | 'w' | 'W' | 's' | 'S' | 'b' | 'B' | 'A' | 'z' | 'Z' | 'h' | 'H' | 'v' | 'V' | 'R' | 'n'
                | 'r' | 't' => keep(&mut run),
                c if c.is_ascii() && !c.is_ascii_alphanumeric() => run.push(c),
                _ => return None,
            },
            Some('?' | '*') => {
                run.pop();
                keep(&mut run);
            }
            Some('{') => {
                while chars
                    .next_if(|c| c.is_ascii_digit() || matches!(c, ',' | ' '))
                    .is_some()
                {}
                chars.next_if_eq(&'}')?;
                run.pop();
                keep(&mut run);
            }
            Some('+' | '.' | '^' | '$') => keep(&mut run),
            Some(c) => run.push(c),
        }
    }
    keep(&mut run);
    Some(if choice { String::new() } else { best })
}

/// The rest of a group, after its opening bracket.
fn bracket(chars: &mut Peekable<Chars>) -> Option<String> {
    if chars.peek() == Some(&'*') {
        return None;
    }
    if chars.next_if_eq(&'?').is_none() {
        return sequence(chars, true);
    }
    let mut kind = chars.next()?;
    if kind == 'P' {
        kind = chars.next_if_eq(&'<')?;
    }
    match kind {
        ':' => sequence(chars, true),
        // Text looked at is not part of the match, or must not be there.
        '=' | '!' => sequence(chars, true).map(|_| String::new()),
        '<' if chars.next_if(|c| matches!(c, '=' | '!')).is_some() => sequence(chars, true).map(|_| String::new()),
        '<' => {
            // Anything but a name here is other syntax, such as the lookbehind `(?<*`.
            while chars.next_if(|c| *c == '_' || c.is_alphanumeric()).is_some() {}
            chars.next_if_eq(&'>')?;
            sequence(chars, true)
        }
        _ => None,
    }
}

/// The rest of a character class, after its opening bracket.
fn class(chars: &mut Peekable<Chars>) -> Option<()> {
    chars.next_if_eq(&'^');
    // Here a closing bracket is one of the characters.
    chars.next_if_eq(&']');
    loop {
        match chars.next()? {
            ']' => return Some(()),
            '\\' if matches!(chars.next()?, 'Q' | 'E' | 'c') => return None,
            '[' if chars.peek() == Some(&':') => {
                let mut name = chars.clone();
                name.next();
                // `[[:<:]]` and `[[:>:]]` stand for the edges of a word.
                if matches!(name.peek(), Some('<' | '>')) {
                    return None;
                }
                while name.next_if(|c| *c == '^' || c.is_ascii_alphabetic()).is_some() {}
                if name.next() == Some(':') && name.next() == Some(']') {
                    *chars = name;
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
#[path = "index_tests.rs"]
mod tests;
