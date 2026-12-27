//! Scripted map appearance. Only ordinary user data travels in a map.
//! Decode on use so invalid or unfamiliar data cannot prevent a map load.
use super::{Map, Room};
use serde_json::Value;
use std::collections::BTreeMap;

pub type Look = serde_json::Map<String, Value>;
pub const KEY: &str = "mist.look";
pub const ENV_PREFIX: &str = "mist.envLook.";

#[derive(Clone, Copy, Debug)]
pub enum Target {
    Room(i32),
    Env(i32),
    Area(i32),
}

fn in_range(value: &Value, low: f64, high: f64) -> bool {
    value.as_f64().is_some_and(|n| (low..=high).contains(&n))
}

fn validate(look: &Look, area: bool) -> Result<(), String> {
    for (key, value) in look {
        let triple = || value.as_array().filter(|v| v.len() == 3);
        let (valid, expected) = match (area, key.as_str()) {
            (false, "shape") => (
                matches!(value.as_str(), Some("box" | "sphere" | "cylinder" | "cone" | "pyramid")),
                "box, sphere, cylinder, cone or pyramid",
            ),
            (false, "color") | (true, "background") => (
                triple().is_some_and(|v| {
                    v.iter()
                        .all(|n| in_range(n, 0., 255.) && n.as_f64().is_some_and(|x| x.fract() == 0.))
                }),
                "three RGB integers in 0..255",
            ),
            (false, "scale") => (
                triple().is_some_and(|v| v.iter().all(|n| in_range(n, 0.1, 4.))),
                "three scale factors in 0.1..4",
            ),
            (false, "opacity" | "glow") | (true, "fog") => (in_range(value, 0., 1.), "a number in 0..1"),
            (false, "height") => (in_range(value, -2., 2.), "a number in -2..2"),
            (true, "light") => (in_range(value, 0., 2.), "a number in 0..2"),
            _ => return Err(format!("unknown look key '{key}'")),
        };
        if !valid {
            return Err(format!("look key '{key}' needs {expected}"));
        }
    }
    Ok(())
}

fn decode(data: &str, area: bool) -> Option<Look> {
    let look: Look = serde_json::from_str(data).ok()?;
    validate(&look, area).ok()?;
    (!look.is_empty()).then_some(look)
}

impl Target {
    /// Explicit overrides only. An existing target with no look gives an empty object.
    pub fn get(self, map: &Map) -> Option<Look> {
        let data = match self {
            Self::Room(id) => map.rooms.room(id)?.user_data.get(KEY),
            Self::Area(id) => map.rooms.area(id)?.user_data.get(KEY),
            Self::Env(id) => map.user_data.get(&format!("{ENV_PREFIX}{id}")),
        };
        Some(
            data.and_then(|s| decode(s, matches!(self, Self::Area(_))))
                .unwrap_or_default(),
        )
    }

    /// Validate the entire patch before asking for mutable access (which marks a map dirty).
    pub fn set(self, map: &mut Map, patch: Look) -> Result<(), String> {
        validate(&patch, matches!(self, Self::Area(_)))?;
        let mut look = self.get(map).ok_or_else(|| self.missing())?;
        if patch.is_empty() {
            return Ok(());
        }
        look.extend(patch);
        self.store(map, Some(Value::Object(look).to_string()))
    }

    pub fn reset(self, map: &mut Map) -> Result<(), String> {
        self.store(map, None)
    }

    pub fn missing(self) -> String {
        match self {
            Self::Room(id) => format!("number {id} is not a valid roomID"),
            Self::Area(id) => format!("number {id} is not a valid area id"),
            Self::Env(id) => format!("unknown environment {id}"),
        }
    }

    fn store(self, map: &mut Map, data: Option<String>) -> Result<(), String> {
        let (target, key) = match self {
            Self::Room(id) => (
                &mut map.rooms.room_mut(id).ok_or_else(|| self.missing())?.user_data,
                KEY.to_owned(),
            ),
            Self::Area(id) => (
                &mut map.rooms.area_mut(id).ok_or_else(|| self.missing())?.user_data,
                KEY.to_owned(),
            ),
            Self::Env(id) => {
                map.rooms.unsaved = true;
                (&mut map.user_data, format!("{ENV_PREFIX}{id}"))
            }
        };
        if let Some(data) = data {
            target.insert(key, data);
        } else {
            target.remove(&key);
        }
        Ok(())
    }
}

/// Build once per scene. Environment data is shared by all rooms of that terrain.
#[derive(Default)]
pub struct Resolver {
    environments: BTreeMap<i32, Look>,
}

impl Resolver {
    pub fn new(map: &Map) -> Self {
        let environments = map
            .user_data
            .iter()
            .filter_map(|(key, data)| {
                let suffix = key.strip_prefix(ENV_PREFIX)?;
                let id = suffix.parse::<i32>().ok()?;
                if id.to_string() != suffix {
                    return None;
                }
                Some((id, decode(data, false)?))
            })
            .collect();
        Self { environments }
    }

    /// None means use the renderer's ordinary appearance unchanged. The common
    /// unstyled path does two lookups and never constructs a defaults object.
    pub fn resolve(&self, room: &Room, defaults: impl FnOnce() -> Look) -> Option<Look> {
        let env = self.environments.get(&room.environment);
        let own = room.user_data.get(KEY).and_then(|s| decode(s, false));
        if env.is_none() && own.is_none() {
            return None;
        }
        let mut result = defaults();
        if let Some(env) = env {
            result.extend(env.clone());
        }
        if let Some(own) = own {
            result.extend(own);
        }
        Some(result)
    }
}
