//! setRoomModel and setEnvModel (Mist only).
use super::{ret, warn, Args, Lua, Map, Ret};
use mlua::Value;
use mud_core::{
    map::models::{self, Model},
    script_path,
};

/// A path below the profile folder, without it, so a map names no home folder.
pub(super) fn in_profile(map: &Map, path: String) -> String {
    let path = script_path(path.as_ref());
    let home = map.profile_dir.as_deref().map(script_path);
    home.and_then(|home| path.strip_prefix(home.trim_end_matches('/')))
        .filter(|rest| rest.starts_with('/'))
        .map(|rest| rest.trim_start_matches('/').to_owned())
        .unwrap_or(path)
}

/// The value of a numeric option; anything else fails every range check.
pub(super) fn number(value: Value) -> f64 {
    match value {
        Value::Integer(n) => n as f64,
        Value::Number(n) => n,
        _ => f64::NAN,
    }
}

pub(super) fn call(lua: &Lua, map: &mut Map, a: &Args) -> Ret {
    let room = a.func() == "setRoomModel";
    let id = a.int(1, if room { "roomID" } else { "environmentID" })?;
    let mut model = None;
    if !matches!(a.get(2), Some(Value::Nil)) {
        let path = a.string(2, "path")?;
        let path = in_profile(map, path);
        let (mut scale, mut rotation) = (1.0, 0.0);
        if !a.is_none_or_nil(3) {
            let Some(options) = a.raw_table(3) else {
                return Err(a.type_error(3, "options", "table", true));
            };
            for pair in options.pairs::<Value, Value>() {
                let (key, value) = pair?;
                match key.as_string().map(|s| s.to_string_lossy()).as_deref() {
                    Some("scale") => scale = number(value),
                    Some("rotation") => rotation = number(value),
                    _ => return warn(lua, "the only options are scale and rotation"),
                }
            }
        }
        model = Some(Model { path, scale, rotation });
    }
    let result = if room {
        models::set_room(map, id, model)
    } else {
        models::set_environment(map, id, model)
    };
    match result {
        Ok(()) => ret(lua, true),
        Err(reason) => warn(lua, reason),
    }
}
