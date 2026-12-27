//! Per-profile console highlights. Only a current, explicit user edit writes to disk.
use crate::{storage::Storage, Session};
use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[derive(Clone, Deserialize, Serialize)]
#[serde(untagged)]
enum Setting {
    Flag(bool),
    Text(String),
}

// Absence means inherit. Explicit false and "none" override group defaults.
type Style = BTreeMap<String, Setting>;

fn valid_style(style: &Style) -> bool {
    style.iter().all(|(key, value)| match (key.as_str(), value) {
        ("fg" | "bg", Setting::Text(color)) => {
            color == "none"
                || color
                    .strip_prefix('#')
                    .is_some_and(|s| s.len() == 6 && s.bytes().all(|c| c.is_ascii_hexdigit()))
        }
        ("mode", Setting::Text(mode)) => matches!(
            mode.as_str(),
            "contains" | "word" | "prefix" | "suffix" | "exact" | "simple" | "wildcard"
        ),
        (
            "bold" | "italic" | "underline" | "strike" | "caseSensitive" | "wholeLine" | "firstOnly",
            Setting::Flag(_),
        ) => true,
        _ => false,
    })
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Group {
    id: u32,
    name: String,
    enabled: bool,
    style: Style,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    id: u32,
    name: String,
    enabled: bool,
    group: Option<u32>,
    pattern: String,
    style: Style,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    revision: u32,
    groups: Vec<Group>,
    rules: Vec<Rule>,
}

impl Settings {
    fn valid(&self) -> bool {
        let name = |s: &str| s.chars().count() <= 80 && !s.chars().any(char::is_control);
        let mut groups = BTreeSet::new();
        let mut rules = BTreeSet::new();
        self.groups.len() <= 32
            && self.rules.len() <= 1024
            && self
                .groups
                .iter()
                .all(|g| groups.insert(g.id) && name(&g.name) && valid_style(&g.style))
            && self.rules.iter().all(|r| {
                rules.insert(r.id)
                    && r.group.is_none_or(|id| groups.contains(&id))
                    && name(&r.name)
                    && valid_style(&r.style)
                    && !r.pattern.is_empty()
                    && r.pattern.chars().count() <= 512
                    && r.pattern.chars().all(|c| !c.is_control() || matches!(c, '\n' | '\t'))
            })
    }
}

struct Preferences {
    file: Storage,
    saved: Settings,
}

pub fn register(session: &Session, home: &Path) -> crate::Result<()> {
    let read = |bytes: &[u8]| {
        let saved: Settings = serde_json::from_slice(bytes)?;
        if saved.valid() {
            Ok(saved)
        } else {
            Err("a value is not allowed".into())
        }
    };
    let path = home.join("highlights.json");
    let Some((file, saved)) = crate::damaged::settings(session, &path, "highlights", read) else {
        return Ok(());
    };
    let saved = saved.unwrap_or_default();
    session.lua.set_app_data(RefCell::new(Preferences { file, saved }));
    Ok(())
}

pub fn snapshot(session: &Session) -> Option<Settings> {
    let state = session.lua.app_data_ref::<RefCell<Preferences>>()?;
    let settings = state.borrow().saved.clone();
    Some(settings)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    generation: u64,
    highlights: Settings,
}

impl Request {
    pub fn apply(self, session: &Session, generation: u64) -> bool {
        if session.remote_echo || !session.profile.automation.borrow().connected || self.generation != generation {
            return false;
        }
        let Some(state) = session.lua.app_data_ref::<RefCell<Preferences>>() else {
            return false;
        };
        let mut state = state.borrow_mut();
        let mut next = self.highlights;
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
    use serde_json::{json, Value};

    fn sample() -> Value {
        json!({"generation":7,"highlights":{
            "revision":0,
            "groups":[{"id":1,"name":"Chat","enabled":true,"style":{"fg":"#ABC123","bold":true,"firstOnly":true,"mode":"prefix"}}],
            "rules":[{"id":1,"name":"Warning","enabled":true,"group":1,"pattern":"alert\n\t🌊",
                "style":{"bold":false,"bg":"none","wholeLine":true,"firstOnly":false,"caseSensitive":false}}]
        }})
    }

    fn apply(s: &Session, data: Value) -> bool {
        serde_json::from_value::<crate::display::Preference>(data).is_ok_and(|edit| edit.apply(s, 7))
    }

    #[test]
    fn persistent_current_edits_only_and_offline_read_access() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("highlights.json");
        let open = || {
            let session = Session::new("demo", d.path()).unwrap();
            register(&session, d.path()).unwrap();
            session
        };
        let mut s = open();
        let mut other = open();
        assert_eq!(
            serde_json::to_value(snapshot(&s)).unwrap(),
            json!({"revision":0,"groups":[],"rules":[]})
        );
        assert!(!apply(&s, sample()));
        s.connect("localhost", 23);
        other.connect("localhost", 23);
        let mut stale = sample();
        stale["generation"] = json!(8);
        assert!(!apply(&s, stale));
        s.mark_remote_echo(true);
        assert!(!apply(&s, sample()));
        s.mark_remote_echo(false);
        assert!(!path.exists());
        assert!(apply(&s, sample()));
        assert!(!apply(&s, sample()));
        assert!(!apply(&other, sample()));
        assert_eq!(snapshot(&other).unwrap().revision, 0);
        let mut next = sample();
        next["highlights"]["revision"] = json!(1);
        let offline = open();
        assert_eq!(serde_json::to_value(snapshot(&offline)).unwrap(), next["highlights"]);
        assert!(!apply(&offline, next.clone()));
        next["highlights"]["rules"] = json!([]);
        assert!(apply(&s, next));
        let saved = snapshot(&open()).unwrap();
        assert_eq!(saved.revision, 2);
        assert!(saved.rules.is_empty());
        std::fs::write(&path, b"corrupt").unwrap();
        let bad = Session::new("demo", d.path()).unwrap();
        register(&bad, d.path()).unwrap();
        let empty = snapshot(&bad).unwrap();
        assert!(empty.rules.is_empty() && empty.revision == 0);
        assert!(!path.exists());
        let copy = format!("highlights.damaged-{}.json", crate::backups::today());
        assert_eq!(std::fs::read(d.path().join(copy)).unwrap(), b"corrupt");
    }

    #[test]
    fn rejects_bad_styles_ids_controls_and_limits_before_writing() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Session::new("demo", d.path()).unwrap();
        register(&s, d.path()).unwrap();
        s.connect("localhost", 23);
        for (key, value) in [
            ("style", json!({"fg":"red"})),
            ("style", json!({"bg":"#12345g"})),
            ("style", json!({"mode":"regex"})),
            ("style", json!({"strike":null})),
            ("style", json!({"italic":"true"})),
            ("style", json!({"firstOnly":"false"})),
            ("style", json!({"url":"bad"})),
            ("id", json!(-1)),
            ("group", json!(2)),
            ("pattern", json!("")),
            ("pattern", json!("a\rb")),
            ("pattern", json!("x".repeat(513))),
            ("name", json!("x".repeat(81))),
        ] {
            let mut bad = sample();
            bad["highlights"]["rules"][0][key] = value;
            assert!(!apply(&s, bad));
        }
        for (key, n) in [("groups", 32), ("rules", 1024)] {
            let mut bad = sample();
            let item = bad["highlights"][key][0].clone();
            bad["highlights"][key] = json!([item, item]);
            assert!(!apply(&s, bad.clone()));
            let rows: Vec<_> = (0..=n)
                .map(|id| {
                    let mut row = item.clone();
                    row["id"] = json!(id);
                    row
                })
                .collect();
            bad["highlights"][key] = json!(rows);
            assert!(!apply(&s, bad.clone()));
            bad["highlights"][key].as_array_mut().unwrap().pop();
            assert!(serde_json::from_value::<Request>(bad).unwrap().highlights.valid());
        }
        assert!(!d.path().join("highlights.json").exists());
    }
}
