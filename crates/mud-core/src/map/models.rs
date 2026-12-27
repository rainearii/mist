//! Package 3D models for rooms (Mist only). Like looks they travel as ordinary
//! user data and are checked on use, so bad data cannot prevent a map load.
use super::{Map, Room};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const KEY: &str = "mist.model";
pub const ENV_PREFIX: &str = "mist.envModel.";
/// Different files one scene may use. Each can be several MiB.
pub const MAX_FILES: usize = 8;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Model {
    /// `Package/file.glb` below the profile folder, so a map can be shared.
    pub path: String,
    pub scale: f64,
    /// Degrees about the vertical, counterclockwise seen from above.
    pub rotation: f64,
}

impl Model {
    pub fn check(&self) -> Result<(), &'static str> {
        if !in_package(&self.path, ".glb") {
            return Err("path must name a .glb file in a package's folder");
        }
        // NaN and infinities are outside both ranges.
        if !(0.01..=100.0).contains(&self.scale) {
            return Err("scale must be a number from 0.01 to 100");
        }
        if !(-360.0..=360.0).contains(&self.rotation) {
            return Err("rotation must be a number from -360 to 360");
        }
        Ok(())
    }

    fn decode(data: &str) -> Option<Self> {
        let model: Self = serde_json::from_str(data).ok()?;
        model.check().is_ok().then_some(model)
    }

    fn encode(&self) -> Result<String, String> {
        self.check()?;
        serde_json::to_string(self).map_err(|e| e.to_string())
    }
}

/// Whether this is `Package/file` with the given extension, and nothing else.
pub(super) fn in_package(path: &str, extension: &str) -> bool {
    path.len() <= 1024
        && path.contains('/')
        && !path.contains([':', '?', '#', '\\'])
        && !path.chars().any(char::is_control)
        && !path.split('/').any(|part| matches!(part, "" | "." | ".."))
        && path.to_ascii_lowercase().ends_with(extension)
}

pub(super) fn put(data: &mut BTreeMap<String, String>, key: String, value: Option<String>) {
    match value {
        Some(value) => data.insert(key, value),
        None => data.remove(&key),
    };
}

/// `None` goes back to the environment's model, or to the plain shape.
pub fn set_room(map: &mut Map, id: i32, model: Option<Model>) -> Result<(), String> {
    let model = model.map(|m| m.encode()).transpose()?;
    let room = map.rooms.room_mut(id).ok_or(format!("room {id} doesn't exist"))?;
    put(&mut room.user_data, KEY.into(), model);
    Ok(())
}

pub fn set_environment(map: &mut Map, id: i32, model: Option<Model>) -> Result<(), String> {
    let model = model.map(|m| m.encode()).transpose()?;
    map.rooms.unsaved = true;
    put(&mut map.user_data, format!("{ENV_PREFIX}{id}"), model);
    Ok(())
}

/// The models of these rooms. A room's own model wins over its environment's.
/// Rooms past the first MAX_FILES files, in order of room number, get none.
pub fn resolve<'a>(map: &Map, rooms: impl Iterator<Item = &'a Room>) -> BTreeMap<i32, Model> {
    let environment = |id: i32| Model::decode(map.user_data.get(&format!("{ENV_PREFIX}{id}"))?);
    let mut environments = BTreeMap::new();
    let mut found: BTreeMap<i32, Model> = rooms
        .filter_map(|room| {
            let own = room.user_data.get(KEY).and_then(|data| Model::decode(data));
            let model = own.or_else(|| {
                environments
                    .entry(room.environment)
                    .or_insert_with_key(|&id| environment(id))
                    .clone()
            });
            Some((room.id(), model?))
        })
        .collect();
    limit_files(&mut found, |model| &model.path);
    found
}

pub(super) fn limit_files<T>(found: &mut BTreeMap<i32, T>, path: impl Fn(&T) -> &String) {
    let mut files = BTreeSet::new();
    found.retain(|_, item| {
        let path = path(item);
        files.contains(path) || (files.len() < MAX_FILES && files.insert(path.clone()))
    });
}
