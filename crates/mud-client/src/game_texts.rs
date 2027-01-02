//! Texts that the game opens for the player to edit, over the GMCP package `Client.Edit`.
//! docs/game-editing.md has the messages. Nothing is written to disk, and the game alone decides
//! what may be opened and saved: a save names the text only by the id the game gave it.
use mud_lua::automation::{Outgoing, Transport};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::time::{Duration, Instant};

use crate::Session;

const PREFIX: &[u8] = b"client.edit.";
const OPEN: &[u8] = b"client.edit.open";
pub const LIMIT: usize = 1024 * 1024;
const MOST: usize = 20;
/// The text field of a browser takes many seconds for more, and the page stands still meanwhile.
const MOST_LINES: usize = 20_000;
/// Keeps these ids apart from those of the texts that scripts open.
pub const FIRST: u64 = 1 << 40;
/// The longest message to the game unless it asks for another size. Many games read into a small buffer.
const MESSAGE: usize = 4000;
const SMALLEST: usize = 512;
const LONGEST_PATH: usize = 512;
const PART: &str = "a part is missing or out of order";
const UNFINISHED: &str = "another text came before all its parts";
const MOST_ACTIONS: usize = 4;
const MOST_FILES: usize = 20_000;
/// How long a second save waits for the answer to the first.
pub const PATIENCE: Duration = Duration::from_secs(20);

#[derive(Serialize)]
struct Open {
    id: u64,
    title: String,
    from: &'static str,
    /// Goes up with every new text: when the game opens the same id again, and when it takes a save.
    revision: u64,
    /// The revision that came with the last `Open`.
    opened: u64,
    /// The page and save that the last answer is for. Two pages can show the same text.
    by: u64,
    said: (u64, bool, String),
    /// Where the game found the problem of the last save, and whether its own text has changed.
    line: Option<u64>,
    column: Option<u64>,
    conflict: bool,
    readonly: bool,
    version: String,
    /// The address of the game. The same file on another game is another text.
    server: String,
    /// The connection that opened it still stands.
    live: bool,
    /// The player makes this file by saving it.
    new: bool,
    /// Where the player wants to look, for example at an error.
    at: Option<u64>,
    /// What the game offers to do with it, and what it said about the last time.
    actions: Vec<Action>,
    done: (u64, String, Option<u64>, Option<u64>),
    /// The game has closed it. It stays here until the page has seen how its last save ended.
    closed: bool,
    /// The game opened it again in answer to a save, so this is the text that is saved there.
    replaced: bool,
    #[serde(skip)]
    name: String,
    #[serde(skip)]
    text: String,
    #[serde(skip)]
    max: usize,
    #[serde(skip)]
    message: usize,
    #[serde(skip)]
    sent: Option<String>,
    /// When the last save went out, and whether any answer has come since.
    #[serde(skip)]
    asked: Option<Instant>,
    #[serde(skip)]
    answered: bool,
    /// How many saves have no answer yet. With more than one, the next answer can be for an older one.
    waiting: u32,
    /// The game has opened it again since the save in `sent`.
    #[serde(skip)]
    reopened: bool,
    /// The text before a save whose answer may have been for an older one.
    #[serde(skip)]
    before: Option<String>,
}

/// For example "Reload in game".
#[derive(Clone, Serialize)]
struct Action {
    name: String,
    label: String,
    /// A question to the player before it is done.
    confirm: String,
}

/// The files of the game, if the player may look through them.
#[derive(Default)]
struct Files {
    /// Where to start. Without it, the game offers none.
    folder: Option<String>,
    /// The folder on show, and how many the game has sent.
    path: String,
    entries: Vec<String>,
    count: u64,
    /// Why the last file did not open: a counter, its path, the words, and whether it could be made.
    said: (u64, String, String, bool),
}

/// A text of which the game has not sent every part.
struct Arriving {
    name: String,
    head: Map<String, Value>,
    text: String,
    next: u64,
    parts: u64,
}

#[derive(Default)]
pub struct GameTexts {
    last: u64,
    open: Vec<Open>,
    arriving: Option<Arriving>,
    files: Files,
}

fn string(body: &Map<String, Value>, key: &str) -> Option<String> {
    match body.get(key)? {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

/// Some games have no true and false in their language and send 1 and 0.
fn flag(body: &Map<String, Value>, key: &str) -> bool {
    match body.get(key) {
        Some(Value::Bool(on)) => *on,
        Some(Value::Number(number)) => number.as_f64() != Some(0.0),
        _ => false,
    }
}

fn number(body: &Map<String, Value>, key: &str) -> Option<u64> {
    // Some languages have only numbers like 2.0, and some send them as text.
    let number = match body.get(key)? {
        Value::Number(number) => number.as_f64()?,
        Value::String(text) => text.parse().ok()?,
        _ => return None,
    };
    (number.fract() == 0.0 && (1.0..=9e15).contains(&number)).then_some(number as u64)
}

/// One line without hidden characters, cut to a length.
fn plain(text: &str, most: usize) -> String {
    let line: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .filter(|&c| !mud_core::hidden(c))
        .take(most)
        .collect();
    line.trim().to_owned()
}

fn title(body: &Map<String, Value>) -> String {
    plain(&string(body, "title").unwrap_or_default(), LONGEST_PATH)
}

/// The game's name for the state of its text. It comes back as it is, so it is never cut.
fn version(body: &Map<String, Value>) -> Option<String> {
    // Written out it must leave room for the text in the smallest message.
    Some(string(body, "version").unwrap_or_default())
        .filter(|version| version.chars().count() <= 100 && json!(version).to_string().len() <= 202)
}

/// The id comes back in every message, so it must be short and need no escapes.
fn valid(name: &str) -> bool {
    (1..=64).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_graphic() && !matches!(b, b'"' | b'\\'))
}

/// A path of the game. It is the game that finds out what it means.
fn path(text: &str) -> Option<String> {
    let fine = (1..=LONGEST_PATH).contains(&text.len())
        && text.trim() == text
        && !text.chars().any(|c| c.is_control() || mud_core::hidden(c));
    fine.then(|| text.to_owned())
}

fn actions(body: &Map<String, Value>) -> Vec<Action> {
    let all = body.get("actions").and_then(Value::as_array);
    let read = |action: &Value| {
        let action = action.as_object()?;
        let text = |key| plain(&string(action, key).unwrap_or_default(), 200);
        let name = string(action, "name").filter(|name| valid(name))?;
        let label = plain(&string(action, "label").unwrap_or_else(|| name.clone()), 30);
        let confirm = text("confirm");
        (!label.is_empty()).then_some(Action { name, label, confirm })
    };
    all.into_iter().flatten().filter_map(read).take(MOST_ACTIONS).collect()
}

fn frame(message: &str, body: &Value) -> Outgoing {
    // JSON in UTF-8 has no byte 255, so nothing needs to be doubled.
    Outgoing::Gmcp(
        [
            b"\xff\xfa\xc9Client.Edit.",
            message.as_bytes(),
            b" ",
            body.to_string().as_bytes(),
            b"\xff\xf0",
        ]
        .concat(),
    )
}

/// Cuts a text so that each piece has at most `most` bytes once it is JSON.
fn pieces(text: &str, most: usize) -> Vec<&str> {
    let (mut all, mut start, mut size) = (vec![], 0, 0);
    for (at, c) in text.char_indices() {
        let cost = match c {
            '"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2,
            '\0'..='\u{1f}' => 6,
            c => c.len_utf8(),
        };
        if size + cost > most {
            all.push(&text[start..at]);
            (start, size) = (at, 0);
        }
        size += cost;
    }
    all.push(&text[start..]);
    all
}

/// What became of a save.
pub enum Saving {
    Sent,
    /// The player has to agree first: the connection is not encrypted.
    Unencrypted,
    /// The game has opened the text again since the page read it.
    Newer,
}

impl GameTexts {
    /// The ids end with the connection. The texts stay for the player to copy.
    pub(crate) fn disconnected(&mut self) {
        self.arriving = None;
        self.files = Files {
            count: self.files.count + 1,
            ..Files::default()
        };
        for open in &mut self.open {
            (open.live, open.sent, open.waiting, open.before) = (false, None, 0, None);
        }
    }

    pub fn snapshot(&self) -> Vec<Value> {
        self.open.iter().map(|open| json!(open)).collect()
    }

    /// What the page needs to know about the files of the game. The folder itself can be long.
    pub fn files(&self) -> Value {
        let files = &self.files;
        match &files.folder {
            Some(folder) => json!({"folder": folder, "count": files.count, "said": files.said}),
            None => Value::Null,
        }
    }

    pub fn folder(&self) -> Value {
        json!({"path": self.files.path, "entries": self.files.entries, "count": self.files.count})
    }

    pub fn read(&self, id: u64) -> Option<Value> {
        let open = self.open.iter().find(|open| open.id == id)?;
        Some(json!({"text": open.text, "revision": open.revision}))
    }

    /// Returns the answer to the game, if there is one.
    fn observe(&mut self, data: &[u8], server: &str) -> Vec<Outgoing> {
        self.heard(data, server).unwrap_or_default()
    }

    fn heard(&mut self, data: &[u8], server: &str) -> Option<Vec<Outgoing>> {
        let end = data.iter().position(u8::is_ascii_whitespace).unwrap_or(data.len());
        let (message, body) = data.split_at(end);
        if message.len() <= PREFIX.len() || !message[..PREFIX.len()].eq_ignore_ascii_case(PREFIX) {
            return None;
        }
        let message = message[PREFIX.len()..].to_ascii_lowercase();
        let Ok(Value::Object(body)) = serde_json::from_slice(body) else {
            return None;
        };
        match &message[..] {
            b"offer" => {
                let folder = string(&body, "folder").and_then(|folder| path(&folder));
                if folder.is_none() {
                    self.files.entries.clear();
                }
                self.files.folder = folder;
                return None;
            }
            b"folder" => {
                self.folder_of(&body);
                return None;
            }
            b"error" if !body.contains_key("id") => {
                let text = |key, most| plain(&string(&body, key).unwrap_or_default(), most);
                let said = &mut self.files.said;
                *said = (
                    said.0 + 1,
                    text("path", LONGEST_PATH),
                    text("message", 200),
                    flag(&body, "missing"),
                );
                return None;
            }
            _ => {}
        }
        let name = string(&body, "id").filter(|name| valid(name))?;
        match &message[..] {
            b"open" => {
                let begun = self.arriving.as_ref().map(|one| (one.name.clone(), title(&one.head)));
                let called = title(&body);
                let result = self.arrive(&name, body, server);
                // Another text has come in between. The game would wait for the first one for ever.
                let left = begun.clone().filter(|(old, _)| {
                    *old != name && !self.arriving.as_ref().is_some_and(|arriving| arriving.name == *old)
                });
                let called = if called.is_empty() {
                    begun.filter(|(old, _)| *old == name).map_or(called, |(_, title)| title)
                } else {
                    called
                };
                let failed = [
                    left.map(|(name, title)| (name, title, UNFINISHED)),
                    result.err().map(|reason| (name, called, reason)),
                ];
                let answers = failed.into_iter().flatten().map(|(name, title, reason)| {
                    self.arriving.take_if(|arriving| arriving.name == name);
                    // The game forgets the id now, so the tab that has it cannot be saved either.
                    self.close(&name);
                    if !title.is_empty() {
                        let said = &mut self.files.said;
                        *said = (
                            said.0 + 1,
                            title.clone(),
                            format!("{title} did not open: {reason}."),
                            false,
                        );
                    }
                    frame("Close", &json!({"id": name, "reason": reason}))
                });
                return Some(answers.collect());
            }
            b"saved" => self.answer(&name, true, &body),
            b"error" => self.answer(&name, false, &body),
            b"done" => {
                if let Some(open) = self.open.iter_mut().find(|open| open.live && open.name == name) {
                    let words = plain(&string(&body, "message").unwrap_or_default(), 200);
                    open.done = (open.done.0 + 1, words, number(&body, "line"), number(&body, "column"));
                }
            }
            b"close" => {
                self.close(&name);
                self.arriving.take_if(|arriving| arriving.name == name);
            }
            _ => {}
        }
        None
    }

    fn close(&mut self, name: &str) {
        if let Some(open) = self.open.iter_mut().find(|open| open.live && open.name == name) {
            (open.live, open.closed, open.sent) = (false, true, None);
        }
    }

    fn folder_of(&mut self, body: &Map<String, Value>) {
        let Some(path) = string(body, "path").and_then(|name| path(&name)) else {
            return;
        };
        if self.files.folder.is_none() {
            return;
        }
        // A name, not a path: the page puts it behind the folder. A folder ends with a slash.
        let name = |entry: &Value| {
            let name = entry.as_str()?;
            let bare = name.strip_suffix('/').unwrap_or(name);
            (self::path(bare).is_some() && !bare.contains('/') && !matches!(bare, "." | "..")).then(|| name.to_owned())
        };
        let entries = body.get("entries").and_then(Value::as_array);
        self.files.entries = entries
            .into_iter()
            .flatten()
            .filter_map(name)
            .take(MOST_FILES)
            .collect();
        self.files.path = path;
        self.files.count += 1;
    }

    fn arrive(&mut self, name: &str, mut body: Map<String, Value>, server: &str) -> Result<(), &'static str> {
        let text = match body.remove("text") {
            Some(Value::String(text)) => text,
            None => String::new(),
            Some(_) => return Err("the text must be a string"),
        };
        // A number that M*st cannot read must not make a whole text of one part.
        let count = |key| match body.get(key) {
            None | Some(Value::Null) => Ok(1),
            Some(_) => number(&body, key).ok_or("part and parts must be numbers from 1 on"),
        };
        let (parts, part) = (count("parts")?, count("part")?);
        let mut arriving = if part == 1 {
            self.arriving = None;
            Arriving {
                name: name.to_owned(),
                head: body,
                text: String::new(),
                next: 1,
                parts,
            }
        } else {
            self.arriving.take().ok_or(PART)?
        };
        if arriving.name != name || arriving.next != part || arriving.parts != parts {
            return Err(PART);
        }
        if arriving.text.len() + text.len() > LIMIT {
            return Err("texts are limited to 1 MiB");
        }
        arriving.text += &text;
        arriving.next += 1;
        if part < parts {
            self.arriving = Some(arriving);
            return Ok(());
        }
        self.arriving = None;
        let ends = arriving.text.replace("\r\n", "\n");
        if ends.bytes().filter(|b| matches!(b, b'\n' | b'\r')).count() >= MOST_LINES {
            return Err("texts are limited to 20,000 lines");
        }
        self.put(arriving, server)
    }

    fn put(&mut self, whole: Arriving, server: &str) -> Result<(), &'static str> {
        let Arriving { name, head, text, .. } = whole;
        let title = title(&head);
        if title.is_empty() {
            return Err("the title is empty");
        }
        let version = version(&head).ok_or("the version is too long")?;
        let of = |open: &Open| open.live && open.name == name;
        // Another title is another file. Words written for the old one must not be saved there.
        if self.open.iter().any(|open| of(open) && open.title != title) {
            self.close(&name);
        }
        let old = self.open.iter().position(of);
        if old.is_none() && self.open.len() >= MOST {
            // One from an earlier connection makes room.
            let gone = self.open.iter().position(|open| !open.live);
            self.open.remove(gone.ok_or("too many texts are open")?);
        }
        self.last += 1;
        let revision = self.last;
        // The answer to a save can still come after the game has opened the text again.
        let (sent, waiting) = old.map_or((None, 0), |at| (self.open[at].sent.take(), self.open[at].waiting));
        let fresh = Open {
            id: old.map_or(FIRST + revision, |at| self.open[at].id),
            title,
            from: "the game",
            revision,
            opened: revision,
            by: old.map_or(0, |at| self.open[at].by),
            said: old.map_or_else(Default::default, |at| std::mem::take(&mut self.open[at].said)),
            line: None,
            column: None,
            conflict: false,
            readonly: flag(&head, "readonly"),
            version,
            server: server.to_owned(),
            live: true,
            new: flag(&head, "new"),
            at: number(&head, "line"),
            actions: actions(&head),
            done: old.map_or_else(Default::default, |at| std::mem::take(&mut self.open[at].done)),
            closed: false,
            replaced: false,
            name,
            text,
            max: number(&head, "max").map_or(LIMIT, |max| LIMIT.min(max as usize)),
            message: number(&head, "message").map_or(MESSAGE, |size| (size as usize).clamp(SMALLEST, LIMIT)),
            reopened: sent.is_some(),
            sent,
            asked: old.and_then(|at| self.open[at].asked),
            answered: old.is_some_and(|at| self.open[at].answered),
            waiting,
            before: None,
        };
        match old {
            Some(at) => self.open[at] = fresh,
            None => self.open.push(fresh),
        }
        Ok(())
    }

    fn answer(&mut self, name: &str, saved: bool, body: &Map<String, Value>) {
        let Some(open) = self.open.iter_mut().find(|open| open.live && open.name == name) else {
            return;
        };
        let waited = open.waiting;
        open.answered = true;
        // A "no" to an older save says nothing about the last one, whose answer is still to come.
        let sent = if saved || waited < 2 { open.sent.take() } else { None };
        open.waiting = waited.saturating_sub(1);
        if saved {
            let now = version(body).unwrap_or_default();
            open.replaced = sent.is_some() && open.reopened && !now.is_empty() && now == open.version;
            match sent {
                Some(_) if open.replaced => {}
                Some(text) => {
                    let old = std::mem::replace(&mut open.text, text);
                    open.before = (waited > 1).then_some(old);
                }
                // The answer before was for an older save, and this is the one for the last.
                None if waited > 0 => open.before = None,
                // Without a save there is nothing that could be saved now.
                None => return,
            }
            open.new = false;
            open.version = now;
            self.last += 1;
            open.revision = self.last;
        } else if let Some(text) = open.before.take().filter(|_| sent.is_none()) {
            // The answer before was for an older save, and this is the one for the last.
            open.text = text;
            self.last += 1;
            open.revision = self.last;
        }
        let words = plain(&string(body, "message").unwrap_or_default(), 200);
        open.said = (open.said.0 + 1, saved, words);
        open.line = number(body, "line").filter(|_| !saved);
        open.column = number(body, "column").filter(|_| !saved);
        open.conflict = !saved && flag(body, "conflict");
    }
}

impl Session {
    /// Only a live game can open texts: not a recording, and not text that a script feeds.
    pub(crate) fn observe_game_texts(&mut self, data: &[u8], recorded: bool) {
        let mut state = self.profile.automation.borrow_mut();
        // While the game hides the typing, the answers to older messages still count.
        if self.remote_echo && data.len() > OPEN.len() && data[..OPEN.len()].eq_ignore_ascii_case(OPEN) {
            return;
        }
        // GMCP as text only comes in, so nothing could be saved.
        if recorded || self.synthetic || !state.connected || self.gmcp_as_text() {
            return;
        }
        let (host, port) = &state.server;
        let server = format!("{}:{port}", host.to_ascii_lowercase());
        let answer = self.game_texts.borrow_mut().observe(data, &server);
        state.outbox.extend(answer);
    }

    /// Asks the game for a file or a folder. `create`: the player wants to make the file.
    pub fn get_game_file(&self, name: &str, line: Option<u64>, create: bool) -> Result<(), String> {
        if self.game_texts.borrow().files.folder.is_none() {
            return Err("The game offers no files now.".into());
        }
        let name = path(name).ok_or("This is not a name of a file.")?;
        let mut body = json!({"path": name});
        if let Some(line) = line.filter(|&line| line > 0) {
            body["line"] = line.into();
        }
        if create {
            body["create"] = true.into();
        }
        self.tell_game("Get", &body)
    }

    /// Lets the game do one of the things it offers for a text.
    pub fn act_on_game_text(&self, id: u64, action: &str) -> Result<(), String> {
        let name = {
            let texts = self.game_texts.borrow();
            let open = texts.open.iter().find(|open| open.live && open.id == id);
            let open = open.filter(|open| open.actions.iter().any(|one| one.name == action));
            open.ok_or("The game does not offer this now.")?.name.clone()
        };
        self.tell_game("Do", &json!({"id": name, "action": action}))
    }

    fn tell_game(&self, message: &str, body: &Value) -> Result<(), String> {
        let mut state = self.profile.automation.borrow_mut();
        if !state.connected {
            return Err("You are not connected to the game.".into());
        }
        state.outbox.push(frame(message, body));
        Ok(())
    }

    pub fn close_game_text(&self, id: u64) {
        let mut texts = self.game_texts.borrow_mut();
        let Some(at) = texts.open.iter().position(|open| open.id == id) else {
            return;
        };
        let open = texts.open.remove(at);
        if open.live {
            let mut state = self.profile.automation.borrow_mut();
            state.outbox.push(frame("Close", &json!({"id": open.name})));
        }
    }

    /// Sends the text to the game, whose answer comes later. `overwrite`: the player has seen that
    /// the game has another text by now. `revision` is the one these words began with. `agreed`: the player accepts an unencrypted connection.
    /// `by` tells the page which save an answer is for.
    pub fn save_game_text(
        &self,
        id: u64,
        text: String,
        revision: u64,
        overwrite: bool,
        agreed: bool,
        by: u64,
    ) -> Result<Saving, String> {
        let mut texts = self.game_texts.borrow_mut();
        let mut state = self.profile.automation.borrow_mut();
        let open = texts.open.iter_mut().find(|open| open.id == id);
        let open = open.ok_or("The game has closed this text. Copy your words to keep them.")?;
        if open.closed {
            return Err("The game has closed this text. Open it again in the game.".into());
        }
        if !open.live || !state.connected {
            return Err("The connection that opened this text has ended. Open it again in the game.".into());
        }
        if open.readonly {
            return Err("The game does not let you change this text.".into());
        }
        if text.len() > open.max {
            return Err(format!(
                "Too long: {} bytes, and the game takes {}.",
                text.len(),
                open.max
            ));
        }
        if open.waiting > 0 && open.asked.is_some_and(|at| at.elapsed() < PATIENCE) {
            return Err("The game has not answered every save yet. Try again in a moment.".into());
        }
        if revision != open.revision && !overwrite {
            return Ok(Saving::Newer);
        }
        if state.transport == Transport::Telnet && !agreed {
            return Ok(Saving::Unencrypted);
        }
        let mut head = json!({"id": open.name, "version": open.version});
        if overwrite {
            head["overwrite"] = true.into();
        }
        // The frame, the name and the numbers of the parts take the rest.
        let room = open.message.saturating_sub(head.to_string().len() + 80).max(64);
        let parts = pieces(&text, room);
        for (at, piece) in parts.iter().enumerate() {
            let mut body = if at == 0 {
                head.clone()
            } else {
                json!({"id": open.name})
            };
            body["text"] = (*piece).into();
            if parts.len() > 1 {
                body["part"] = (at + 1).into();
                body["parts"] = parts.len().into();
            }
            state.outbox.push(frame("Save", &body));
        }
        // Answers come in order. After this long, one that is still missing never comes.
        if open.answered {
            (open.waiting, open.before) = (0, None);
        }
        (open.sent, open.asked, open.answered) = (Some(text), Some(Instant::now()), false);
        open.waiting += 1;
        open.reopened = false;
        open.by = by;
        Ok(Saving::Sent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(transport: Transport) -> (tempfile::TempDir, Session) {
        let home = tempfile::tempdir().unwrap();
        let s = Session::new("Edit", home.path()).unwrap();
        let mut state = s.profile.automation.borrow_mut();
        (state.connected, state.transport) = (true, transport);
        drop(state);
        (home, s)
    }

    fn game(s: &mut Session, message: &str, body: Value) -> Vec<(String, Value)> {
        s.observe_game_texts(format!("Client.Edit.{message} {body}").as_bytes(), false);
        sent(s)
    }

    /// The messages that go to the game.
    fn sent(s: &Session) -> Vec<(String, Value)> {
        let frames = std::mem::take(&mut s.profile.automation.borrow_mut().outbox);
        let read = |frame| {
            let Outgoing::Gmcp(frame) = frame else { panic!() };
            let text = String::from_utf8(frame[3..frame.len() - 2].to_vec()).unwrap();
            let (name, body) = text.split_once(' ').unwrap();
            (name.to_owned(), serde_json::from_str(body).unwrap())
        };
        frames.into_iter().map(read).collect()
    }

    fn shown(s: &Session) -> Vec<Value> {
        s.game_texts.borrow().snapshot()
    }

    fn save(s: &Session, at: usize, text: &str) -> Result<Saving, String> {
        let open = &shown(s)[at];
        let number = |key: &str| open[key].as_u64().unwrap();
        s.save_game_text(number("id"), text.into(), number("revision"), false, false, 1)
    }

    #[test]
    fn a_text_comes_in_parts_and_a_save_names_only_its_id() {
        let (_home, mut s) = session(Transport::Tls);
        assert!(game(
            &mut s,
            "Open",
            json!({"id": "a1", "title": "/x/heal.lua", "text": "one ", "part": 1, "parts": 2, "version": 7})
        )
        .is_empty());
        assert!(shown(&s).is_empty(), "not before it is whole");
        assert!(game(
            &mut s,
            "Open",
            json!({"id": "a1", "text": "two", "part": 2, "parts": 2})
        )
        .is_empty());
        let id = shown(&s)[0]["id"].as_u64().unwrap();
        assert!(id >= FIRST);
        assert_eq!(s.game_texts.borrow().read(id).unwrap()["text"], "one two");
        assert!(
            !shown(&s)[0].to_string().contains("a1"),
            "the id of the game stays here"
        );
        assert!(matches!(save(&s, 0, "three"), Ok(Saving::Sent)));
        assert_eq!(
            sent(&s),
            [(
                "Client.Edit.Save".into(),
                json!({"id": "a1", "text": "three", "version": "7"})
            )]
        );
        assert!(save(&s, 0, "four").err().unwrap().contains("not answered"));
        game(&mut s, "Saved", json!({"id": "a1", "version": "8"}));
        assert_eq!(shown(&s)[0]["said"], json!([1, true, ""]));
        assert_eq!(s.game_texts.borrow().read(id).unwrap()["text"], "three");
        save(&s, 0, "four").unwrap();
        assert_eq!(sent(&s)[0].1["version"], "8");
        game(
            &mut s,
            "Error",
            json!({"id": "a1", "message": "no\n;", "line": 3, "conflict": 1}),
        );
        let open = &shown(&s)[0];
        assert_eq!(
            (&open["said"], &open["line"], &open["conflict"]),
            (&json!([2, false, "no ;"]), &json!(3), &json!(true))
        );
        // Nothing waits for an answer now, so this one means nothing.
        game(&mut s, "Saved", json!({"id": "a1"}));
        assert_eq!(shown(&s)[0]["said"][0], 2);
        assert_eq!(s.game_texts.borrow().read(id).unwrap()["text"], "three");
    }

    #[test]
    fn the_pieces_fit_and_give_the_text_back() {
        let (_home, mut s) = session(Transport::SshSubsystem);
        let text = "a\u{1}\"\\\n\u{7f}é🐉\t".repeat(700);
        for size in [1, 700, 4000] {
            let id = "i".repeat(64);
            game(
                &mut s,
                "Open",
                json!({"id": id, "title": "t", "message": size, "version": "é".repeat(100)}),
            );
            save(&s, 0, &text).unwrap();
            let frames: Vec<usize> = s
                .profile
                .automation
                .borrow()
                .outbox
                .iter()
                .map(|frame| {
                    let Outgoing::Gmcp(frame) = frame else { panic!() };
                    frame.len()
                })
                .collect();
            assert!(
                frames.iter().all(|&len| len <= size.max(SMALLEST)),
                "{size}: {:?}",
                frames.iter().max()
            );
            let parts = sent(&s);
            let whole: String = parts.iter().map(|(_, body)| body["text"].as_str().unwrap()).collect();
            assert_eq!(whole, text);
            let last = &parts.last().unwrap().1;
            assert_eq!(
                (&last["part"], &last["parts"]),
                (&json!(parts.len()), &json!(parts.len()))
            );
            game(&mut s, "Saved", json!({"id": id}));
        }
    }

    #[test]
    fn what_cannot_be_opened_is_closed_with_a_reason() {
        let (_home, mut s) = session(Transport::Tls);
        let mut refused = |body: Value, why: &str| {
            let answer = game(&mut s, "Open", body);
            assert!(
                answer[0].0 == "Client.Edit.Close" && answer[0].1["reason"].as_str().unwrap().contains(why),
                "{answer:?}"
            );
        };
        refused(json!({"id": "a", "text": "x"}), "title");
        refused(json!({"id": "a", "title": "t", "text": 5}), "string");
        refused(json!({"id": "a", "title": "t", "version": "x".repeat(101)}), "version");
        refused(
            json!({"id": "a", "title": "t", "version": "\u{1}".repeat(40)}),
            "version",
        );
        refused(json!({"id": "a", "title": "t", "part": 2, "parts": 2}), "part");
        refused(json!({"id": "a", "title": "t", "text": "x".repeat(LIMIT + 1)}), "1 MiB");
        let body = json!({"id": "a", "title": "t", "text": "x".repeat(LIMIT), "part": 1, "parts": 3});
        assert!(game(&mut s, "Open", body).is_empty());
        let answer = game(&mut s, "Open", json!({"id": "a", "text": "x", "part": 2, "parts": 3}));
        assert!(
            answer[0].1["reason"].as_str().unwrap().contains("1 MiB"),
            "all parts together"
        );
        for (part, parts) in [(3, 3), (2, 2)] {
            game(&mut s, "Open", json!({"id": "a", "title": "t", "part": 1, "parts": 3}));
            let answer = game(&mut s, "Open", json!({"id": "a", "part": part, "parts": parts}));
            let reason = answer[0].1["reason"].as_str().unwrap();
            assert!(reason.contains("out of order"), "{part} of {parts}");
        }
        for bad in ["", "a\"b", "a b", &"x".repeat(65)] {
            assert!(game(&mut s, "Open", json!({"id": bad, "title": "t"})).is_empty());
        }
        assert!(shown(&s).is_empty());
        for n in 0..MOST {
            assert!(game(&mut s, "Open", json!({"id": n, "title": "t"})).is_empty());
        }
        let answer = game(&mut s, "Open", json!({"id": "more", "title": "t"}));
        assert!(answer[0].1["reason"].as_str().unwrap().contains("too many"));
        assert_eq!(shown(&s).len(), MOST);
        s.game_texts.borrow_mut().disconnected();
        assert!(game(&mut s, "Open", json!({"id": "more", "title": "t"})).is_empty());
        assert_eq!(shown(&s).len(), MOST, "one from before made room");
    }

    #[test]
    fn a_save_needs_the_same_connection_the_right_text_and_encryption_or_the_players_word() {
        let (_home, mut s) = session(Transport::Telnet);
        game(&mut s, "Open", json!({"id": "a", "title": "t", "max": 5}));
        let id = shown(&s)[0]["id"].as_u64().unwrap();
        let revision = shown(&s)[0]["revision"].as_u64().unwrap();
        assert!(matches!(save(&s, 0, "x"), Ok(Saving::Unencrypted)));
        assert!(save(&s, 0, "éé é").err().unwrap().contains("Too long"), "bytes count");
        assert!(sent(&s).is_empty());
        game(&mut s, "Open", json!({"id": "a", "title": "t"}));
        assert_eq!(shown(&s)[0]["id"], id);
        assert!(matches!(
            s.save_game_text(id, "x".into(), revision, false, true, 1),
            Ok(Saving::Newer)
        ));
        assert!(sent(&s).is_empty());
        assert!(matches!(
            s.save_game_text(id, "x".into(), revision, true, true, 1),
            Ok(Saving::Sent)
        ));
        assert_eq!(sent(&s)[0].1["overwrite"], true);
        game(&mut s, "Open", json!({"id": "r", "title": "t", "readonly": 1}));
        assert!(save(&s, 1, "x").err().unwrap().contains("does not let you"));
        game(&mut s, "Close", json!({"id": "r"}));
        assert!(save(&s, 1, "x").err().unwrap().contains("closed"));
        s.close_game_text(shown(&s)[1]["id"].as_u64().unwrap());
        assert!(sent(&s).is_empty(), "the game closed it itself");
        // The id of one connection is worth nothing on the next.
        s.disconnect();
        s.profile.automation.borrow_mut().set_connected(true);
        assert!(save(&s, 0, "x").err().unwrap().contains("has ended"));
        game(&mut s, "Saved", json!({"id": "a"}));
        assert_eq!(shown(&s)[0]["said"][0], 0);
    }

    #[test]
    fn a_late_answer_does_not_count_for_the_next_save() {
        let (_home, mut s) = session(Transport::Tls);
        game(&mut s, "Open", json!({"id": "a", "title": "t", "text": "old"}));
        let id = shown(&s)[0]["id"].as_u64().unwrap();
        let read = |s: &Session| s.game_texts.borrow().read(id).unwrap()["text"].clone();
        save(&s, 0, "one").unwrap();
        // The player has waited long enough.
        s.game_texts.borrow_mut().open[0].asked = Some(Instant::now() - PATIENCE);
        save(&s, 0, "two").unwrap();
        game(&mut s, "Saved", json!({"id": "a", "version": "1"}));
        let between = shown(&s)[0]["revision"].as_u64().unwrap();
        game(&mut s, "Error", json!({"id": "a", "message": "no"}));
        assert_eq!(read(&s), "old", "nobody knows better");
        assert!(shown(&s)[0]["revision"].as_u64().unwrap() > between);
        // An error alone, with no save overdue, changes nothing.
        save(&s, 0, "three").unwrap();
        game(&mut s, "Saved", json!({"id": "a"}));
        game(&mut s, "Error", json!({"id": "a", "message": "no"}));
        assert_eq!(read(&s), "three");
    }

    fn overdue(s: &Session) {
        s.game_texts.borrow_mut().open[0].asked = Some(Instant::now() - PATIENCE);
    }

    #[test]
    fn the_answer_to_the_last_save_counts_after_a_late_one() {
        let (_home, mut s) = session(Transport::Tls);
        game(
            &mut s,
            "Open",
            json!({"id": "a", "title": "a", "text": "one", "version": 1}),
        );
        save(&s, 0, "two").unwrap();
        overdue(&s);
        save(&s, 0, "three").unwrap();
        game(&mut s, "Saved", json!({"id": "a", "version": 2}));
        game(&mut s, "Saved", json!({"id": "a", "version": 3}));
        let text = shown(&s).remove(0);
        assert_eq!((&text["version"], &text["said"]), (&json!("3"), &json!([2, true, ""])));
        assert_eq!(read(&s), "three");
        // No save is left that a third one could be for.
        game(&mut s, "Saved", json!({"id": "a", "version": 4}));
        assert_eq!(shown(&s)[0]["version"], "3");
    }

    fn read(s: &Session) -> String {
        let id = shown(s)[0]["id"].as_u64().unwrap();
        let text = s.game_texts.borrow().read(id).unwrap();
        text["text"].as_str().unwrap().into()
    }

    #[test]
    fn a_game_can_open_the_text_again_before_it_answers_the_save() {
        let (_home, mut s) = session(Transport::Tls);
        let open = |s: &mut Session, text: &str, version: u32| {
            game(
                s,
                "Open",
                json!({"id": "a", "title": "a", "text": text, "version": version}),
            );
        };
        // The game has changed the saved words itself.
        open(&mut s, "one", 1);
        save(&s, 0, "two").unwrap();
        open(&mut s, "TWO", 2);
        assert!(save(&s, 0, "x").is_err(), "the save still waits");
        game(&mut s, "Saved", json!({"id": "a", "version": 2}));
        assert_eq!((read(&s).as_str(), &shown(&s)[0]["replaced"]), ("TWO", &json!(true)));
        // It opened the text for another reason while the save was on its way.
        save(&s, 0, "three").unwrap();
        open(&mut s, "TWO", 2);
        game(&mut s, "Saved", json!({"id": "a", "version": 3}));
        assert_eq!((read(&s).as_str(), &shown(&s)[0]["replaced"]), ("three", &json!(false)));
        assert!(matches!(save(&s, 0, "four"), Ok(Saving::Sent)), "nothing waits");
    }

    #[test]
    fn a_late_no_leaves_the_last_save_waiting_for_its_answer() {
        let (_home, mut s) = session(Transport::Tls);
        game(&mut s, "Open", json!({"id": "a", "title": "a", "text": "one"}));
        save(&s, 0, "two").unwrap();
        overdue(&s);
        save(&s, 0, "three").unwrap();
        game(&mut s, "Error", json!({"id": "a", "message": "busy"}));
        assert_eq!((read(&s).as_str(), &shown(&s)[0]["waiting"]), ("one", &json!(1)));
        game(&mut s, "Saved", json!({"id": "a"}));
        assert_eq!((read(&s).as_str(), &shown(&s)[0]["waiting"]), ("three", &json!(0)));
    }

    #[test]
    fn a_save_without_an_answer_does_not_spoil_the_ones_after_it() {
        let (_home, mut s) = session(Transport::Tls);
        game(&mut s, "Open", json!({"id": "a", "title": "a", "text": "zero"}));
        save(&s, 0, "one").unwrap();
        overdue(&s);
        save(&s, 0, "two").unwrap();
        game(&mut s, "Saved", json!({"id": "a"}));
        assert!(
            save(&s, 0, "three").is_err(),
            "this can still be the answer to the first"
        );
        overdue(&s);
        save(&s, 0, "three").unwrap();
        game(&mut s, "Error", json!({"id": "a", "message": "no"}));
        assert_eq!((read(&s).as_str(), &shown(&s)[0]["waiting"]), ("two", &json!(0)));
        assert!(matches!(save(&s, 0, "four"), Ok(Saving::Sent)));
    }

    #[test]
    fn another_title_under_the_same_id_is_another_text() {
        let (_home, mut s) = session(Transport::Tls);
        for title in ["/a.txt", "/b.txt"] {
            game(
                &mut s,
                "Open",
                json!({"id": "ed", "title": title, "text": title, "version": 1}),
            );
        }
        let all = shown(&s);
        assert_eq!((&all[0]["title"], &all[0]["closed"]), (&json!("/a.txt"), &json!(true)));
        assert_eq!((&all[1]["title"], &all[1]["live"]), (&json!("/b.txt"), &json!(true)));
        assert_ne!(all[0]["id"], all[1]["id"]);
        assert!(save(&s, 0, "x").is_err());
        save(&s, 1, "x").unwrap();
    }

    #[test]
    fn a_text_of_very_many_lines_does_not_open() {
        let (_home, mut s) = session(Transport::Tls);
        for (end, lines, opens) in [
            ("\n", MOST_LINES, true),
            ("\r\n", MOST_LINES, true),
            ("\n", MOST_LINES + 1, false),
            ("\r", MOST_LINES + 1, false),
        ] {
            let text = vec!["x"; lines].join(end);
            let answer = game(&mut s, "Open", json!({"id": "a", "title": "a", "text": text}));
            assert_eq!(answer.is_empty(), opens, "{end:?} {lines}");
        }
    }

    #[test]
    fn a_text_that_does_not_open_is_said_to_the_game_and_the_player() {
        let (_home, mut s) = session(Transport::Tls);
        game(&mut s, "Offer", json!({"folder": "/"}));
        let said = |s: &Session| s.game_texts.borrow().files()["said"].clone();
        let part = |s: &mut Session, id: &str, part: u32| {
            let title = if part == 1 { id } else { "" };
            game(s, "Open", json!({"id": id, "title": title, "part": part, "parts": 2}))
        };
        // Another text between the parts: the first one is over, and the second one opens.
        part(&mut s, "a", 1);
        let answer = part(&mut s, "b", 1);
        assert_eq!((answer.len(), &answer[0].1["id"]), (1, &json!("a")));
        assert_eq!((&said(&s)[0], &said(&s)[1]), (&json!(1), &json!("a")));
        assert!(part(&mut s, "b", 2).is_empty());
        assert_eq!(shown(&s)[0]["title"], "b");
        // A later part that is wrong still has the name of its text.
        part(&mut s, "c", 1);
        assert_eq!(part(&mut s, "c", 3).len(), 1);
        assert_eq!(said(&s)[1], "c");
        for n in 1..MOST {
            game(&mut s, "Open", json!({"id": n, "title": "t"}));
        }
        assert_eq!(game(&mut s, "Open", json!({"id": "x", "title": "one more"})).len(), 1);
        assert!(said(&s)[2].as_str().unwrap().contains("too many texts"));
    }

    #[test]
    fn a_number_that_is_not_understood_does_not_make_a_whole_text() {
        let (_home, mut s) = session(Transport::Tls);
        let open = |s: &mut Session, part: Value, parts: Value| {
            game(
                s,
                "Open",
                json!({"id": "a", "title": "a", "text": "x", "part": part, "parts": parts}),
            )
        };
        for (one, two) in [(json!(1.0), json!(2.0)), (json!("1"), json!("2"))] {
            assert!(open(&mut s, one, two.clone()).is_empty());
            assert!(open(&mut s, two.clone(), two).is_empty());
            assert_eq!(read(&s), "xx");
        }
        for bad in [json!(0), json!(1.5), json!("one"), json!(-1), json!([])] {
            let answer = open(&mut s, json!(1), bad);
            assert_eq!(answer[0].0, "Client.Edit.Close");
            // The game has forgotten the id, so the tab from before cannot be saved.
            let text = shown(&s).pop().unwrap();
            assert_eq!((&text["live"], &text["closed"]), (&json!(false), &json!(true)));
            open(&mut s, json!(1), json!(1));
        }
    }

    #[test]
    fn a_text_knows_its_game() {
        let (_home, mut s) = session(Transport::Tls);
        s.profile.automation.borrow_mut().server = ("Game.Example".into(), 4000);
        game(&mut s, "Open", json!({"id": "a", "title": "a"}));
        assert_eq!(shown(&s)[0]["server"], "game.example:4000");
    }

    #[test]
    fn every_save_makes_a_new_revision_that_another_page_must_see_first() {
        let (_home, mut s) = session(Transport::Tls);
        game(&mut s, "Open", json!({"id": "a", "title": "t", "text": "old"}));
        let number = |s: &Session, key: &str| shown(s)[0][key].as_u64().unwrap();
        let (id, first) = (number(&s, "id"), number(&s, "revision"));
        s.save_game_text(id, "one".into(), first, false, false, 7).unwrap();
        game(&mut s, "Saved", json!({"id": "a"}));
        assert!(number(&s, "revision") > first);
        assert_eq!((number(&s, "opened"), number(&s, "by")), (first, 7));
        let late = s.save_game_text(id, "two".into(), first, false, false, 8);
        assert!(matches!(late, Ok(Saving::Newer)));
        assert_eq!(number(&s, "by"), 7, "nothing was sent for it");
    }

    #[test]
    fn while_typing_is_hidden_no_text_opens_but_an_answer_counts() {
        let (_home, mut s) = session(Transport::Tls);
        game(&mut s, "Open", json!({"id": "a", "title": "t", "text": "old"}));
        save(&s, 0, "new").unwrap();
        s.remote_echo = true;
        game(&mut s, "Saved", json!({"id": "a"}));
        game(&mut s, "Open", json!({"id": "b", "title": "u"}));
        assert_eq!(shown(&s).len(), 1);
        assert_eq!(shown(&s)[0]["said"][1], true);
    }

    #[test]
    fn files_open_by_name_only_while_the_game_offers_them() {
        let (_home, mut s) = session(Transport::Tls);
        let files = |s: &Session| s.game_texts.borrow().files();
        game(&mut s, "Folder", json!({"path": "/hall", "entries": ["door.c"]}));
        assert!(files(&s).is_null());
        assert!(s.get_game_file("/hall/door.c", None, false).is_err());
        game(&mut s, "Offer", json!({"folder": "/hall"}));
        assert_eq!(files(&s)["folder"], "/hall");
        assert_eq!(s.game_texts.borrow().folder()["entries"], json!([]));
        s.get_game_file("/hall", Some(0), false).unwrap();
        s.get_game_file("new.c", Some(8), true).unwrap();
        let asked = sent(&s);
        assert_eq!(asked[0], ("Client.Edit.Get".into(), json!({"path": "/hall"})));
        assert_eq!(asked[1].1, json!({"path": "new.c", "line": 8, "create": true}));
        for bad in ["", " a", "a\nb", "a\u{202e}b", &"x".repeat(513)] {
            assert!(s.get_game_file(bad, None, false).is_err(), "{bad:?}");
        }
        // Only names stand in a folder, whatever the game sends.
        let entries = json!(["guests/", "door.c", "../up", "a/b", "..", "./", "", "/", 5, "a\u{7}b"]);
        game(&mut s, "Folder", json!({"path": "/hall", "entries": entries}));
        let folder = s.game_texts.borrow().folder();
        assert_eq!(
            (&folder["path"], &folder["entries"]),
            (&json!("/hall"), &json!(["guests/", "door.c"]))
        );
        assert_eq!(files(&s)["count"], folder["count"]);
        game(
            &mut s,
            "Error",
            json!({"path": "x.c", "message": "There is no x.c", "missing": 1}),
        );
        assert_eq!(files(&s)["said"], json!([1, "x.c", "There is no x.c", true]));
        game(&mut s, "Offer", json!({}));
        assert!(files(&s).is_null() && s.get_game_file("a.c", None, false).is_err());
        game(&mut s, "Offer", json!({"folder": "/hall"}));
        s.game_texts.borrow_mut().disconnected();
        assert!(files(&s).is_null(), "the offer ends with the connection");
    }

    #[test]
    fn a_text_says_where_to_look_and_what_the_game_can_do_with_it() {
        let (_home, mut s) = session(Transport::Tls);
        let offered = json!([{"name": "reload", "label": "Reload in game", "confirm": "Sure?"}, {"name": "b"}, {"label": "no name"}, {"name": "c d"}, 5]);
        game(
            &mut s,
            "Open",
            json!({"id": "a", "title": "a.c", "new": true, "line": 8, "actions": offered}),
        );
        let text = shown(&s).remove(0);
        assert_eq!((&text["new"], &text["at"]), (&json!(true), &json!(8)));
        let labels: Vec<_> = text["actions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| &a["label"])
            .collect();
        assert_eq!(labels, ["Reload in game", "b"]);
        let id = text["id"].as_u64().unwrap();
        s.act_on_game_text(id, "reload").unwrap();
        assert_eq!(
            sent(&s),
            [("Client.Edit.Do".into(), json!({"id": "a", "action": "reload"}))]
        );
        assert!(s.act_on_game_text(id, "shutdown").is_err(), "never offered");
        game(&mut s, "Done", json!({"id": "a", "message": "Parse error", "line": 3}));
        assert_eq!(shown(&s)[0]["done"], json!([1, "Parse error", 3, null]));
        save(&s, 0, "x").unwrap();
        game(&mut s, "Saved", json!({"id": "a"}));
        assert_eq!(shown(&s)[0]["new"], false);
        game(&mut s, "Close", json!({"id": "a"}));
        assert!(s.act_on_game_text(id, "reload").is_err());
    }

    #[test]
    fn only_the_live_game_opens_texts() {
        let (_home, mut s) = session(Transport::Tls);
        let open = br#"Client.Edit.Open {"id":"a","title":"t"}"#;
        s.observe_game_texts(open, true);
        s.profile.automation.borrow_mut().connected = false;
        s.observe_game_texts(open, false);
        assert!(shown(&s).is_empty());
        s.profile.automation.borrow_mut().connected = true;
        // The whole way, as the bytes of a game.
        s.receive(b"\xff\xfb\xc9").unwrap();
        let hello = String::from_utf8_lossy(&s.take_output()).into_owned();
        assert!(hello.contains(r#""Client.Edit 1""#), "{hello}");
        s.receive(&[b"\xff\xfa\xc9" as &[u8], open, b"\xff\xf0"].concat())
            .unwrap();
        assert_eq!(shown(&s).len(), 1);
        // While the game hides a password, nothing may take the keyboard.
        s.remote_echo = true;
        s.receive(b"\xff\xfa\xc9Client.Edit.Open {\"id\":\"b\",\"title\":\"t\"}\xff\xf0")
            .unwrap();
        assert_eq!(shown(&s).len(), 1);
        // A reset of the scripts keeps the texts.
        let home = tempfile::tempdir().unwrap();
        let mut next = Session::new("Edit", home.path()).unwrap();
        next.resume_connection(&mut s);
        assert_eq!(shown(&next).len(), 1);
    }
}
