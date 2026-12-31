//! Texts that scripts open in the notepad for the player to edit. Nothing here is written to
//! disk: a save hands the text to the script that opened it.
use crate::notepad::{clean, LIMIT};
use mlua::{Function, RegistryKey, Value};
use mud_client::Session;
use serde::Serialize;
use serde_json::json;
use std::cell::RefCell;

const MOST: usize = 20;

#[derive(Serialize)]
struct Open {
    id: u64,
    title: String,
    /// The package that opened it. Empty for a script of the player.
    from: String,
    /// Goes up when the script opens the same title again.
    revision: u64,
    /// What the script said about the last save: a counter, whether it is saved, and its words.
    said: (u64, bool, String),
    #[serde(skip)]
    text: String,
    /// Handed to the script, which has not said yet that it is saved.
    #[serde(skip)]
    sent: Option<String>,
    #[serde(skip)]
    save: RegistryKey,
}

#[derive(Default)]
struct Texts {
    last: u64,
    open: Vec<Open>,
}

pub fn register(session: &Session) -> mlua::Result<()> {
    session.lua.set_app_data(RefCell::new(Texts::default()));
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
            let last = texts.last;
            if let Some(old) = texts.open.iter_mut().find(|t| t.title == title && t.from == from) {
                old.revision = last;
                old.text = text.into();
                old.sent = None;
                old.save = save;
            } else if texts.open.len() == MOST {
                return refuse("too many texts are open");
            } else {
                texts.open.push(Open {
                    id: last,
                    title,
                    from,
                    revision: last,
                    said: Default::default(),
                    text: text.into(),
                    sent: None,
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
            let found = texts.open.iter_mut().find(|t| t.title == title && t.from == from);
            Ok(found.is_some_and(|text| {
                text.said = (text.said.0 + 1, saved, words);
                if saved {
                    text.text = text.sent.take().unwrap_or(std::mem::take(&mut text.text));
                }
                true
            }))
        },
    )?;
    session.lua.globals().set("mistTextSaved", said)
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
    texts.map_or_else(|| json!([]), |texts| json!(texts.borrow().open))
}

const GONE: &str = "The script that opened this text is gone. Copy the text to keep it.";

pub fn read(session: &Session, id: u64) -> Result<serde_json::Value, String> {
    let texts = session.lua.app_data_ref::<RefCell<Texts>>().ok_or(GONE)?;
    let texts = texts.borrow();
    let text = texts.open.iter().find(|t| t.id == id).ok_or(GONE)?;
    Ok(json!({"text": text.text, "revision": text.revision}))
}

pub fn close(session: &Session, id: u64) {
    if let Some(texts) = session.lua.app_data_ref::<RefCell<Texts>>() {
        texts.borrow_mut().open.retain(|t| t.id != id);
    }
}

/// Hands the text to its script. `saved` is false while the script still works on it.
pub fn save(session: &Session, id: u64, text: String) -> Result<serde_json::Value, String> {
    if text.len() > LIMIT {
        return Err("Texts are limited to 1 MiB.".into());
    }
    if session.profile.automation.borrow().halted() {
        return Err("Scripts are stopped. Resume automation, then save again.".into());
    }
    let lua = &session.lua;
    let save: Function = {
        let texts = lua.app_data_ref::<RefCell<Texts>>().ok_or(GONE)?;
        let mut texts = texts.borrow_mut();
        let open = texts.open.iter_mut().find(|t| t.id == id).ok_or(GONE)?;
        open.sent = Some(text.clone());
        lua.registry_value(&open.save).map_err(|_| GONE)?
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
    if let Some(texts) = lua.app_data_ref::<RefCell<Texts>>() {
        if let Some(open) = texts.borrow_mut().open.iter_mut().find(|t| t.id == id) {
            if saved {
                open.text = text;
            }
        }
    }
    Ok(json!({"saved": saved, "message": words}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> (tempfile::TempDir, Session) {
        let home = tempfile::tempdir().unwrap();
        let s = Session::new("Texts", home.path()).unwrap();
        register(&s).unwrap();
        (home, s)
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
        assert_eq!(save(&s, id, "two é".into()).unwrap()["saved"], true);
        assert_eq!(s.lua.globals().get::<String>("got").unwrap(), "two é");
        assert_eq!(read(&s, id).unwrap()["text"], "two é");
        close(&s, id);
        assert!(save(&s, id, "three".into()).unwrap_err().contains("gone"));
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
        assert_eq!(
            save(&s, 1, "x".into()).unwrap(),
            json!({"saved": false, "message": "Sending"})
        );
        assert!(save(&s, 2, "x".into()).unwrap_err().contains("no disk"));
        assert_eq!(s.profile.automation.borrow().errors.len(), 1);
        assert_eq!(
            save(&s, 3, "x".into()).unwrap(),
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
        assert!(save(&s, 1, "x".into()).unwrap_err().contains("stopped"));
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
        assert_eq!((&shown[0]["id"], &shown[0]["revision"]), (&json!(1), &json!(2)));
        assert_eq!(read(&s, 1).unwrap()["text"], "two");
    }
}
