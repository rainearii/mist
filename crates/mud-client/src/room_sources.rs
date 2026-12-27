//! Explicit per-profile overrides for the room inspector, independent of map edits.
use crate::{storage::Storage, Session};
use mud_client::room_data::RoomData;
use serde::{Deserialize, Serialize};
use std::{cell::RefCell, collections::BTreeMap, path::Path};

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    revision: u32,
    #[serde(default, rename = "liveTerrain", skip_serializing_if = "std::ops::Not::not")]
    live_terrain: bool,
    #[serde(default, rename = "liveScene", skip_serializing_if = "std::ops::Not::not")]
    live_scene: bool,
    #[serde(default, rename = "liveCounts", skip_serializing_if = "std::ops::Not::not")]
    live_counts: bool,
    choices: BTreeMap<String, String>,
}
impl Settings {
    fn valid(&self) -> bool {
        self.choices.len() <= 23
            && self
                .choices
                .iter()
                .all(|(property, path)| RoomData::valid_source(property, path))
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
    let path = home.join("room-sources.json");
    let Some((file, saved)) = crate::damaged::settings(session, &path, "room source settings", read) else {
        return Ok(());
    };
    let saved = saved.unwrap_or_default();
    session.lua.set_app_data(RefCell::new(Preferences { file, saved }));
    Ok(())
}

pub fn occupants(session: &Session, player: &mud_core::map::Room) -> Option<serde_json::Value> {
    let state = session.lua.app_data_ref::<RefCell<Preferences>>()?;
    let state = state.borrow();
    if !state.saved.live_counts || player.hidden {
        return None;
    }
    let count = |field| {
        let source = session.live_room_observation(field, &state.saved.choices, player.id())?;
        let n = source.value.parse::<u16>().ok()?;
        Some((n, format!("{} · {}", source.protocol, source.path)))
    };
    let players = count("Players");
    let npcs = count("NPCs");
    (players.is_some() || npcs.is_some()).then(|| {
        serde_json::json!({
            "players": players.as_ref().map(|v| v.0),
            "npcs": npcs.as_ref().map(|v| v.0),
            "playerSource": players.map(|v| v.1),
            "npcSource": npcs.map(|v| v.1)
        })
    })
}

pub fn atmosphere(session: &Session, player: &mud_core::map::Room) -> Option<serde_json::Value> {
    let state = session.lua.app_data_ref::<RefCell<Preferences>>()?;
    let state = state.borrow();
    if !state.saved.live_scene || player.hidden {
        return None;
    }
    let source = |field| session.live_room_field(field, &state.saved.choices, player.id());
    let light = source("Lighting");
    let weather = source("Weather");
    (light.is_some() || weather.is_some()).then(|| serde_json::json!({"light":light,"weather":weather}))
}

/// No automatic map writes. Numeric labels use explicit environment
/// assignments only, never guesses based on an arbitrary server ID.
pub fn terrain(session: &Session, map: &mud_core::map::Map, player: &mud_core::map::Room) -> Option<&'static str> {
    let state = session.lua.app_data_ref::<RefCell<Preferences>>()?;
    let state = state.borrow();
    if !state.saved.live_terrain || player.hidden {
        return None;
    }
    let value = session.live_room_field("Terrain", &state.saved.choices, player.id())?;
    let kits = mud_core::map::environment::stored(map);
    if kits.contains_key(&player.environment) {
        return None;
    }
    if let Ok(id) = value.parse::<i32>() {
        return kits.get(&id).copied();
    }
    Some(match value.to_ascii_lowercase().as_str() {
        "plain" | "plains" | "field" | "grass" | "grassland" | "meadow" => "plain",
        "road" | "path" | "street" | "trail" | "highway" => "road",
        "forest" | "woodland" | "woods" | "jungle" => "forest",
        "water" | "river" | "lake" | "sea" | "ocean" | "underwater" => "water",
        "building" | "inside" | "indoors" | "house" | "shop" => "building",
        _ => return None,
    })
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
    sources: Settings,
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
        let mut next = self.sources;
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
    fn only_allowlisted_paths_survive_restart() {
        let temp = tempfile::tempdir().unwrap();
        let start = || {
            let mut s = Session::new("demo", temp.path()).unwrap();
            register(&s, temp.path()).unwrap();
            s.connect("localhost", 23);
            s
        };
        let apply = |s: &Session, choices: serde_json::Value, revision: u32| {
            let request: Request =
                serde_json::from_value(json!({"generation":1,"sources":{"revision":revision,"choices":choices}}))
                    .unwrap();
            request.apply(s, 1)
        };
        let mut s = start();
        let valid = json!({"Room ID":"GMCP · Room.Info.id","Exit · East":"GMCP · room.exits.east.num","Y":"MSDP · ROOM_INFO.COORDS.Y","Name":"MSDP · ROOM_NAME"});
        for path in [
            "GMCP · room.token",
            "GMCP · room.id.secret",
            "GMCP · room.name",
            "MSDP · ROOM_ACCOUNT",
            "Private value",
        ] {
            assert!(!apply(&s, json!({"Room ID":path}), 0));
        }
        s.mark_remote_echo(true);
        assert!(!apply(&s, valid.clone(), 0));
        s.mark_remote_echo(false);
        assert!(apply(&s, valid.clone(), 0));
        assert!(!apply(&s, json!({}), 0));
        let other = start();
        assert_eq!(serde_json::to_value(snapshot(&other).unwrap().choices).unwrap(), valid);
        assert!(apply(&other, json!({}), 1));
        assert!(!apply(&s, valid, 1));
        assert!(snapshot(&start()).unwrap().choices.is_empty());
    }
}
