//! Lua bindings for Mist's map appearance overrides.
use super::{ret, warn, Args, Lua, Map, Ret, Table, Value};
use mlua::LuaSerdeExt;
use mud_core::map::look::{Look, Target};
use serde_json::Value as Json;

// Read one flat triple without invoking metamethods or descending into arbitrary
// (possibly recursive) Lua tables. Null fails the core's field-specific checks.
fn triple(table: Table) -> mlua::Result<Json> {
    let mut values = [Json::Null, Json::Null, Json::Null];
    for pair in table.pairs::<Value, Value>() {
        let (index, value) = pair?;
        let i = match index {
            Value::Integer(n @ 1..=3) => n as usize,
            Value::Number(n) if (1.0..=3.0).contains(&n) && n.fract() == 0.0 => n as usize,
            _ => return Ok(Json::Null),
        };
        values[i - 1] = match value {
            Value::Integer(n) => Json::from(n),
            Value::Number(n) => Json::from(n),
            _ => return Ok(Json::Null),
        };
    }
    Ok(Json::from(values))
}

pub(super) fn call(lua: &Lua, map: &mut Map, a: &Args) -> Ret {
    let name = a.func();
    let target = if name.ends_with("RoomLook") {
        Target::Room(a.int(1, "roomID")?)
    } else if name.ends_with("AreaLook") {
        Target::Area(a.int(1, "areaID")?)
    } else {
        Target::Env(a.int(1, "environmentID")?)
    };
    if name.starts_with("get") {
        return match target.get(map) {
            Some(look) => ret(lua, lua.to_value(&look)?),
            None => warn(lua, target.missing()),
        };
    }
    let result = if name.starts_with("reset") {
        target.reset(map)
    } else {
        let table = a.raw_table(2).ok_or_else(|| a.type_error(2, "look", "table", false))?;
        let mut patch = Look::new();
        for pair in table.pairs::<Value, Value>() {
            let (key, value) = pair?;
            let Value::String(key) = key else {
                return warn(lua, "look keys must be strings");
            };
            let value = match value {
                Value::String(s) => Json::String(s.to_string_lossy()),
                Value::Integer(n) => Json::from(n),
                Value::Number(n) => Json::from(n),
                Value::Table(t) => triple(t)?,
                _ => Json::Null,
            };
            patch.insert(key.to_string_lossy(), value);
        }
        target.set(map, patch)
    };
    match result {
        Ok(()) => ret(lua, true),
        Err(message) => warn(lua, message),
    }
}
