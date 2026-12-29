use super::super::{LineInput, Regex};
use super::*;

/// A small repeatable generator, so that a failure comes back.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % sides as u64) as usize
    }

    fn pick<'a>(&mut self, from: &[&'a str]) -> &'a str {
        from[self.roll(from.len())]
    }
}

#[test]
fn text_of_known_patterns() {
    for (pattern, text) in [
        (
            r"^The (\w+) number 7 hits you for (\d+) points",
            " number 7 hits you for ",
        ),
        (r"^You (?:hit|miss) the goblin\.$", " the goblin."),
        (r"(a long capture) x", "a long capture"),
        (r"(a long capture)? x", " x"),
        (r"(a long capture)* x", " x"),
        (r"(a long capture){0,1} x", " x"),
        (r"(a long capture)+ x", "a long capture"),
        ("abcdé?f", "abcd"),
        ("abcdé*f", "abcd"),
        ("abcdé{0,2}f", "abcd"),
        ("abcdé+f", "abcdé"),
        ("ab.cdef", "cdef"),
        (r"ab\dcdef", "cdef"),
        (r"ab\[cd\]", "ab[cd]"),
        ("one|another", ""),
        ("(?:one|another) x", " x"),
        ("(?=lookahead)look", "look"),
        ("(?!lookahead)look", "look"),
        ("(?<=lookbehind)x", "x"),
        ("(?<!lookbehind)x", "x"),
        ("(?<name>value)x", "value"),
        ("(?P<name>value)x", "value"),
        ("[]abcd(]xy", "xy"),
        ("[^]abcd(]xy", "xy"),
        (r"[\]abcd(]xy", "xy"),
        ("[[:alpha:]abcd(]xy", "xy"),
        ("[[:alpha]xyz", "xyz"),
    ] {
        Regex::new(pattern).unwrap();
        assert_eq!(regex_text(pattern).as_deref(), Some(text), "{pattern}");
    }
}

#[test]
fn unknown_syntax_is_always_tried() {
    for pattern in [
        "(?i)goblin",
        "(?i:goblin)",
        "(?x) gob lin",
        "(*UCP)goblin",
        "(*ACCEPT)goblin",
        "(goblin(*ACCEPT))",
        "(?#comment)goblin",
        "(?|goblin)",
        "(?>goblin)",
        "(?*goblin)goblin",
        "(?<*goblin)x",
        "(?<*[>]goblin)x",
        "[[:<:]]goblin",
        "goblin[[:>:]]",
        "(?'name'goblin)",
        "(a)?(?(1)goblin|x)",
        r"\Qgoblin?\E*",
        r"[\Q]\E]goblin",
        r"[\c]]goblin",
        r"\x41goblin",
        r"(a)\1goblin",
        r"\p{L}goblin",
        r"\Kgoblin",
        "goblin{x}",
        "goblin{",
    ] {
        Regex::new(pattern).unwrap();
        assert_eq!(regex_text(pattern), None, "{pattern}");
    }
}

/// Every text that PCRE2 matches has to hold what was found in the pattern.
#[test]
fn text_is_in_whatever_pcre2_matches() {
    const PARTS: &[&str] = &[
        "a",
        "b",
        "ab",
        "ba",
        "aab",
        "é",
        "(",
        "(",
        "(?:",
        "(?=",
        "(?!",
        "(?<=",
        "(?<!",
        "(?<n>",
        "(?*",
        "(?<*",
        "[>]",
        "[[:<:]]",
        "[[:>:]]",
        ")",
        ")",
        ")",
        "|",
        "?",
        "*",
        "+",
        "+?",
        "??",
        "{0}",
        "{0,1}",
        "{2}",
        "{,1}",
        "{",
        "}",
        "[ab]",
        "[^a]",
        "[]a]",
        "[^]a]",
        "[",
        "]",
        "[[:alpha:]]",
        "[[:x]",
        ".",
        "^",
        "$",
        r"\w",
        r"\b",
        r"\(",
        r"\[",
        r"\]",
        r"\)",
        r"\\",
        r"\",
        ":",
        "-",
    ];
    const TEXT: &[&str] = &["a", "b", "ab", "é", "(", ")", "[", "]", ":", "x", "{", "}", "-", r"\"];
    let mut dice = Dice(0x5EED);
    let (mut told, mut matched) = (0, 0);
    for _ in 0..60_000 {
        let pattern: String = (0..1 + dice.roll(9)).map(|_| dice.pick(PARTS)).collect();
        let Some(text) = regex_text(&pattern).filter(|text| !text.is_empty()) else {
            continue;
        };
        let Ok(regex) = Regex::new(&pattern) else { continue };
        told += 1;
        for _ in 0..12 {
            let line: String = (0..dice.roll(9)).map(|_| dice.pick(TEXT)).collect();
            if regex.captures(&line, false).is_some() {
                matched += 1;
                assert!(line.contains(&text), "{pattern:?} matches {line:?} without {text:?}");
            }
        }
    }
    assert!(told > 5_000 && matched > 5_000, "{told} {matched}");
}

fn line(text: &str) -> LineInput<'_> {
    LineInput {
        regex_text: None,
        text,
        is_prompt: false,
        style: None,
    }
}

#[test]
fn files_new_triggers_and_forgets_old_ones() {
    let mut triggers = Triggers::new();
    let mut index = TriggerIndex::default();
    let add = |triggers: &mut Triggers, parent, patterns| {
        let data = Trigger {
            patterns,
            ..Trigger::default()
        };
        triggers.add(None, parent, true, data).unwrap()
    };
    let text = |text: &str| Pattern::Substring(text.into());
    let group = add(&mut triggers, None, vec![]);
    let short = add(&mut triggers, Some(group), vec![text("orc")]);
    let either = add(&mut triggers, None, vec![text("goblin"), text("orc")]);
    let both = add(
        &mut triggers,
        None,
        vec![text("goblin"), text(""), Pattern::BeginOfLine("dragon".into())],
    );
    let blank = add(&mut triggers, None, vec![text("\n")]);
    index.sync(&triggers);
    assert_eq!(index.always(None), [group, either, blank]);
    assert_eq!(index.always(Some(group)), [short]);
    assert_eq!(index.candidates("a goblin"), [both]);
    assert_eq!(index.candidates("dragon dragon"), [both]);
    assert!(index.candidates("gob").is_empty());

    for n in 0..2_000 {
        let id = add(&mut triggers, None, vec![text(&format!("number {n}!"))]);
        index.sync(&triggers);
        assert_eq!(index.newest(), id);
        let found = index.candidates(&format!("a number {n}!"));
        assert!(found.contains(&id));
        assert!(triggers
            .get(id)
            .unwrap()
            .data
            .matches(line(&format!("a number {n}!")))
            .is_some());
        triggers.remove(id);
        assert!(index.filed <= 2 * triggers.len() + 260, "{}", index.filed);
    }
    assert_eq!(index.always(None), [group, either, blank]);
    assert_eq!(index.candidates("a goblin"), [both]);
}
