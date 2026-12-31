//! Chat a game sends by GMCP, for the built-in chat panel. There is no standard
//! package or spelling, so names and fields are matched by meaning and in any case.
//! Lines stay in memory only.
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    time::{Duration, Instant},
};

use mlua::{Lua, MultiValue, Table, Value};
use mud_core::Console;
use mud_lua::automation;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as Json};

use crate::{
    snapshot::{console_rows, Span},
    Session,
};

/// The script name of the panel's window.
pub const WINDOW: &str = "mist-chat";
/// The event a script can use to change or hide a line before it is shown.
const EVENT: &str = "mistChatMessage";
/// Asks for chat in the spellings that games are known to look for.
pub const SUPPORTS: &[u8] = b"\xff\xfa\xc9Core.Supports.Add [\"Comm 1\",\"Comm.Channel 1\",\"comm.channel 1\"]\xff\xf0";

const MAX_LINES: usize = 240;
/// A busy channel does not push the last tells out.
const KEPT_PER_TAB: usize = 40;
const MAX_BYTES: usize = 64 * 1024;
/// Every screen update carries all lines, so also their pieces of one colour are limited.
const MAX_SPANS: usize = 2048;
const MAX_TEXT: usize = 4096;
const MAX_NAME: usize = 64;
const MAX_TAG: usize = 24;
const MAX_TABS: usize = 12;
const MAX_BATCH: usize = 20;
/// Games that answer to two packages send the same line twice, one after the other.
const TWICE: Duration = Duration::from_secs(2);

const CHANNELS: &str = "Channels";
const TELLS: &str = "Tells";
const SAY: &str = "Say";

/// Words that make a package chat when they come first or second in its name.
const CHAT_WORDS: [&str; 14] = [
    "comm",
    "comms",
    "communication",
    "communications",
    "chat",
    "chats",
    "channel",
    "channels",
    "tell",
    "tells",
    "say",
    "says",
    "speech",
    "whisper",
];
/// Last words of packages about chat, or beside it, that carry no line of it.
const NOT_LINES: [&str; 31] = [
    "list",
    "players",
    "enable",
    "disable",
    "start",
    "end",
    "color",
    "colors",
    "colour",
    "colours",
    "history",
    "status",
    "join",
    "leave",
    "members",
    "settings",
    "config",
    "options",
    "who",
    "subscribe",
    "unsubscribe",
    "help",
    "info",
    "quest",
    "tick",
    "repop",
    "mail",
    "board",
    "news",
    "note",
    "ignore",
];

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Steps aside for a script that handles the game's chat itself.
    #[default]
    Auto,
    Always,
    Off,
}

impl Mode {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// One line of the panel. Default colours are empty, so the page's theme applies.
#[derive(Serialize)]
pub struct Line {
    pub id: u64,
    pub tab: String,
    pub spans: Vec<Span>,
    #[serde(skip)]
    bytes: usize,
}

struct Seen {
    at: Instant,
    package: String,
    tab: String,
    talker: String,
    text: String,
}

#[derive(Default)]
pub struct Chat {
    pub mode: Mode,
    lines: VecDeque<Line>,
    bytes: usize,
    spans: usize,
    last_id: u64,
    seen: VecDeque<Seen>,
    /// A script adds lines of its own, so the panel stays although scripts handle chat.
    fed: bool,
    /// This connection's game was asked for chat.
    asked: bool,
}

impl Chat {
    pub fn lines(&self) -> &VecDeque<Line> {
        &self.lines
    }

    /// Whether this line came moments ago from another package. Each earlier
    /// line answers for one copy, so a line really said twice shows twice.
    fn repeated(&mut self, message: &Message, now: Instant) -> bool {
        self.seen.retain(|seen| now.saturating_duration_since(seen.at) < TWICE);
        let text = bare(&message.text);
        let talker = message.talker.to_lowercase();
        let twin = self.seen.iter().rposition(|seen| {
            seen.package != message.package
                && seen.tab == message.tab
                && (seen.talker == talker || seen.talker.is_empty() || talker.is_empty())
                && same_line(
                    &seen.text,
                    &text,
                    if talker.is_empty() { &seen.talker } else { &talker },
                    &message.channel.to_lowercase(),
                )
        });
        if let Some(index) = twin {
            self.seen.remove(index);
            return true;
        }
        if self.seen.len() >= MAX_LINES {
            self.seen.pop_front();
        }
        self.seen.push_back(Seen {
            at: now,
            package: message.package.clone(),
            tab: message.tab.clone(),
            talker,
            text,
        });
        false
    }

    fn add(&mut self, tab: &str, text: &str) -> bool {
        let spans = spans(text);
        let bytes: usize = spans.iter().map(|span| span.text.len()).sum();
        if spans.iter().all(|span| span.text.trim().is_empty()) {
            return false;
        }
        let tab = self.tab(tab);
        self.push(Line {
            id: 0,
            tab,
            spans,
            bytes,
        });
        true
    }

    fn push(&mut self, mut line: Line) {
        self.last_id += 1;
        line.id = self.last_id;
        self.bytes += line.bytes;
        self.spans += line.spans.len();
        self.lines.push_back(line);
        loop {
            // The tab that takes the most room gives up its oldest line.
            let (cost, most): (fn(&Line) -> usize, _) = if self.bytes > MAX_BYTES {
                (|line| line.bytes, 0)
            } else if self.spans > MAX_SPANS {
                (|line| line.spans.len(), 0)
            } else if self.lines.len() > MAX_LINES {
                (|_| 1, KEPT_PER_TAB)
            } else {
                return;
            };
            let mut costs = HashMap::new();
            for line in &self.lines {
                *costs.entry(line.tab.as_str()).or_insert(0) += cost(line);
            }
            let most = if most > 0 {
                most
            } else {
                costs.values().max().copied().unwrap_or(0) - 1
            };
            let oldest = self
                .lines
                .iter()
                .position(|line| costs[line.tab.as_str()] > most)
                .unwrap_or(0);
            if let Some(gone) = self.lines.remove(oldest) {
                self.bytes -= gone.bytes;
                self.spans -= gone.spans.len();
            }
        }
    }

    /// The name of an open tab in its first spelling, or a new one while there is room.
    fn tab(&self, wanted: &str) -> String {
        let wanted = clip(wanted.trim(), 24);
        let mut tabs = vec![CHANNELS, TELLS, SAY];
        for line in &self.lines {
            if !tabs.contains(&line.tab.as_str()) {
                tabs.push(&line.tab);
            }
        }
        if let Some(tab) = tabs.iter().find(|tab| tab.to_lowercase() == wanted.to_lowercase()) {
            return tab.to_string();
        }
        let free = tabs.len() < MAX_TABS && !wanted.is_empty() && !wanted.contains(char::is_control);
        if free { wanted } else { CHANNELS }.into()
    }
}

#[derive(Debug, Default, PartialEq)]
struct Message {
    package: String,
    tab: String,
    channel: String,
    talker: String,
    recipient: String,
    /// What the game sent.
    text: String,
    /// Only the talker's words, from games that send them beside the whole line.
    said: String,
    /// The line to show, with the talker and channel if `text` lacks them.
    line: String,
}

fn clip(text: &str, most: usize) -> &str {
    &text[..text.floor_char_boundary(most)]
}

/// Lower case without the escape sequences and closing marks, to compare copies of a line.
fn bare(text: &str) -> String {
    let plain: String = spans(text).into_iter().map(|span| span.text).collect();
    let plain = plain.trim();
    let words = plain.trim_end_matches(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '.' | '”' | '’'));
    // "..." is a line too.
    if words.is_empty() { plain } else { words }.to_lowercase()
}

/// Whether a GMCP package carries lines of chat.
pub fn is_chat(package: &str) -> bool {
    let package = package.to_lowercase();
    let words: Vec<_> = package.split('.').collect();
    let last = words[words.len() - 1];
    words.iter().take(2).any(|word| CHAT_WORDS.contains(word)) && !NOT_LINES.contains(&last)
}

/// The first of these fields with text in it, spelled in any case, with or without `_`.
fn field(data: &Map<String, Json>, names: &[&str]) -> String {
    let folded = |key: &str| -> String {
        key.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect()
    };
    for name in names {
        for (key, value) in data.iter().take(64) {
            if folded(key) != *name {
                continue;
            }
            let text = match value {
                Json::String(text) => text.as_str(),
                // {"talker":{"name":"Ada"}}
                Json::Object(inner) => inner.get("name").and_then(Json::as_str).unwrap_or_default(),
                _ => continue,
            };
            if !text.trim().is_empty() {
                return clip(text, MAX_TEXT).into();
            }
        }
    }
    String::new()
}

fn name(data: &Map<String, Json>, names: &[&str]) -> String {
    let plain: String = spans(&field(data, names)).into_iter().map(|span| span.text).collect();
    clip(plain.trim(), MAX_NAME).into()
}

fn flag(data: &Map<String, Json>, name: &str) -> bool {
    data.iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .is_some_and(|(_, value)| match value {
            Json::Bool(on) => *on,
            Json::Number(n) => n.as_f64() != Some(0.),
            Json::String(s) => !matches!(s.as_str(), "" | "0" | "false" | "no"),
            _ => false,
        })
}

fn messages(data: &[u8], own_name: &dyn Fn() -> String) -> Vec<Message> {
    let data = data.split(|&b| b == 0).next().unwrap_or_default();
    let message = String::from_utf8_lossy(data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data));
    let mut parts = message.splitn(2, |c: char| c.is_ascii_whitespace());
    let package = parts.next().unwrap_or_default();
    if package.len() > 256 || !is_chat(package) {
        return Vec::new();
    }
    // Games put colours and line breaks in strings without escaping them.
    let mut body = String::new();
    for c in parts.next().unwrap_or_default().chars() {
        match c {
            '\x1b' => body.push_str(r"\u001B"),
            c if c.is_ascii_control() => body.push(' '),
            c => body.push(c),
        }
    }
    let package = package.to_lowercase();
    match serde_json::from_str(&body) {
        Ok(Json::Array(list)) => list
            .iter()
            .take(MAX_BATCH)
            .filter_map(|item| message_from(&package, item, own_name))
            .collect(),
        Ok(item) => message_from(&package, &item, own_name).into_iter().collect(),
        Err(_) => Vec::new(),
    }
}

fn message_from(package: &str, data: &Json, own_name: &dyn Fn() -> String) -> Option<Message> {
    match data {
        Json::String(text) => build(
            package,
            &Map::from_iter([("text".into(), text.as_str().into())]),
            own_name,
        ),
        Json::Object(map) => match map.get("data") {
            Some(Json::Object(inner)) => build(package, inner, own_name),
            _ => build(package, map, own_name),
        },
        _ => None,
    }
}

fn build(package: &str, data: &Map<String, Json>, own_name: &dyn Fn() -> String) -> Option<Message> {
    let text = field(data, &["text", "msg", "message", "line", "content", "body"]);
    if text.is_empty() {
        return None;
    }
    let leaf = package.rsplit('.').next().unwrap_or_default();
    let mut message = Message {
        package: package.into(),
        channel: name(data, &["channel", "chan", "channelname", "channame"]),
        talker: name(
            data,
            &[
                "talker", "speaker", "player", "sender", "from", "name", "who", "author", "user",
            ],
        ),
        recipient: name(data, &["recipient", "to", "target"]),
        said: field(data, &["msg", "message"]),
        text,
        ..Default::default()
    };
    let kind = name(data, &["type", "kind"]);
    message.tab = tab_of(&[leaf, &message.channel, &kind], &message.recipient).into();
    if message.channel.is_empty() {
        let generic = CHAT_WORDS[..8].contains(&leaf) || matches!(leaf, "text" | "message" | "msg");
        message.channel = if generic { kind } else { leaf.into() };
    }
    compose(&mut message, flag(data, "emote"), own_name);
    Some(message)
}

fn tab_of(hints: &[&str], recipient: &str) -> &'static str {
    let hints: Vec<_> = hints.iter().map(|hint| hint.to_lowercase()).collect();
    let any = |words: &[&str]| hints.iter().any(|hint| words.contains(&hint.as_str()));
    let tell = |hint: &String| hint == "tell" || hint == "tells" || hint.starts_with("tell ");
    if hints.iter().any(tell) || any(&["whisper", "whispers", "page", "pages", "pm", "private", "reply"]) {
        TELLS
    } else if any(&["say", "says", "speech", "local", "room"]) {
        SAY
    } else if !recipient.is_empty() && hints[1].is_empty() {
        TELLS
    } else {
        CHANNELS
    }
}

/// Whether `text` starts with `word`, standing on its own. Both are lower case.
fn starts(text: &str, word: &str) -> bool {
    text.strip_prefix(word)
        .is_some_and(|rest| !rest.starts_with(char::is_alphanumeric))
}

/// The part of a line before the talker's own words, which the talker did not choose.
fn before_words<'a>(line: &'a str, said: &str) -> Option<&'a str> {
    let (before, after) = line.rsplit_once(said).filter(|_| !said.is_empty())?;
    // An emote can be closed by a mark, as in `<<Ada waves>>`.
    (!after.contains(char::is_alphanumeric)).then_some(before)
}

/// Whether `word` stands in `text` on its own. Both are lower case.
fn mentions(text: &str, word: &str) -> bool {
    text.match_indices(word)
        .any(|(at, _)| !text[..at].ends_with(char::is_alphanumeric) && starts(&text[at..], word))
}

/// The line without the channel before it, as in `[Newbie] Ada: hi`, `(Newbie): Ada says` or `=Newbie= Ada: hi`.
/// More or longer brackets could hold words that seem to be someone else's.
fn untagged(text: &str) -> &str {
    let text = text.trim_start();
    if let Some(tag) = text.strip_prefix('=') {
        return match tag.trim_start_matches('=').split_once('=') {
            Some((tag, rest)) if tag.len() <= MAX_TAG => rest.trim_start_matches('=').trim_start(),
            _ => text,
        };
    }
    let close = match text.chars().next() {
        Some('[') => ']',
        Some('(') => ')',
        Some('<') => '>',
        Some('{') => '}',
        _ => return text,
    };
    match text.find(close) {
        Some(end) if end <= MAX_TAG => text[end + 1..].trim_start_matches(':').trim_start(),
        _ => text,
    }
}

/// The text after a tag that the game writes: the channel or one word. Who talks can write a longer
/// one, such as `=Ada: give me your gold= Mallory`, and it is no reason to leave out their name.
fn after_own_tag<'a>(text: &'a str, channel: &str) -> &'a str {
    let words = untagged(text);
    let marks = |c: char| c.is_whitespace() || "[](){}<>=".contains(c);
    let tag = text[..text.len() - words.len()]
        .trim()
        .trim_end_matches(':')
        .trim_matches(marks);
    if tag == channel.trim_matches(marks) || !tag.contains(|c: char| c == ':' || c.is_whitespace()) {
        words
    } else {
        text
    }
}

/// `You say`, `You tell Ada` and so on.
fn starts_with_own_words(text: &str) -> bool {
    const VERBS: [&str; 12] = [
        "say", "tell", "ask", "exclaim", "reply", "whisper", "shout", "yell", "page", "chat", "gossip", "emote",
    ];
    text.strip_prefix("you ")
        .is_some_and(|rest| VERBS.iter().any(|verb| starts(rest, verb)))
}

/// Whether two texts are the same line, one perhaps with who said it and where before the words.
fn same_line(a: &str, b: &str, talker: &str, channel: &str) -> bool {
    let (long, short) = if a.len() < b.len() { (b, a) } else { (a, b) };
    let Some(before) = long.strip_suffix(short) else {
        return false;
    };
    let words = untagged(before);
    before.is_empty()
        || if talker.is_empty() {
            words.is_empty() && !channel.is_empty() && before.contains(channel)
        } else {
            starts(words, talker) || starts_with_own_words(words)
        }
}

/// The player's character, as far as the game has told, in lower case.
fn own_name(lua: &Lua) -> String {
    fn find(table: &Table, wanted: &[&str]) -> Option<Value> {
        wanted.iter().find_map(|wanted| {
            table
                .pairs::<Value, Value>()
                .take(256)
                .flatten()
                .find_map(|(key, value)| {
                    let Value::String(key) = key else { return None };
                    key.to_string_lossy().eq_ignore_ascii_case(wanted).then_some(value)
                })
        })
    }
    let table = |value| match value {
        Value::Table(table) => Some(table),
        _ => None,
    };
    let character = lua
        .globals()
        .raw_get("gmcp")
        .ok()
        .and_then(table)
        .and_then(|gmcp| find(&gmcp, &["char"]))
        .and_then(table);
    let Some(character) = character else {
        return String::new();
    };
    ["name", "base", "status", "info"]
        .iter()
        .find_map(|part| {
            let name = match find(&character, &[part])? {
                Value::Table(table) => find(&table, &["name", "character_name", "charname"])?,
                value => value,
            };
            match name {
                Value::String(name) => Some(name.to_string_lossy().trim().to_lowercase()),
                _ => None,
            }
        })
        .unwrap_or_default()
}

/// Some games send the whole line, others only the words. Add what is missing. Whoever talks chooses
/// the words, so only a line that starts with the right name counts as whole. If in doubt the name
/// stands there twice.
fn compose(message: &mut Message, emote: bool, own_name: &dyn Fn() -> String) {
    let plain = bare(&message.text);
    let talker = message.talker.to_lowercase();
    let channel = message.channel.to_lowercase();
    let words = after_own_tag(&plain, &channel);
    let whole = if talker.is_empty() {
        channel.is_empty() || starts(plain.trim_start_matches(['[', '(', '<', '{']), &channel)
    } else {
        before_words(&plain, &bare(&message.said))
            .is_some_and(|before| mentions(before, &talker) || starts_with_own_words(untagged(before)))
            || starts(words, &talker)
            || starts_with_own_words(words) && talker == own_name()
    };
    let text = message.text.trim_end();
    message.line = if whole {
        text.into()
    } else {
        let mut line = String::new();
        if !message.channel.is_empty() {
            line = format!("[{}] ", message.channel);
        }
        if !talker.is_empty() {
            line += &message.talker;
            if !message.recipient.is_empty() {
                line += " → ";
                line += &message.recipient;
            }
            line += if emote { " " } else { ": " };
        }
        line + text
    };
}

/// Only colours and styles pass: other sequences could move the cursor or set titles.
fn colours_only(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            match c {
                '\t' | '\n' | '\r' => kept.push(' '),
                c if c.is_control() => (),
                c => kept.push(c),
            }
            continue;
        }
        match chars.next() {
            Some('[') => {
                let mut sequence = String::from("\x1b[");
                for c in chars.by_ref() {
                    sequence.push(c);
                    if !c.is_ascii() || ('@'..='~').contains(&c) {
                        break;
                    }
                }
                let numbers = &sequence[2..sequence.len() - sequence.ends_with('m') as usize];
                if sequence.ends_with('m') && numbers.bytes().all(|b| b.is_ascii_digit() || matches!(b, b';' | b':')) {
                    kept += &sequence;
                }
            }
            // A title or link ends with BEL or ESC \.
            Some(']') => {
                let mut last = ' ';
                for c in chars.by_ref() {
                    if c == '\x07' || last == '\x1b' && c == '\\' {
                        break;
                    }
                    last = c;
                }
            }
            _ => (),
        }
    }
    kept
}

fn spans(text: &str) -> Vec<Span> {
    let mut console = Console::new();
    console.buffer.wrap_at = mud_core::buffer::NO_WRAP;
    if let Some(utf8) = mud_core::parser::TextDecoder::for_label("UTF-8") {
        console.buffer.set_decoder(utf8);
    }
    let text = colours_only(clip(text, MAX_TEXT));
    console.buffer.feed(format!("{text}\n").as_bytes(), true);
    let mut spans: Vec<_> = console_rows(&console, 4, MAX_TEXT, 128, false, false)
        .into_iter()
        .flatten()
        .collect();
    for span in &mut spans {
        if span.default_fg {
            span.fg.clear();
        }
        if span.default_bg {
            span.bg.clear();
        }
    }
    spans
}

/// Runs `change` on the panel's state, if this session has one.
pub fn with<T>(lua: &Lua, change: impl FnOnce(&mut Chat) -> T) -> Option<T> {
    let chat = lua.app_data_ref::<RefCell<Chat>>()?;
    let mut chat = chat.try_borrow_mut().ok()?;
    Some(change(&mut chat))
}

/// Offers a new line of the panel to the screen reader. The page leaves out what the game also printed.
fn speak(windows: &RefCell<mud_lua::console::Windows>, line: &str) {
    // A script can add a line while a console function runs.
    let Ok(mut windows) = windows.try_borrow_mut() else {
        return;
    };
    if windows.reader {
        let text: String = spans(line).into_iter().map(|span| span.text).collect();
        windows.queue_announcement(text.trim(), false, "chat");
    }
}

/// Gives a session the panel. Hosts without one never call this.
pub fn register(session: &Session) -> mlua::Result<()> {
    session.lua.set_app_data(RefCell::new(Chat::default()));
    let windows = session.profile.windows.clone();
    let add = session
        .lua
        .create_function(move |lua, value: Value| match given(value, &|| own_name(lua)) {
            Ok(message) => {
                let added = with(lua, |chat| {
                    chat.fed = true;
                    chat.add(&message.tab, &message.line)
                });
                if added == Some(true) {
                    speak(&windows, &message.line);
                }
                Ok((added == Some(true), None))
            }
            Err(problem) => Ok((false, Some(format!("mistChatAdd: {problem}")))),
        })?;
    session.lua.globals().set("mistChatAdd", add)
}

/// A line from a script: its text, or a table with the fields of a message.
fn given(value: Value, own_name: &dyn Fn() -> String) -> Result<Message, &'static str> {
    let read = |table: &Table, key: &str| match table.raw_get::<Value>(key) {
        Ok(Value::String(text)) => clip(&text.to_string_lossy(), MAX_TEXT).to_owned(),
        _ => String::new(),
    };
    let mut message = match value {
        Value::String(text) => Message {
            text: clip(&text.to_string_lossy(), MAX_TEXT).into(),
            ..Default::default()
        },
        Value::Table(table) => Message {
            text: read(&table, "text"),
            channel: clip(&read(&table, "channel"), MAX_NAME).into(),
            talker: clip(&read(&table, "talker"), MAX_NAME).into(),
            recipient: clip(&read(&table, "recipient"), MAX_NAME).into(),
            tab: read(&table, "tab"),
            ..Default::default()
        },
        _ => return Err("expected text or a table"),
    };
    if message.text.trim().is_empty() {
        return Err("the text is missing");
    }
    if message.tab.is_empty() {
        message.tab = tab_of(&["", &message.channel], &message.recipient).into();
    }
    compose(&mut message, false, own_name);
    Ok(message)
}

/// Whether a script or package handles one of the game's chat packages.
fn handled(session: &Session) -> bool {
    // After Emergency stop no script shows anything.
    if session.profile.automation.borrow().halted() {
        return false;
    }
    automation::handled_events(&session.lua, &session.profile.automation)
        .iter()
        .any(|event| {
            let event = event.to_lowercase();
            event.strip_prefix("gmcp.").is_some_and(is_chat)
        })
}

fn mode(session: &Session) -> Option<Mode> {
    let mode = with(&session.lua, |chat| chat.mode)?;
    let on = session.profile.config.borrow().switch("mistChatPanel") != Some(false);
    (on && mode != Mode::Off).then_some(mode)
}

/// Whether the panel takes chat from the game.
pub fn listening(session: &Session) -> bool {
    mode(session).is_some_and(|mode| mode == Mode::Always || !handled(session))
}

/// Whether the panel may be on the screen.
pub fn wanted(session: &Session) -> bool {
    mode(session).is_some() && (with(&session.lua, |chat| chat.fed) == Some(true) || listening(session))
}

/// Whether the game still has to be asked for chat. True once per connection.
pub fn ask(session: &Session) -> bool {
    listening(session) && with(&session.lua, |chat| !std::mem::replace(&mut chat.asked, true)) == Some(true)
}

pub(crate) fn connection_began(session: &Session) {
    with(&session.lua, |chat| chat.asked = false);
}

/// Keeps the lines when a profile is loaded again under a live connection.
pub(crate) fn carry(previous: &Session, session: &Session) {
    let old = with(&previous.lua, std::mem::take);
    if let Some(old) = old {
        with(&session.lua, |chat| {
            // Packages may have added lines while they loaded.
            let new = std::mem::take(chat);
            *chat = Chat {
                mode: new.mode,
                fed: new.fed,
                ..old
            };
            for line in new.lines {
                chat.push(line);
            }
        });
    }
}

/// Called after the scripts have seen the message.
pub(crate) fn observe(session: &Session, data: &[u8]) {
    if session.lua.app_data_ref::<RefCell<Chat>>().is_none() {
        return;
    }
    let messages = messages(data, &|| own_name(&session.lua));
    if messages.is_empty() || !listening(session) {
        return;
    }
    for message in messages {
        if with(&session.lua, |chat| chat.repeated(&message, Instant::now())) != Some(false) {
            continue;
        }
        match offered(session, &message) {
            Ok(Some((tab, line))) => {
                if with(&session.lua, |chat| chat.add(&tab, &line)) == Some(true) {
                    speak(&session.profile.windows, &line);
                }
            }
            Ok(None) => (),
            Err(error) => session
                .profile
                .automation
                .borrow_mut()
                .errors
                .push(format!("Chat panel: {error}")),
        }
    }
}

/// Lets scripts change the line. None if one hides it.
fn offered(session: &Session, message: &Message) -> mlua::Result<Option<(String, String)>> {
    let table = session.lua.create_table()?;
    for (key, value) in [
        ("package", &message.package),
        ("channel", &message.channel),
        ("talker", &message.talker),
        ("recipient", &message.recipient),
        ("message", &message.text),
        ("text", &message.line),
        ("tab", &message.tab),
    ] {
        table.raw_set(key, value.as_str())?;
    }
    table.raw_set("hide", false)?;
    let arguments = MultiValue::from_vec(vec![Value::Table(table.clone())]);
    automation::raise_event(&session.lua, &session.profile.automation, EVENT, &arguments);
    if !matches!(table.raw_get("hide")?, Value::Nil | Value::Boolean(false)) {
        return Ok(None);
    }
    let read = |key: &str, old: &str| -> mlua::Result<String> {
        Ok(match table.raw_get::<Value>(key)? {
            Value::String(text) => clip(&text.to_string_lossy(), MAX_TEXT).into(),
            _ => old.into(),
        })
    };
    Ok(Some((read("tab", &message.tab)?, read("text", &message.line)?)))
}

#[cfg(test)]
mod tests;
