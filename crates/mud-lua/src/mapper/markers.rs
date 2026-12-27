//! Mist only: script markers and paths on the map.
use super::{bad_area, bad_room, ret, warn, ApiError, Args, Lua, Map, Ret};
use mlua::{Table, Value};
use mud_core::map::overlay::*;

pub(super) fn call(lua: &Lua, map: &mut Map, a: &Args) -> Ret {
    let name = a.string(1, "name")?;
    let func = a.func();
    match func {
        "removeMapMarker" => return ret(lua, map.menu.overlay.markers.remove(&name).is_some()),
        "removeMapPath" => return ret(lua, map.menu.overlay.paths.remove(&name).is_some()),
        _ => {}
    }
    if name.is_empty() || name.len() > MAX_NAME_BYTES {
        return warn(lua, format!("name must be 1 to {MAX_NAME_BYTES} bytes long"));
    }
    if func == "addMapPath" {
        return add_path(lua, map, a, name);
    }
    let place = match place(map, a)? {
        Ok(place) => place,
        Err(message) => return warn(lua, message),
    };
    let markers = &mut map.menu.overlay.markers;
    if func == "moveMapMarker" {
        if !a.is_none_or_nil(3) {
            return Err(a.raise("moveMapMarker takes no options"));
        }
        let marker = markers.get_mut(&name);
        return ret(lua, marker.map(|m| m.place = place).is_some());
    }
    let style = style(a, &["color", "size", "label"], [255, 196, 64, 255])?;
    if markers.len() >= MAX_MARKERS && !markers.contains_key(&name) {
        return warn(lua, format!("there may be no more than {MAX_MARKERS} markers"));
    }
    let marker = Marker {
        place,
        color: style.color,
        size: style.size,
        label: style.label,
    };
    markers.insert(name, marker);
    ret(lua, true)
}

fn add_path(lua: &Lua, map: &mut Map, a: &Args, name: String) -> Ret {
    let list = a
        .raw_table(2)
        .ok_or_else(|| a.type_error(2, "roomIDs", "table", false))?;
    let count = list.raw_len();
    if count == 0 {
        return Err(a.raise("the list of roomIDs is empty"));
    }
    if count > MAX_PATH_ROOMS {
        return warn(lua, format!("a path may have no more than {MAX_PATH_ROOMS} rooms"));
    }
    if list.clone().pairs::<Value, Value>().take(count + 1).count() != count {
        return Err(a.raise("roomIDs must be a dense list"));
    }
    let mut rooms = Vec::with_capacity(count);
    for i in 1..=count {
        let id = integer(&list.raw_get::<Value>(i)?)
            .ok_or_else(|| a.raise(format!("roomID {i} in the list is not a number")))?;
        if map.rooms.room(id).is_none() {
            return warn(lua, bad_room(id));
        }
        rooms.push(id);
    }
    let style = style(a, &["color", "width"], [104, 226, 198, 255])?;
    let paths = &mut map.menu.overlay.paths;
    if paths.len() >= MAX_PATHS && !paths.contains_key(&name) {
        return warn(lua, format!("there may be no more than {MAX_PATHS} paths"));
    }
    let others: usize = paths
        .iter()
        .filter(|(n, _)| **n != name)
        .map(|(_, p)| p.rooms.len())
        .sum();
    if others + count > MAX_TOTAL_PATH_ROOMS {
        return warn(
            lua,
            format!("all paths together may have no more than {MAX_TOTAL_PATH_ROOMS} rooms"),
        );
    }
    let path = MarkPath {
        rooms,
        color: style.color,
        width: style.width,
    };
    paths.insert(name, path);
    ret(lua, true)
}

fn integer(value: &Value) -> Option<i32> {
    match *value {
        Value::Integer(i) => i32::try_from(i).ok(),
        Value::Number(n) if n.fract() == 0. && n >= i32::MIN as f64 && n <= i32::MAX as f64 => Some(n as i32),
        _ => None,
    }
}

/// Argument 2: a roomID or {area=,x=,y=,z=}. The inner error is for the
/// nil-and-message return.
fn place(map: &Map, a: &Args) -> Result<Result<Place, String>, ApiError> {
    let Some(table) = a.raw_table(2) else {
        let id = a
            .get(2)
            .and_then(integer)
            .ok_or_else(|| a.type_error(2, "roomID or position", "whole number or table", false))?;
        return Ok(match map.rooms.room(id) {
            Some(_) => Ok(Place::Room(id)),
            None => Err(bad_room(id)),
        });
    };
    let field = |key: &str| -> Result<i32, ApiError> {
        integer(&table.raw_get::<Value>(key)?)
            .ok_or_else(|| a.raise(format!("position field '{key}' must be a whole number")))
    };
    let [area, x, y, z] = [field("area")?, field("x")?, field("y")?, field("z")?];
    if table.clone().pairs::<Value, Value>().take(5).count() != 4 {
        return Err(a.raise("a position takes only area, x, y and z"));
    }
    Ok(match map.rooms.area(area) {
        Some(_) => Ok(Place::At { area, x, y, z }),
        None => Err(bad_area(area)),
    })
}

struct Style {
    color: [u8; 4],
    size: f64,
    label: String,
    width: f64,
}

/// Argument 3, a closed list: any other key or a wrong value raises.
fn style(a: &Args, allowed: &[&str], color: [u8; 4]) -> Result<Style, ApiError> {
    let mut style = Style {
        color,
        size: 0.5,
        label: String::new(),
        width: 3.,
    };
    if a.is_none_or_nil(3) {
        return Ok(style);
    }
    let options = a
        .raw_table(3)
        .ok_or_else(|| a.type_error(3, "options", "table", true))?;
    for pair in options.clone().pairs::<Value, Value>() {
        let (key, value) = pair?;
        let key = match &key {
            Value::String(s) => s.to_string_lossy(),
            _ => String::new(),
        };
        if !allowed.contains(&key.as_str()) {
            return Err(a.raise(format!("unknown option '{key}' (expected {})", allowed.join(", "))));
        }
        let number = |low: f64, high: f64| {
            let n = match value {
                Value::Integer(i) => i as f64,
                Value::Number(n) => n,
                _ => f64::NAN,
            };
            if n >= low && n <= high {
                Ok(n)
            } else {
                Err(a.raise(format!("option '{key}' must be a number from {low} to {high}")))
            }
        };
        match key.as_str() {
            "size" => style.size = number(0.1, 3.)?,
            "width" => style.width = number(1., 20.)?,
            "color" => {
                style.color = match &value {
                    Value::Table(t) => rgba(t),
                    _ => None,
                }
                .ok_or_else(|| a.raise("option 'color' must be {r, g, b} or {r, g, b, a}, each 0 to 255"))?
            }
            _ => {
                style.label = match &value {
                    Value::String(s) => Some(s.to_string_lossy()),
                    _ => None,
                }
                .filter(|s| s.chars().count() <= MAX_LABEL_CHARS)
                .ok_or_else(|| {
                    a.raise(format!(
                        "option 'label' must be a string of up to {MAX_LABEL_CHARS} characters"
                    ))
                })?
            }
        }
    }
    Ok(style)
}

fn rgba(table: &Table) -> Option<[u8; 4]> {
    let count = table.clone().pairs::<Value, Value>().take(5).count();
    if !(3..=4).contains(&count) {
        return None;
    }
    let mut color = [255; 4];
    for (i, channel) in color.iter_mut().enumerate().take(count) {
        *channel = u8::try_from(integer(&table.raw_get::<Value>(i + 1).ok()?)?).ok()?;
    }
    Some(color)
}
