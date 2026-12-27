//! What a Qt style sheet gives a label or user window: the text and title set
//! through a `qproperty`, the font and the smallest size.
//!
//! Follows what Qt does with the sheet, not CSS: hex escapes are replaced
//! before the sheet is read, a string Qt cannot read ends the sheet there,
//! and only the rules complete before that point count.

mod selectors;
pub(crate) use selectors::Node;

enum Tok {
    Str(String),
    P(char),
    W(String),
    Sp,
}

/// Qt replaces `\` plus up to six hex digits that fit 16 bits; any other
/// escape is left for the scanner.
fn preprocess(input: &str) -> Vec<char> {
    let chars: Vec<char> = input.chars().collect();
    let mut out = Vec::with_capacity(chars.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '\\' {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        let start = i + 1;
        let digits = chars[start..]
            .iter()
            .take(6)
            .take_while(|c| c.is_ascii_hexdigit())
            .count();
        let hex: String = chars[start..start + digits].iter().collect();
        match u16::from_str_radix(&hex, 16) {
            Ok(code) => {
                out.push(char::from_u32(code.into()).unwrap_or(char::REPLACEMENT_CHARACTER));
                i = start + digits;
            }
            Err(_) => {
                out.push('\\');
                i = start;
            }
        }
    }
    out
}

#[cfg(test)]
thread_local! { static PARSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

#[test]
fn shared_label_sheet_parses_once() {
    let mut w = crate::console::Windows::default();
    w.profile_style_sheet
        .push_str("QLabel:enabled { min-width: 17px } QLabel[text='special'] {font-size: 19pt}");
    PARSES.set(0);
    for n in 0..32 {
        let name = n.to_string();
        let item = w.widgets.items.entry(name.clone()).or_default();
        item.kind = "label";
        if n == 3 {
            item.text = "special".into();
        }
        w.labels.entry(name.clone()).or_default();
        super::restyle_label(&mut w, &name);
        assert_eq!(w.labels[&name].sheet_minimum.0, 17);
        assert_eq!(w.labels[&name].sheet_size, (n == 3).then_some(19));
    }
    assert_eq!(PARSES.get(), 1);
}

#[test]
fn changed_and_evicted_label_sheets_take_effect_immediately() {
    let mut w = crate::console::Windows::default();
    w.widgets.items.entry("a".into()).or_default().kind = "label";
    w.labels.entry("a".into()).or_default();
    for size in (1..=80).chain([1, 2]) {
        w.profile_style_sheet = format!("QLabel {{ min-width: {size}px; qproperty-text: '{size}' }}");
        super::restyle_label(&mut w, "a");
        assert_eq!(w.labels["a"].sheet_minimum, (size, 0));
        assert_eq!(w.widgets.items["a"].text, size.to_string());
        assert!(w.widgets.label_sheets.0.borrow().len() <= 64);
    }
    w.profile_style_sheet.clear();
    super::restyle_label(&mut w, "a");
    assert_eq!(w.labels["a"].sheet_minimum, (0, 0));
    assert_eq!(w.widgets.items["a"].text, "2");
}

#[test]
fn irrelevant_invalid_rule_still_ends_the_sheet() {
    let chain = [Node::new(&["QLabel"], "a")];
    let style = LabelSheets::default().read(
        "QLabel {font-size: 12pt} QLabel[ {color: red} QLabel {font-size: 18pt}",
        &chain,
    );
    assert_eq!(style.font.1, Some(12));
}

/// The tokens up to the first string Qt cannot read, and whether the whole
/// sheet was read.
fn tokens(text: &[char]) -> (Vec<Tok>, bool) {
    #[cfg(test)]
    PARSES.set(PARSES.get() + 1);
    let mut out = Vec::new();
    let mut i = 0;
    while i < text.len() {
        let c = text[i];
        if c.is_whitespace() {
            if !matches!(out.last(), Some(Tok::Sp)) {
                out.push(Tok::Sp);
            }
            i += 1;
        } else if c == '/' && text.get(i + 1) == Some(&'*') {
            i += 2;
            if !matches!(out.last(), Some(Tok::Sp)) {
                out.push(Tok::Sp);
            }
            while i < text.len() && !(text[i] == '*' && text.get(i + 1) == Some(&'/')) {
                i += 1;
            }
            i += 2;
        } else if c == '"' || c == '\'' {
            let mut value = String::new();
            i += 1;
            loop {
                match text.get(i).copied() {
                    Some(q) if q == c => break,
                    None | Some('\n' | '\r' | '\x0c' | '\0') => return (out, false),
                    Some('\\') => {
                        i += 1;
                        match text.get(i).copied() {
                            // Qt keeps the line break of a continued string.
                            Some(n @ ('\n' | '\r' | '\x0c')) => value.push(n),
                            Some(n) if !n.is_ascii_digit() && !('a'..='f').contains(&n) => value.push(n),
                            _ => return (out, false),
                        }
                        if text.get(i) == Some(&'\r') && text.get(i + 1) == Some(&'\n') {
                            value.push('\n');
                            i += 1;
                        }
                    }
                    Some(other) => value.push(other),
                }
                i += 1;
            }
            i += 1;
            out.push(Tok::Str(value));
        } else if matches!(c, '{' | '}' | ';' | ':' | ',' | '!') {
            out.push(Tok::P(c));
            i += 1;
        } else {
            let start = i;
            while i < text.len()
                && !text[i].is_whitespace()
                && !matches!(text[i], '{' | '}' | ';' | ':' | ',' | '!' | '"' | '\'')
                && !(text[i] == '/' && text.get(i + 1) == Some(&'*'))
            {
                i += 1;
            }
            out.push(Tok::W(text[start..i].iter().collect()));
        }
    }
    (out, true)
}

/// A block's declarations in order. Qt drops a trailing `!important`; it
/// gives the declaration no precedence.
fn declarations(toks: &[Tok]) -> impl Iterator<Item = (&str, Vec<&Tok>)> {
    toks.split(|t| matches!(t, Tok::P(';'))).filter_map(|part| {
        let mut words = part.iter().filter(|t| !matches!(t, Tok::Sp));
        let (Some(Tok::W(name)), Some(Tok::P(':'))) = (words.next(), words.next()) else {
            return None;
        };
        let mut value: Vec<&Tok> = words.collect();
        if let [.., Tok::P('!'), Tok::W(word)] = value.as_slice() {
            if word.eq_ignore_ascii_case("important") {
                value.truncate(value.len() - 2);
            }
        }
        Some((name.as_str(), value))
    })
}

fn quoted(value: &[&Tok]) -> Option<String> {
    match value {
        [Tok::Str(text)] => Some(text.clone()),
        _ => None,
    }
}

/// Splits `21pt` into its number and lower-case unit.
fn length(word: &str) -> Option<(f64, String)> {
    let unit = word.find(|c: char| !c.is_ascii_digit() && c != '.')?;
    Some((word[..unit].parse().ok()?, word[unit..].to_ascii_lowercase()))
}

fn font_points(word: &str) -> Option<i32> {
    let points = match length(word)? {
        (n, unit) if unit == "pt" => n,
        (n, unit) if unit == "px" => n * 0.75,
        _ => return None,
    };
    let points = points.round() as i32;
    (1..=1000).contains(&points).then_some(points)
}

/// The first family of a list, quoted or as bare words.
fn first_family(value: &[&Tok]) -> Option<String> {
    let first = value.split(|t| matches!(t, Tok::P(','))).next()?;
    if let Some(name) = quoted(first) {
        return Some(name);
    }
    let words: Option<Vec<&str>> = first
        .iter()
        .map(|t| match t {
            Tok::W(word) => Some(word.as_str()),
            _ => None,
        })
        .collect();
    words.filter(|w| !w.is_empty()).map(|w| w.join(" "))
}

// Keep parsed sheets within the profile. Never cache selector matches:
// properties, ancestors and pseudo-states can differ on every use.
#[derive(Default)]
pub(super) struct LabelSheets(std::cell::RefCell<std::collections::VecDeque<(String, Sheet)>>);

impl LabelSheets {
    pub(super) fn read(&self, source: &str, chain: &[Node]) -> LabelStyle {
        if source.is_empty() {
            return LabelStyle::default();
        }
        let mut entries = self.0.borrow_mut();
        if let Some(i) = entries.iter().position(|(key, _)| key == source) {
            entries.swap(0, i);
            return entries[0].1.label(chain);
        }
        let sheet = Sheet::parse(source);
        let style = sheet.label(chain);
        // Bound both entry count and total source + token storage.
        const LIMIT: usize = 2 * 1024 * 1024;
        let bytes = source.len() + sheet.bytes;
        if bytes <= LIMIT {
            let mut used: usize = entries.iter().map(|(s, p)| s.len() + p.bytes).sum();
            while entries.len() >= 64 || used + bytes > LIMIT {
                let (s, p) = entries.pop_back().unwrap();
                used -= s.len() + p.bytes;
            }
            entries.push_front((source.to_owned(), sheet));
        }
        style
    }
}

#[derive(Default)]
pub(super) struct LabelStyle {
    pub font: (Option<String>, Option<i32>),
    pub minimum: (Option<i32>, Option<i32>),
    pub text: Option<String>,
}

struct Rule {
    selector: Option<std::ops::Range<usize>>,
    body: std::ops::Range<usize>,
    properties: u8,
}

const FONT: u8 = 1;
const MINIMUM: u8 = 2;
const TEXT: u8 = 4;
const TITLE: u8 = 8;

fn property_kind(name: &str) -> u8 {
    if name.eq_ignore_ascii_case("font")
        || name.eq_ignore_ascii_case("font-size")
        || name.eq_ignore_ascii_case("font-family")
    {
        FONT
    } else if name.eq_ignore_ascii_case("min-width") || name.eq_ignore_ascii_case("min-height") {
        MINIMUM
    } else if name.eq_ignore_ascii_case("qproperty-text") {
        TEXT
    } else if name.eq_ignore_ascii_case("qproperty-windowTitle") {
        TITLE
    } else {
        0
    }
}

struct Sheet {
    toks: Vec<Tok>,
    rules: Vec<Rule>,
    bytes: usize,
}

impl Sheet {
    fn parse(source: &str) -> Self {
        let (toks, complete) = tokens(&preprocess(source));
        let rules = rules(&toks, complete);
        let mut bytes = toks.capacity() * std::mem::size_of::<Tok>() + rules.capacity() * std::mem::size_of::<Rule>();
        for token in &toks {
            if let Tok::W(s) | Tok::Str(s) = token {
                bytes += s.capacity();
            }
        }
        Self { toks, rules, bytes }
    }

    fn label(&self, chain: &[Node]) -> LabelStyle {
        LabelStyle {
            font: sheet_font(
                self,
                &Target {
                    chain,
                    states: &["enabled", "active"],
                },
            ),
            minimum: sheet_minimum(self, chain, &["enabled"]),
            text: property(self, "qproperty-text", &Target { chain, states: &[] }, quoted),
        }
    }
}

/// The chain starts at the console, pane or label being styled.
pub(crate) fn window_font(sheet: &str, chain: &[Node]) -> (Option<String>, Option<i32>) {
    sheet_font(
        &Sheet::parse(sheet),
        &Target {
            chain,
            states: &["enabled", "active"],
        },
    )
}

/// A later declaration wins, the shorthand and the longhands alike.
fn sheet_font(sheet: &Sheet, target: &Target<'_>) -> (Option<String>, Option<i32>) {
    let size = |value: &[&Tok]| match value {
        [Tok::W(word)] => font_points(word),
        _ => None,
    };
    // The shorthand is [style and weight] size family.
    let short = |value: &[&Tok]| {
        let at = value
            .iter()
            .position(|t| matches!(t, Tok::W(w) if font_points(w).is_some()))?;
        let Tok::W(word) = value[at] else { return None };
        Some((first_family(&value[at + 1..]), font_points(word)))
    };
    let (mut family, mut points) = (None, None);
    for (property, value) in cascade(sheet, FONT, target) {
        if property.eq_ignore_ascii_case("font") {
            if let Some((named, sized)) = short(&value) {
                family = named.or(family);
                points = sized.or(points);
            }
        } else if property.eq_ignore_ascii_case("font-family") {
            family = first_family(&value).or(family);
        } else if property.eq_ignore_ascii_case("font-size") {
            points = size(&value).or(points);
        }
    }
    (family, points)
}

/// The smallest size a widget's sheet allows. Qt also adds box edges,
/// only the bare `min-width` and `min-height` in pixels are read here.
pub(crate) fn minimum(sheet: &str, chain: &[Node], states: &'static [&'static str]) -> (Option<i32>, Option<i32>) {
    sheet_minimum(&Sheet::parse(sheet), chain, states)
}
fn sheet_minimum(sheet: &Sheet, chain: &[Node], states: &'static [&'static str]) -> (Option<i32>, Option<i32>) {
    let pixels = |value: &[&Tok]| match value {
        [Tok::W(word)] => length(word)
            .filter(|(_, unit)| unit == "px")
            .map(|(n, _)| n.min(f64::from(super::LIMIT)) as i32),
        _ => None,
    };
    let target = Target { chain, states };
    (
        property(sheet, "min-width", &target, pixels),
        property(sheet, "min-height", &target, pixels),
    )
}

struct Target<'a> {
    chain: &'a [Node],
    states: &'static [&'static str],
}

// Qt's pseudo-state names; a rule whose first one is none of these styles a
// sub-control.
const PSEUDO_STATES: &str = "active adjoins-item alternate bottom checked closable closed default disabled \
     edit-focus editable enabled exclusive first flat floatable focus has-children has-siblings horizontal \
     hover indeterminate last left maximized middle minimized movable next-selected no-frame non-exclusive \
     off on only-one open pressed previous-selected read-only right selected top unchecked vertical window";

// QCss::Parser::parse consumes an optional charset followed by imports.
// Ignore the referenced sheets without opening files or fetching URLs.
fn after_preamble(mut input: &[Tok]) -> &[Tok] {
    // The scanner collapses adjacent spaces and comments.
    fn trim(tokens: &[Tok]) -> &[Tok] {
        if let [Tok::Sp, rest @ ..] = tokens {
            rest
        } else {
            tokens
        }
    }
    if let [Tok::W(keyword), rest @ ..] = input {
        if keyword.eq_ignore_ascii_case("@charset") {
            let [Tok::Str(_), Tok::P(';'), tail @ ..] = trim(rest) else {
                return &[];
            };
            input = tail;
        }
    }
    loop {
        let [Tok::W(keyword), rest @ ..] = trim(input) else {
            return input;
        };
        if !keyword.eq_ignore_ascii_case("@import") {
            return input;
        }
        let mut values = rest.iter().enumerate().filter(|(_, t)| !matches!(t, Tok::Sp));
        match values.next() {
            Some((_, Tok::Str(_))) => {}
            Some((_, Tok::W(url))) if url.get(..4).is_some_and(|prefix| prefix.eq_ignore_ascii_case("url(")) => {
                if !url.ends_with(')') {
                    loop {
                        match values.next() {
                            Some((_, Tok::W(s))) if s.ends_with(')') => break,
                            Some((_, Tok::P('{' | '}'))) | None => return &[],
                            _ => {}
                        }
                    }
                }
            }
            _ => return &[],
        }
        // Optional comma-separated media names.
        let mut next = values.next();
        while matches!(next, Some((_, Tok::W(_)))) {
            next = values.next();
            if !matches!(next, Some((_, Tok::P(',')))) {
                break;
            }
            next = values.next();
            if !matches!(next, Some((_, Tok::W(_)))) {
                return &[];
            }
        }
        let Some((end, Tok::P(';'))) = next else {
            return &[];
        };
        input = &rest[end + 1..];
    }
}

// Index declarations once. Even an irrelevant rule must be checked for
// malformed selectors, which terminate the entire sheet in Qt.
fn rules(toks: &[Tok], complete: bool) -> Vec<Rule> {
    let mut rules = Vec::new();
    let mut index = |selector, body: std::ops::Range<usize>| {
        let properties = declarations(&toks[body.clone()]).fold(0, |bits, (key, _)| bits | property_kind(key));
        if properties != 0 {
            rules.push(Rule {
                selector,
                body,
                properties,
            });
        }
    };
    if !toks.iter().any(|t| matches!(t, Tok::P('{'))) {
        if complete {
            index(None, 0..toks.len());
        }
        return rules;
    }
    let mut i = toks.len() - after_preamble(toks).len();
    'rules: while let Some(open) = toks[i..].iter().position(|t| matches!(t, Tok::P('{'))).map(|p| p + i) {
        let at_rule =
            matches!(toks[i..open].iter().find(|t| !matches!(t,Tok::Sp)),Some(Tok::W(word)) if word.starts_with('@'));
        let mut depth = 1;
        let mut j = open + 1;
        while j < toks.len() && depth > 0 {
            match toks[j] {
                Tok::P('{') if !at_rule => break 'rules,
                Tok::P('{') => depth += 1,
                Tok::P('}') => depth -= 1,
                _ => {}
            }
            j += 1;
        }
        if depth > 0 {
            break;
        }
        if at_rule {
            i = j;
            continue;
        }
        let validation = Target {
            chain: &[],
            states: &[],
        };
        if selectors::specificity(&toks[i..open], &validation).is_err() {
            break;
        }
        index(Some(i..open), open + 1..j - 1);
        i = j;
    }
    rules
}

/// The declarations that reach the widget, the weakest first.
fn cascade<'a>(sheet: &'a Sheet, kind: u8, target: &Target<'_>) -> Vec<(&'a str, Vec<&'a Tok>)> {
    let mut blocks = Vec::new();
    for rule in &sheet.rules {
        if rule.properties & kind == 0 {
            continue;
        }
        let body = &sheet.toks[rule.body.clone()];
        let Some(selector) = &rule.selector else {
            return declarations(body).collect();
        };
        if let Ok(Some(weight)) = selectors::specificity(&sheet.toks[selector.clone()], target) {
            blocks.push((weight, body));
        }
    }
    // Stable, so the later of two equal rules stays later.
    blocks.sort_by_key(|(weight, _)| *weight);
    blocks.into_iter().flat_map(|(_, block)| declarations(block)).collect()
}

pub(crate) fn dock_title(sheet: &str, profile: &str, name: &str, floating: bool) -> Option<String> {
    let chain = super::ancestry::dock_nodes(profile, name, floating);
    property(
        &Sheet::parse(sheet),
        "qproperty-windowTitle",
        &Target {
            chain: &chain,
            states: &[],
        },
        quoted,
    )
}

/// The last value of `name` that `read` accepts, in cascade order.
fn property<T>(sheet: &Sheet, name: &str, target: &Target<'_>, read: impl Fn(&[&Tok]) -> Option<T>) -> Option<T> {
    cascade(sheet, property_kind(name), target)
        .into_iter()
        .filter(|(property, _)| property.eq_ignore_ascii_case(name))
        .filter_map(|(_, value)| read(&value))
        .next_back()
}

/// Index just past the quoted string or comment starting at `i`, or `i`
/// when none starts there.
fn past_quote_or_comment(sheet: &[char], i: usize) -> usize {
    let c = sheet[i];
    if c == '"' || c == '\'' {
        let mut j = i + 1;
        while j < sheet.len() && sheet[j] != c {
            j += if sheet[j] == '\\' { 2 } else { 1 };
        }
        return (j + 1).min(sheet.len());
    }
    if c == '/' && sheet.get(i + 1) == Some(&'*') {
        return sheet[i + 2..]
            .windows(2)
            .position(|pair| pair == ['*', '/'])
            .map_or(sheet.len(), |at| i + 2 + at + 2);
    }
    i
}

/// The end of the `background-image` declaration starting at `i`, or `i`
/// when none starts there. A url() may hold a `;` of its own.
fn past_background_image(sheet: &[char], i: usize) -> usize {
    const PROPERTY: &str = "background-image";
    let named = sheet.len() - i >= PROPERTY.len()
        && sheet[i..]
            .iter()
            .zip(PROPERTY.chars())
            .all(|(c, p)| c.to_lowercase().eq([p]));
    if !named {
        return i;
    }
    let mut j = i + PROPERTY.len();
    while j < sheet.len() && sheet[j].is_whitespace() {
        j += 1;
    }
    if sheet.get(j) != Some(&':') {
        return i;
    }
    let mut parentheses = 0;
    j += 1;
    while j < sheet.len() {
        let skipped = past_quote_or_comment(sheet, j);
        if skipped != j {
            j = skipped;
            continue;
        }
        match sheet[j] {
            '(' => parentheses += 1,
            ')' if parentheses > 0 => parentheses -= 1,
            ';' if parentheses == 0 => return j + 1,
            '}' if parentheses == 0 => return j,
            _ => {}
        }
        j += 1;
    }
    j
}

/// The sheet without the background-image declarations outside its rules,
/// as Mudlet's resetBackgroundImage leaves it. Comments, quoted strings and
/// a url()'s contents hold no declarations; one starts the sheet or follows
/// a `;` or a rule's `}`, so a selector naming the property is not one.
pub(crate) fn without_background_image(sheet: &str) -> String {
    let sheet: Vec<char> = sheet.chars().collect();
    let mut result = String::new();
    let mut copied = 0;
    let mut braces = 0;
    let mut parentheses = 0;
    let mut can_start = true;
    let mut i = 0;
    while i < sheet.len() {
        let skipped = past_quote_or_comment(&sheet, i);
        if skipped != i {
            if sheet[i] != '/' {
                can_start = false;
            }
            i = skipped;
            continue;
        }
        let c = sheet[i];
        if c == '(' {
            parentheses += 1;
        } else if c == ')' && parentheses > 0 {
            parentheses -= 1;
        }
        if parentheses > 0 {
            i += 1;
            continue;
        }
        if braces == 0 && can_start {
            let end = past_background_image(&sheet, i);
            if end != i {
                result.extend(&sheet[copied..i]);
                copied = end;
                i = end;
                continue;
            }
        }
        if c == '{' {
            braces += 1;
        } else if c == '}' && braces > 0 {
            braces -= 1;
        }
        if !c.is_whitespace() {
            can_start = c == ';' || c == '}';
        }
        i += 1;
    }
    result.extend(&sheet[copied..]);
    result
}

/// The sheet with every `background-color` declaration set to this colour,
/// or with one added on a line of its own. Mudlet matches
/// `(?<![-\w])background-color\s*:[^;]*;`, so selection-background-color
/// and a last declaration without its `;` are passed over.
pub(crate) fn with_background_color(sheet: &str, [r, g, b, a]: [u8; 4]) -> String {
    const PROPERTY: &str = "background-color";
    let color = format!("background-color: rgba({r}, {g}, {b}, {a});");
    let mut result = String::new();
    let mut rest = sheet;
    let mut found = false;
    while let Some(at) = rest.find(PROPERTY) {
        let (head, tail) = rest.split_at(at);
        let after = &tail[PROPERTY.len()..];
        let joined = result
            .chars()
            .chain(head.chars())
            .next_back()
            .is_some_and(|c| c == '-' || c == '_' || c.is_ascii_alphanumeric());
        let value = after.trim_start_matches([' ', '\t', '\n', '\x0b', '\x0c', '\r']);
        let end = value.strip_prefix(':').and_then(|v| v.find(';').map(|n| &v[n + 1..]));
        result.push_str(head);
        match end {
            Some(end) if !joined => {
                result.push_str(&color);
                rest = end;
                found = true;
            }
            _ => {
                result.push_str(PROPERTY);
                rest = after;
            }
        }
    }
    result.push_str(rest);
    if !found {
        if !result.is_empty() && !result.ends_with('\n') {
            result.push('\n');
        }
        result.push_str(&color);
    }
    result
}
