//! Qt-style sheet selectors, matched from the widget outwards like
//! TNullConsoleFrontend::selectorSpecificity.
use super::{Target, Tok, PSEUDO_STATES};

#[derive(PartialEq, Eq)]
pub(crate) struct Node {
    classes: &'static [&'static str],
    name: Option<String>,
    property: Option<(&'static str, String)>,
}

impl Node {
    pub fn new(classes: &'static [&'static str], name: impl Into<String>) -> Self {
        let name = name.into();
        Self {
            classes,
            name: (!name.is_empty()).then_some(name),
            property: None,
        }
    }

    pub fn with(mut self, key: &'static str, value: impl Into<String>) -> Self {
        self.property = Some((key, value.into()));
        self
    }

    fn attribute(&self, key: &str) -> Option<&str> {
        match key {
            "class" => self.classes.first().copied(),
            "objectName" => self.name.as_deref(),
            _ => self
                .property
                .as_ref()
                .filter(|(k, _)| *k == key)
                .map(|(_, value)| value.as_str()),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Part<'a> {
    Word(&'a str),
    Quoted(&'a str),
    Mark(char),
}

// Split punctuation only in selectors. Declaration values may contain units,
// URL fragments and strings which must survive this step unchanged.
fn parts(tokens: &[Tok]) -> Vec<Part<'_>> {
    let mut out = Vec::new();
    for token in tokens {
        match token {
            Tok::Sp => out.push(Part::Mark(' ')),
            Tok::P(c) => out.push(Part::Mark(*c)),
            Tok::Str(value) => out.push(Part::Quoted(value)),
            Tok::W(word) => {
                let mut from = 0;
                for (i, c) in word.char_indices() {
                    if c.is_ascii() && !c.is_ascii_alphanumeric() && !matches!(c, '_' | '-') {
                        if from < i {
                            out.push(Part::Word(&word[from..i]));
                        }
                        out.push(Part::Mark(c));
                        from = i + 1;
                    }
                }
                if from < word.len() {
                    out.push(Part::Word(&word[from..]));
                }
            }
        }
    }
    out
}

#[derive(Default)]
struct Basic<'a> {
    kind: Option<&'a str>,
    ids: Vec<&'a str>,
    attrs: Vec<(&'a str, char, &'a str)>,
    states: Vec<(&'a str, bool)>,
    relation: Option<char>,
}

impl Basic<'_> {
    fn matches(&self, node: &Node) -> bool {
        self.kind.is_none_or(|kind| node.classes.contains(&kind))
            && (self.ids.is_empty() || (self.ids.len() == 1 && node.name.as_deref() == Some(self.ids[0])))
            && self.attrs.iter().all(|&(key, op, value)| {
                node.attribute(key).is_some_and(|v| match op {
                    '?' => true,
                    '=' => v == value,
                    '~' => v.split_whitespace().any(|part| part == value),
                    '^' => v.starts_with(value),
                    '$' => v.ends_with(value),
                    '*' => v.contains(value),
                    '|' => v == value || v.strip_prefix(value).is_some_and(|rest| rest.starts_with('-')),
                    _ => false,
                })
            })
    }
}

struct Parser<'a, 'b>(&'b [Part<'a>]);

impl<'a> Parser<'a, '_> {
    fn take(&mut self, c: char) -> bool {
        if self.0.first() != Some(&Part::Mark(c)) {
            return false;
        }
        self.0 = &self.0[1..];
        true
    }

    fn word(&mut self, id: bool) -> Result<&'a str, ()> {
        let [Part::Word(word), tail @ ..] = self.0 else {
            return Err(());
        };
        if !id
            && !word
                .strip_prefix('-')
                .unwrap_or(word)
                .starts_with(|c: char| c == '_' || c.is_alphabetic() || !c.is_ascii())
        {
            return Err(());
        }
        self.0 = tail;
        Ok(word)
    }

    fn basic(&mut self) -> Result<Basic<'a>, ()> {
        let mut b = Basic::default();
        let before = self.0.len();
        if !self.take('*') && matches!(self.0.first(), Some(Part::Word(_))) {
            b.kind = Some(self.word(false)?);
        }
        loop {
            if self.take('#') {
                b.ids.push(self.word(true)?);
            } else if self.take('.') {
                b.attrs.push(("class", '~', self.word(false)?));
            } else if self.take('[') {
                self.take(' ');
                let key = self.word(false)?;
                self.take(' ');
                if self.take(']') {
                    b.attrs.push((key, '?', ""));
                    continue;
                }
                let op = match self.0.first().copied() {
                    Some(Part::Mark(c @ ('~' | '|' | '^' | '$' | '*'))) => {
                        self.0 = &self.0[1..];
                        c
                    }
                    _ => '=',
                };
                if !self.take('=') {
                    return Err(());
                }
                self.take(' ');
                let value = if let [Part::Quoted(value), tail @ ..] = self.0 {
                    self.0 = tail;
                    *value
                } else {
                    self.word(false)?
                };
                self.take(' ');
                if !self.take(']') {
                    return Err(());
                }
                b.attrs.push((key, op, value));
            } else if self.take(':') {
                self.take(':');
                let negated = self.take('!');
                let mut state = self.word(false)?;
                if self.take('(') {
                    self.take(' ');
                    self.word(false)?;
                    self.take(' ');
                    if !self.take(')') {
                        return Err(());
                    }
                    state = "";
                }
                b.states.push((state, negated));
            } else {
                break;
            }
        }
        if self.0.len() == before {
            return Err(());
        }
        let spaced = self.take(' ');
        if let Some(Part::Mark(c @ ('>' | '+' | '~'))) = self.0.first().copied() {
            self.0 = &self.0[1..];
            self.take(' ');
            b.relation = Some(c);
        } else if spaced && !self.0.is_empty() {
            b.relation = Some(' ');
        }
        Ok(b)
    }
}

fn weight(group: &[Part<'_>], target: &Target<'_>) -> Result<Option<usize>, ()> {
    let chain = target.chain;
    let mut parser = Parser(group);
    parser.take(' ');
    let mut basics = Vec::new();
    loop {
        let b = parser.basic()?;
        let end = b.relation.is_none();
        basics.push(b);
        if end {
            break;
        }
    }
    if !parser.0.is_empty() {
        return Err(());
    }
    let mut depth = 0;
    let mut score = 0;
    for b in basics.iter().rev() {
        match b.relation {
            None => {
                // An unknown first state names a sub-control. An unknown
                // later state clears earlier positive requirements in Qt.
                let mut held = true;
                for (i, &(name, negated)) in b.states.iter().enumerate() {
                    if !PSEUDO_STATES
                        .split_whitespace()
                        .any(|known| known.eq_ignore_ascii_case(name))
                    {
                        held = i != 0;
                        break;
                    }
                    let has = target.states.iter().any(|value| value.eq_ignore_ascii_case(name));
                    if negated && has {
                        return Ok(None);
                    }
                    held &= negated || has;
                }
                if !held {
                    return Ok(None);
                }
            }
            Some('>') => depth += 1,
            Some(' ') => {
                depth += 1;
                while depth < chain.len() && !b.matches(&chain[depth]) {
                    depth += 1;
                }
            }
            _ => return Ok(None),
        }
        if chain.get(depth).is_none_or(|node| !b.matches(node)) {
            return Ok(None);
        }
        score += usize::from(b.kind.is_some()) + 16 * (b.attrs.len() + b.states.len()) + 256 * b.ids.len();
    }
    Ok(Some(score))
}

pub(super) fn specificity(tokens: &[Tok], target: &Target<'_>) -> Result<Option<usize>, ()> {
    let mut best = None;
    for group in parts(tokens).split(|t| *t == Part::Mark(',')) {
        best = best.max(weight(group, target)?);
    }
    Ok(best)
}
