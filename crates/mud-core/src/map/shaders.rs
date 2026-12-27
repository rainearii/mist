//! Package shaders for environments (Mist only). A map only names them; the
//! person playing decides whether a package's shaders may run.
use super::{models, Map, Room};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const ENV_PREFIX: &str = "mist.envShader.";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shader {
    /// `Package/file.frag` below the profile folder.
    pub path: String,
    /// How fast its clock runs. At 0 the room is drawn once and stays still.
    pub speed: f64,
}

impl Shader {
    fn check(&self) -> Result<(), &'static str> {
        if !models::in_package(&self.path, ".frag") {
            return Err("path must name a .frag file in a package's folder");
        }
        if !(0.0..=10.0).contains(&self.speed) {
            return Err("speed must be a number from 0 to 10");
        }
        Ok(())
    }

    fn decode(data: &str) -> Option<Self> {
        let shader: Self = serde_json::from_str(data).ok()?;
        shader.check().is_ok().then_some(shader)
    }
}

/// `None` goes back to the plain surface.
pub fn set_environment(map: &mut Map, id: i32, shader: Option<Shader>) -> Result<(), String> {
    let data = match shader {
        Some(shader) => {
            shader.check()?;
            Some(serde_json::to_string(&shader).map_err(|e| e.to_string())?)
        }
        None => None,
    };
    map.rooms.unsaved = true;
    models::put(&mut map.user_data, format!("{ENV_PREFIX}{id}"), data);
    Ok(())
}

/// The shaders of these rooms, from at most models::MAX_FILES files.
pub fn resolve<'a>(map: &Map, rooms: impl Iterator<Item = &'a Room>) -> BTreeMap<i32, Shader> {
    let mut environments = BTreeMap::new();
    let mut found = rooms
        .filter_map(|room| {
            let shader = environments
                .entry(room.environment)
                .or_insert_with_key(|id| Shader::decode(map.user_data.get(&format!("{ENV_PREFIX}{id}"))?))
                .clone()?;
            Some((room.id(), shader))
        })
        .collect();
    models::limit_files(&mut found, |shader| &shader.path);
    found
}
