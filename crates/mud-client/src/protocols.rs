//! Explicit negotiation preferences for the next graphical launch.
//! Never persist negotiated state, script overrides or server-supplied names.
use crate::{damaged, profile_save, storage::Storage, Result, Session};
use serde::Deserialize;
use std::{cell::RefCell, collections::BTreeMap, path::Path};

type Choices = BTreeMap<String, bool>;

const SWITCHES: &[(&str, &str)] = &[
    ("GMCP", "enableGMCP"),
    ("MSSP", "enableMSSP"),
    ("MSDP", "enableMSDP"),
    ("MSP", "enableMSP"),
    ("MXP", "enableMXP"),
    ("NAWS", "enableNAWS"),
    ("CHARSET", "enableCHARSET"),
    ("NEW-ENVIRON", "enableNEWENVIRON"),
    ("MNES", "enableMNES"),
    ("MTTS", "enableMTTS"),
    ("Screen reader", "advertiseScreenReader"),
    ("TTYPE version", "versionInTTYPE"),
    ("MCCP", "specialForceCompressionOff"),
];

struct Preferences {
    file: Storage,
    saved: Choices,
}

pub fn known(key: &str) -> bool {
    SWITCHES.iter().any(|&(name, _)| key == name)
}

fn valid(values: &Choices) -> bool {
    values.keys().all(|key| known(key))
}

pub fn register(session: &Session, home: &Path) -> Result<()> {
    let read = |bytes: &[u8]| {
        let saved: Choices = serde_json::from_slice(bytes)?;
        match saved.keys().find(|key| !known(key)) {
            Some(key) => Err(format!("unknown field `{key}`").into()),
            None => Ok(saved),
        }
    };
    let path = home.join("telnet-options.json");
    let Some((file, saved)) = damaged::settings(session, &path, "Telnet options", read) else {
        return Ok(());
    };
    let saved = saved.unwrap_or_default();
    let settings = SWITCHES
        .iter()
        .filter_map(|&(name, key)| {
            let enabled = *saved.get(name)?;
            Some((key.to_owned(), (enabled ^ (name == "MCCP")).into()))
        })
        .collect();
    profile_save::restore_settings(session, settings)?;
    session.lua.set_app_data(RefCell::new(Preferences { file, saved }));
    Ok(())
}

pub fn snapshot(session: &Session) -> Option<serde_json::Value> {
    let state = session.lua.app_data_ref::<RefCell<Preferences>>()?;
    let config = session.profile.config.borrow();
    let current: BTreeMap<_, _> = SWITCHES
        .iter()
        .map(|&(name, key)| (name, config.switch(key).expect("registered switch") ^ (name == "MCCP")))
        .collect();
    Some(serde_json::json!({"current":current, "saved":state.borrow().saved}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    profile: u64,
    saved: Choices,
    protocols: Choices,
}

impl Request {
    pub fn apply(self, session: &Session, generation: u64) -> bool {
        if session.remote_echo
            || !session.profile.automation.borrow().connected
            || self.profile != generation
            || !valid(&self.protocols)
        {
            return false;
        }
        let Some(state) = session.lua.app_data_ref::<RefCell<Preferences>>() else {
            return false;
        };
        let mut state = state.borrow_mut();
        if self.saved != state.saved {
            return false;
        }
        let Ok(bytes) = serde_json::to_vec_pretty(&self.protocols) else {
            return false;
        };
        if state.file.save(&bytes).is_err() {
            return false;
        }
        state.saved = self.protocols;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_only_reviewed_options_and_waits_for_next_launch() {
        let dir = tempfile::tempdir().unwrap();
        let open = || {
            let mut s = Session::new("Harbour", dir.path()).unwrap();
            register(&s, dir.path()).unwrap();
            s.connect("localhost", 1234);
            s
        };
        let mut session = open();
        let edit = || Request {
            profile: 1,
            saved: Choices::new(),
            protocols: Choices::from([("GMCP".into(), false), ("MCCP".into(), false), ("MSDP".into(), true)]),
        };
        let mut bad = edit();
        bad.protocols.insert("logInHTML".into(), true);
        assert!(!bad.apply(&session, 1));
        assert!(!edit().apply(&session, 2));
        session.mark_remote_echo(true);
        assert!(!edit().apply(&session, 1));
        session.mark_remote_echo(false);
        let old = open();
        assert!(edit().apply(&session, 1));
        assert!(!edit().apply(&session, 1));
        assert!(!edit().apply(&old, 1));
        assert_eq!(snapshot(&session).unwrap()["current"]["GMCP"], true);
        let next = open();
        next.lua.load("assert(not getConfig('enableGMCP') and getConfig('enableMSDP') and getConfig('specialForceCompressionOff'))").exec().unwrap();
        assert_eq!(snapshot(&next).unwrap()["current"]["MCCP"], false);
        assert!(Request {
            profile: 1,
            saved: edit().protocols,
            protocols: Choices::new()
        }
        .apply(&next, 1));
        assert_eq!(snapshot(&open()).unwrap()["current"]["MCCP"], true);
    }

    #[test]
    fn unknown_settings_never_reach_lua() {
        let dir = tempfile::tempdir().unwrap();
        let session = Session::new("Harbour", dir.path()).unwrap();
        let path = dir.path().join("telnet-options.json");
        let newer = br#"{"GMCP":false,"logInHTML":true}"#;
        std::fs::write(&path, newer).unwrap();
        register(&session, dir.path()).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), newer);
        assert!(snapshot(&session).is_none());
        session
            .lua
            .load("assert(getConfig('enableGMCP') and not getConfig('logInHTML'))")
            .exec()
            .unwrap();
    }
}
