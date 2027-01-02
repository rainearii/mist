//! Texts that scripts open in the notepad for the player to edit. Nothing here is written to
//! disk: a save hands the text to the script that opened it. The texts that the game itself opens
//! are in the same list, and a save sends them back to the game (see `game_texts`).
use crate::{
    notepad::{clean, LIMIT},
    storage::Storage,
};
use mlua::{Function, RegistryKey, Value};
use mud_client::{
    game_texts::{Saving, FIRST, PATIENCE},
    Session,
};
use serde::Serialize;
use serde_json::json;
use std::{
    cell::RefCell,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
};

const MOST: usize = 20;

#[derive(Serialize)]
struct Open {
    id: u64,
    title: String,
    /// The package that opened it. Empty for a script of the player.
    from: String,
    /// Goes up with every new text, from the script or from a save.
    revision: u64,
    /// Goes up when the script opens the same title again.
    opened: u64,
    /// The same for the same text, also after the script has started again.
    version: String,
    /// The number that the page gave to the last save.
    by: u64,
    /// What the script said about the last save: a counter, whether it is saved, and its words.
    said: (u64, bool, String),
    /// The script has opened its own text again since the save that it now calls saved.
    replaced: bool,
    #[serde(skip)]
    renewed: bool,
    #[serde(skip)]
    text: String,
    /// Handed to the script, which has not said yet that it is saved.
    #[serde(skip)]
    sent: Option<String>,
    /// The text before the last save, in case the script takes its word back.
    #[serde(skip)]
    before: Option<String>,
    #[serde(skip)]
    save: RegistryKey,
}

#[derive(Default)]
struct Texts {
    last: u64,
    /// Scripts that start again count from here on, so no revision comes twice. In millionths of a second.
    start: u64,
    open: Vec<Open>,
}

impl Texts {
    /// Puts a saved text in the place of the one before.
    fn store(&mut self, at: usize, text: String) {
        self.last += 1;
        let open = &mut self.open[at];
        (open.revision, open.version) = (self.start + self.last, version(&text));
        open.before = Some(std::mem::replace(&mut open.text, text));
        open.sent = None;
    }
}

/// The games where the player agreed to send texts without encryption.
struct Agreed {
    path: PathBuf,
    games: Vec<String>,
}

pub fn register(session: &Session, home: &Path) -> mlua::Result<()> {
    let path = std::path::absolute(home)?.join("unencrypted-editing.json");
    let saved = Storage::open(&path).ok();
    let games = saved.and_then(|file| serde_json::from_slice(file.contents()?).ok());
    session.lua.set_app_data(RefCell::new(Agreed {
        path,
        games: games.unwrap_or_default(),
    }));
    session.lua.set_app_data(RefCell::new(Texts {
        start: std::time::SystemTime::UNIX_EPOCH
            .elapsed()
            .map_or(0, |time| time.as_micros() as u64),
        ..Texts::default()
    }));
    let automation = session.profile.automation.clone();
    let open = session.lua.create_function(
        move |lua, (title, text, save): (mlua::LuaString, mlua::LuaString, Value)| {
            let refuse = |why: &str| Ok((false, Some(format!("mistOpenText: {why}"))));
            let Value::Function(save) = save else {
                return refuse("the third value must be the function that saves the text");
            };
            let Some(title) = clean(&title.to_string_lossy()) else {
                return refuse("the title is empty or too long");
            };
            let bytes = text.as_bytes();
            if bytes.len() > LIMIT {
                return refuse("texts are limited to 1 MiB");
            }
            let Ok(text) = std::str::from_utf8(&bytes) else {
                return refuse("the text is not valid UTF-8");
            };
            let from = automation
                .try_borrow()
                .ok()
                .and_then(|state| state.package_calling(lua))
                .unwrap_or_default();
            let save = lua.create_registry_value(save)?;
            let Some(texts) = lua.app_data_ref::<RefCell<Texts>>() else {
                return refuse("not available here");
            };
            let mut texts = texts.borrow_mut();
            texts.last += 1;
            let (last, revision) = (texts.last, texts.start + texts.last);
            if let Some(old) = texts.open.iter_mut().find(|t| t.title == title && t.from == from) {
                (old.revision, old.opened, old.version) = (revision, revision, version(text));
                old.text = text.into();
                (old.sent, old.before) = (None, None);
                old.renewed = true;
                old.save = save;
            } else if texts.open.len() == MOST {
                return refuse("too many texts are open");
            } else {
                texts.open.push(Open {
                    id: last,
                    title,
                    from,
                    revision,
                    opened: revision,
                    version: version(text),
                    by: 0,
                    said: Default::default(),
                    replaced: false,
                    renewed: false,
                    text: text.into(),
                    sent: None,
                    before: None,
                    save,
                });
            }
            Ok((true, None))
        },
    )?;
    session.lua.globals().set("mistOpenText", open)?;
    let automation = session.profile.automation.clone();
    let said = session.lua.create_function(
        move |lua, (title, saved, words): (mlua::LuaString, bool, Option<mlua::LuaString>)| {
            let title = clean(&title.to_string_lossy()).unwrap_or_default();
            let from = automation
                .try_borrow()
                .ok()
                .and_then(|state| state.package_calling(lua))
                .unwrap_or_default();
            let words = words.map(|w| short(&w.to_string_lossy())).unwrap_or_default();
            let Some(texts) = lua.app_data_ref::<RefCell<Texts>>() else {
                return Ok(false);
            };
            let mut texts = texts.borrow_mut();
            let Some(at) = texts.open.iter().position(|t| t.title == title && t.from == from) else {
                return Ok(false);
            };
            let open = &mut texts.open[at];
            open.said = (open.said.0 + 1, saved, words);
            open.replaced = saved && open.renewed;
            // Two saves can wait for the script at once. A no after a yes is for the text that counts as saved.
            let text = if saved {
                open.sent.take()
            } else if open.sent.is_none() {
                open.before.take()
            } else {
                None
            };
            if let Some(text) = text {
                texts.store(at, text);
            }
            if !saved {
                texts.open[at].before = None;
            }
            Ok(true)
        },
    )?;
    session.lua.globals().set("mistTextSaved", said)
}

fn version(text: &str) -> String {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    format!("{:x}", hasher.finish())
}

fn short(text: &str) -> String {
    let one: String = text
        .chars()
        .take(200)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    one.trim().to_owned()
}

pub fn snapshot(session: &Session) -> serde_json::Value {
    let texts = session.lua.app_data_ref::<RefCell<Texts>>();
    let scripts = texts.map_or_else(Vec::new, |texts| texts.borrow().open.iter().map(|t| json!(t)).collect());
    let game = session.game_texts.borrow().snapshot();
    json!([scripts, game].concat())
}

/// Sends the text back to the game. An unencrypted connection needs the player's word once.
pub fn save_to_game(
    session: &Session,
    id: u64,
    text: String,
    revision: u64,
    overwrite: bool,
    agree: bool,
    by: u64,
) -> Result<serde_json::Value, String> {
    let (host, port) = session.profile.automation.borrow().server.clone();
    let game = format!("{}:{port}", host.to_ascii_lowercase());
    let agreed = session.lua.app_data_ref::<RefCell<Agreed>>().ok_or(GONE)?;
    let mut agreed = agreed.borrow_mut();
    if agree && !agreed.games.contains(&game) {
        agreed.games.push(game.clone());
        // If this fails, the question comes again the next time the game starts.
        let games = json!(agreed.games).to_string();
        if let Err(error) = Storage::open(&agreed.path).and_then(|mut file| file.save(games.as_bytes())) {
            eprintln!("Could not keep the answer about unencrypted editing: {error}");
        }
    }
    Ok(
        match session.save_game_text(id, text, revision, overwrite, agreed.games.contains(&game), by)? {
            Saving::Sent => json!({"saved": false, "message": "Sending…", "wait": PATIENCE.as_millis() as u64}),
            Saving::Newer => json!({"saved": false, "message": "Not saved", "newer": true}),
            Saving::Unencrypted => json!({"saved": false, "message": "Not saved", "unencrypted": true}),
        },
    )
}

const GONE: &str = "The script that opened this text is gone. Copy the text to keep it.";

pub fn read(session: &Session, id: u64) -> Result<serde_json::Value, String> {
    if id >= FIRST {
        let text = session.game_texts.borrow().read(id);
        return text.ok_or_else(|| "The game has closed this text. Copy your words to keep them.".into());
    }
    let texts = session.lua.app_data_ref::<RefCell<Texts>>().ok_or(GONE)?;
    let texts = texts.borrow();
    let text = texts.open.iter().find(|t| t.id == id).ok_or(GONE)?;
    Ok(json!({"text": text.text, "revision": text.revision}))
}

pub fn close(session: &Session, id: u64) {
    session.close_game_text(id);
    if let Some(texts) = session.lua.app_data_ref::<RefCell<Texts>>() {
        texts.borrow_mut().open.retain(|t| t.id != id);
    }
}

/// Hands the text to its script. `saved` is false while the script still works on it. `revision`,
/// `overwrite` and `by` are as in `save_to_game`.
pub fn save(
    session: &Session,
    id: u64,
    text: String,
    revision: u64,
    overwrite: bool,
    by: u64,
) -> Result<serde_json::Value, String> {
    if text.len() > LIMIT {
        return Err("Texts are limited to 1 MiB.".into());
    }
    if session.profile.automation.borrow().halted() {
        return Err("Scripts are stopped. Resume automation, then save again.".into());
    }
    let lua = &session.lua;
    let (save, opened): (Function, u64) = {
        let texts = lua.app_data_ref::<RefCell<Texts>>().ok_or(GONE)?;
        let mut texts = texts.borrow_mut();
        let open = texts.open.iter_mut().find(|t| t.id == id).ok_or(GONE)?;
        // Another page has saved it, or the script has opened it again, since the page read it.
        if revision != open.revision && !overwrite {
            return Ok(json!({"saved": false, "message": "Not saved", "newer": true}));
        }
        (open.sent, open.by) = (Some(text.clone()), by);
        open.renewed = false;
        (lua.registry_value(&open.save).map_err(|_| GONE)?, open.opened)
    };
    // The script can open or close texts itself, so nothing is borrowed here.
    let result =
        mud_lua::automation::with_caller(lua, false, || save.call::<(Value, Value)>(lua.create_string(&text)?));
    let (good, words) = match result {
        Ok((good, words)) => (good, words),
        Err(error) => {
            let error = error.to_string();
            let line = short(error.lines().next().unwrap_or_default());
            session.profile.automation.borrow_mut().errors.push(error);
            return Err(format!("The script failed: {line}"));
        }
    };
    let words = match words {
        Value::String(words) => short(&words.to_string_lossy()),
        _ => String::new(),
    };
    // As in most Lua functions, false or nil with a reason means no. Nothing at all means yes.
    let saved = !matches!(good, Value::Boolean(false)) && !(good.is_nil() && !words.is_empty());
    let mut now = revision;
    if let Some(texts) = lua.app_data_ref::<RefCell<Texts>>() {
        let mut texts = texts.borrow_mut();
        if let Some(at) = texts.open.iter().position(|t| t.id == id) {
            // If the script has opened it again from there, that is the newest text.
            if saved && texts.open[at].opened == opened {
                texts.store(at, text);
            }
            now = texts.open[at].revision;
        }
    }
    Ok(json!({"saved": saved, "message": words, "revision": now}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> (tempfile::TempDir, Session) {
        let home = tempfile::tempdir().unwrap();
        let s = Session::new("Texts", home.path()).unwrap();
        register(&s, home.path()).unwrap();
        (home, s)
    }

    fn put(s: &Session, id: u64, text: &str) -> Result<serde_json::Value, String> {
        let revision = read(s, id).map_or(0, |text| text["revision"].as_u64().unwrap());
        let mut answer = save(s, id, text.into(), revision, false, 1)?;
        answer.as_object_mut().unwrap().remove("revision");
        Ok(answer)
    }

    #[test]
    fn a_script_can_take_its_word_back_for_the_second_of_two_saves() {
        let (_home, s) = session();
        s.lua
            .load(r#"mistOpenText("a", "one", function() return false, "Sending" end)"#)
            .exec()
            .unwrap();
        let say = |saved: bool| {
            s.lua
                .load(format!("assert(mistTextSaved('a', {saved}))"))
                .exec()
                .unwrap();
            read(&s, 1).unwrap()["text"].as_str().unwrap().to_owned()
        };
        put(&s, 1, "two").unwrap();
        put(&s, 1, "three").unwrap();
        assert_eq!(say(true), "three");
        assert_eq!(say(false), "one", "the yes was for the first");
        assert_eq!(say(false), "one");
        put(&s, 1, "four").unwrap();
        assert_eq!(say(false), "one");
        assert_eq!(say(true), "four", "the no was for an older one");
    }

    #[test]
    fn a_page_cannot_save_over_a_text_that_it_has_not_seen() {
        let (_home, s) = session();
        let open = |text: &str| {
            s.lua
                .load(format!("mistOpenText('a', '{text}', function(new) got = new end)"))
                .exec()
                .unwrap();
            read(&s, 1).unwrap()["revision"].as_u64().unwrap()
        };
        let first = open("one");
        let version = snapshot(&s)[0]["version"].clone();
        let saved = save(&s, 1, "two".into(), first, false, 7).unwrap();
        assert_eq!(saved["revision"], read(&s, 1).unwrap()["revision"]);
        assert_ne!(saved["revision"], first);
        assert_eq!(snapshot(&s)[0]["by"], 7);
        assert_eq!(save(&s, 1, "other".into(), first, false, 8).unwrap()["newer"], true);
        assert_eq!(s.lua.globals().get::<String>("got").unwrap(), "two");
        assert_eq!(save(&s, 1, "other".into(), first, true, 8).unwrap()["saved"], true);
        // The same words have the same version, so changes to them stay good.
        open("one");
        assert_eq!(snapshot(&s)[0]["version"], version);
    }

    #[test]
    fn a_script_can_open_the_text_again_while_it_saves() {
        let (_home, s) = session();
        s.lua
            .load(
                r#"function store(text) mistOpenText("a", text:upper(), store) end
                mistOpenText("a", "one", store)"#,
            )
            .exec()
            .unwrap();
        put(&s, 1, "two").unwrap();
        assert_eq!(read(&s, 1).unwrap()["text"], "TWO");
    }

    #[test]
    fn a_save_hands_the_text_to_its_script() {
        let (_home, s) = session();
        s.lua
            .load(r#"assert(mistOpenText("heal.lua", "one", function(text) got = text end))"#)
            .exec()
            .unwrap();
        let shown = snapshot(&s);
        assert_eq!(shown[0]["title"], "heal.lua");
        assert!(!shown.to_string().contains("one"), "the text itself is asked for apart");
        let id = shown[0]["id"].as_u64().unwrap();
        assert_eq!(read(&s, id).unwrap()["text"], "one");
        assert_eq!(put(&s, id, "two é").unwrap()["saved"], true);
        assert_eq!(s.lua.globals().get::<String>("got").unwrap(), "two é");
        assert_eq!(read(&s, id).unwrap()["text"], "two é");
        close(&s, id);
        assert!(put(&s, id, "three").unwrap_err().contains("gone"));
        assert_eq!(s.lua.globals().get::<String>("got").unwrap(), "two é");
    }

    #[test]
    fn a_script_can_refuse_fail_or_answer_later() {
        let (_home, s) = session();
        s.lua
            .load(
                r#"mistOpenText("a", "", function() return false, "Sending" end)
                mistOpenText("b", "", function() error("no disk") end)
                mistOpenText("c", "", function() return nil, "read only" end)"#,
            )
            .exec()
            .unwrap();
        assert_eq!(put(&s, 1, "x").unwrap(), json!({"saved": false, "message": "Sending"}));
        assert!(put(&s, 2, "x").unwrap_err().contains("no disk"));
        assert_eq!(s.profile.automation.borrow().errors.len(), 1);
        assert_eq!(
            put(&s, 3, "x").unwrap(),
            json!({"saved": false, "message": "read only"})
        );
        s.lua
            .load(
                r#"assert(mistTextSaved("a", true, "Stored"))
            assert(not mistTextSaved("z", true))"#,
            )
            .exec()
            .unwrap();
        assert_eq!(snapshot(&s)[0]["said"], json!([1, true, "Stored"]));
        // A reload of the page shows what the script has, not what it refused.
        assert_eq!(read(&s, 1).unwrap()["text"], "x");
        assert_eq!(read(&s, 3).unwrap()["text"], "");
        s.profile.automation.borrow_mut().paused = true;
        assert!(put(&s, 1, "x").unwrap_err().contains("stopped"));
    }

    #[test]
    fn the_same_title_replaces_its_text_and_bad_calls_are_refused() {
        let (_home, s) = session();
        s.lua
            .load(
                r#"assert(mistOpenText("a", "one", print)); assert(mistOpenText("a", "two", print))
                assert(not mistOpenText("a", "x")); assert(not mistOpenText(" ", "x", print))
                assert(not mistOpenText("a", "\255", print))
                assert(not mistOpenText("a", ("x"):rep(1024 * 1024 + 1), print))
                for n = 2, 20 do assert(mistOpenText("t" .. n, "", print)) end
                local ok, why = mistOpenText("one more", "", print)
                assert(not ok and why:find("too many"))"#,
            )
            .exec()
            .unwrap();
        let shown = snapshot(&s);
        assert_eq!(shown.as_array().unwrap().len(), MOST);
        let revision = shown[0]["revision"].as_u64().unwrap();
        assert_eq!(shown[0]["id"], 1);
        assert!((2..1 << 53).contains(&revision), "a page can count with it");
        // Scripts that start again must not come to the same number for another text.
        let (_home, other) = session();
        other
            .lua
            .load(r#"mistOpenText("a", "one", print) mistOpenText("a", "three", print)"#)
            .exec()
            .unwrap();
        assert!(snapshot(&other)[0]["revision"].as_u64().unwrap() > revision);
        assert_eq!(read(&s, 1).unwrap()["text"], "two");
    }

    #[test]
    fn unencrypted_saves_are_agreed_once_for_each_game() {
        let (home, mut s) = session();
        let connect = |s: &mut Session, host: &str| {
            let mut state = s.profile.automation.borrow_mut();
            state.connected = true;
            state.server = (host.into(), 4000);
        };
        let open = |s: &mut Session| {
            s.receive(b"\xff\xfb\xc9\xff\xfa\xc9Client.Edit.Open {\"id\":\"a\",\"title\":\"t\"}\xff\xf0")
                .unwrap();
            let shown = snapshot(s);
            let text = shown.as_array().unwrap().last().unwrap().clone();
            (text["id"].as_u64().unwrap(), text["revision"].as_u64().unwrap())
        };
        connect(&mut s, "Game.example");
        let (id, revision) = open(&mut s);
        let asks = |s: &Session, (id, revision), agree| {
            save_to_game(s, id, "x".into(), revision, false, agree, 1).unwrap()["unencrypted"] == true
        };
        assert!(asks(&s, (id, revision), false));
        assert!(!asks(&s, (id, revision), true));
        // The next start knows it, for this game and no other.
        let mut s = Session::new("Texts", home.path()).unwrap();
        register(&s, home.path()).unwrap();
        connect(&mut s, "game.example");
        let text = open(&mut s);
        assert!(!asks(&s, text, false));
        let mut s = Session::new("Texts", home.path()).unwrap();
        register(&s, home.path()).unwrap();
        connect(&mut s, "other.example");
        let text = open(&mut s);
        assert!(asks(&s, text, false));
    }
}
