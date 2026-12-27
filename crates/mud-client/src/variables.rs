//! The variables scripts hold, for the page's Variables window: shown, changed and kept between
//! launches. Everything here reads and writes tables directly. No metamethod and no text from the
//! page ever runs as Lua.
mod saved;

use crate::storage::Storage;
use mlua::{Lua, RegistryKey, Table, Value};
use mud_client::Session;
use saved::Saved;
use serde::{Deserialize, Serialize};
use std::{
    cell::{Cell, RefCell},
    cmp::Ordering,
    collections::{BTreeSet, HashSet, VecDeque},
    hash::{BuildHasher, RandomState},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// Which variables the player saves and hides.
const MARKS: &str = "variables.json";
/// The file `saveVars()` and `loadVars()` use too.
const VALUES: &str = "SavedVariables.lua";
/// The longest text the page can show in full or send.
const TEXT: usize = 256 * 1024;
/// Room for that text with every character escaped.
pub const BODY: usize = 6 * TEXT + 64 * 1024;
const NAME: usize = 256;
const MARKED: usize = 1000;
const DEPTH: usize = 32;
const PAGE: usize = 200;
const PREVIEW: usize = 200;
/// Entries looked at to list one table, to count a table inside it, and for one search.
const LISTED: usize = 10_000;
const COUNTED: usize = 1000;
const SEARCHED: usize = 20_000;
/// The desktop app may stop this process without notice, so saved variables are also written
/// while playing. A slow save waits this many times its own length before the next one.
const DELAY: Duration = Duration::from_secs(30);
const REST: u32 = 50;
/// A script may have written the file during a save. That is worth one more try.
const AGAIN: Duration = Duration::from_secs(1);

/// Names the client or its library sets later than startup.
const LATER: &[&str] = &[
    "_G",
    "_saveTable",
    "atcp",
    "channel102",
    "color_table",
    "command",
    "debug",
    "gmcp",
    "installPackage",
    "lfs",
    "line",
    "luaGlobalPath",
    "matches",
    "msdp",
    "mssp",
    "msspValues",
    "multimatches",
    "mxp",
    "nativeLuaGlobalPath",
    "speedWalkDir",
    "speedWalkPath",
    "speedWalkWeight",
    "unzip",
    "zip",
];

const CHANGED: &str = "This variable changed since it was shown. Nothing was written. Its current value is shown now.";
const GONE: &str = "This table is no longer there. The list was refreshed.";
const LOCKED: &str = "Mist or its script library uses this one, so it cannot be changed here.";
const CLOSED: &str = "The connection changed or is requesting a password. Reopen Variables after login.";
const TAKEN: &str = "That name is already in use here.";
const BAD_NAME: &str = "Enter a name of at most 256 bytes. Outside a table it must be text.";
const FAILED: &str = "Lua could not store the change.";
const FOREIGN: &str = "SavedVariables.lua holds something other than saved variables, so Mist left it as it is. Saved variables are not kept until it is fixed or moved away.";
const LARGE: &str = "The saved variables are too large: at most 100,000 entries and 8 MiB. The last save was kept.";
const UNWRITTEN: &str = "Could not write SavedVariables.lua or variables.json in this game's profile folder.";
const PLAIN: &str = "Only text, numbers, booleans and tables can be saved.";

type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Default, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Marks {
    saved: BTreeSet<String>,
    hidden: BTreeSet<String>,
}

struct State {
    home: PathBuf,
    file: Storage,
    marks: Marks,
    /// Names and tables that belong to the client. It holds the tables, so that a new one never
    /// gets the address of an old one.
    builtin: RegistryKey,
    hasher: RandomState,
    due: Instant,
    failed: bool,
    /// The save that waits for the disk.
    running: RefCell<Option<Storage>>,
    /// The last one failed there and is tried again.
    again: bool,
    /// The saved values could not be put back, so the file holds what no global does.
    unread: Cell<bool>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
enum Key {
    #[serde(rename = "s")]
    Text(String),
    /// As text, because JSON numbers lose some of Lua's.
    #[serde(rename = "n")]
    Number(String),
    #[serde(rename = "b")]
    Bool(bool),
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    String,
    Number,
    Boolean,
    Table,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
enum Action {
    List {
        path: Vec<Key>,
        offset: usize,
        builtin: bool,
        hidden: bool,
    },
    Search {
        text: String,
        builtin: bool,
        hidden: bool,
    },
    Read {
        path: Vec<Key>,
    },
    Set {
        path: Vec<Key>,
        seen: String,
        kind: Kind,
        value: String,
    },
    Rename {
        path: Vec<Key>,
        seen: String,
        key: Key,
    },
    Add {
        path: Vec<Key>,
        key: Key,
        kind: Kind,
        value: String,
    },
    Delete {
        path: Vec<Key>,
        seen: String,
    },
    Mark {
        name: String,
        saved: Option<bool>,
        hidden: Option<bool>,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    generation: u64,
    action: Action,
}

#[derive(Debug, Serialize)]
pub struct Row {
    /// None for a key the page cannot name, such as a table. Such a row is only shown.
    path: Option<Vec<Key>>,
    name: String,
    #[serde(rename = "type")]
    kind: &'static str,
    value: String,
    /// The value goes on, or the table has more entries than were counted.
    more: bool,
    /// Identifies what the page saw, so that an edit cannot replace something newer.
    seen: String,
    locked: bool,
    builtin: bool,
    /// The table contains itself on this path.
    cycle: bool,
    saved: bool,
    /// `remember()` saves it, not the player.
    script: bool,
    hidden: bool,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum Reply {
    Rows {
        rows: Vec<Row>,
        total: usize,
        /// Some entries were not looked at.
        capped: bool,
    },
    Value {
        row: Row,
        /// None if the page's text box cannot hold it unchanged.
        text: Option<String>,
    },
    Done {
        /// The change was made, but saving it failed.
        note: Option<&'static str>,
    },
}

impl Key {
    fn read(value: &Value) -> Option<Self> {
        Some(match value {
            Value::String(text) if text.as_bytes().len() <= NAME => {
                Self::Text(std::str::from_utf8(&text.as_bytes()).ok()?.to_owned())
            }
            Value::Integer(n) => Self::Number(n.to_string()),
            Value::Number(n) => Self::Number(saved::number(*n)),
            Value::Boolean(value) => Self::Bool(*value),
            _ => return None,
        })
    }

    fn value(&self, lua: &Lua) -> Result<Value> {
        match self {
            Self::Text(text) if text.len() <= NAME => lua.create_string(text).map(Value::String).map_err(|_| FAILED),
            Self::Number(text) if text.len() <= NAME => match text.trim().parse::<f64>() {
                Ok(n) if !n.is_nan() => Ok(Value::Number(n)),
                _ => Err("Enter a number such as 12 or -0.5."),
            },
            Self::Bool(value) => Ok(Value::Boolean(*value)),
            _ => Err(BAD_NAME),
        }
    }

    fn global(&self) -> Result<&str> {
        match self {
            Self::Text(name) if !name.is_empty() && name.len() <= NAME => Ok(name),
            _ => Err(BAD_NAME),
        }
    }
}

fn cut(text: &[u8], limit: usize) -> (String, bool) {
    // A character takes at most four bytes, so this never decodes a huge text.
    let part = String::from_utf8_lossy(&text[..text.len().min(4 * limit)]);
    let mut chars = part.chars();
    let short: String = chars.by_ref().take(limit).collect();
    let more = chars.next().is_some() || text.len() > 4 * limit;
    (short, more)
}

fn name(key: &Value) -> String {
    match key {
        Value::String(text) => cut(&text.as_bytes(), NAME).0,
        Value::Integer(n) => n.to_string(),
        Value::Number(n) => saved::number(*n),
        Value::Boolean(value) => value.to_string(),
        other => format!("({} key)", other.type_name()),
    }
}

fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Integer(n) => Some(*n as f64),
        Value::Number(n) => Some(*n),
        _ => None,
    }
}

/// Numbers first, in order. Then text, then everything else.
fn order(a: &Value, b: &Value) -> Ordering {
    let rank = |v: &Value| match v {
        Value::Integer(_) | Value::Number(_) => 0,
        Value::String(_) => 1,
        _ => 2,
    };
    rank(a).cmp(&rank(b)).then_with(|| match (a, b) {
        (Value::String(a), Value::String(b)) => (*a.as_bytes()).cmp(&*b.as_bytes()),
        _ => number(a)
            .zip(number(b))
            .map_or(Ordering::Equal, |(a, b)| a.total_cmp(&b)),
    })
}

fn count(table: &Table) -> usize {
    table.pairs::<Value, Value>().take(COUNTED + 1).count()
}

fn plain(value: &Value) -> bool {
    matches!(
        value,
        Value::String(_) | Value::Integer(_) | Value::Number(_) | Value::Boolean(_) | Value::Table(_)
    )
}

fn make(lua: &Lua, kind: Kind, text: &str) -> Result<Value> {
    if text.len() > TEXT {
        return Err("Text is limited to 256 KiB here.");
    }
    match kind {
        Kind::String => lua.create_string(text).map(Value::String).map_err(|_| FAILED),
        Kind::Number => match text.trim().parse::<f64>() {
            Ok(n) if n.is_finite() => Ok(Value::Number(n)),
            _ => Err("Enter a number such as 12 or -0.5."),
        },
        Kind::Boolean => match text.trim() {
            "true" => Ok(Value::Boolean(true)),
            "false" => Ok(Value::Boolean(false)),
            _ => Err("Enter true or false."),
        },
        Kind::Table => lua.create_table().map(Value::Table).map_err(|_| FAILED),
    }
}

/// Every global of a new session and every table they lead to.
fn builtins(lua: &Lua) -> mlua::Result<Table> {
    let known = lua.create_table()?;
    for name in LATER {
        known.raw_set(*name, true)?;
    }
    for pair in lua.globals().pairs::<Value, Value>() {
        known.raw_set(pair?.0, true)?;
    }
    let mut queue = vec![lua.globals()];
    while let Some(table) = queue.pop() {
        if known.raw_get::<Value>(&table)?.is_nil() {
            known.raw_set(&table, true)?;
            for pair in table.pairs::<Value, Value>() {
                let (key, value) = pair?;
                queue.extend([key, value].into_iter().filter_map(|v| match v {
                    Value::Table(table) => Some(table),
                    _ => None,
                }));
            }
        }
    }
    Ok(known)
}

/// The table `remember()` fills. A script may have put something else there.
fn remembered(lua: &Lua, create: bool) -> Option<Table> {
    match lua.globals().raw_get("_saveTable").ok()? {
        Value::Table(table) => Some(table),
        Value::Nil if create => {
            let table = lua.create_table().ok()?;
            lua.globals().raw_set("_saveTable", &table).ok()?;
            Some(table)
        }
        _ => None,
    }
}

fn remember(lua: &Lua, name: &str, value: Value) {
    if let Some(table) = remembered(lua, !value.is_nil()) {
        let _ = table.raw_set(name, value);
    }
}

impl State {
    /// Whether this name or table belongs to the client. Doubt counts as yes.
    fn known(&self, lua: &Lua, what: impl mlua::IntoLua) -> bool {
        lua.registry_value::<Table>(&self.builtin)
            .and_then(|known| known.raw_get::<Value>(what))
            .map_or(true, |found| !found.is_nil())
    }

    /// The table at a path, the tables on the way to it, and whether it is the client's.
    fn table(&self, lua: &Lua, path: &[Key]) -> Result<(Table, Vec<usize>, bool)> {
        if path.len() > DEPTH {
            return Err("That is too deep to show here.");
        }
        let mut table = lua.globals();
        let mut way = vec![table.to_pointer() as usize];
        let mut locked = false;
        for (depth, key) in path.iter().enumerate() {
            if depth == 0 {
                locked = self.known(lua, key.global()?);
            }
            let Ok(Value::Table(next)) = table.raw_get(key.value(lua)?) else {
                return Err(GONE);
            };
            locked |= self.known(lua, &next);
            way.push(next.to_pointer() as usize);
            table = next;
        }
        Ok((table, way, locked))
    }

    /// A key's table, the key itself and its value, if it can be changed.
    fn target(&self, lua: &Lua, path: &[Key], seen: Option<&str>) -> Result<(Table, Value, Value)> {
        let (key, parents) = path.split_last().ok_or(LOCKED)?;
        let (table, _, locked) = self.table(lua, parents)?;
        if locked || parents.is_empty() && self.known(lua, key.global()?) {
            return Err(LOCKED);
        }
        let key = key.value(lua)?;
        let value: Value = table.raw_get(&key).map_err(|_| CHANGED)?;
        if let Some(seen) = seen {
            if value.is_nil() || self.seen(&value) != seen {
                return Err(CHANGED);
            }
            if !plain(&value) {
                return Err("Functions and other program objects can only be looked at.");
            }
        }
        Ok((table, key, value))
    }

    fn seen(&self, value: &Value) -> String {
        let place = value.to_pointer() as usize;
        let hash = match value {
            // Lua keeps one copy of equal texts, so its address stands for a long one.
            Value::String(text) if text.as_bytes().len() > TEXT => {
                self.hasher.hash_one((1, place, text.as_bytes().len()))
            }
            Value::String(text) => self.hasher.hash_one((2, &*text.as_bytes())),
            Value::Table(table) => self.hasher.hash_one((3, place, count(table))),
            Value::Boolean(value) => self.hasher.hash_one((4, value)),
            Value::Integer(_) | Value::Number(_) => {
                self.hasher.hash_one((5, number(value).unwrap_or_default().to_bits()))
            }
            _ => self.hasher.hash_one((6, value.type_name(), place)),
        };
        format!("{hash:016x}")
    }

    fn row(&self, lua: &Lua, parents: &[Key], way: &[usize], locked: bool, key: &Value, value: &Value) -> Row {
        let path = Key::read(key)
            .filter(|key| !parents.is_empty() || key.global().is_ok())
            .map(|key| [parents, &[key]].concat());
        let top = path
            .as_ref()
            .filter(|path| path.len() == 1)
            .and_then(|path| path[0].global().ok());
        let builtin = locked || parents.is_empty() && self.known(lua, key);
        let (text, more) = match value {
            Value::String(text) => cut(&text.as_bytes(), PREVIEW),
            Value::Table(table) => {
                let count = count(table);
                (count.min(COUNTED).to_string(), count > COUNTED)
            }
            Value::Integer(_) | Value::Number(_) | Value::Boolean(_) => (name(value), false),
            _ => Default::default(),
        };
        let saved = top.is_some_and(|name| self.marks.saved.contains(name));
        Row {
            name: name(key),
            kind: match value {
                Value::Integer(_) => "number",
                other => other.type_name(),
            },
            value: text,
            more,
            seen: self.seen(value),
            locked: builtin || path.is_none() || !plain(value),
            builtin,
            cycle: matches!(value, Value::Table(table) if way.contains(&(table.to_pointer() as usize))),
            saved,
            script: !saved
                && top.is_some_and(|name| {
                    remembered(lua, false)
                        .and_then(|table| table.raw_get::<Value>(name).ok())
                        .is_some_and(|value| !value.is_nil())
                }),
            hidden: top.is_some_and(|name| self.marks.hidden.contains(name)),
            path,
        }
    }

    /// Whether the switches leave this global out.
    fn omitted(&self, lua: &Lua, key: &Value, builtin: bool, hidden: bool) -> bool {
        !builtin && self.known(lua, key)
            || !hidden && matches!(Key::read(key), Some(Key::Text(name)) if self.marks.hidden.contains(&name))
    }

    fn list(&self, lua: &Lua, path: &[Key], offset: usize, builtin: bool, hidden: bool) -> Result<Reply> {
        let (table, way, locked) = self.table(lua, path)?;
        let mut found = Vec::new();
        let mut capped = false;
        for (at, pair) in table.pairs::<Value, Value>().enumerate() {
            if at == LISTED {
                capped = true;
                break;
            }
            let Ok((key, value)) = pair else { break };
            if !path.is_empty() || !self.omitted(lua, &key, builtin, hidden) {
                found.push((key, value));
            }
        }
        if path.is_empty() {
            // Without this a saved variable that a script emptied could not be unticked.
            for name in &self.marks.saved {
                let key = Value::String(lua.create_string(name).map_err(|_| FAILED)?);
                let empty = table.raw_get::<Value>(&key).is_ok_and(|value| value.is_nil());
                if empty && !self.omitted(lua, &key, builtin, hidden) {
                    found.push((key, Value::Nil));
                }
            }
        }
        found.sort_by(|(a, _), (b, _)| order(a, b));
        Ok(Reply::Rows {
            total: found.len(),
            capped,
            rows: found
                .iter()
                .skip(offset)
                .take(PAGE)
                .map(|(key, value)| self.row(lua, path, &way, locked, key, value))
                .collect(),
        })
    }

    fn search(&self, lua: &Lua, text: &str, builtin: bool, hidden: bool) -> Result<Reply> {
        let text = text.trim().to_lowercase();
        if text.is_empty() || text.len() > NAME {
            return Err("Enter part of a name to search for.");
        }
        let mut rows = Vec::new();
        let mut capped = false;
        let mut left = SEARCHED;
        let globals = lua.globals();
        let mut seen = HashSet::from([globals.to_pointer() as usize]);
        let mut queue = VecDeque::from([(globals, Vec::new(), false)]);
        // Nearest tables first, each table once.
        'search: while let Some((table, path, locked)) = queue.pop_front() {
            for pair in table.pairs::<Value, Value>() {
                let Ok((key, value)) = pair else { break };
                if left == 0 || rows.len() == PAGE {
                    capped = true;
                    break 'search;
                }
                left -= 1;
                if path.is_empty() && self.omitted(lua, &key, builtin, hidden) {
                    continue;
                }
                if name(&key).to_lowercase().contains(&text) {
                    rows.push(self.row(lua, &path, &[], locked, &key, &value));
                }
                let (Value::Table(next), Some(step)) = (value, Key::read(&key)) else {
                    continue;
                };
                let client = self.known(lua, &next);
                if client && !builtin || path.is_empty() && step.global().is_err() {
                    continue;
                }
                if path.len() + 1 == DEPTH {
                    capped = true;
                } else if seen.insert(next.to_pointer() as usize) {
                    let locked = locked || client || path.is_empty() && self.known(lua, &key);
                    queue.push_back((next, [&path[..], &[step]].concat(), locked));
                }
            }
        }
        Ok(Reply::Rows {
            total: rows.len(),
            rows,
            capped,
        })
    }

    fn read(&self, lua: &Lua, path: &[Key]) -> Result<Reply> {
        let (key, parents) = path.split_last().ok_or(GONE)?;
        let (table, way, locked) = self.table(lua, parents)?;
        let key = key.value(lua)?;
        let value: Value = table.raw_get(&key).map_err(|_| GONE)?;
        if value.is_nil() && !matches!(path, [Key::Text(name)] if self.marks.saved.contains(name)) {
            return Err("This variable is no longer there. The list was refreshed.");
        }
        Ok(Reply::Value {
            row: self.row(lua, parents, &way, locked, &key, &value),
            text: match &value {
                Value::String(text) => {
                    let text = text.as_bytes();
                    // A text box turns every carriage return into a line break.
                    (text.len() <= TEXT && !text.contains(&b'\r'))
                        .then(|| std::str::from_utf8(&text).ok().map(str::to_owned))
                        .flatten()
                }
                Value::Integer(_) | Value::Number(_) | Value::Boolean(_) => Some(name(&value)),
                _ => Some(String::new()),
            },
        })
    }

    fn save_marks(&mut self, marks: Marks) -> Result<()> {
        if marks.saved.len() > MARKED || marks.hidden.len() > MARKED {
            return Err("At most 1,000 variables can be saved, and as many hidden.");
        }
        if marks != self.marks {
            let bytes = serde_json::to_vec_pretty(&marks).map_err(|_| UNWRITTEN)?;
            self.file.save(&bytes).map_err(|_| UNWRITTEN)?;
            self.marks = marks;
        }
        Ok(())
    }

    fn values(&self) -> Result<(Storage, Saved)> {
        // What is read next must include a save that still runs. If that one
        // fails, the next save writes the same variables again.
        drop(self.running.take());
        let file = Storage::open(&self.home.join(VALUES)).map_err(|_| UNWRITTEN)?;
        let values = Saved::parse(file.contents().unwrap_or_default()).ok_or(FOREIGN)?;
        Ok((file, values))
    }

    /// Writes the ticked variables. Whatever scripts saved themselves stays as it is.
    fn write(&self, lua: &Lua, saved: &BTreeSet<String>, dropped: Option<&str>, later: bool) -> Result<()> {
        let (mut file, mut values) = self.values()?;
        if let Some(name) = dropped {
            values.remove(name);
        }
        let mut live = Vec::new();
        for name in saved.iter().filter(|name| !self.known(lua, name.as_str())) {
            values.remove(name);
            let value: Value = lua.globals().raw_get(name.as_str()).map_err(|_| FAILED)?;
            // saveVars() then writes it too, and an export of the profile includes it.
            remember(lua, name, value.clone());
            live.push((name.clone(), value));
        }
        if !values
            .insert(live, |table| self.known(lua, table))
            .map_err(|_| FAILED)?
        {
            return Err(LARGE);
        }
        if file.contents().is_none() && values.is_empty() {
            return Ok(());
        }
        let bytes = values.bytes().ok_or(LARGE)?;
        if self.unread.get() && file.contents().is_some() {
            let label = format!("unread-{}", crate::backups::today());
            file.copy_aside(&label).map_err(|_| UNWRITTEN)?;
        }
        if later {
            file.save_later(&bytes, |_| Ok(None)).map_err(|_| UNWRITTEN)?;
            self.running.replace(Some(file));
            return Ok(());
        }
        file.save(&bytes).map_err(|_| UNWRITTEN)?;
        self.unread.set(false);
        Ok(())
    }

    /// Saves after a change to a global or to something inside it.
    fn changed(&self, lua: &Lua, path: &[Key]) -> Reply {
        let saved = matches!(path.first(), Some(Key::Text(name)) if self.marks.saved.contains(name));
        Reply::Done {
            note: saved
                .then(|| self.write(lua, &self.marks.saved, None, false).err())
                .flatten(),
        }
    }

    fn mark(&mut self, lua: &Lua, name: &str, saved: Option<bool>, hidden: Option<bool>) -> Result<Reply> {
        Key::Text(name.to_owned()).global()?;
        if self.known(lua, name) {
            return Err(LOCKED);
        }
        let mut marks = self.marks.clone();
        match hidden {
            Some(true) => drop(marks.hidden.insert(name.to_owned())),
            Some(false) => drop(marks.hidden.remove(name)),
            None => {}
        }
        let mut note = None;
        match saved {
            Some(true) if !marks.saved.contains(name) => {
                if !lua.globals().raw_get::<Value>(name).is_ok_and(|value| plain(&value)) {
                    return Err(PLAIN);
                }
                marks.saved.insert(name.to_owned());
                self.write(lua, &marks.saved, None, false)?;
                self.save_marks(marks)?;
            }
            Some(false) if marks.saved.remove(name) => {
                self.save_marks(marks)?;
                remember(lua, name, Value::Nil);
                note = self.write(lua, &self.marks.saved, Some(name), false).err();
            }
            _ => self.save_marks(marks)?,
        }
        Ok(Reply::Done { note })
    }

    /// Moves or removes what is kept about a global that got another name or was deleted.
    fn moved(&mut self, lua: &Lua, from: &str, to: Option<&str>) -> Reply {
        let mut marks = self.marks.clone();
        for set in [&mut marks.saved, &mut marks.hidden] {
            if set.remove(from) {
                set.extend(to.map(str::to_owned));
            }
        }
        let script = remembered(lua, false)
            .and_then(|table| table.raw_get::<Value>(from).ok())
            .is_some_and(|value| !value.is_nil());
        if script {
            remember(lua, from, Value::Nil);
            if let Some(to) = to {
                remember(lua, to, lua.globals().raw_get(to).unwrap_or(Value::Nil));
            }
        }
        let saved = self.marks.saved.contains(from);
        Reply::Done {
            note: self
                .save_marks(marks)
                .and_then(|()| {
                    if saved {
                        self.write(lua, &self.marks.saved, Some(from), false)
                    } else {
                        Ok(())
                    }
                })
                .err(),
        }
    }

    fn act(&mut self, lua: &Lua, action: Action) -> Result<Reply> {
        match action {
            Action::List {
                path,
                offset,
                builtin,
                hidden,
            } => self.list(lua, &path, offset, builtin, hidden),
            Action::Search { text, builtin, hidden } => self.search(lua, &text, builtin, hidden),
            Action::Read { path } => self.read(lua, &path),
            Action::Set {
                path,
                seen,
                kind,
                value,
            } => {
                let (table, key, _) = self.target(lua, &path, Some(&seen))?;
                table.raw_set(key, make(lua, kind, &value)?).map_err(|_| FAILED)?;
                Ok(self.changed(lua, &path))
            }
            Action::Rename { path, seen, key: new } => {
                let (table, key, value) = self.target(lua, &path, Some(&seen))?;
                let mut to = path.clone();
                *to.last_mut().ok_or(LOCKED)? = new.clone();
                // Also refuses a name the client uses.
                let (_, new_key, there) = self.target(lua, &to, None)?;
                if !there.is_nil() {
                    return Err(TAKEN);
                }
                table.raw_set(new_key, value).map_err(|_| FAILED)?;
                table.raw_set(key, Value::Nil).map_err(|_| FAILED)?;
                Ok(match (&path[..], &new) {
                    ([Key::Text(from)], Key::Text(to)) => self.moved(lua, from, Some(to)),
                    _ => self.changed(lua, &path),
                })
            }
            Action::Add { path, key, kind, value } => {
                let path = [path, vec![key]].concat();
                let (table, key, there) = self.target(lua, &path, None)?;
                if !there.is_nil() {
                    return Err(TAKEN);
                }
                table.raw_set(key, make(lua, kind, &value)?).map_err(|_| FAILED)?;
                Ok(self.changed(lua, &path))
            }
            Action::Delete { path, seen } => {
                let (table, key, _) = self.target(lua, &path, Some(&seen))?;
                table.raw_set(key, Value::Nil).map_err(|_| FAILED)?;
                Ok(match &path[..] {
                    [Key::Text(name)] => self.moved(lua, name, None),
                    _ => self.changed(lua, &path),
                })
            }
            Action::Mark { name, saved, hidden } => self.mark(lua, &name, saved, hidden),
        }
    }
}

impl Request {
    pub fn run(self, session: &Session, generation: u64) -> Result<Reply> {
        if self.generation != generation || session.remote_echo || !session.profile.automation.borrow().connected {
            return Err(CLOSED);
        }
        let state = session
            .lua
            .app_data_ref::<RefCell<State>>()
            .ok_or("Variables unavailable. Check variables.json in this game's profile folder.")?;
        let reply = state.borrow_mut().act(&session.lua, self.action);
        reply
    }
}

fn complain(session: &Session, reason: &str) {
    let text = format!("Variables: {reason}");
    session.profile.automation.borrow_mut().errors.push(text);
}

/// Call before any package or script runs. Their globals are the player's, everything already
/// there is the client's. Puts the saved variables back. A reset passes the session it replaces,
/// whose values are saved first.
pub fn register(session: &Session, home: &Path, previous: Option<&Session>) {
    if let Some(old) = previous {
        save(old);
    }
    let lua = &session.lua;
    let open = || -> crate::Result<State> {
        let file = Storage::open(&home.join(MARKS))?;
        let marks = match file.contents() {
            Some(bytes) => serde_json::from_slice(bytes)?,
            None => Marks::default(),
        };
        Ok(State {
            home: home.to_owned(),
            file,
            marks,
            builtin: lua.create_registry_value(builtins(lua)?)?,
            hasher: RandomState::new(),
            due: Instant::now() + DELAY,
            failed: false,
            running: RefCell::new(None),
            again: false,
            unread: Cell::new(false),
        })
    };
    let state = match open() {
        Ok(state) => state,
        Err(e) => return complain(session, &format!("ignoring unavailable {MARKS}: {e}")),
    };
    if !state.marks.saved.is_empty() {
        let restored = state.values().and_then(|(_, values)| {
            values
                .restore(lua, |name| state.marks.saved.contains(name) && !state.known(lua, name))
                .map_err(|_| FAILED)
        });
        match restored {
            Ok(values) => {
                for (name, value) in values {
                    remember(lua, &name, value.clone());
                    let _ = lua.globals().raw_set(name, value);
                }
            }
            Err(reason) => {
                state.unread.set(true);
                complain(session, reason);
            }
        }
    }
    lua.set_app_data(RefCell::new(state));
}

/// Saves the ticked variables when it is time, while the session goes on.
/// Returns when to call it again.
pub fn tick(session: &Session) -> Option<Duration> {
    let state = session.lua.app_data_ref::<RefCell<State>>()?;
    let mut state = state.borrow_mut();
    let mut running = state.running.take();
    if let Some(done) = running.as_mut().map(Storage::poll) {
        match done {
            None => {
                state.running.replace(running);
                return Some(crate::rules_save::SAVING);
            }
            Some(Ok(_)) => {
                state.unread.set(false);
                state.again = false;
                state.failed = false;
            }
            Some(Err(_)) if !state.again => {
                state.again = true;
                state.due = Instant::now() + AGAIN;
            }
            Some(Err(_)) => state.finished(session, Err(UNWRITTEN)),
        }
    }
    if state.marks.saved.is_empty() {
        return None;
    }
    if state.due <= Instant::now() {
        state.save(session, true);
        if state.running.get_mut().is_some() {
            return Some(crate::rules_save::SAVING);
        }
    }
    Some(state.due.saturating_duration_since(Instant::now()))
}

/// Writes the ticked variables and returns when they are on the disk.
pub fn save(session: &Session) {
    if let Some(state) = session.lua.app_data_ref::<RefCell<State>>() {
        let mut state = state.borrow_mut();
        if !state.marks.saved.is_empty() {
            state.save(session, false);
        }
    }
}

impl State {
    fn save(&mut self, session: &Session, later: bool) {
        let start = Instant::now();
        let result = self.write(&session.lua, &self.marks.saved, None, later);
        self.due = Instant::now() + DELAY.max(start.elapsed() * REST);
        if self.running.get_mut().is_none() {
            self.finished(session, result);
        }
    }

    /// Only the first failure in a row is reported.
    fn finished(&mut self, session: &Session, result: Result<()>) {
        self.again = false;
        let known = std::mem::replace(&mut self.failed, result.is_err());
        if let (Err(reason), false) = (result, known) {
            complain(session, reason);
        }
    }
}

#[cfg(test)]
mod tests;
