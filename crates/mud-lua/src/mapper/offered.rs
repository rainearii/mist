//! A map file that the game offered and the player accepted.
use super::{audit, map_in_use, Map, SharedMap};
use mlua::Lua;
use mud_core::map::{
    file::{self, LoadReport},
    xml,
};
use std::path::Path;

/// Mudlet goes by the end of the address. The content says it more reliably:
/// a binary map starts with its version number, never with `<`.
fn read(map: &mut Map, bytes: &[u8]) -> Result<LoadReport, String> {
    let text = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes).trim_ascii_start();
    if text.starts_with(b"<") {
        xml::load(map, text)
    } else {
        file::load(map, bytes).map_err(|e| e.to_string())
    }
}

/// Reads the file into a map of its own. Returns how many rooms it holds.
pub fn check(bytes: &[u8]) -> Result<usize, String> {
    let mut map = Map::new();
    read(&mut map, bytes)?;
    match map.rooms.room_count() {
        0 => Err("The file holds no rooms.".into()),
        rooms => Ok(rooms),
    }
}

/// False while a script or a path search is using the map.
pub fn replaceable(lua: &Lua, map: &SharedMap) -> bool {
    map.try_borrow_mut().is_ok_and(|m| !map_in_use(lua, &m))
}

/// Puts a checked file in place of the map. An error changes nothing.
pub fn replace(lua: &Lua, map: &SharedMap, bytes: &[u8]) -> Result<(), String> {
    let mut m = map.try_borrow_mut().map_err(|_| super::MAP_IN_USE)?;
    if map_in_use(lua, &m) {
        return Err(super::MAP_IN_USE.into());
    }
    let report = read(&mut m, bytes)?;
    m.rooms.unsaved = true;
    m.rooms.take_events();
    audit::record(
        lua,
        &m,
        Path::new("map from the game"),
        "Loading map(1)",
        &report.messages,
    );
    Ok(())
}
