// Ported from Mudlet src/TLuaInterpreterMapper.cpp at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2013-2022, 2025 by Stephen Lyons,
// 2014-2017 by Ahmed Charles, 2016 by Eric Wallace, 2016 by Chris Leacy,
// 2016-2018 by Ian Adkins, 2017 by Chris Reid, 2022-2025 by Lecker Kebap.
// GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

//! Lua mapper API over [`Map`] (ported from Mudlet's
//! `TLuaInterpreterMapper.cpp`). Function names, argument order, return
//! values and message texts follow Mudlet.

use std::cell::{RefCell, RefMut};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use mlua::{Function, IntoLuaMulti, Lua, Table, Value};
use mud_core::map::environment;
use mud_core::map::{
    dir_code_to_string, file, json, short_string_to_dir_code, AreaParentResult, CustomLine, LineStyle, Map, MapEvent,
    MapLabel, Route, ROOM_UI_BORDERCOLOR, ROOM_UI_BORDERTHICKNESS,
};
use mud_core::Color;
use unicode_normalization::UnicodeNormalization;

use crate::args::type_name;
use crate::automation::{raise_event, SharedAutomation};
use crate::{ret, warn, ApiError, ApiFn, Args, Registrar, Ret, SharedFn};

/// The map, shared between the Lua API and the rest of the client.
pub type SharedMap = Rc<RefCell<Map>>;

const MAP_IN_USE: &str =
    "rooms and areas cannot be deleted, nor the map replaced, from inside an exit weight filter or map info callback";

struct InMapInfo;

// Only a host using the isolated event pump needs a virtual paint pass.
// Graphical frames already collect the same contributors during rendering.
struct PendingPaint {
    profile: crate::profile::Profile,
    dirty: std::cell::Cell<bool>,
    main: mlua::RegistryKey,
}

pub(crate) fn install_pump(lua: &Lua, profile: &crate::profile::Profile) -> mlua::Result<()> {
    if std::env::var_os("MUDLET_TEST_MODE").is_some() {
        lua.set_app_data(PendingPaint {
            profile: profile.clone(),
            main: lua.create_registry_value(lua.current_thread())?,
            dirty: Default::default(),
        });
    }
    Ok(())
}

fn request_paint(lua: &Lua) {
    if let Some(paint) = lua.app_data_ref::<PendingPaint>() {
        paint.dirty.set(true);
    }
}

pub(crate) fn pump_paint(lua: &Lua) {
    if lua.app_data_ref::<InMapInfo>().is_some() || !crate::map_view::has_mapper(lua) {
        return;
    }
    let profile = lua
        .app_data_ref::<PendingPaint>()
        .filter(|paint| {
            paint.dirty.get()
                && paint.profile.map.try_borrow().is_ok()
                && paint.profile.windows.try_borrow_mut().is_ok()
                && lua
                    .registry_value::<mlua::Thread>(&paint.main)
                    .is_ok_and(|main| main == lua.current_thread())
        })
        .filter(|paint| paint.dirty.replace(false))
        .map(|paint| paint.profile.clone());
    if let Some(profile) = profile {
        profile.map_info_lines(lua);
    }
}

/// Keep ordinary map reads and edits available during a contributor call.
/// A contributor may itself request a path, so this is independent of graph construction.
pub(crate) fn with_map_info_callback<T>(lua: &Lua, call: impl FnOnce() -> T) -> T {
    let outer = lua.set_app_data(InMapInfo);
    let result = crate::automation::with_caller(lua, false, call);
    if outer.is_none() {
        lua.remove_app_data::<InMapInfo>();
    }
    result
}

fn map_in_use(lua: &Lua, m: &Map) -> bool {
    m.path.build_in_progress || lua.app_data_ref::<InMapInfo>().is_some()
}

const FULL_ERRORS: &str = "enableFullErrorReporting {default = false}";
const NO_PLAYER_ROOM: &str = "no roomID provided and the player does not have a valid roomID set";
const EMPTY_KEY: &str = "key is not allowed to be an empty string";
const EMPTY_SPECIAL_EXIT: &str = "the special exit name/command cannot be empty";
const EMPTY_AREA_NAME: &str = "area names may not be empty strings (and spaces are trimmed from the ends)";

fn bad_room(id: i32) -> String {
    format!("number {id} is not a valid roomID")
}

fn bad_exit_room(id: i32) -> String {
    format!("number {id} is not a valid exit roomID")
}

fn bad_area(id: i32) -> String {
    format!("number {id} is not a valid area id")
}

fn bad_area_name(name: &str) -> String {
    format!("string '{name}' is not a valid area name")
}

fn duplicate_area_name(id: i32, name: &str) -> String {
    format!("area names may not be duplicated and areaID {id} already has the name '{name}'")
}

/// A list of numbers whose first key is `base` (Mudlet has 0-based and
/// 1-based variants of several functions).
fn int_list(lua: &Lua, items: impl IntoIterator<Item = i32>, base: i64) -> mlua::Result<Table> {
    let table = lua.create_table()?;
    for (i, item) in items.into_iter().enumerate() {
        table.raw_set(base + i as i64, item)?;
    }
    Ok(table)
}

fn string_map(lua: &Lua, map: &BTreeMap<String, String>) -> mlua::Result<Table> {
    let table = lua.create_table()?;
    for (key, value) in map {
        table.raw_set(key.as_str(), value.as_str())?;
    }
    Ok(table)
}

fn sorted(mut ids: Vec<i32>) -> Vec<i32> {
    ids.sort_unstable();
    ids
}

/// The room given as argument 1, or the player's room when there is none.
fn room_or_player(m: &Map, a: &Args) -> Result<Result<i32, &'static str>, ApiError> {
    if !a.is_empty() {
        return Ok(Ok(a.int(1, "roomID")?));
    }
    Ok(m.player_room.filter(|id| *id > 0).ok_or(NO_PLAYER_ROOM))
}

/// Colour components given as arguments `first..`, each 0 to 255.
/// `Err` holds the 0-based index and value of the first one out of range.
fn components(a: &Args, first: usize, names: &[&str]) -> Result<Result<Vec<u8>, (usize, i32)>, ApiError> {
    let mut values = Vec::with_capacity(names.len());
    for (i, name) in names.iter().enumerate() {
        values.push(a.int(first + i, name)?);
    }
    Ok(match values.iter().position(|v| !(0..=255).contains(v)) {
        Some(i) => Err((i, values[i])),
        None => Ok(values.into_iter().map(|v| v as u8).collect()),
    })
}

// ---- areas ---------------------------------------------------------------

fn add_area_name(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let name = a.string(1, "area name")?.trim().to_owned();
    if name.is_empty() {
        return warn(lua, EMPTY_AREA_NAME);
    }
    if let Some(id) = m.rooms.area_id_by_name(&name) {
        return warn(lua, duplicate_area_name(id, &name));
    }
    ret(lua, m.rooms.add_area_named(&name))
}

fn delete_area(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    if map_in_use(lua, m) {
        return warn(lua, MAP_IN_USE);
    }
    let db = &m.rooms;
    let id = if let Some(number) = a.to_number(1) {
        let id = number as i32;
        if id < 1 {
            return warn(lua, format!("number {id} is not a valid areaID greater than zero"));
        }
        if db.area(id).is_none() && !db.area_names().contains_key(&id) {
            return warn(lua, bad_area(id));
        }
        id
    } else if let Some(name) = a.to_string(1) {
        if name.is_empty() {
            return warn(lua, "an empty string is not a valid area name");
        }
        let Some(id) = db.area_id_by_name(&name) else {
            return warn(lua, bad_area_name(&name));
        };
        if id == -1 {
            return warn(lua, "you can't delete the default area");
        }
        id
    } else {
        return Err(a.raise(format!(
            "bad argument #1 type (area Id as number or area name as string expected, got {}!)",
            a.type_name(1)
        )));
    };
    remove_from_map(lua, m, |map| map.remove_area(id))
}

fn set_area_name(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let db = &mut m.rooms;
    let id = if let Some(number) = a.to_number(1) {
        let id = number as i32;
        if id < 1 {
            return warn(lua, format!("number {id} is not a valid areaID greater than zero"));
        }
        id
    } else if let Some(old) = a.to_string(1) {
        if old.is_empty() {
            return warn(lua, "area name cannot be empty");
        }
        let Some(id) = db.area_id_by_name(&old) else {
            return warn(lua, bad_area_name(&old));
        };
        if id == -1 {
            return warn(
                lua,
                format!("area name '{old}' is reserved and protected - it cannot be changed"),
            );
        }
        id
    } else {
        return Err(a.raise(format!(
            "bad argument #1 type (areaID as number or area name as string expected, got {}!)",
            a.type_name(1)
        )));
    };
    let name = a.string(2, "area name")?.trim().to_owned();
    if name.is_empty() {
        return warn(lua, EMPTY_AREA_NAME);
    }
    match db.area_id_by_name(&name) {
        Some(other) if other != id => warn(lua, duplicate_area_name(other, &name)),
        Some(_) => ret(lua, true),
        None => ret(lua, db.set_area_name(id, &name)),
    }
}

fn get_area_table(lua: &Lua, m: &mut Map, _: &Args) -> Ret {
    let table = lua.create_table()?;
    for (id, name) in m.rooms.area_names() {
        table.raw_set(name.as_str(), *id)?;
    }
    ret(lua, table)
}

fn get_area_table_swap(lua: &Lua, m: &mut Map, _: &Args) -> Ret {
    let table = lua.create_table()?;
    for (id, name) in m.rooms.area_names() {
        table.raw_set(*id, name.as_str())?;
    }
    ret(lua, table)
}

fn area_rooms(lua: &Lua, m: &Map, a: &Args, base: i64) -> Ret {
    let id = a.int(1, "areaID")?;
    match m.rooms.area(id) {
        Some(area) => ret(lua, int_list(lua, area.rooms().iter().copied(), base)?),
        None => ret(lua, Value::Nil),
    }
}

fn get_area_rooms(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    area_rooms(lua, m, a, 0)
}

fn get_area_rooms1(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    area_rooms(lua, m, a, 1)
}

fn get_area_exits(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "areaID")?;
    let full = a.len() > 1 && a.boolean_optional(2, "full data wanted")?;
    let Some(area) = m.rooms.area(id) else {
        return warn(lua, bad_area(id));
    };
    if !full {
        return ret(lua, int_list(lua, sorted(area.area_exit_room_ids()), 1)?);
    }
    let table = lua.create_table()?;
    for (from, exit, to) in area.area_exit_room_data(m.rooms.rooms()) {
        let per_room: Table = match table.raw_get(from)? {
            Value::Table(t) => t,
            _ => {
                let t = lua.create_table()?;
                table.raw_set(from, &t)?;
                t
            }
        };
        per_room.raw_set(exit, to)?;
    }
    ret(lua, table)
}

fn set_area_parent(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "areaID")?;
    let parent = match a.is_none_or_nil(2) {
        true => None,
        false => Some(a.int(2, "parent areaID {nil for the top level}")?),
    };
    let shown = parent.unwrap_or_default();
    let message = match m.rooms.set_area_parent(id, parent) {
        AreaParentResult::Changed | AreaParentResult::Unchanged => return ret(lua, true),
        AreaParentResult::NoSuchArea => bad_area(id),
        AreaParentResult::NoSuchParent => format!("parent number {shown} is not a valid area id"),
        AreaParentResult::OwnParent => "an area cannot be its own parent".to_owned(),
        AreaParentResult::DefaultAreaAsParent => "the default area cannot have other areas nested in it".to_owned(),
        AreaParentResult::DefaultAreaNested => "the default area cannot be nested in another area".to_owned(),
        AreaParentResult::ParentInside => format!("area {shown} is inside area {id}, so it cannot be its parent"),
    };
    warn(lua, message)
}

fn get_area_parent(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "areaID")?;
    if !m.rooms.area_names().contains_key(&id) {
        return warn(lua, bad_area(id));
    }
    ret(lua, m.rooms.area_parent(id))
}

fn get_area_children(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = match a.is_none_or_nil(1) {
        true => None,
        false => Some(a.int(1, "areaID {nil for the top level}")?),
    };
    let recursive = !a.is_none_or_nil(2) && a.boolean_optional(2, "recursive")?;
    if let Some(id) = id.filter(|id| !m.rooms.area_names().contains_key(id)) {
        return warn(lua, bad_area(id));
    }
    ret(lua, int_list(lua, m.rooms.area_children(id, recursive), 1)?)
}

fn get_grid_mode(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "areaID")?;
    match m.rooms.area(id) {
        Some(area) => ret(lua, area.grid_mode),
        None => warn(lua, bad_area(id)),
    }
}

fn set_grid_mode(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "areaID")?;
    let on = a.boolean(2, "true/false")?;
    ret(lua, m.rooms.set_grid_mode(id, on))
}

fn rooms_by_position(lua: &Lua, m: &Map, a: &Args, base: i64) -> Ret {
    let id = a.int(1, "areaID")?;
    let (x, y, z) = (a.int(2, "x")?, a.int(3, "y")?, a.int(4, "z")?);
    match m.rooms.area(id) {
        Some(area) => ret(lua, int_list(lua, area.rooms_by_position(x, y, z), base)?),
        None => ret(lua, Value::Nil),
    }
}

fn get_rooms_by_position(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    rooms_by_position(lua, m, a, 0)
}

fn get_rooms_by_position1(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    rooms_by_position(lua, m, a, 1)
}

// ---- user data -----------------------------------------------------------

fn get_area_user_data(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "areaID")?;
    let key = a.string(2, "key")?;
    if key.is_empty() {
        return warn(lua, EMPTY_KEY);
    }
    let Some(area) = m.rooms.area(id) else {
        return warn(lua, bad_area(id));
    };
    match area.user_data.get(&key) {
        Some(value) => ret(lua, value.as_str()),
        None => warn(lua, format!("no user data with key '{key}' in areaID {id}")),
    }
}

fn set_area_user_data(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "areaID")?;
    let key = a.string(2, "key")?;
    let value = a.string(3, "value")?;
    if key.is_empty() {
        return warn(lua, EMPTY_KEY);
    }
    let Some(area) = m.rooms.area_mut(id) else {
        return warn(lua, bad_area(id));
    };
    area.user_data.insert(key, value);
    m.rooms.unsaved = true;
    ret(lua, true)
}

fn get_all_area_user_data(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "areaID")?;
    match m.rooms.area(id) {
        Some(area) => ret(lua, string_map(lua, &area.user_data)?),
        None => warn(lua, bad_area(id)),
    }
}

fn clear_area_user_data(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "areaID")?;
    let Some(area) = m.rooms.area_mut(id) else {
        return warn(lua, bad_area(id));
    };
    let had = !area.user_data.is_empty();
    area.user_data.clear();
    m.rooms.unsaved |= had;
    ret(lua, had)
}

fn clear_area_user_data_item(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "areaID")?;
    let key = a.string(2, "key")?;
    let Some(area) = m.rooms.area_mut(id) else {
        return warn(lua, bad_area(id));
    };
    if key.is_empty() {
        return warn(lua, "key can not be an empty string");
    }
    let removed = area.user_data.remove(&key).is_some();
    m.rooms.unsaved |= removed;
    ret(lua, removed)
}

fn get_map_user_data(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let key = a.string(1, "key")?;
    match m.user_data.get(&key) {
        Some(value) => ret(lua, value.as_str()),
        None => warn(lua, format!("no user data with key '{key}' in map")),
    }
}

fn set_map_user_data(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let key = a.string(1, "key")?;
    let value = a.string(2, "value")?;
    if key.is_empty() {
        return warn(lua, EMPTY_KEY);
    }
    if key.starts_with("room.ui_") && m.user_data.get(&key) != Some(&value) {
        request_paint(lua);
    }
    m.user_data.insert(key, value);
    m.rooms.unsaved = true;
    ret(lua, true)
}

fn get_all_map_user_data(lua: &Lua, m: &mut Map, _: &Args) -> Ret {
    ret(lua, string_map(lua, &m.user_data)?)
}

fn clear_map_user_data(lua: &Lua, m: &mut Map, _: &Args) -> Ret {
    if m.user_data.keys().any(|k| k.starts_with("room.ui_")) {
        request_paint(lua);
    }
    let had = !m.user_data.is_empty();
    m.user_data.clear();
    m.rooms.unsaved |= had;
    ret(lua, had)
}

fn clear_map_user_data_item(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let key = a.string(1, "key")?;
    if key.is_empty() {
        return warn(lua, "key can not be an empty string");
    }
    let removed = m.user_data.remove(&key).is_some();
    if removed && key.starts_with("room.ui_") {
        request_paint(lua);
    }
    m.rooms.unsaved |= removed;
    ret(lua, removed)
}

fn get_room_user_data(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let key = a.string(2, "key")?;
    let full = a.len() > 2 && a.boolean_optional(3, FULL_ERRORS)?;
    let Some(room) = m.rooms.room(id) else {
        return if full { warn(lua, bad_room(id)) } else { ret(lua, "") };
    };
    match room.user_data.get(&key) {
        Some(value) => ret(lua, value.as_str()),
        None if full => warn(lua, format!("no user data with key '{key}' in room with ID {id}")),
        None => ret(lua, ""),
    }
}

fn set_room_user_data(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let key = a.string(2, "key")?;
    let value = a.string(3, "value")?;
    let Some(room) = m.rooms.room_mut(id) else {
        return warn(lua, bad_room(id));
    };
    if key == ROOM_UI_BORDERCOLOR || key == ROOM_UI_BORDERTHICKNESS {
        return warn(
            lua,
            format!(
                "key '{key}' is reserved for the room's border, use setRoomBorderColor() or setRoomBorderThickness()"
            ),
        );
    }
    room.user_data.insert(key, value);
    ret(lua, true)
}

fn get_all_room_user_data(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    match m.rooms.room(id) {
        Some(room) => ret(lua, string_map(lua, &room.user_data)?),
        None => warn(lua, bad_room(id)),
    }
}

fn get_room_user_data_keys(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let Some(room) = m.rooms.room(id) else {
        return warn(lua, bad_room(id));
    };
    let table = lua.create_table()?;
    for (i, key) in room.user_data.keys().enumerate() {
        table.raw_set(i + 1, key.as_str())?;
    }
    ret(lua, table)
}

fn clear_room_user_data(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    if !m.rooms.room(id).is_some_and(|r| !r.user_data.is_empty()) {
        return match m.rooms.room(id) {
            Some(_) => ret(lua, false),
            None => warn(lua, bad_room(id)),
        };
    }
    m.rooms.room_mut(id).expect("checked above").user_data.clear();
    ret(lua, true)
}

fn clear_room_user_data_item(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let key = a.string(2, "key")?;
    match m.rooms.room(id) {
        None => return warn(lua, bad_room(id)),
        Some(room) if !room.user_data.contains_key(&key) => return ret(lua, false),
        Some(_) => {}
    }
    m.rooms.room_mut(id).expect("checked above").user_data.remove(&key);
    ret(lua, true)
}

// ---- rooms ---------------------------------------------------------------

fn add_room(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let area = if a.len() > 1 { a.int(2, "areaID")? } else { -1 };
    let added = m.rooms.add_room(id);
    if added {
        m.rooms.graph_needs_update = true;
        if !m.set_room_area(id, area) {
            m.set_room_area(id, -1);
            return warn(
                lua,
                format!(
                    "addRoom: created roomID {id} but failed to place it in areaID {area}, does that area actually exist? (Room has been placed in areaID -1 instead.)"
                ),
            );
        }
    }
    ret(lua, added)
}

fn create_room_id(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let minimum = if a.is_empty() {
        1
    } else {
        a.int_optional(1, "minimum room Id")?
    };
    if minimum < 1 {
        return warn(
            lua,
            format!("minimum roomID {minimum} is an optional value but if provided it must be greater than zero"),
        );
    }
    match m.rooms.lowest_free_room_id(minimum) {
        0 => warn(lua, format!("no free room ID at or above {minimum}")),
        id => ret(lua, id),
    }
}

fn delete_room(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    if id <= 0 {
        return warn(lua, bad_room(id));
    }
    if map_in_use(lua, m) {
        return warn(lua, MAP_IN_USE);
    }
    if m.rooms.room(id).is_none() {
        return warn(lua, bad_room(id));
    }
    remove_from_map(lua, m, |map| map.remove_room(id))
}

fn delete_map(lua: &Lua, m: &mut Map, _: &Args) -> Ret {
    if map_in_use(lua, m) {
        return warn(lua, MAP_IN_USE);
    }
    remove_from_map(lua, m, |map| {
        map.clear();
        true
    })
}

fn remove_from_map(lua: &Lua, m: &mut Map, remove: impl FnOnce(&mut Map) -> bool) -> Ret {
    let had_route = !m.path.path_list.is_empty();
    let removed = remove(m);
    if had_route && m.path.path_list.is_empty() {
        // Avoid invoking __newindex while the map is mutably borrowed.
        for name in ["speedWalkPath", "speedWalkDir", "speedWalkWeight"] {
            lua.globals().raw_set(name, lua.create_table()?)?;
        }
    }
    ret(lua, removed)
}

fn room_exists(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    ret(lua, m.rooms.room(id).is_some())
}

fn lua_room_name(name: &str) -> &str {
    name.split_once('\0').map_or(name, |(prefix, _)| prefix)
}

fn get_rooms(lua: &Lua, m: &mut Map, _: &Args) -> Ret {
    let table = lua.create_table()?;
    // Lua 5.1's length for a sparse table depends on insertion order.
    for id in sorted(m.rooms.rooms().keys().copied().collect()) {
        table.raw_set(id, lua_room_name(&m.rooms.rooms()[&id].name))?;
    }
    ret(lua, table)
}

fn get_room_area(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    ret(lua, m.rooms.room(id).map(|r| r.area()))
}

fn get_room_area_name(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let db = &m.rooms;
    if let Some(number) = a.raw_number(1) {
        let id = number as i32;
        return match db.area_names().get(&id) {
            Some(name) => ret(lua, name.as_str()),
            None => ret(
                lua,
                (-1, format!("getRoomAreaName: number {id} is not a valid area id")),
            ),
        };
    }
    let Some(name) = a.raw_string(1) else {
        return Err(a.raise(format!(
            "bad argument #1 type (area id as number or area name as string expected, got {}!)",
            a.type_name(1)
        )));
    };
    match db.area_id_by_name(&name) {
        Some(id) => ret(lua, id),
        None => ret(
            lua,
            (-1, format!("getRoomAreaName: string '{name}' is not a valid area name")),
        ),
    }
}

fn set_room_area(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let db = &m.rooms;
    let mut ids = Vec::new();
    if let Some(number) = a.to_number(1) {
        ids.push(number as i32);
    } else if let Some(table) = a.raw_table(1) {
        for pair in table.pairs::<Value, Value>() {
            let (_, value) = pair?;
            ids.push(lua.coerce_number(value)?.map_or(0, |n| n as i32));
        }
    } else {
        return Err(a.raise(format!(
            "bad argument #1 type (roomID as number or table of roomIDs expected, got {}!)",
            a.type_name(1)
        )));
    }
    if let Some(&id) = ids.iter().find(|id| db.room(**id).is_none()) {
        return warn(lua, bad_room(id));
    }
    let area = if let Some(number) = a.to_number(2) {
        let area = number as i32;
        if area < 1 {
            return warn(
                lua,
                format!(
                    "number {area} is not a valid areaID greater than zero. To remove a room's area, use resetRoomArea(roomID)"
                ),
            );
        }
        if !db.area_names().contains_key(&area) {
            return warn(lua, bad_area(area));
        }
        area
    } else if let Some(name) = a.to_string(2) {
        if name.is_empty() {
            return warn(lua, "area name cannot be empty");
        }
        match db.area_id_by_name(&name) {
            Some(area) => area,
            None => return warn(lua, format!("area name '{name}' does not exist")),
        }
    } else {
        return Err(a.raise(format!(
            "bad argument #2 type (areaID as number or area name as string expected, got {}!)",
            a.type_name(2)
        )));
    };
    let mut all = true;
    for id in ids {
        all &= m.set_room_area(id, area);
    }
    ret(lua, all)
}

fn reset_room_area(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    if m.rooms.room(id).is_none() {
        return warn(lua, bad_room(id));
    }
    ret(lua, m.set_room_area(id, -1))
}

fn get_room_name(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    match m.rooms.room(id) {
        Some(room) => ret(lua, lua_room_name(&room.name)),
        None => warn(lua, bad_room(id)),
    }
}

fn set_room_name(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let name = a.string(2, "room name")?;
    let Some(room) = m.rooms.room_mut(id) else {
        return warn(lua, bad_room(id));
    };
    room.name = name;
    ret(lua, true)
}

fn get_room_coordinates(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    match m.rooms.room(id) {
        Some(room) => ret(lua, (room.x(), room.y(), room.z())),
        None => ret(lua, (Value::Nil, Value::Nil, Value::Nil)),
    }
}

fn set_room_coordinates(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let (x, y, z) = (a.int(2, "x")?, a.int(3, "y")?, a.int(4, "z")?);
    ret(lua, m.rooms.set_room_coordinates(id, x, y, z))
}

fn get_room_env(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    match m.rooms.room(id) {
        Some(room) => ret(lua, room.environment),
        None => warn(lua, bad_room(id)),
    }
}

fn set_room_env(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let environment = a.int(2, "environmentID")?;
    let Some(room) = m.rooms.room_mut(id) else {
        return warn(lua, bad_room(id));
    };
    room.environment = environment;
    ret(lua, true)
}

fn get_room_char(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    match m.rooms.room(id) {
        Some(room) => ret(lua, room.symbol.as_str()),
        None => warn(lua, bad_room(id)),
    }
}

fn set_room_char(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let symbol = a.string(2, "room symbol")?;
    let Some(room) = m.rooms.room_mut(id) else {
        return warn(lua, bad_room(id));
    };
    room.symbol = symbol.nfc().collect();
    ret(lua, true)
}

fn get_room_char_color(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let Some(room) = m.rooms.room(id) else {
        return warn(lua, bad_room(id));
    };
    // An unset colour reads as 0, 0, 0 (Mudlet: an invalid QColor).
    let color = room.symbol_color.unwrap_or(Color::rgb(0, 0, 0));
    ret(lua, (color.r, color.g, color.b))
}

fn set_room_char_color(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let names = ["red component", "green component", "blue component"];
    let rgb = match components(a, 2, &names)? {
        Ok(rgb) => rgb,
        Err((i, value)) => {
            return Err(a.raise(format!(
                "bad argument #{} value ({} {} is out of range 0 to 255)",
                i + 2,
                names[i],
                value
            )))
        }
    };
    let Some(room) = m.rooms.room_mut(id) else {
        return warn(lua, bad_room(id));
    };
    room.symbol_color = Some(Color::rgb(rgb[0], rgb[1], rgb[2]));
    ret(lua, true)
}

fn unset_room_char_color(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let Some(room) = m.rooms.room_mut(id) else {
        return warn(lua, bad_room(id));
    };
    room.symbol_color = None;
    ret(lua, true)
}

fn get_room_weight(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = match room_or_player(m, a)? {
        Ok(id) => id,
        Err(message) => return warn(lua, message),
    };
    match m.rooms.room(id) {
        Some(room) => ret(lua, room.weight()),
        None => warn(lua, bad_room(id)),
    }
}

fn set_room_weight(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let weight = a.int(2, "weight")?;
    let full = a.len() > 2 && a.boolean_optional(3, FULL_ERRORS)?;
    if m.rooms.room(id).is_none() {
        return warn(lua, bad_room(id));
    }
    if full && weight < 1 {
        return warn(
            lua,
            format!("weight {weight} is outside of the usable range of 1 to 2147483647"),
        );
    }
    m.rooms.set_room_weight(id, weight);
    ret(lua, true)
}

fn room_locked(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    ret(lua, m.rooms.room(id).is_some_and(|r| r.is_locked()))
}

fn lock_room(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let locked = a.boolean(2, "lockIfTrue")?;
    if m.rooms.room(id).is_none() {
        return ret(lua, false);
    }
    m.rooms.set_room_locked(id, locked);
    m.rooms.graph_needs_update = true;
    ret(lua, true)
}

fn get_room_hidden(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = match room_or_player(m, a)? {
        Ok(id) => id,
        Err(message) => return warn(lua, message),
    };
    match m.rooms.room(id) {
        Some(room) => ret(lua, room.hidden),
        None => warn(lua, bad_room(id)),
    }
}

fn set_room_hidden(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let hidden = a.boolean(2, "hidden")?;
    let Some(room) = m.rooms.room_mut(id) else {
        return warn(lua, bad_room(id));
    };
    room.hidden = hidden;
    ret(lua, true)
}

fn get_hidden_rooms(lua: &Lua, m: &mut Map, _: &Args) -> Ret {
    let hidden = m.rooms.rooms().values().filter(|r| r.hidden).map(|r| r.id()).collect();
    ret(lua, int_list(lua, sorted(hidden), 1)?)
}

fn un_highlight_room(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let Some(room) = m.rooms.room_mut(id) else {
        return ret(lua, false);
    };
    room.highlight = false;
    ret(lua, true)
}

fn set_room_border_color(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let names = ["red", "green", "blue", "alpha"];
    let full_names = ["red component", "green component", "blue component", "alpha component"];
    let count = if a.len() > 4 { 4 } else { 3 };
    let parts = components(a, 2, &full_names[..count])?;
    let Some(room) = m.rooms.room_mut(id) else {
        return warn(lua, bad_room(id));
    };
    match parts {
        Ok(c) => {
            room.border_color = Some(Color {
                r: c[0],
                g: c[1],
                b: c[2],
                a: c.get(3).copied().unwrap_or(255),
            });
            ret(lua, true)
        }
        Err((i, value)) => warn(
            lua,
            format!("{} component value {} out of range (0 to 255)", names[i], value),
        ),
    }
}

fn get_room_border_color(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let Some(room) = m.rooms.room(id) else {
        return warn(lua, bad_room(id));
    };
    match room.border_color {
        Some(c) => ret(lua, (c.r, c.g, c.b, c.a)),
        None => ret(lua, Value::Nil),
    }
}

fn clear_room_border_color(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let Some(room) = m.rooms.room_mut(id) else {
        return warn(lua, bad_room(id));
    };
    room.border_color = None;
    ret(lua, true)
}

fn set_room_border_thickness(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let thickness = a.int(2, "thickness")?;
    let Some(room) = m.rooms.room_mut(id) else {
        return warn(lua, bad_room(id));
    };
    if !(1..=10).contains(&thickness) {
        return warn(lua, format!("thickness {thickness} is out of range (must be 1 to 10)"));
    }
    room.border_thickness = thickness;
    ret(lua, true)
}

fn get_room_border_thickness(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let Some(room) = m.rooms.room(id) else {
        return warn(lua, bad_room(id));
    };
    ret(lua, (room.border_thickness > 0).then_some(room.border_thickness))
}

fn clear_room_border_thickness(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let Some(room) = m.rooms.room_mut(id) else {
        return warn(lua, bad_room(id));
    };
    room.border_thickness = 0;
    ret(lua, true)
}

fn get_room_hash_by_id(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    match m.rooms.room_hash(id) {
        Some(hash) => ret(lua, hash),
        None => warn(lua, format!("no hash for room {id}")),
    }
}

fn get_room_id_by_hash(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let hash = a.string(1, "hash")?;
    ret(lua, m.rooms.room_by_hash(&hash).unwrap_or(-1))
}

fn set_room_id_by_hash(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let hash = a.string(2, "hash")?;
    if m.rooms.room(id).is_none() {
        return warn(lua, bad_room(id));
    }
    // The database reports whether anything changed, Lua reports success.
    m.rooms.set_room_hash(id, &hash);
    ret(lua, true)
}

fn get_all_room_entrances(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    if m.rooms.room(id).is_none() {
        return warn(lua, bad_room(id));
    }
    ret(lua, int_list(lua, sorted(m.rooms.entrances(id)), 1)?)
}

fn get_player_room(lua: &Lua, m: &mut Map, _: &Args) -> Ret {
    if !crate::map_view::has_mapper(lua) {
        return warn(lua, "you haven't opened a map yet");
    }
    match m.player_room {
        Some(id) => ret(lua, id),
        None => warn(lua, "the player does not have a valid roomID set"),
    }
}

/// A secondary camera can be centered before the primary mapper exists.
fn centerview(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let mut view_id = 0;
    let mut move_player = true;
    if !a.is_none_or_nil(2) {
        match a.get(2) {
            Some(Value::Boolean(b)) => move_player = *b,
            _ if a.to_number(2).is_some() => {
                view_id = a.int(2, "view id")?;
            }
            _ => return Err(a.type_error(2, "view id or movePlayer", "number or boolean", true)),
        }
    }
    if m.rooms.room(id).is_none() {
        return warn(lua, bad_room(id));
    }
    if view_id > 0 {
        let Some(view) = m.views.get_mut(&view_id) else {
            return warn(lua, format!("view {view_id} not found"));
        };
        view.center = Some(id);
        view.area = m.rooms.room(id).unwrap().area();
    } else if !crate::map_view::has_mapper(lua) {
        return warn(lua, "you haven't opened a map yet");
    } else if move_player {
        m.player_room = Some(id);
        m.player_room_confirmed = true;
    }
    if view_id <= 0 {
        request_paint(lua);
    }
    ret(lua, true)
}

fn update_map(lua: &Lua, _: &mut Map, _: &Args) -> Ret {
    request_paint(lua);
    ret(lua, ())
}

// ---- exits ---------------------------------------------------------------

/// Argument `pos` as the code of a normal exit, or the function's
/// "direction as number or string" error.
fn direction(a: &Args, pos: usize) -> Result<i32, ApiError> {
    match a.dir_to_number(pos) {
        0 => Err(a.raise(format!(
            "bad argument #{pos} type (direction as number or string expected, got {}!)",
            a.type_name(pos)
        ))),
        dir => Ok(dir),
    }
}

fn set_exit(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let from = a.int(1, "from roomID")?;
    let to = a.int(2, "to roomID")?;
    let dir = direction(a, 3)?;
    let set = m.rooms.set_exit(from, to, dir);
    ret(lua, set)
}

fn get_room_exits(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let Some(room) = m.rooms.room(id) else {
        return warn(lua, bad_room(id));
    };
    let table = lua.create_table()?;
    for dir in 1..=12 {
        if room.exit(dir) != -1 {
            table.raw_set(dir_code_to_string(dir).unwrap_or_default(), room.exit(dir))?;
        }
    }
    ret(lua, table)
}

fn exit_stubs(lua: &Lua, m: &Map, a: &Args, base: i64) -> Ret {
    let id = a.int(1, "roomID")?;
    match m.rooms.room(id) {
        Some(room) => ret(lua, int_list(lua, room.exit_stubs().iter().copied(), base)?),
        None => warn(lua, bad_room(id)),
    }
}

fn get_exit_stubs(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    exit_stubs(lua, m, a, 0)
}

fn get_exit_stubs1(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    exit_stubs(lua, m, a, 1)
}

fn get_exit_stubs_names(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let Some(room) = m.rooms.room(id) else {
        return warn(lua, bad_room(id));
    };
    let table = lua.create_table()?;
    for (i, dir) in room.exit_stubs().iter().enumerate() {
        table.raw_set(i + 1, dir_code_to_string(*dir).unwrap_or("other"))?;
    }
    ret(lua, table)
}

fn set_exit_stub(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let dir = direction(a, 2)?;
    let on = a.boolean(3, "set/unset")?;
    let Some(room) = m.rooms.room(id) else {
        return Err(a.raise("roomId doesn't exist"));
    };
    let refused = on && room.has_exit(dir);
    m.rooms.set_exit_stub(id, dir, on);
    if refused {
        // The refusal is reported here, so drop the copy RoomDB queued.
        m.rooms.take_errors();
        return warn(
            lua,
            format!(
                "roomID {id} already has an exit in direction '{}', so it cannot have a stub there too",
                dir_code_to_string(dir).unwrap_or_default()
            ),
        );
    }
    ret(lua, true)
}

fn get_special_exits(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "exit roomID")?;
    let show_all = a.len() > 1 && a.boolean_optional(2, "show every exit to same entrance roomID")?;
    let Some(room) = m.rooms.room(id) else {
        return warn(lua, bad_exit_room(id));
    };
    // Mudlet walks the commands leading to one room in reverse order.
    let mut by_target: BTreeMap<i32, Vec<&str>> = BTreeMap::new();
    for (command, to) in room.special_exits().iter().rev() {
        by_target.entry(*to).or_default().push(command);
    }
    let lock_flag = |command: &str| if room.has_special_exit_lock(command) { "1" } else { "0" };
    let table = lua.create_table()?;
    for (to, commands) in by_target {
        let per_room = lua.create_table()?;
        if show_all || commands.len() == 1 {
            for command in commands {
                per_room.raw_set(command, lock_flag(command))?;
            }
        } else {
            // The lightest unlocked exit, else the lightest locked one; the
            // first one met wins a tie.
            let best = |locked: bool| {
                let candidates = commands
                    .iter()
                    .copied()
                    .filter(|c| room.has_special_exit_lock(c) == locked);
                candidates.reduce(|best, c| {
                    if room.exit_weight(c) < room.exit_weight(best) {
                        c
                    } else {
                        best
                    }
                })
            };
            if let Some(command) = best(false).or_else(|| best(true)) {
                per_room.raw_set(command, lock_flag(command))?;
            }
        }
        table.raw_set(to, per_room)?;
    }
    ret(lua, table)
}

fn get_special_exits_swap(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let Some(number) = a.to_number(1) else {
        return Err(a.raise(format!(
            "bad argument #1 type (exit roomID as number expected, got {}!)",
            a.type_name(1)
        )));
    };
    let id = number as i32;
    let Some(room) = m.rooms.room(id) else {
        return warn(lua, bad_room(id));
    };
    let table = lua.create_table()?;
    for (command, to) in room.special_exits() {
        table.raw_set(command.as_str(), *to)?;
    }
    ret(lua, table)
}

fn add_special_exit(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let from = a.int(1, "exit roomID")?;
    let to = a.int(2, "entrance roomID")?;
    let command = a.string(3, "special exit name/command")?;
    let db = &mut m.rooms;
    if db.room(from).is_none() {
        return warn(lua, bad_exit_room(from));
    }
    if db.room(to).is_none() {
        return warn(lua, format!("number {to} is not a valid entrance roomID"));
    }
    if command.is_empty() {
        return warn(lua, EMPTY_SPECIAL_EXIT);
    }
    db.set_special_exit(from, to, &command);
    ret(lua, true)
}

fn remove_special_exit(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "exit roomID")?;
    let command = a.string(2, "special exit name/command")?;
    let db = &mut m.rooms;
    let Some(room) = db.room(id) else {
        return warn(lua, bad_exit_room(id));
    };
    if command.is_empty() {
        return warn(lua, "the exit command cannot be empty");
    }
    if !room.special_exits().contains_key(&command) {
        return warn(
            lua,
            format!("the special exit name/command '{command}' does not exist in exit roomID {id}"),
        );
    }
    db.set_special_exit(id, -1, &command);
    db.graph_needs_update = true;
    ret(lua, true)
}

fn clear_special_exits(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    if m.rooms.room(id).is_none() {
        return warn(lua, bad_room(id));
    }
    m.rooms.clear_special_exits(id);
    m.rooms.graph_needs_update = true;
    ret(lua, true)
}

fn has_exit_lock(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let dir = direction(a, 2)?;
    match m.rooms.room(id) {
        Some(room) => ret(lua, room.has_exit_lock(dir)),
        None => warn(lua, bad_room(id)),
    }
}

fn lock_exit(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let dir = direction(a, 2)?;
    let locked = a.boolean(3, "lockIfTrue")?;
    if m.rooms.room(id).is_none() {
        return warn(lua, bad_room(id));
    }
    m.rooms.set_exit_lock(id, dir, locked);
    m.rooms.graph_needs_update = true;
    ret(lua, true)
}

fn has_special_exit_lock(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "exit roomID")?;
    // Argument 2 (once the entrance room) is ignored, as in Mudlet.
    let command = a.string(3, "special exit name/command")?;
    if command.is_empty() {
        return warn(lua, EMPTY_SPECIAL_EXIT);
    }
    let Some(room) = m.rooms.room(id) else {
        return warn(lua, bad_exit_room(id));
    };
    if !room.special_exits().contains_key(&command) {
        return warn(
            lua,
            format!("the special exit name/command '{command}' does not exist in roomID {id}"),
        );
    }
    ret(lua, room.has_special_exit_lock(&command))
}

fn lock_special_exit(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "exit roomID")?;
    let command = a.string(3, "special exit name/command")?;
    let locked = a.boolean(4, "special exit lock state")?;
    if command.is_empty() {
        return warn(lua, EMPTY_SPECIAL_EXIT);
    }
    if m.rooms.room(id).is_none() {
        return warn(lua, bad_exit_room(id));
    }
    if !m.rooms.set_special_exit_lock(id, &command, locked) {
        return warn(
            lua,
            format!("the special exit name/command {command} does not exist in roomID {id}"),
        );
    }
    m.rooms.graph_needs_update = true;
    ret(lua, true)
}

fn get_exit_weights(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let full = a.len() > 1 && a.boolean_optional(2, FULL_ERRORS)?;
    let table = lua.create_table()?;
    match m.rooms.room(id) {
        Some(room) => {
            for (command, weight) in room.exit_weights() {
                table.raw_set(command.as_str(), *weight)?;
            }
        }
        None if full => return warn(lua, bad_room(id)),
        None => {}
    }
    ret(lua, table)
}

/// Argument 2 as the key of a normal or special exit of the room, for the
/// functions that take "direction as string or number".
fn exit_key_arg(a: &Args, range: &str) -> Result<String, ApiError> {
    if a.raw_number(2).is_none() && a.raw_string(2).is_none() {
        return Err(a.raise(format!(
            "bad argument #2 type (direction as string or number {range} expected, got {}!)",
            a.type_name(2)
        )));
    }
    Ok(a.dir_to_string(2))
}

fn set_exit_weight(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let Some(room) = m.rooms.room(id) else {
        return warn(lua, bad_room(id));
    };
    let key = exit_key_arg(a, "{between 1 and 12 inclusive}")?;
    let weight = a.int(3, "exit weight")?;
    if !room.has_exit_or_special_exit(&key) {
        return warn(
            lua,
            format!(
                "roomID {id} does not have an exit that can be identified from '{}'",
                a.to_string(2).unwrap_or_default()
            ),
        );
    }
    if weight < 0 {
        return warn(
            lua,
            format!(
                "weight {weight} is outside of the usable range of 0 (which resets the weight back to that of the destination room) to 2147483647"
            ),
        );
    }
    m.rooms.set_exit_weight(id, &key, weight);
    ret(lua, true)
}

fn get_doors(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let Some(room) = m.rooms.room(id) else {
        return warn(lua, bad_room(id));
    };
    let table = lua.create_table()?;
    for (command, status) in room.doors() {
        table.raw_set(command.as_str(), *status)?;
    }
    ret(lua, table)
}

fn set_door(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let Some(room) = m.rooms.room(id) else {
        return warn(lua, bad_room(id));
    };
    let command = a.string(2, "door command")?;
    match short_string_to_dir_code(&command) {
        Some(dir) if room.exit(dir) <= 0 && !room.has_exit_stub(dir) => {
            return warn(
                lua,
                format!("roomID {id} does not have a normal exit or a stub exit in direction '{command}'"),
            );
        }
        None if !room.special_exits().contains_key(&command) => {
            return warn(
                lua,
                format!("roomID {id} does not have a special exit in direction '{command}'"),
            );
        }
        _ => {}
    }
    let status = a.int(3, "door type  {0='none', 1='open', 2='closed' or 3='locked'}")?;
    if !(0..=3).contains(&status) {
        return warn(
            lua,
            format!("door type {status} is not one of 0='none', 1='open', 2='closed' or 3='locked'"),
        );
    }
    ret(lua, m.rooms.set_door(id, &command, status))
}

// ---- custom exit lines and environment colours ------------------------------

fn style_name(style: LineStyle) -> &'static str {
    match style {
        LineStyle::Dot => "dot line",
        LineStyle::Dash => "dash line",
        LineStyle::DashDot => "dash dot line",
        LineStyle::DashDotDot => "dash dot dot line",
        LineStyle::Solid => "solid line",
    }
}

/// `named`: colour as `{r, g, b}` fields and 0-based `{x, y}` points
/// (`getCustomLines`); otherwise 1-based lists with the room's z added
/// (`getCustomLines1`).
fn custom_lines(lua: &Lua, m: &Map, a: &Args, named: bool) -> Ret {
    let id = a.int(1, "room id")?;
    let Some(room) = m.rooms.room(id) else {
        return warn(lua, format!("room {id} doesn't exist"));
    };
    let table = lua.create_table()?;
    for (key, line) in room.custom_lines() {
        let color = lua.create_table()?;
        let points = lua.create_table()?;
        if named {
            color.raw_set("r", line.color.r)?;
            color.raw_set("g", line.color.g)?;
            color.raw_set("b", line.color.b)?;
        } else {
            color.raw_set(1, line.color.r)?;
            color.raw_set(2, line.color.g)?;
            color.raw_set(3, line.color.b)?;
        }
        for (i, (x, y)) in line.points.iter().enumerate() {
            let point = lua.create_table()?;
            if named {
                point.raw_set("x", *x)?;
                point.raw_set("y", *y)?;
                points.raw_set(i, point)?;
            } else {
                point.raw_set(1, *x)?;
                point.raw_set(2, *y)?;
                point.raw_set(3, room.z())?;
                points.raw_set(i + 1, point)?;
            }
        }
        let attributes = lua.create_table()?;
        attributes.raw_set("style", style_name(line.style))?;
        attributes.raw_set("arrow", line.arrow)?;
        attributes.raw_set("color", color)?;
        let entry = lua.create_table()?;
        entry.raw_set("attributes", attributes)?;
        entry.raw_set("points", points)?;
        table.raw_set(key.as_str(), entry)?;
    }
    ret(lua, table)
}

fn get_custom_lines(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    custom_lines(lua, m, a, true)
}

fn get_custom_lines1(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    custom_lines(lua, m, a, false)
}

fn remove_custom_line(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let Some(room) = m.rooms.room(id) else {
        return warn(lua, bad_room(id));
    };
    let key = exit_key_arg(a, "(between 1 and 12 inclusive)")?;
    let given = a.to_string(2).unwrap_or_default();
    if !room.has_exit_or_special_exit(&key) {
        return warn(
            lua,
            format!("roomID {id} does not have an exit that can be identified from '{given}'"),
        );
    }
    if !room.custom_lines().contains_key(&key) {
        return warn(
            lua,
            format!("roomID {id} does not appear to have a custom exit line for the exit indentifed from '{given}'"),
        );
    }
    m.rooms.set_custom_line(id, &key, None);
    ret(lua, true)
}

fn audit_areas(lua: &Lua, m: &mut Map, _: &Args) -> Ret {
    m.audit_areas();
    ret(lua, ())
}

fn export_area_image(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let player = m.player_room.and_then(|id| m.rooms.room(id));
    let area = if a.is_none_or_nil(1) {
        let Some(room) = player else {
            return warn(
                lua,
                "no areaID provided and the player does not have a valid roomID set",
            );
        };
        room.area()
    } else {
        a.int(1, "areaID")?
    };
    let path = a.string(2, "file path")?;
    let level = match a.get(3) {
        None => Some(player.map_or(0, |r| r.z())),
        Some(Value::Boolean(true)) => None,
        Some(Value::Boolean(false)) => {
            return warn(lua, "zLevel parameter when boolean must be true to export all Z levels")
        }
        _ => Some(a.int_optional(3, "z level")?),
    };
    if m.rooms.area(area).is_none() {
        return warn(lua, format!("areaID {area} not found"));
    }
    match m.export_area_image(area, std::path::Path::new(&path), level) {
        Ok(skipped) => {
            if skipped > 0 {
                let labels = if skipped == 1 { "image label" } else { "image labels" };
                let text = format!("Map export left out {skipped} {labels}: too many large pictures to draw.");
                if !audit::notify(lua, &text) {
                    eprintln!("{text}");
                }
            }
            ret(lua, true)
        }
        // Mudlet accepts the request and reports a filesystem failure on
        // the console. Keep the error return when no console is attached.
        Err(e)
            if e.raw_os_error().is_some()
                && audit::notify(lua, &format!("Failed to save image to {}: {e}", audit::clean(&path))) =>
        {
            ret(lua, true)
        }
        Err(e) => ret(lua, (false, e.to_string())),
    }
}

fn environment_kit(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    if a.func() == "getMapEnvironmentKits" {
        let kits = lua.create_table()?;
        for (id, name) in environment::stored(m) {
            kits.raw_set(id, name)?;
        }
        return ret(lua, kits);
    }
    let id = a.int(1, "environmentID")?;
    if a.func() == "getMapEnvironmentKit" {
        return match environment::stored(m).get(&id) {
            Some(name) => ret(lua, (*name, true)),
            None => ret(lua, (environment::guess(m.environment_color(id).0), false)),
        };
    }
    let name = if a.is_none_or_nil(2) {
        String::new()
    } else {
        a.string_optional(2, "kit name")?.trim().to_lowercase()
    };
    match environment::set(m, id, &name) {
        Ok(()) => ret(lua, true),
        Err(message) => warn(lua, message),
    }
}

fn get_map_env_color(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let (c, defined) = m.environment_color(a.int(1, "environmentID")?);
    ret(lua, (c.r, c.g, c.b, c.a, defined))
}

fn get_custom_env_color_table(lua: &Lua, m: &mut Map, _: &Args) -> Ret {
    let table = lua.create_table()?;
    for (id, c) in &m.custom_env_colors {
        table.raw_set(*id, [c.r, c.g, c.b, c.a])?;
    }
    for (i, c) in m.mapper_palette.iter().enumerate() {
        table.raw_set(257 + i, [c.r, c.g, c.b, c.a])?;
    }
    ret(lua, table)
}

fn set_custom_env_color(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "environmentID")?;
    let names = [
        "red color component",
        "green color component",
        "blue color component",
        "alpha color component",
    ];
    let count = if a.len() > 4 { 4 } else { 3 };
    match components(a, 2, &names[..count])? {
        Ok(c) => {
            let color = Color {
                r: c[0],
                g: c[1],
                b: c[2],
                a: c.get(3).copied().unwrap_or(255),
            };
            if (257..=272).contains(&id) {
                m.mapper_palette[(id - 257) as usize] = color;
            }
            m.custom_env_colors.insert(id, color);
            m.rooms.unsaved = true;
            ret(lua, true)
        }
        Err((i, value)) => warn(lua, format!("{} {} out of range {{0 to 255}}", names[i], value)),
    }
}

// Use the same profile paths as the Lua package overlay. Consult the live
// registry on each call so unloading an archive exposes disk files again.
fn mounted_map(lua: &Lua, path: &std::path::Path) -> mlua::Result<Option<mlua::LuaString>> {
    let Some(files) = lua.named_registry_value::<Option<Table>>(crate::profile::PACKAGE_RESOURCES)? else {
        return Ok(None);
    };
    files.raw_get(mud_core::script_path(path))
}

/// Mudlet: `loadMap([location])`. Discover binary and JSON maps when no
/// path is given. Explicit paths use XML for .xml and binary otherwise.
fn load_map(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let location = if a.is_empty() {
        String::new()
    } else {
        let what = "Map pathFile {loads last stored map if omitted}";
        a.to_string(1).ok_or_else(|| a.type_error(1, what, "string", true))?
    };
    if map_in_use(lua, m) {
        return warn(lua, MAP_IN_USE);
    }
    if location.is_empty() {
        return ret(lua, file::load_from(m, &location).is_ok());
    }
    let path = file::resolve(m, &location);
    let mounted = mounted_map(lua, &path)?;
    if location.to_ascii_lowercase().ends_with(".xml") {
        let result = match mounted {
            Some(bytes) => mud_core::map::xml::load(m, &bytes.as_bytes()),
            None => mud_core::map::xml::load_file(m, &path),
        };
        return match result {
            Ok(_) => ret(lua, true),
            Err(message) => warn(lua, &message),
        };
    }
    let result = match mounted {
        Some(bytes) => file::load(m, &bytes.as_bytes()),
        None => file::load_file(m, &path),
    };
    if let Ok(report) = &result {
        audit::record(lua, m, &path, "Loading map(1)", &report.messages);
    }
    ret(lua, result.is_ok())
}

/// Mudlet: `loadJsonMap(location)`.
fn load_json_map(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    if !crate::map_view::has_mapper(lua) {
        return warn(lua, "no map present or loaded");
    }
    if map_in_use(lua, m) {
        return warn(lua, MAP_IN_USE);
    }
    let location = a
        .to_string(1)
        .ok_or_else(|| a.type_error(1, "import pathFileName", "string", false))?;
    if location.is_empty() {
        return warn(lua, "a non-empty path and file name to read to must be provided");
    }
    let path = file::resolve(m, &location);
    let result = match mounted_map(lua, &path)? {
        Some(bytes) => json::load(m, &bytes.as_bytes(), &path.to_string_lossy()),
        None => json::load_file(m, &path),
    };
    match result {
        Ok(report) => {
            audit::record(lua, m, &path, "Importing JSON map", &report.messages);
            ret(lua, true)
        }
        Err(message) => warn(lua, &message),
    }
}

fn save_json_map(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    if !crate::map_view::has_mapper(lua) {
        return warn(lua, "no map present or loaded");
    }
    let location = if a.is_empty() {
        String::new()
    } else {
        a.to_string(1)
            .ok_or_else(|| a.type_error(1, "export pathFileName", "string", true))?
    };
    let timestamp = if location.is_empty() {
        let os: Table = lua.globals().get("os")?;
        os.get::<mlua::Function>("date")?.call::<String>("%Y-%m-%d#%H-%M-%S")?
    } else {
        String::new()
    };
    if !location.is_empty() {
        let mut path = file::resolve(m, &location);
        if !location.to_ascii_lowercase().ends_with(".json") {
            path.as_mut_os_string().push(".json");
        }
        if mounted_map(lua, &path)?.is_some() {
            return warn(lua, "package resources are read-only");
        }
    }
    match json::save_to(m, &location, &timestamp) {
        Ok(_) => ret(lua, true),
        Err(message) => warn(lua, &message),
    }
}

/// Mudlet: `saveMap([location[, version]])`.
fn save_map(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let mut location = String::new();
    let mut version = 0;
    if !a.is_empty() {
        let what = "save location path and file name";
        location = a.to_string(1).ok_or_else(|| a.type_error(1, what, "string", true))?;
        if a.len() > 1 {
            version = a.int_optional(2, "map format version")?;
        }
    }
    let timestamp = if location.is_empty() {
        let os: Table = lua.globals().get("os")?;
        os.get::<mlua::Function>("date")?.call::<String>("%Y-%m-%d#%H-%M-%S")?
    } else {
        String::new()
    };
    if !location.is_empty() && mounted_map(lua, &file::resolve(m, &location))?.is_some() {
        return ret(lua, false);
    }
    ret(lua, file::save_to(m, &location, &timestamp, version).is_ok())
}

// ---- route finding ----------------------------------------------------

/// Registry key of the function given to `setExitWeightFilter`.
const EXIT_WEIGHT_FILTER: &str = "mud-lua.exitWeightFilter";
const IN_EXIT_WEIGHT_FILTER: &str = "a path cannot be found from inside an exit weight filter";

fn borrow(map: &SharedMap) -> mlua::Result<RefMut<'_, Map>> {
    map.try_borrow_mut()
        .map_err(|_| mlua::Error::runtime("the map is in use"))
}

fn set_exit_weight_filter(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    match a.get(1) {
        None | Some(Value::Nil) => lua.unset_named_registry_value(EXIT_WEIGHT_FILTER)?,
        Some(Value::Function(filter)) => lua.set_named_registry_value(EXIT_WEIGHT_FILTER, filter)?,
        Some(_) => return Err(a.type_error(1, "callback", "function", false)),
    }
    m.rooms.graph_needs_update = true;
    ret(lua, true)
}

/// Mudlet: `TLuaInterpreter::applyExitWeightFilter()`: whether the route
/// stays, after giving it the weight the filter asked for. A filter that
/// fails, and an answer that makes no sense, leave the route as it is.
fn apply_exit_weight_filter(filter: &Function, route: &mut Route) -> bool {
    let Ok(answer) = filter.call::<Value>((route.source, route.key.as_str())) else {
        return true;
    };
    let number = match &answer {
        Value::Boolean(keep) => return *keep,
        Value::Integer(n) => Some(*n as f64),
        Value::Number(n) => Some(*n),
        // Lua takes a string that reads as a number for one.
        Value::String(text) => match text.to_str().ok().and_then(|t| t.trim().parse::<f64>().ok()) {
            Some(n) => Some(n),
            None => return !text.to_string_lossy().eq_ignore_ascii_case("block"),
        },
        _ => None,
    };
    if let Some(weight) = number {
        route.cost = if weight.is_nan() || weight < 1.0 {
            1
        } else {
            weight.min(f64::from(i32::MAX)).round() as i32
        };
    }
    true
}

/// Brings the route graph up to date the way Mudlet's `TMap::findPath()`
/// does, asking the exit weight filter about every exit. The filter may
/// use the mapper functions: no borrow of the map is held while it runs.
/// When it changed the map, the graph is built once more and then taken
/// as it is.
fn update_graph(lua: &Lua, map: &SharedMap) -> mlua::Result<()> {
    let filter = match lua.named_registry_value::<Value>(EXIT_WEIGHT_FILTER)? {
        Value::Function(filter) => Some(filter),
        _ => None,
    };
    for _ in 0..2 {
        let mut routes = {
            let mut m = borrow(map)?;
            if !m.rooms.graph_needs_update {
                return Ok(());
            }
            m.begin_graph()
        };
        if let Some(filter) = &filter {
            crate::automation::with_caller(lua, false, || {
                routes.retain_mut(|route| apply_exit_weight_filter(filter, route));
            });
        }
        // Not `borrow()`: the build must be ended whatever a filter did.
        map.borrow_mut().finish_graph(routes);
    }
    borrow(map)?.rooms.graph_needs_update = false;
    Ok(())
}

/// Mudlet: `Host::assemblePath()`: the last path as the globals
/// `speedWalkPath`, `speedWalkDir` and `speedWalkWeight`, lists of strings.
fn assemble_path(lua: &Lua, map: &SharedMap) -> mlua::Result<i64> {
    let (rooms, dirs, weights, total) = {
        let m = borrow(map)?;
        let path = &m.path;
        let text = |numbers: &[i32]| numbers.iter().map(i32::to_string).collect::<Vec<_>>();
        (
            text(&path.path_list),
            path.dir_list.clone(),
            text(&path.weight_list),
            path.total_weight(),
        )
    };
    // Setting a global can run a script's metamethod: the borrow is over.
    let globals = lua.globals();
    globals.set("speedWalkPath", rooms)?;
    globals.set("speedWalkDir", dirs)?;
    globals.set("speedWalkWeight", weights)?;
    Ok(total)
}

fn get_path(lua: &Lua, map: &SharedMap, a: &Args) -> Ret {
    let from = a.int(1, "starting roomID")?;
    let to = a.int(2, "target roomID")?;
    {
        let m = borrow(map)?;
        if m.rooms.room(from).is_none() {
            return warn(lua, format!("number {from} is not a valid source roomID"));
        }
        if m.rooms.room(to).is_none() {
            return warn(lua, format!("number {to} is not a valid target roomID"));
        }
        if m.path.build_in_progress {
            return warn(lua, IN_EXIT_WEIGHT_FILTER);
        }
    }
    update_graph(lua, map)?;
    let found = borrow(map)?.find_path(from, to);
    let total = assemble_path(lua, map)?;
    if found {
        ret(lua, (true, total))
    } else {
        ret(
            lua,
            (
                false,
                -1,
                format!("getPath: no path found from the roomID {from} to roomID {to}!"),
            ),
        )
    }
}

/// On success runs the script function `doSpeedWalk()`, which walks the
/// path in the `speedWalk…` globals. What it raises goes to the profile's
/// error list and does not reach the caller.
fn goto_room(lua: &Lua, map: &SharedMap, a: &Args) -> Ret {
    let to = a.int(1, "target roomID")?;
    {
        let m = borrow(map)?;
        if m.rooms.room(to).is_none() {
            return warn(lua, format!("number {to} is not a valid target roomID"));
        }
        if m.path.build_in_progress {
            return warn(lua, IN_EXIT_WEIGHT_FILTER);
        }
    }
    update_graph(lua, map)?;
    let (found, has_player_room) = {
        let mut m = borrow(map)?;
        let found = m.goto_room(to);
        (found, m.player_room.is_some_and(|id| m.rooms.room(id).is_some()))
    };
    assemble_path(lua, map)?;
    if !found {
        return ret(
            lua,
            (
                false,
                if has_player_room {
                    format!("no path found from current room to room with id {to}")
                } else {
                    "the player does not have a valid roomID set, so there is no current room to walk from".to_owned()
                },
            ),
        );
    }
    if let Value::Function(walk) = lua.globals().get::<Value>("doSpeedWalk")? {
        let result = walk.call::<()>(());
        let windows = lua
            .app_data_ref::<audit::Output>()
            .and_then(|output| output.0.upgrade());
        if let Some(windows) = windows {
            crate::console::report_event_error(&windows, "doSpeedWalk", result);
        }
    }
    ret(lua, true)
}

// ---- searching -------------------------------------------------------------

/// One character of Qt's case-insensitive comparison, which folds a
/// character at a time; lower case stands in for Qt's fold table.
fn fold_char(c: char) -> char {
    let mut lower = c.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(single), None) => single,
        _ => c,
    }
}

fn fold(text: &str) -> String {
    text.chars().map(fold_char).collect()
}

/// Strings in the order Qt sorts them: by UTF-16 code unit.
fn qt_sorted(items: BTreeSet<&str>) -> Vec<&str> {
    let mut list: Vec<&str> = items.into_iter().collect();
    list.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    list
}

fn search_room(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    if let Some(number) = a.to_number(1) {
        let id = number as i64 as i32;
        return match m.rooms.room(id) {
            Some(room) => ret(lua, lua_room_name(&room.name)),
            None => warn(lua, bad_room(id)),
        };
    }
    let Some(wanted) = a.to_string(1) else {
        return Err(a.raise(format!(
            "bad argument #1 (\"room name\" as string expected, got {}!)",
            a.type_name(1)
        )));
    };
    let flag = |pos: usize, what: &str| match a.get(pos) {
        Some(Value::Boolean(b)) => Ok(*b),
        _ => Err(a.raise(format!(
            "bad argument #{pos} type (\"{what}\" as boolean is optional, got {}!)",
            a.type_name(pos)
        ))),
    };
    let case_sensitive = a.len() > 1 && flag(2, "case sensitive")?;
    let exact = a.len() > 2 && flag(3, "exact match")?;
    let needle = if case_sensitive { wanted } else { fold(&wanted) };
    let table = lua.create_table()?;
    for (id, room) in m.rooms.rooms() {
        let visible = lua_room_name(&room.name);
        let folded;
        let name = if case_sensitive {
            visible
        } else {
            folded = fold(visible);
            folded.as_str()
        };
        if if exact { name == needle } else { name.contains(&needle) } {
            table.raw_set(*id, visible)?;
        }
    }
    ret(lua, table)
}

/// `searchRoomUserData` and `searchAreaUserData`: all keys, the values of
/// one key, or the ids that hold a key with a value.
fn search_user_data<'m>(lua: &Lua, a: &Args, items: impl Iterator<Item = (i32, &'m BTreeMap<String, String>)>) -> Ret {
    let key = if a.is_empty() {
        None
    } else {
        Some(a.string_optional(1, "key")?)
    };
    let value = if a.len() > 1 {
        Some(a.string_optional(2, "value")?)
    } else {
        None
    };
    let table = lua.create_table()?;
    match (key, value) {
        (None, _) => {
            let keys: BTreeSet<&str> = items.flat_map(|(_, data)| data.keys().map(String::as_str)).collect();
            for (i, key) in qt_sorted(keys).into_iter().enumerate() {
                table.raw_set(i + 1, key)?;
            }
        }
        (Some(key), None) => {
            let values: BTreeSet<&str> = items
                .filter_map(|(_, data)| data.get(&key).map(String::as_str))
                .collect();
            for (i, value) in qt_sorted(values).into_iter().enumerate() {
                table.raw_set(i + 1, value)?;
            }
        }
        (Some(key), Some(value)) => {
            let ids = items
                .filter(|(_, data)| data.get(&key) == Some(&value))
                .map(|(id, _)| id);
            for (i, id) in sorted(ids.collect()).into_iter().enumerate() {
                table.raw_set(i + 1, id)?;
            }
        }
    }
    ret(lua, table)
}

fn search_room_user_data(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    search_user_data(lua, a, m.rooms.rooms().iter().map(|(id, room)| (*id, &room.user_data)))
}

fn search_area_user_data(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    search_user_data(lua, a, m.rooms.areas().iter().map(|(id, area)| (*id, &area.user_data)))
}

// ---- area surveys ----------------------------------------------------------

fn get_area_exploration(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "areaID")?;
    let Some(area) = m.rooms.area(id) else {
        return warn(lua, bad_area(id));
    };
    let mut open_exits = 0;
    let mut open_rooms = Vec::new();
    for room in area.rooms().iter().filter_map(|id| m.rooms.room(*id)) {
        // A stub that also has an exit is mapped; one listed twice counts once.
        let unmapped: BTreeSet<i32> = room
            .exit_stubs()
            .iter()
            .copied()
            .filter(|dir| room.exit(*dir) < 1)
            .collect();
        if !unmapped.is_empty() {
            open_exits += unmapped.len();
            open_rooms.push(room.id());
        }
    }
    let table = lua.create_table()?;
    table.raw_set("rooms", area.rooms().len())?;
    table.raw_set("openExits", open_exits)?;
    table.raw_set("roomsWithOpenExits", int_list(lua, sorted(open_rooms), 1)?)?;
    ret(lua, table)
}

/// A way between two areas: (from room, exit, to room).
type Passage = (i32, String, i32);

fn passages(lua: &Lua, mut list: Vec<Passage>) -> mlua::Result<Table> {
    list.sort_by(|a, b| {
        (a.0.cmp(&b.0))
            .then_with(|| a.1.encode_utf16().cmp(b.1.encode_utf16()))
            .then(a.2.cmp(&b.2))
    });
    let table = lua.create_table()?;
    for (i, (from, exit, to)) in list.into_iter().enumerate() {
        let entry = lua.create_table()?;
        entry.raw_set("from", from)?;
        entry.raw_set("to", to)?;
        entry.raw_set("exit", exit)?;
        table.raw_set(i + 1, entry)?;
    }
    Ok(table)
}

fn get_area_connections(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "areaID")?;
    let Some(area) = m.rooms.area(id) else {
        return warn(lua, bad_area(id));
    };
    // Per neighbouring area: the ways out to it, the ways in from it.
    let mut neighbours: BTreeMap<i32, (Vec<Passage>, Vec<Passage>)> = BTreeMap::new();
    for (from, exit, to) in area.area_exit_room_data(m.rooms.rooms()) {
        if let Some(to_area) = m.rooms.room(to).map(|room| room.area()).filter(|other| *other != id) {
            neighbours.entry(to_area).or_default().0.push((from, exit, to));
        }
    }
    for &to in area.rooms() {
        for from in m.rooms.entrances(to) {
            let Some(room) = m.rooms.room(from).filter(|room| room.area() != id) else {
                continue;
            };
            let ways_in = &mut neighbours.entry(room.area()).or_default().1;
            for dir in (1..=12).filter(|dir| room.exit(*dir) == to) {
                ways_in.push((from, dir_code_to_string(dir).unwrap_or_default().to_owned(), to));
            }
            for (command, target) in room.special_exits() {
                if *target == to && !command.is_empty() {
                    ways_in.push((from, command.clone(), to));
                }
            }
        }
    }
    let table = lua.create_table()?;
    for (neighbour, (exits, entrances)) in neighbours {
        // Mudlet makes no entry for a room that leads here by no exit at all.
        if exits.is_empty() && entrances.is_empty() {
            continue;
        }
        let entry = lua.create_table()?;
        entry.raw_set("exits", passages(lua, exits)?)?;
        entry.raw_set("entrances", passages(lua, entrances)?)?;
        table.raw_set(neighbour, entry)?;
    }
    ret(lua, table)
}

fn get_collision_locations_in_area(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "areaID")?;
    let Some(area) = m.rooms.area(id) else {
        return warn(lua, format!("areaID {id} not found"));
    };
    let table = lua.create_table()?;
    for (i, (x, y, z)) in area.collision_nodes().into_iter().enumerate() {
        table.raw_set(i + 1, [x, y, z])?;
    }
    ret(lua, table)
}

// ---- exit stubs, highlights, environment colours ---------------------------

/// A number as Qt's `QString::arg(double)` shows the ones that reach here.
fn plain_number(number: f64) -> String {
    if number.fract() == 0.0 {
        format!("{}", number as i64)
    } else {
        format!("{number}")
    }
}

/// Mudlet: `connectExitStub(fromID, direction)`, `(fromID, toID)` or
/// `(fromID, toID, direction)`.
fn connect_exit_stub(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let from = a.int(1, "fromID")?;
    if a.len() < 2 {
        return Err(a.raise("missing argument #2 (toID as number or direction as number or string expected)"));
    }
    let (has_direction, has_to) = if a.len() > 2 {
        (true, true)
    } else if a.raw_string(2).is_some() {
        (true, false)
    } else if let Some(number) = a.raw_number(2) {
        let rounded = number.round();
        if (1.0..=12.0).contains(&rounded) {
            // Small numbers can be a room or a direction code.
            let value = rounded as i32;
            let is_room = m.rooms.room(value).is_some();
            let is_stub = m.rooms.room(from).is_some_and(|room| room.has_exit_stub(value));
            match (is_room, is_stub) {
                (true, true) => {
                    return warn(
                        lua,
                        format!(
                            "{} is too ambiguous a number to parse into a toID or a direction code as both are valid in this case. If this is a direction, try providing it as a string",
                            plain_number(number)
                        ),
                    )
                }
                (false, false) => {
                    return warn(
                        lua,
                        format!("{} is not valid as a toID nor a direction code", plain_number(number)),
                    )
                }
                (true, false) => (false, true),
                (false, true) => (true, false),
            }
        } else {
            (false, true)
        }
    } else {
        return Err(a.type_error(2, "toID or direction", "number or string", false));
    };
    let mut dir = 0;
    if has_direction {
        let pos = if has_to { 3 } else { 2 };
        dir = a.dir_to_number(pos);
        if dir == 0 {
            return warn(
                lua,
                format!(
                    "argument {pos} as '{}' cannot be parsed as a valid direction",
                    a.to_string(pos).unwrap_or_default()
                ),
            );
        }
    }
    let to = if has_to { a.int(2, "toID")? } else { 0 };
    let connected = match (has_direction, has_to) {
        (true, true) => m.connect_exit_stub_by_direction_and_to_id(from, dir, to),
        (true, false) => m.connect_exit_stub_by_direction(from, dir),
        _ => m.connect_exit_stub_by_to_id(from, to),
    };
    match connected {
        Ok(()) => {
            m.rooms.graph_needs_update = true;
            ret(lua, true)
        }
        Err(message) => warn(lua, message),
    }
}

/// Mudlet: `highlightRoom(roomID, r1, g1, b1, r2, g2, b2, radius, alpha1,
/// alpha2)`. Components outside 0 to 255 give Qt's invalid colour, which
/// paints as opaque black.
fn highlight_room(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let names = [
        "color1Red",
        "color1Green",
        "color1Blue",
        "color2Red",
        "color2Green",
        "color2Blue",
    ];
    let mut c = [0; 6];
    for (i, name) in names.iter().enumerate() {
        c[i] = a.int(i + 2, name)?;
    }
    let radius = a.number(8, "highlightRadius")? as f32;
    let alpha1 = a.int(9, "color1Alpha")?;
    let alpha2 = a.int(10, "color2Alpha")?;
    let color = |parts: [i32; 4]| {
        if parts.iter().all(|part| (0..=255).contains(part)) {
            Color {
                r: parts[0] as u8,
                g: parts[1] as u8,
                b: parts[2] as u8,
                a: parts[3] as u8,
            }
        } else {
            Color::BLACK
        }
    };
    let Some(room) = m.rooms.room_mut(id) else {
        return ret(lua, false);
    };
    room.highlight = true;
    room.highlight_color = color([c[0], c[1], c[2], alpha1]);
    room.highlight_color2 = color([c[3], c[4], c[5], alpha2]);
    room.highlight_radius = radius;
    ret(lua, true)
}

fn unset_custom_env_color(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "environmentID")?;
    if (257..=272).contains(&id) {
        return warn(
            lua,
            format!("environment ID {id} is one of the 16 default colors {{257 to 272}}, which cannot be removed"),
        );
    }
    if !m.custom_env_colors.contains_key(&id) {
        return warn(lua, format!("environment ID {id} does not have a custom color"));
    }
    // A remap in env_colors decides which colour a room is drawn in.
    let user = m
        .rooms
        .rooms()
        .values()
        .filter(|room| m.env_colors.get(&room.environment).copied().unwrap_or(room.environment) == id)
        .map(|room| room.id())
        .min();
    if let Some(room) = user {
        return warn(lua, format!("environment ID {id} is still used by room ID {room}"));
    }
    m.custom_env_colors.remove(&id);
    m.rooms.unsaved = true;
    ret(lua, true)
}

// ---- custom exit lines -----------------------------------------------------

const LINE_STYLES: [(&str, LineStyle); 5] = [
    ("solid line", LineStyle::Solid),
    ("dot line", LineStyle::Dot),
    ("dash line", LineStyle::Dash),
    ("dash dot line", LineStyle::DashDot),
    ("dash dot dot line", LineStyle::DashDotDot),
];

/// A table item that is a real number, as `lua_type() == LUA_TNUMBER`.
fn item_number(value: &Value) -> Option<f64> {
    match value {
        Value::Integer(i) => Some(*i as f64),
        Value::Number(n) => Some(*n),
        _ => None,
    }
}

/// Mudlet: `addCustomLine(roomID, toID or {{x, y, z}, ...}, direction,
/// style, {r, g, b}, arrow)`.
fn add_custom_line(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "roomID")?;
    let Some(room) = m.rooms.room(id) else {
        return warn(lua, bad_room(id));
    };
    let mut xs = Vec::new();
    let mut ys = Vec::new();
    let mut zs = Vec::new();
    if let Some(number) = a.to_number(2) {
        let to = number as i64 as i32;
        let Some(target) = m.rooms.room(to) else {
            return warn(lua, format!("number {to} is not a valid target roomID"));
        };
        if target.area() != room.area() {
            let name = |area: i32| m.rooms.area_names().get(&area).cloned().unwrap_or_default();
            return warn(
                lua,
                format!(
                    "target room is in area '{}' (ID: {}) which is not the one '{}' (ID: {}) in which this custom line is to be drawn",
                    name(target.area()),
                    target.area(),
                    name(room.area()),
                    room.area()
                ),
            );
        }
        xs.push(f64::from(target.x()));
        ys.push(f64::from(target.y()));
        zs.push(room.z());
    } else if let Some(list) = a.raw_table(2) {
        let mut groups = 0;
        for pair in list.pairs::<Value, Value>() {
            let (_, group) = pair?;
            groups += 1;
            let Value::Table(group) = group else {
                return Err(a.raise(format!(
                    "bad argument #2 table item index #{groups} type (coordinate list must be a table containing tables of three coordinates, got {} as indicated item!)",
                    type_name(&group)
                )));
            };
            for (j, pair) in group.pairs::<Value, Value>().enumerate().take(3) {
                let (_, item) = pair?;
                let axis = ['x', 'y', 'z'][j];
                let Some(value) = item_number(&item) else {
                    return Err(a.raise(format!(
                        "bad argument #2 table item index #{groups} inner table item #{} type (coordinates list as table containing tables of three numbers (x, y and z coordinates}} expected, but got a {} as the {axis}-coordinate at that index!)",
                        j + 1,
                        type_name(&item)
                    )));
                };
                // Room coordinates are ints. The negated test also refuses NaN.
                if !(value >= f64::from(i32::MIN) && value <= f64::from(i32::MAX)) {
                    return warn(
                        lua,
                        format!("the {axis}-coordinate of point #{groups} is outside the range of room coordinates"),
                    );
                }
                match j {
                    0 => xs.push(value),
                    1 => ys.push(value),
                    _ => zs.push(value as i32),
                }
            }
        }
        if xs.is_empty() {
            return warn(lua, "missing coordinates to create the line to");
        }
        if xs.len() != ys.len() || xs.len() != zs.len() {
            return warn(
                lua,
                "mismatch in numbers of coordinates for the points for the custom line given in table as second argument; each must contain three coordinates, i.e. x, y AND z numeric values as a sub-table",
            );
        }
    } else {
        return Err(a.raise(format!(
            "bad argument #2 type (target roomID as number or coordinate list as table expected, got {}!)",
            a.type_name(2)
        )));
    }

    let key = a.dir_to_string(3);
    if key.is_empty() {
        return Err(a.raise(format!(
            "bad argument #3 type (direction as string or number (between 1 and 12 inclusive) expected, got {}!)",
            a.type_name(3)
        )));
    }
    if !room.has_exit_or_special_exit(&key) {
        return warn(
            lua,
            format!(
                "roomID {id} does not have an exit in a direction that can be identified from '{}'",
                a.to_string(3).unwrap_or_default()
            ),
        );
    }

    let style_text = a.string(4, "line style")?;
    let Some(style) = LINE_STYLES
        .iter()
        .find(|(name, _)| *name == style_text)
        .map(|(_, style)| *style)
    else {
        return warn(
            lua,
            format!(
                "line style must be \"solid line\", \"dot line\", \"dash line\", \"dash dot line\" or \"dash dot dot line\", got \"{style_text}\""
            ),
        );
    };

    let Some(color_table) = a.raw_table(5) else {
        return Err(a.raise(format!(
            "bad argument #5 type (RGB color components as a table expected, got {}!)",
            a.type_name(5)
        )));
    };
    let mut rgb = [0u8; 3];
    for (i, name) in ["red", "green", "blue"].into_iter().enumerate() {
        let item: Value = color_table.raw_get(i + 1)?;
        if item.is_nil() {
            return warn(
                lua,
                format!(
                    "the color table in the fifth argument has no {name} color component (item #{}) but red, green and blue are all needed",
                    i + 1
                ),
            );
        }
        let Some(value) = item_number(&item) else {
            return Err(a.raise(format!(
                "bad argument #5 table item #{} type ({name} color component as a number between 0 and 255 expected, got {}!)",
                i + 1,
                type_name(&item)
            )));
        };
        let component = value as i64;
        if !(0..=255).contains(&component) {
            return warn(
                lua,
                format!(
                    "{name} color component in the table of the fifth argument is {component} which is out of the valid range (0 to 255)"
                ),
            );
        }
        rgb[i] = component as u8;
    }
    let arrow = a.boolean(6, "end with arrow")?;

    if let Some(i) = zs.iter().position(|z| *z != zs[0]) {
        return warn(
            lua,
            format!(
                "the z values are not all on the same level (first wrong value is {} at index {})",
                zs[i],
                i + 1
            ),
        );
    }
    let line = CustomLine {
        points: xs.into_iter().zip(ys).collect(),
        color: Color::rgb(rgb[0], rgb[1], rgb[2]),
        style,
        arrow,
    };
    m.rooms.set_custom_line(id, &key, Some(line));
    ret(lua, true)
}

// ---- map labels ------------------------------------------------------------

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().fold(0u32, |n, byte| n << 8 | u32::from(*byte)) << (8 * (3 - chunk.len()));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn bad_label_id(id: i32) -> String {
    format!("labelID {id} is invalid, it must be zero or greater")
}

fn no_area(id: i32) -> String {
    format!("areaID {id} does not exist")
}

fn no_label(label: i32, area: i32) -> String {
    format!("labelID {label} does not exist in area with areaID {area}")
}

/// Store a bounded image at the requested zoom alongside the map dimensions.
fn create_map_image_label(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    use mud_core::map::{label_image, MAX_LABEL_PNG_BYTES};
    use std::io::Read;

    let area_id = a.int(1, "areaID")?;
    let name = a.string(2, "imagePathFileName")?;
    let pos = (
        a.number(3, "posX")? as f32,
        a.number(4, "posY")? as f32,
        a.number(5, "posZ")? as f32,
    );
    let width = a.number(6, "width")? as f32;
    let height = a.number(7, "height")? as f32;
    let zoom = a.number(8, "zoom")? as f32;
    let show_on_top = a.boolean(9, "showOnTop")?;
    let temporary = a.len() >= 10 && a.boolean_optional(10, "temporary")?;
    if ![pos.0, pos.1, pos.2, width, height, zoom]
        .into_iter()
        .all(f32::is_finite)
        || width <= 0.
        || height <= 0.
        || zoom <= 0.
        || m.rooms.area(area_id).is_none()
    {
        return ret(lua, -1);
    }
    let path = file::resolve(m, &name);
    let mut pix = Vec::new();
    if !path.is_file()
        || std::fs::File::open(path)
            .and_then(|file| file.take(MAX_LABEL_PNG_BYTES as u64 + 1).read_to_end(&mut pix))
            .is_err()
    {
        return warn(lua, format!("image file '{name}' could not be read"));
    }
    let Some(pix) = label_image(&pix, width, height, zoom) else {
        return warn(lua, format!("image file '{name}' could not be read"));
    };
    let size = (f64::from(width), f64::from(height));
    insert_label(
        lua,
        m,
        area_id,
        MapLabel {
            pos,
            size,
            click_size: size,
            pix,
            show_on_top,
            temporary,
            ..Default::default()
        },
    )
}

fn insert_label(lua: &Lua, m: &mut Map, area_id: i32, label: MapLabel) -> Ret {
    let dirty = m.rooms.unsaved || !label.temporary;
    let Some(area) = m.rooms.area_mut(area_id) else {
        return ret(lua, -1);
    };
    let id = area.create_label_id();
    area.labels.insert(id, label);
    m.rooms.unsaved = dirty;
    ret(lua, id)
}

/// Mudlet: TLuaInterpreter::createMapLabel. Zoom and point size come as
/// a pair. If the outline is supplied, all three channels are required.
fn create_map_label(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let area_id = a.int(1, "areaID")?;
    let text = a.string(2, "text")?;
    let pos = (
        a.number(3, "posX")? as f32,
        a.number(4, "posY")? as f32,
        a.number(5, "posZ")? as f32,
    );
    let byte = |v: i32| v.clamp(0, 255) as u8;
    let rgb = |start: usize, names: [&str; 3]| -> Result<Color, ApiError> {
        Ok(Color::rgb(
            byte(a.int(start, names[0])?),
            byte(a.int(start + 1, names[1])?),
            byte(a.int(start + 2, names[2])?),
        ))
    };
    let mut fg_color = rgb(6, ["fgRed", "fgGreen", "fgBlue"])?;
    let mut bg_color = rgb(9, ["bgRed", "bgGreen", "bgBlue"])?;
    let (zoom, points) = if a.len() > 11 {
        let zoom = a
            .to_number(12)
            .ok_or_else(|| a.type_error(12, "zoom", "number", true))?;
        (zoom as f32, a.int_optional(13, "fontSize")?)
    } else {
        (30., 50)
    };
    let show_on_top = a.len() < 14 || a.boolean_optional(14, "showOnTop")?;
    let no_scaling = a.len() < 15 || a.boolean_optional(15, "noScaling")?;
    let family = if a.len() >= 16 {
        a.string_optional(16, "fontName")?
    } else {
        String::new()
    };
    fg_color.a = if a.len() >= 17 {
        byte(a.int_optional(17, "foregroundTransparency")?)
    } else {
        255
    };
    bg_color.a = if a.len() >= 18 {
        byte(a.int_optional(18, "backgroundTransparency")?)
    } else {
        50
    };
    let temporary = a.len() >= 19 && a.boolean_optional(19, "temporary")?;
    let mut outline_color = if a.len() >= 20 {
        rgb(20, ["outlineRed", "outlineGreen", "outlineBlue"])?
    } else {
        fg_color
    };
    outline_color.a = fg_color.a;

    if text.is_empty()
        || family.contains('|')
        || points <= 0
        || zoom <= 0.
        || ![pos.0, pos.1, pos.2, zoom].into_iter().all(f32::is_finite)
    {
        return ret(lua, -1);
    }
    let size = MapLabel::text_size(&text, points, zoom);
    insert_label(
        lua,
        m,
        area_id,
        MapLabel {
            pos,
            size,
            click_size: size,
            text,
            fg_color,
            bg_color,
            outline_color,
            font: if family.is_empty() {
                String::new()
            } else {
                format!("{family}|{points}|50|0")
            },
            show_on_top,
            no_scaling,
            temporary,
            ..Default::default()
        },
    )
}

/// Mudlet: `pushMapLabelPropertiesToLua()`.
fn label_properties(lua: &Lua, label: &MapLabel) -> mlua::Result<Table> {
    let rgb = |color: Color| -> mlua::Result<Table> {
        let table = lua.create_table()?;
        table.raw_set("r", color.r)?;
        table.raw_set("g", color.g)?;
        table.raw_set("b", color.b)?;
        Ok(table)
    };
    let table = lua.create_table()?;
    table.raw_set("X", label.pos.0)?;
    table.raw_set("Y", label.pos.1)?;
    table.raw_set("Z", label.pos.2.round())?;
    table.raw_set("Width", label.size.0)?;
    table.raw_set("Height", label.size.1)?;
    table.raw_set("Text", label.text.as_str())?;
    table.raw_set("Pixmap", base64(&label.pix))?;
    table.raw_set("OnTop", label.show_on_top)?;
    table.raw_set("Scaling", !label.no_scaling)?;
    table.raw_set("Temporary", label.temporary)?;
    table.raw_set("FgColor", rgb(label.fg_color)?)?;
    table.raw_set("BgColor", rgb(label.bg_color)?)?;
    Ok(table)
}

/// Mudlet: `getMapLabel(areaID, labelID or labelText)`. By id: that
/// label's properties; by text: the properties of each label with it, by id.
fn get_map_label(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let area_id = a.int(1, "areaID")?;
    let by_id = a.raw_number(2).map(|number| number as i64 as i32);
    let text = match by_id {
        Some(_) => String::new(),
        None => a.to_string(2).ok_or_else(|| {
            a.raise(format!(
                "bad argument #2 type (labelID as number or labelText as string expected, got {}!)",
                a.type_name(2)
            ))
        })?,
    };
    if let Some(id) = by_id.filter(|id| *id < 0) {
        return warn(lua, bad_label_id(id));
    }
    let Some(area) = m.rooms.area(area_id) else {
        return warn(lua, no_area(area_id));
    };
    let table = lua.create_table()?;
    if area.labels.is_empty() {
        return ret(lua, table);
    }
    if let Some(id) = by_id {
        return match area.labels.get(&id) {
            Some(label) => ret(lua, label_properties(lua, label)?),
            None => warn(lua, no_label(id, area_id)),
        };
    }
    for (id, label) in area.labels.iter().filter(|(_, label)| label.text == text) {
        table.raw_set(*id, label_properties(lua, label)?)?;
    }
    ret(lua, table)
}

fn get_map_labels(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let area_id = a.int(1, "areaID")?;
    let full_errors = a.len() > 1 && a.boolean_optional(2, FULL_ERRORS)?;
    let area = m.rooms.area(area_id);
    if area.is_none() && full_errors {
        return warn(lua, no_area(area_id));
    }
    let table = lua.create_table()?;
    for (id, label) in area.iter().flat_map(|area| &area.labels) {
        table.raw_set(*id, label.text.as_str())?;
    }
    ret(lua, table)
}

fn delete_map_label(lua: &Lua, m: &mut Map, a: &Args) -> Ret {
    let area_id = a.int(1, "areaID")?;
    let id = a.int(2, "labelID")?;
    if id < 0 {
        return warn(lua, bad_label_id(id));
    }
    // `area_mut()` marks the map unsaved; only losing a label that would
    // have been saved is a change to it.
    let was_unsaved = m.rooms.unsaved;
    let Some(area) = m.rooms.area_mut(area_id) else {
        return warn(lua, no_area(area_id));
    };
    let removed = area.labels.remove(&id);
    m.rooms.unsaved = was_unsaved || removed.as_ref().is_some_and(|label| !label.temporary);
    match removed {
        Some(_) => ret(lua, true),
        None => warn(lua, no_label(id, area_id)),
    }
}

/// The functions that run scripts while they work.
const SHARED_FUNCTIONS: &[(&str, SharedFn<Map>)] = &[("getPath", get_path), ("gotoRoom", goto_room)];

mod audit;
mod graph;
mod looks;
mod markers;
mod menu;
mod model;
pub mod offered;
mod shader;

const FUNCTIONS: &[(&str, ApiFn<Map>)] = &[
    ("setRoomModel", model::call),
    ("setEnvModel", model::call),
    ("setEnvShader", shader::call),
    ("clearEnvShader", shader::call),
    ("addMapMarker", markers::call),
    ("addMapMenu", menu::call),
    ("addMapPath", markers::call),
    ("moveMapMarker", markers::call),
    ("removeMapMarker", markers::call),
    ("removeMapPath", markers::call),
    ("getAreaGraph", graph::call),
    ("setAreaGraphPosition", graph::call),
    ("resetAreaGraphLayout", graph::call),
    ("addMapEvent", menu::call),
    ("getMapMenus", menu::call),
    ("getMapEvents", menu::call),
    ("removeMapMenu", menu::call),
    ("removeMapEvent", menu::call),
    ("getMapMenuPriority", menu::call),
    ("setMapMenuPriority", menu::call),
    ("hideMapMenuItem", menu::call),
    ("showMapMenuItem", menu::call),
    ("getHiddenMapMenuItems", menu::call),
    ("searchRoom", search_room),
    ("searchRoomUserData", search_room_user_data),
    ("searchAreaUserData", search_area_user_data),
    ("getAreaExploration", get_area_exploration),
    ("getAreaConnections", get_area_connections),
    ("getCollisionLocationsInArea", get_collision_locations_in_area),
    ("connectExitStub", connect_exit_stub),
    ("highlightRoom", highlight_room),
    ("unsetCustomEnvColor", unset_custom_env_color),
    ("addCustomLine", add_custom_line),
    ("createMapLabel", create_map_label),
    ("createMapImageLabel", create_map_image_label),
    ("getMapLabel", get_map_label),
    ("getMapLabels", get_map_labels),
    ("deleteMapLabel", delete_map_label),
    ("addAreaName", add_area_name),
    ("addRoom", add_room),
    ("addSpecialExit", add_special_exit),
    ("centerview", centerview),
    ("clearAreaUserData", clear_area_user_data),
    ("clearAreaUserDataItem", clear_area_user_data_item),
    ("clearMapUserData", clear_map_user_data),
    ("clearMapUserDataItem", clear_map_user_data_item),
    ("clearRoomBorderColor", clear_room_border_color),
    ("clearRoomBorderThickness", clear_room_border_thickness),
    ("clearRoomUserData", clear_room_user_data),
    ("clearRoomUserDataItem", clear_room_user_data_item),
    ("clearSpecialExits", clear_special_exits),
    ("createRoomID", create_room_id),
    ("deleteArea", delete_area),
    ("deleteMap", delete_map),
    ("deleteRoom", delete_room),
    ("getAllAreaUserData", get_all_area_user_data),
    ("getAllMapUserData", get_all_map_user_data),
    ("getAllRoomEntrances", get_all_room_entrances),
    ("getAllRoomUserData", get_all_room_user_data),
    ("getAreaChildren", get_area_children),
    ("getAreaExits", get_area_exits),
    ("getAreaParent", get_area_parent),
    ("getAreaRooms", get_area_rooms),
    ("getAreaRooms1", get_area_rooms1),
    ("getAreaTable", get_area_table),
    ("getAreaTableSwap", get_area_table_swap),
    ("getAreaUserData", get_area_user_data),
    ("auditAreas", audit_areas),
    ("exportAreaImage", export_area_image),
    ("getMapEnvironmentKits", environment_kit),
    ("getMapEnvironmentKit", environment_kit),
    ("setMapEnvironmentKit", environment_kit),
    ("getCustomEnvColorTable", get_custom_env_color_table),
    ("getMapEnvColor", get_map_env_color),
    ("getCustomLines", get_custom_lines),
    ("getCustomLines1", get_custom_lines1),
    ("getDoors", get_doors),
    ("getExitStubs", get_exit_stubs),
    ("getExitStubs1", get_exit_stubs1),
    ("getExitStubsNames", get_exit_stubs_names),
    ("getExitWeights", get_exit_weights),
    ("getGridMode", get_grid_mode),
    ("getHiddenRooms", get_hidden_rooms),
    ("getMapUserData", get_map_user_data),
    ("getPlayerRoom", get_player_room),
    ("getRoomArea", get_room_area),
    ("getRoomAreaName", get_room_area_name),
    ("getRoomBorderColor", get_room_border_color),
    ("getRoomBorderThickness", get_room_border_thickness),
    ("getRoomChar", get_room_char),
    ("getRoomCharColor", get_room_char_color),
    ("getRoomCoordinates", get_room_coordinates),
    ("getRoomEnv", get_room_env),
    ("getRoomExits", get_room_exits),
    ("getRoomHashByID", get_room_hash_by_id),
    ("getRoomHidden", get_room_hidden),
    ("getRoomIDbyHash", get_room_id_by_hash),
    ("getRoomName", get_room_name),
    ("getRoomUserData", get_room_user_data),
    ("getRoomUserDataKeys", get_room_user_data_keys),
    ("getRoomWeight", get_room_weight),
    ("getRooms", get_rooms),
    ("getRoomsByPosition", get_rooms_by_position),
    ("getRoomsByPosition1", get_rooms_by_position1),
    ("getSpecialExits", get_special_exits),
    ("getSpecialExitsSwap", get_special_exits_swap),
    ("hasExitLock", has_exit_lock),
    ("hasSpecialExitLock", has_special_exit_lock),
    ("lockExit", lock_exit),
    ("lockRoom", lock_room),
    ("loadJsonMap", load_json_map),
    ("loadMap", load_map),
    ("lockSpecialExit", lock_special_exit),
    ("removeCustomLine", remove_custom_line),
    ("removeSpecialExit", remove_special_exit),
    ("resetRoomArea", reset_room_area),
    ("roomExists", room_exists),
    ("roomLocked", room_locked),
    ("saveJsonMap", save_json_map),
    ("saveMap", save_map),
    ("setAreaName", set_area_name),
    ("setAreaParent", set_area_parent),
    ("setAreaUserData", set_area_user_data),
    ("setCustomEnvColor", set_custom_env_color),
    ("setDoor", set_door),
    ("setExit", set_exit),
    ("setExitStub", set_exit_stub),
    ("setExitWeight", set_exit_weight),
    ("setExitWeightFilter", set_exit_weight_filter),
    ("setGridMode", set_grid_mode),
    ("setMapUserData", set_map_user_data),
    ("setRoomArea", set_room_area),
    ("setRoomBorderColor", set_room_border_color),
    ("setRoomBorderThickness", set_room_border_thickness),
    ("setRoomChar", set_room_char),
    ("setRoomCharColor", set_room_char_color),
    ("setRoomCoordinates", set_room_coordinates),
    ("setRoomEnv", set_room_env),
    ("setRoomHidden", set_room_hidden),
    ("setRoomIDbyHash", set_room_id_by_hash),
    ("setRoomName", set_room_name),
    ("setRoomUserData", set_room_user_data),
    ("setRoomLook", looks::call),
    ("getRoomLook", looks::call),
    ("resetRoomLook", looks::call),
    ("setEnvLook", looks::call),
    ("getEnvLook", looks::call),
    ("resetEnvLook", looks::call),
    ("setAreaLook", looks::call),
    ("getAreaLook", looks::call),
    ("resetAreaLook", looks::call),
    ("setRoomWeight", set_room_weight),
    ("unHighlightRoom", un_highlight_room),
    ("unsetRoomCharColor", unset_room_char_color),
    ("updateMap", update_map),
];

/// A mouse press on the map, under the older name first as Mudlet does.
pub fn pressed(lua: &Lua, automation: &SharedAutomation) {
    for name in ["sysMapWindowMousePressEvent", "sysMapWindowMousePressed"] {
        raise_event(lua, automation, name, &Default::default());
    }
}

/// What the page may say about a map pointer. Closed, so anything else is
/// refused before it reaches a script.
#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MapButton {
    Left,
    Middle,
    Right,
}

#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MapSurface {
    Map,
    Atlas,
}

impl MapSurface {
    fn name(self) -> &'static str {
        match self {
            Self::Map => "map",
            Self::Atlas => "atlas",
        }
    }
}

/// The room that was under the pointer when a button went down.
#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MapClick {
    pub room: i32,
    pub button: MapButton,
    pub view: MapSurface,
}

pub fn clicked(lua: &Lua, automation: &SharedAutomation, map: &SharedMap, click: MapClick) {
    if map.borrow().rooms.room(click.room).is_none() {
        return;
    }
    let button = match click.button {
        MapButton::Left => "left",
        MapButton::Middle => "middle",
        MapButton::Right => "right",
    };
    if let Ok(arguments) = (click.room, button, click.view.name()).into_lua_multi(lua) {
        raise_event(lua, automation, "mistMapRoomClick", &arguments);
    }
}

/// The room under the pointer changed, to none when `room` is `None`.
pub fn hovered(lua: &Lua, automation: &SharedAutomation, map: &SharedMap, room: Option<i32>, view: MapSurface) {
    if room.is_some_and(|id| map.borrow().rooms.room(id).is_none()) {
        return;
    }
    if let Ok(arguments) = (room, view.name()).into_lua_multi(lua) {
        raise_event(lua, automation, "mistMapRoomHover", &arguments);
    }
}

/// Names of the mapper functions [`register`] defines.
pub fn function_names() -> impl Iterator<Item = &'static str> {
    FUNCTIONS
        .iter()
        .map(|(name, _)| *name)
        .chain(SHARED_FUNCTIONS.iter().map(|(name, _)| *name))
}

/// Defines the mapper functions as Lua globals working on `map`.
pub fn register(lua: &Lua, map: &SharedMap) -> mlua::Result<()> {
    register_with_events(lua, map, None)
}

pub(crate) fn register_with_events(
    lua: &Lua,
    map: &SharedMap,
    automation: Option<&SharedAutomation>,
) -> mlua::Result<()> {
    let registrar = Registrar::new(lua)?;
    if let Some(automation) = automation {
        lua.set_app_data(audit::Output(automation.borrow().wire.windows.clone()));
    }
    for &(name, function) in FUNCTIONS {
        let Some(automation) = automation.filter(|_| {
            matches!(
                name,
                "setAreaParent" | "deleteArea" | "deleteRoom" | "deleteMap" | "loadMap" | "loadJsonMap"
            )
        }) else {
            registrar.add(name, map, function)?;
            continue;
        };
        let map = Rc::clone(map);
        let automation = Rc::clone(automation);
        registrar.define(name, move |lua, args| {
            // Handlers may query paths or mutate the map again. Release the
            // borrow and detach this edit's events before calling any Lua.
            let mut m = borrow(&map)?;
            let values = function(lua, &mut m, args)?;
            if !matches!(values.front(), Some(Value::Boolean(true))) {
                return Ok(values);
            }
            let generation = m.rooms.map_generation();
            let events = m.rooms.take_events();
            drop(m);
            for event in events {
                if let MapEvent::AreaParentChanged {
                    area,
                    old_parent,
                    new_parent,
                } = event
                {
                    // An earlier child handler may replace the map or move
                    // another child before its turn (TRoomDB::afterAreaRemoved).
                    let current = borrow(&map)?;
                    if current.rooms.map_generation() != generation {
                        break;
                    }
                    if current.rooms.area(area).is_none() || current.rooms.area_parent(area) != new_parent {
                        continue;
                    }
                    drop(current);
                    let args = (area, old_parent, new_parent).into_lua_multi(lua)?;
                    raise_event(lua, &automation, "sysAreaParentChanged", &args);
                }
            }
            match name {
                "deleteMap" => raise_event(lua, &automation, "sysMapDeleted", &Default::default()),
                "loadMap" | "loadJsonMap" => raise_event(lua, &automation, "sysMapLoaded", &Default::default()),
                _ => {}
            }
            Ok(values)
        })?;
    }
    for (name, function) in SHARED_FUNCTIONS {
        registrar.add_shared(name, map, *function)?;
    }
    Ok(())
}
