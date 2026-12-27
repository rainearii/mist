//! Only explicit saves persist built-in action IDs. Search and recency stay in the UI.
use crate::{storage::Storage, Session};
use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    revision: u32,
    pins: BTreeSet<String>,
    shortcuts: BTreeMap<String, String>,
}

fn valid_id(id: &str) -> bool {
    const UI: &str = include_str!("../../../ui/dist/index.html");
    if id.is_empty() || id.len() > 80 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_:".contains(&b)) {
        return false;
    }
    if let Some(topic) = id.strip_prefix("help:") {
        return matches!(
            topic,
            "first" | "navigation" | "actions" | "mapper" | "triggers" | "aliases" | "packages" | "output"
        );
    }
    if let Some(protocol) = id.strip_prefix("protocol:") {
        return crate::protocols::known(protocol);
    }
    if let Some(name) = id.strip_prefix("pref:") {
        return matches!(name, "font-search" | "font-ready") || UI.contains(&format!(" name=\"{name}\""));
    }
    UI.contains(&format!(" id=\"{id}\""))
}

impl Settings {
    /// The menu once had a second entry for the script editor.
    fn replace_old_editor(&mut self) {
        const OLD: &str = "automation-open";
        const NEW: &str = "script-editor";
        if self.pins.remove(OLD) {
            self.pins.insert(NEW.into());
        }
        if self.shortcuts.values().any(|id| id == NEW) {
            self.shortcuts.retain(|_, id| id != OLD);
        }
        if let Some(id) = self.shortcuts.values_mut().find(|id| *id == OLD) {
            *id = NEW.into();
        }
    }
    fn valid(&self) -> bool {
        self.pins.len() <= 256
            && self.shortcuts.len() <= 9
            && self
                .shortcuts
                .keys()
                .all(|code| matches!(code.as_bytes(), [b'D', b'i', b'g', b'i', b't', b'1'..=b'9']))
            && self.shortcuts.values().collect::<BTreeSet<_>>().len() == self.shortcuts.len()
            && self.pins.iter().chain(self.shortcuts.values()).all(|id| valid_id(id))
    }
}
struct Preferences {
    file: Storage,
    saved: Settings,
}

pub fn register(session: &Session, home: &Path) -> crate::Result<()> {
    let read = |bytes: &[u8]| {
        let mut saved: Settings = serde_json::from_slice(bytes)?;
        saved.replace_old_editor();
        if saved.valid() {
            Ok(saved)
        } else {
            Err("a value is not allowed".into())
        }
    };
    let path = home.join("action-palette.json");
    let Some((file, saved)) = crate::damaged::settings(session, &path, "action palette settings", read) else {
        return Ok(());
    };
    let saved = saved.unwrap_or_default();
    session.lua.set_app_data(RefCell::new(Preferences { file, saved }));
    Ok(())
}

pub fn snapshot(session: &Session) -> Option<Settings> {
    let state = session.lua.app_data_ref::<RefCell<Preferences>>()?;
    let saved = state.borrow().saved.clone();
    Some(saved)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    generation: u64,
    palette: Settings,
}

impl Request {
    pub fn apply(self, session: &Session, generation: u64) -> bool {
        if self.generation != generation || session.remote_echo || !session.profile.automation.borrow().connected {
            return false;
        }
        let Some(state) = session.lua.app_data_ref::<RefCell<Preferences>>() else {
            return false;
        };
        let mut state = state.borrow_mut();
        let mut next = self.palette;
        if next.revision != state.saved.revision || !next.valid() {
            return false;
        }
        let Some(revision) = next.revision.checked_add(1) else {
            return false;
        };
        next.revision = revision;
        let Ok(bytes) = serde_json::to_vec_pretty(&next) else {
            return false;
        };
        if state.file.save(&bytes).is_err() {
            return false;
        }
        state.saved = next;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn saves_only_action_ids_and_rejects_private_stale_and_concurrent_requests() {
        let dir = tempfile::tempdir().unwrap();
        let start = || {
            let mut s = Session::new("test", dir.path()).unwrap();
            register(&s, dir.path()).unwrap();
            s.connect("localhost", 23);
            s
        };
        let mut s = start();
        let stale = start();
        let request = |shortcuts: serde_json::Value| -> Request {
            serde_json::from_value(json!({"generation":7,"palette":{"revision":0,"pins":["pref:perspective","help:mapper","protocol:GMCP"],"shortcuts":shortcuts}})).unwrap()
        };
        for bad in [
            json!({"Digit0":"script-editor"}),
            json!({"Digit2":"send('command')"}),
            json!({"Digit1":"script-editor","Digit2":"script-editor"}),
            json!({"Digit2":"unknown"}),
        ] {
            assert!(!request(bad).apply(&s, 7));
        }
        let save = || request(json!({"Digit3":"script-editor"}));
        assert!(!save().apply(&s, 8));
        s.mark_remote_echo(true);
        assert!(!save().apply(&s, 7));
        assert!(!dir.path().join("action-palette.json").exists());
        s.mark_remote_echo(false);
        assert!(save().apply(&s, 7));
        assert!(!save().apply(&s, 7));
        assert!(!save().apply(&stale, 7));
        let persisted = snapshot(&start()).unwrap();
        assert_eq!(persisted.shortcuts["Digit3"], "script-editor");
        assert_eq!(persisted.pins.len(), 3);
    }

    #[test]
    fn choices_for_the_old_automation_editor_entry_move_to_the_script_editor() {
        for (shortcuts, key) in [
            (json!({"Digit1":"automation-open"}), "Digit1"),
            (json!({"Digit1":"automation-open","Digit2":"script-editor"}), "Digit2"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let saved = json!({"revision":1,"pins":["automation-open"],"shortcuts":shortcuts});
            std::fs::write(dir.path().join("action-palette.json"), saved.to_string()).unwrap();
            let s = Session::new("test", dir.path()).unwrap();
            register(&s, dir.path()).unwrap();
            let now = snapshot(&s).unwrap();
            assert!(now.pins.iter().eq(["script-editor"]));
            assert_eq!(now.shortcuts, BTreeMap::from([(key.into(), "script-editor".into())]));
        }
    }
}
