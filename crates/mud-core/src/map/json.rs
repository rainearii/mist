// Ported from Mudlet src/TMap.cpp (writeJsonMapFile, readJsonMapFile),
// src/TArea.cpp, src/TRoom.cpp at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2014-2017 by Ahmed Charles,
// 2014-2026 by Stephen Lyons, 2025 by Lecker Kebap. GPL-2.0-or-later
// upstream; this port GPL-3.0-or-later.

//! Mudlet's JSON map format, version 1.000 (`TMap::writeJsonMapFile`,
//! `TMap::readJsonMapFile` and the `writeJson…`/`readJson…` members of
//! `TArea` and `TRoom`).
//!
//! The reader follows Qt's lenient accessors: a value of the wrong type
//! counts as absent, and a number is an integer only when it is whole.
//!
//! Differences from Mudlet:
//! - the reason and offset in a parse error are serde_json's, not Qt's;
//! - a label image is written with the bytes it was read with, Mudlet
//!   encodes its pixmap as PNG again;
//! - `defaultAreaName` and `anonymousAreaName` are written but not taken
//!   from a file: every area in a file carries its own name;
//! - an empty array is written as `[]`, Qt puts a line break in it;
//! - a relative path is inside the profile directory, not the working one;
//! - a player room colour that is no colour leaves the one the map has.
//!
//! As in Mudlet, a file does not keep everything: a room's highlight, a
//! temporary label and the order of stub exits are lost, and a special
//! exit whose command is the long name of a direction ("in", "north")
//! comes back as the normal exit in that direction.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Map as Object, Value};

use super::file::{self, LoadReport};
use super::{
    dir_code_to_short_string, dir_code_to_string, string_to_dir_code, Area, CustomLine, LineStyle, Map, MapLabel, Room,
    RoomDB, DEFAULT_AREA_NAME, DEFAULT_MAP_VERSION, DEFAULT_XY_ZOOM, DIR_OTHER, ROOM_UI_BORDERCOLOR,
    ROOM_UI_BORDERTHICKNESS, UNNAMED_AREA_NAME,
};
use crate::tchar::Color;

/// Order in which Mudlet writes the normal exits of a room.
const EXIT_ORDER: [&str; 12] = [
    "north",
    "northeast",
    "northwest",
    "east",
    "west",
    "south",
    "southeast",
    "southwest",
    "up",
    "down",
    "in",
    "out",
];

const MAX_JSON_BYTES: usize = 192 * 1024 * 1024;

/// Mudlet: `kPixmapDataLineSize`.
const IMAGE_LINE_LENGTH: usize = 64;

/// Text of a label that was made without one; Mudlet leaves it out.
const NO_TEXT: &str = "no text";

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = u32::from(chunk[0]) << 16
            | u32::from(*chunk.get(1).unwrap_or(&0)) << 8
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(BASE64[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// `QByteArray::fromBase64()`: what is no base64 character is passed over.
fn base64_decode(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let mut buffer = 0u32;
    let mut bits = 0;
    for byte in text.bytes() {
        let Some(value) = BASE64.iter().position(|c| *c == byte) else {
            continue;
        };
        buffer = buffer << 6 | value as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    out
}

// ---- Qt's view of a JSON value -----------------------------------------

/// `QJsonValue::toInt()`: 0 unless the value is a whole number an `int` holds.
fn to_int(value: Option<&Value>) -> i32 {
    match value.and_then(Value::as_f64) {
        Some(n) if n.fract() == 0.0 && n >= f64::from(i32::MIN) && n <= f64::from(i32::MAX) => n as i32,
        _ => 0,
    }
}

/// Mudlet's `jsonInt()`: rounds, 0 for what an `int` cannot hold.
fn json_int(value: Option<&Value>) -> i32 {
    let n = to_double(value);
    if n >= f64::from(i32::MIN) && n <= f64::from(i32::MAX) {
        n.round() as i32
    } else {
        0
    }
}

fn to_double(value: Option<&Value>) -> f64 {
    value.and_then(Value::as_f64).unwrap_or(0.0)
}

fn to_str(value: Option<&Value>) -> &str {
    value.and_then(Value::as_str).unwrap_or("")
}

fn to_bool(value: Option<&Value>) -> bool {
    value.and_then(Value::as_bool).unwrap_or(false)
}

fn is_number(value: Option<&Value>) -> bool {
    value.is_some_and(Value::is_number)
}

fn array(value: Option<&Value>) -> &[Value] {
    value.and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

/// A number as Qt writes it: a whole one without a fraction.
fn num(v: f64) -> Value {
    if v.fract() == 0.0 && v.abs() < 9.0e15 {
        Value::from(v as i64)
    } else {
        serde_json::Number::from_f64(v).map_or(Value::Null, Value::Number)
    }
}

/// `TMap::writeJsonColor`: the colour goes into `obj` itself.
fn write_color(obj: &mut Object<String, Value>, c: Color) {
    if c.a < 255 {
        obj.insert("color32RGBA".to_owned(), serde_json::json!([c.r, c.g, c.b, c.a]));
    } else {
        obj.insert("color24RGB".to_owned(), serde_json::json!([c.r, c.g, c.b]));
    }
}

fn color_value(c: Color) -> Value {
    let mut obj = Object::new();
    write_color(&mut obj, c);
    Value::Object(obj)
}

/// `TMap::readJsonColor`: `None` stands for Qt's invalid colour.
fn read_color(value: Option<&Value>) -> Option<Color> {
    let obj = value?.as_object()?;
    let is_array = |key: &str| obj.get(key).is_some_and(Value::is_array);
    if !is_array("color32RGBA") && !is_array("color24RGB") {
        return None;
    }
    let has_alpha = obj.contains_key("color32RGBA");
    let parts = array(obj.get(if has_alpha { "color32RGBA" } else { "color24RGB" }));
    if !(parts.len() == 3 || parts.len() == 4) || !parts[..3].iter().all(Value::is_number) {
        return None;
    }
    let component = |index: usize| {
        let value = to_double(parts.get(index));
        (value > -0.5 && value < 255.5).then(|| value.round() as u8)
    };
    let mut color = Color::rgb(component(0)?, component(1)?, component(2)?);
    if has_alpha && parts.len() == 4 && parts[3].is_number() {
        if let Some(alpha) = component(3) {
            color.a = alpha;
        }
    }
    Some(color)
}

fn write_user_data(obj: &mut Object<String, Value>, user_data: &BTreeMap<String, String>) {
    if !user_data.is_empty() {
        let data: Object<String, Value> = user_data
            .iter()
            .map(|(key, value)| (key.clone(), Value::from(value.as_str())))
            .collect();
        obj.insert("userData".to_owned(), Value::Object(data));
    }
}

/// `readJsonUserData`: only what is a string is taken.
fn read_user_data(value: Option<&Value>) -> BTreeMap<String, String> {
    let Some(obj) = value.and_then(Value::as_object) else {
        return BTreeMap::new();
    };
    obj.iter()
        .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned())))
        .collect()
}

// ---- writing -----------------------------------------------------------

fn door_name(door: i32) -> Option<&'static str> {
    match door {
        1 => Some("open"),
        2 => Some("closed"),
        3 => Some("locked"),
        _ => None,
    }
}

fn door_from_name(name: &str) -> Option<i32> {
    match name {
        "open" => Some(1),
        "closed" => Some(2),
        "locked" => Some(3),
        _ => None,
    }
}

fn style_name(style: LineStyle) -> Option<&'static str> {
    match style {
        LineStyle::Solid => None,
        LineStyle::Dot => Some("dot line"),
        LineStyle::DashDot => Some("dash dot line"),
        LineStyle::DashDotDot => Some("dash dot dot line"),
        LineStyle::Dash => Some("dash line"),
    }
}

fn style_from_name(name: &str) -> LineStyle {
    match name {
        "dot line" => LineStyle::Dot,
        "dash dot line" => LineStyle::DashDot,
        "dash dot dot line" => LineStyle::DashDotDot,
        "dash line" => LineStyle::Dash,
        _ => LineStyle::Solid,
    }
}

/// One exit: `name` is what the file calls it, `key` what the room's
/// tables of doors, weights and lines call it.
fn exit_value(room: &Room, name: &str, key: &str, target: i32, locked: bool) -> Value {
    let mut obj = Object::new();
    obj.insert("name".to_owned(), Value::from(name));
    obj.insert("exitId".to_owned(), Value::from(target));
    if let Some(door) = room.doors.get(key).copied().and_then(door_name) {
        obj.insert("door".to_owned(), Value::from(door));
    }
    if let Some(weight) = room.exit_weights.get(key) {
        obj.insert("weight".to_owned(), Value::from(*weight));
    }
    if locked {
        obj.insert("locked".to_owned(), Value::from(true));
    }
    if let Some(line) = room.custom_lines.get(key).filter(|line| !line.points.is_empty()) {
        let mut line_obj = Object::new();
        let points: Vec<Value> = line
            .points
            .iter()
            .map(|(x, y)| Value::Array(vec![num(*x), num(*y)]))
            .collect();
        line_obj.insert("coordinates".to_owned(), Value::Array(points));
        write_color(&mut line_obj, line.color);
        line_obj.insert("endsInArrow".to_owned(), Value::from(line.arrow));
        if let Some(style) = style_name(line.style) {
            line_obj.insert("style".to_owned(), Value::from(style));
        }
        obj.insert("customLine".to_owned(), Value::Object(line_obj));
    }
    Value::Object(obj)
}

/// `TRoom::writeJsonRoom`. The highlight is not written; Mudlet leaves it
/// out as well.
fn room_value(db: &RoomDB, room: &Room) -> Value {
    let mut obj = Object::new();
    obj.insert("id".to_owned(), Value::from(room.id));
    if !room.name.is_empty() {
        obj.insert("name".to_owned(), Value::from(room.name.as_str()));
    }
    obj.insert("coordinates".to_owned(), serde_json::json!([room.x, room.y, room.z]));
    if room.is_locked {
        obj.insert("locked".to_owned(), Value::from(true));
    }
    if room.hidden {
        obj.insert("hidden".to_owned(), Value::from(true));
    }
    if room.weight != 1 {
        obj.insert("weight".to_owned(), Value::from(room.weight));
    }
    if !room.symbol.is_empty() {
        let mut symbol = Object::new();
        symbol.insert("text".to_owned(), Value::from(room.symbol.as_str()));
        if let Some(color) = room.symbol_color {
            write_color(&mut symbol, color);
        }
        obj.insert("symbol".to_owned(), Value::Object(symbol));
    }
    let mut border = Object::new();
    if let Some(color) = room.border_color {
        write_color(&mut border, color);
    }
    if room.border_thickness > 0 {
        border.insert("thickness".to_owned(), Value::from(room.border_thickness));
    }
    if !border.is_empty() {
        obj.insert("border".to_owned(), Value::Object(border));
    }
    obj.insert("environment".to_owned(), Value::from(room.environment));
    if let Some(hash) = db.room_hash(room.id).filter(|hash| !hash.is_empty()) {
        obj.insert("hash".to_owned(), Value::from(hash));
    }

    let mut exits = Vec::new();
    for name in EXIT_ORDER {
        let dir = string_to_dir_code(name);
        let target = room.exits[(dir - 1) as usize];
        if target > 0 {
            let key = dir_code_to_short_string(dir).unwrap_or(name);
            exits.push(exit_value(room, name, key, target, room.exit_locks.contains(&dir)));
        }
    }
    for (name, target) in &room.special_exits {
        if *target > 0 && !name.is_empty() {
            let locked = room.special_exit_locks.contains(name);
            exits.push(exit_value(room, name, name, *target, locked));
        }
    }
    obj.insert("exits".to_owned(), Value::Array(exits));

    let mut stubs: Vec<(&str, i32)> = room
        .exit_stubs
        .iter()
        .filter_map(|dir| Some((dir_code_to_string(*dir)?, *dir)))
        .collect();
    stubs.sort();
    if !stubs.is_empty() {
        let stubs = stubs
            .into_iter()
            .map(|(name, dir)| {
                let mut stub = Object::new();
                stub.insert("name".to_owned(), Value::from(name));
                let key = dir_code_to_short_string(dir).unwrap_or(name);
                if let Some(door) = room.doors.get(key).copied().and_then(door_name) {
                    stub.insert("door".to_owned(), Value::from(door));
                }
                if room.exit_locks.contains(&dir) {
                    stub.insert("locked".to_owned(), Value::from(true));
                }
                Value::Object(stub)
            })
            .collect();
        obj.insert("stubExits".to_owned(), Value::Array(stubs));
    }
    write_user_data(&mut obj, &room.user_data);
    Value::Object(obj)
}

/// `TArea::writeJsonLabel`.
fn label_value(id: i32, label: &MapLabel) -> Value {
    let mut obj = Object::new();
    obj.insert("id".to_owned(), Value::from(id));
    let (x, y, z) = label.pos;
    obj.insert(
        "coordinates".to_owned(),
        Value::Array(vec![num(f64::from(x)), num(f64::from(y)), num(f64::from(z))]),
    );
    obj.insert(
        "size".to_owned(),
        Value::Array(vec![num(label.size.0), num(label.size.1)]),
    );
    if !label.text.is_empty() && label.text != NO_TEXT {
        obj.insert("text".to_owned(), Value::from(label.text.as_str()));
    }
    if label.fg_color != Color::BLACK || label.bg_color != Color::BLACK {
        obj.insert(
            "colors".to_owned(),
            Value::Array(vec![color_value(label.fg_color), color_value(label.bg_color)]),
        );
    }
    let encoded = base64_encode(&label.pix);
    let lines: Vec<Value> = encoded
        .as_bytes()
        .chunks(IMAGE_LINE_LENGTH)
        .map(|line| Value::from(String::from_utf8_lossy(line).into_owned()))
        .collect();
    obj.insert("image".to_owned(), Value::Array(lines));
    obj.insert("showOnTop".to_owned(), Value::from(label.show_on_top));
    obj.insert("scaledels".to_owned(), Value::from(!label.no_scaling));
    obj.insert("outlineColor".to_owned(), color_value(label.outline_color));
    if let [family, point_size, weight, italic] = label.font.split('|').collect::<Vec<_>>()[..] {
        if !family.is_empty() {
            let int = |text: &str| text.parse::<i32>().unwrap_or(0);
            obj.insert(
                "font".to_owned(),
                serde_json::json!({
                    "family": family,
                    "pointSize": int(point_size),
                    "weight": int(weight),
                    "italic": int(italic) != 0,
                }),
            );
        }
    }
    Value::Object(obj)
}

struct Counts {
    rooms: usize,
    labels: usize,
}

/// `TArea::writeJsonArea`.
fn area_value(db: &RoomDB, id: i32, area: &Area, counts: &mut Counts) -> Value {
    let mut obj = Object::new();
    obj.insert("id".to_owned(), Value::from(id));
    let name = db.area_names().get(&id).map_or("", String::as_str);
    obj.insert("name".to_owned(), Value::from(name));
    if area.grid_mode {
        obj.insert("gridMode".to_owned(), Value::from(true));
    }
    if area.last_2d_map_zoom != DEFAULT_XY_ZOOM {
        obj.insert("zoom2D".to_owned(), num(area.last_2d_map_zoom));
    }
    if area.zone_area_ref > 0 {
        obj.insert("parentArea".to_owned(), Value::from(area.zone_area_ref));
    }
    let mut user_data = area.user_data.clone();
    file::drop_file_only_user_data(&mut user_data);
    write_user_data(&mut obj, &user_data);

    let rooms: Vec<Value> = area
        .rooms
        .iter()
        .filter_map(|room_id| db.room(*room_id))
        .map(|room| room_value(db, room))
        .collect();
    counts.rooms += rooms.len();
    obj.insert("roomCount".to_owned(), Value::from(rooms.len()));
    obj.insert("rooms".to_owned(), Value::Array(rooms));

    if !area.labels.is_empty() {
        let labels: Vec<Value> = area
            .labels
            .iter()
            .filter(|(_, label)| !label.temporary)
            .map(|(label_id, label)| label_value(*label_id, label))
            .collect();
        counts.labels += labels.len();
        obj.insert("labels".to_owned(), Value::Array(labels));
    }
    Value::Object(obj)
}

/// The map as the JSON document Mudlet writes (`TMap::writeJsonMapFile`).
pub fn to_value(map: &Map) -> Value {
    let db = &map.rooms;
    let mut obj = Object::new();
    obj.insert("formatVersion".to_owned(), num(1.0));
    write_user_data(&mut obj, &map.user_data);

    let mut counts = Counts { rooms: 0, labels: 0 };
    let areas: Vec<Value> = db
        .areas()
        .iter()
        .map(|(id, area)| area_value(db, *id, area, &mut counts))
        .collect();
    obj.insert("areas".to_owned(), Value::Array(areas));
    let area_ids: BTreeSet<i32> = db.areas().keys().chain(db.area_names().keys()).copied().collect();
    obj.insert("areaCount".to_owned(), Value::from(area_ids.len()));
    obj.insert("roomCount".to_owned(), Value::from(counts.rooms));
    obj.insert("labelCount".to_owned(), Value::from(counts.labels));
    obj.insert("defaultAreaName".to_owned(), Value::from(DEFAULT_AREA_NAME));
    obj.insert("anonymousAreaName".to_owned(), Value::from(UNNAMED_AREA_NAME));

    if !map.env_colors.is_empty() {
        let colors: Object<String, Value> = map
            .env_colors
            .iter()
            .map(|(env, color)| (env.to_string(), Value::from(*color)))
            .collect();
        obj.insert("envToColorMapping".to_owned(), Value::Object(colors));
    }
    let mut player_rooms: Object<String, Value> = map
        .other_player_rooms
        .iter()
        .map(|(profile, room)| (profile.clone(), Value::from(*room)))
        .collect();
    if let Some(room) = map.player_room {
        player_rooms.insert(map.profile_name.clone(), Value::from(room));
    }
    obj.insert("playersRoomId".to_owned(), Value::Object(player_rooms));
    // A live profile supplies missing default slots. Keep the original
    // on-disk values when the active display palette differs from a file.
    // Standalone codec round trips have no profile colours to contribute.
    let mut profile_colors;
    let colors = if map.profile_dir.is_some() {
        profile_colors = map.custom_env_colors.clone();
        for (index, color) in map.mapper_palette.iter().enumerate() {
            profile_colors.entry(257 + index as i32).or_insert(*color);
        }
        &profile_colors
    } else {
        &map.custom_env_colors
    };
    let custom: Vec<Value> = colors
        .iter()
        .map(|(id, color)| {
            let mut entry = Object::new();
            entry.insert("id".to_owned(), Value::from(*id));
            write_color(&mut entry, *color);
            Value::Object(entry)
        })
        .collect();
    obj.insert("customEnvColors".to_owned(), Value::Array(custom));

    obj.insert(
        "mapSymbolFontDetails".to_owned(),
        Value::from(map.symbol_font.json_description()),
    );
    obj.insert("mapSymbolFontFudgeFactor".to_owned(), num(map.symbol_font_fudge));
    obj.insert(
        "onlyMapSymbolFontToBeUsed".to_owned(),
        Value::from(map.only_symbol_font),
    );
    obj.insert(
        "playerRoomColors".to_owned(),
        Value::Array(vec![
            color_value(map.player_room_outer_color),
            color_value(map.player_room_inner_color),
        ]),
    );
    obj.insert("playerRoomStyle".to_owned(), Value::from(map.player_room_style));
    obj.insert(
        "playerRoomOuterDiameterPercentage".to_owned(),
        Value::from(map.player_room_outer_diameter),
    );
    obj.insert(
        "playerRoomInnerDiameterPercentage".to_owned(),
        Value::from(map.player_room_inner_diameter),
    );
    Value::Object(obj)
}

// Qt puts closing brackets on their own line even for empty containers.
#[derive(Default)]
struct MapFormat(usize);

impl MapFormat {
    fn newline<W: std::io::Write + ?Sized>(&self, w: &mut W) -> std::io::Result<()> {
        w.write_all(b"\n")?;
        for _ in 0..self.0 {
            w.write_all(b"    ")?;
        }
        Ok(())
    }
}

impl serde_json::ser::Formatter for MapFormat {
    fn begin_array<W: std::io::Write + ?Sized>(&mut self, w: &mut W) -> std::io::Result<()> {
        self.0 += 1;
        w.write_all(b"[")
    }
    fn end_array<W: std::io::Write + ?Sized>(&mut self, w: &mut W) -> std::io::Result<()> {
        self.0 -= 1;
        self.newline(w)?;
        w.write_all(b"]")
    }
    fn begin_array_value<W: std::io::Write + ?Sized>(&mut self, w: &mut W, first: bool) -> std::io::Result<()> {
        if !first {
            w.write_all(b",")?;
        }
        self.newline(w)
    }
    fn begin_object<W: std::io::Write + ?Sized>(&mut self, w: &mut W) -> std::io::Result<()> {
        self.0 += 1;
        w.write_all(b"{")
    }
    fn end_object<W: std::io::Write + ?Sized>(&mut self, w: &mut W) -> std::io::Result<()> {
        self.0 -= 1;
        self.newline(w)?;
        w.write_all(b"}")
    }
    fn begin_object_key<W: std::io::Write + ?Sized>(&mut self, w: &mut W, first: bool) -> std::io::Result<()> {
        self.begin_array_value(w, first)
    }
    fn begin_object_value<W: std::io::Write + ?Sized>(&mut self, w: &mut W) -> std::io::Result<()> {
        w.write_all(b": ")
    }
}

/// The text of a JSON map file: keys in order, four spaces of indent, as
/// Qt writes it.
pub fn save(map: &Map) -> String {
    let mut out = Vec::new();
    let formatter = MapFormat::default();
    let mut serializer = serde_json::Serializer::with_formatter(&mut out, formatter);
    to_value(map)
        .serialize(&mut serializer)
        .expect("a JSON value serialises into memory");
    out.push(b'\n');
    String::from_utf8(out).expect("serde_json writes UTF-8")
}

/// Mudlet: `saveJsonMap()`. An empty `location` stands for
/// `map/<timestamp>map.json` in the profile directory; a name without
/// `.json` at its end gets it. A relative path is inside the profile
/// directory (Mudlet: the working directory). Gives the file written.
pub fn save_to(map: &Map, location: &str, timestamp: &str) -> Result<PathBuf, String> {
    let mut path = if location.is_empty() {
        let Some(dir) = &map.profile_dir else {
            return Err("no profile directory to save the map in".to_owned());
        };
        let dir = dir.join("map");
        // A failure shows when the file is written.
        let _ = std::fs::create_dir_all(&dir);
        dir.join(format!("{timestamp}map.json"))
    } else {
        file::resolve(map, location)
    };
    if !path.to_string_lossy().to_ascii_lowercase().ends_with(".json") {
        path.as_mut_os_string().push(".json");
    }
    file::replace(&path, save(map).as_bytes())
        .map_err(|e| format!("could not open save file \"{}\", reason: {e}", path.display()))?;
    Ok(path)
}

// ---- reading -----------------------------------------------------------

/// The exits of `TRoom::readJsonExits`; true if one came with a custom
/// line entry.
fn read_exits(room: &mut Room, exits: &[Value]) -> bool {
    let mut has_custom_line = false;
    for exit in exits {
        let Some(exit) = exit.as_object() else {
            continue;
        };
        let name = to_str(exit.get("name"));
        let target = to_int(exit.get("exitId"));
        if target < 1 {
            continue;
        }
        let dir = string_to_dir_code(name);
        let key = if dir == DIR_OTHER {
            if name.is_empty() {
                continue;
            }
            room.special_exits.insert(name.to_owned(), target);
            name
        } else {
            room.exits[(dir - 1) as usize] = target;
            dir_code_to_short_string(dir).unwrap_or(name)
        };
        if is_number(exit.get("weight")) {
            let weight = to_int(exit.get("weight"));
            if weight > 0 {
                room.exit_weights.insert(key.to_owned(), weight);
            }
        }
        if to_bool(exit.get("locked")) {
            if dir == DIR_OTHER {
                room.special_exit_locks.insert(name.to_owned());
            } else {
                room.exit_locks.push(dir);
            }
        }
        if let Some(line) = exit.get("customLine").and_then(Value::as_object) {
            has_custom_line = true;
            let points: Vec<(f64, f64)> = array(line.get("coordinates"))
                .iter()
                .filter_map(|point| match point.as_array()?.as_slice() {
                    [x, y] => Some((x.as_f64()?, y.as_f64()?)),
                    _ => None,
                })
                .collect();
            if !array(line.get("coordinates")).is_empty() {
                room.custom_lines.insert(
                    key.to_owned(),
                    CustomLine {
                        points,
                        // Qt draws with an invalid colour as with black.
                        color: read_color(exit.get("customLine")).unwrap_or(Color::BLACK),
                        style: style_from_name(to_str(line.get("style"))),
                        arrow: to_bool(line.get("endsInArrow")),
                    },
                );
            }
        }
        if let Some(door) = door_from_name(to_str(exit.get("door"))) {
            room.doors.insert(key.to_owned(), door);
        }
    }
    has_custom_line
}

/// `TRoom::readJsonRoom`; the second value is the room's hash.
fn read_room(obj: &Object<String, Value>, area_id: i32) -> (Room, String) {
    let mut room = Room::new(to_int(obj.get("id")));
    room.name = to_str(obj.get("name")).to_owned();
    room.area = area_id;
    room.user_data = read_user_data(obj.get("userData"));
    room.user_data.remove(ROOM_UI_BORDERCOLOR);
    room.user_data.remove(ROOM_UI_BORDERTHICKNESS);
    let coordinates = array(obj.get("coordinates"));
    room.x = to_int(coordinates.first());
    room.y = to_int(coordinates.get(1));
    room.z = to_int(coordinates.get(2));
    room.is_locked = to_bool(obj.get("locked"));
    room.hidden = to_bool(obj.get("hidden"));
    if is_number(obj.get("weight")) {
        room.weight = to_int(obj.get("weight")).max(1);
    }
    if let Some(symbol) = obj.get("symbol").and_then(Value::as_object) {
        if let Some(text) = symbol.get("text").and_then(Value::as_str) {
            room.symbol = text.to_owned();
        }
        if let Some(color) = read_color(obj.get("symbol")) {
            room.symbol_color = Some(color);
        }
    }
    if let Some(border) = obj.get("border").and_then(Value::as_object) {
        if let Some(color) = read_color(obj.get("border")) {
            room.border_color = Some(color);
        }
        if is_number(border.get("thickness")) {
            let thickness = to_int(border.get("thickness"));
            if (1..=10).contains(&thickness) {
                room.border_thickness = thickness;
            }
        }
    }
    if is_number(obj.get("environment")) {
        room.environment = to_int(obj.get("environment"));
    }
    if let Some(highlight) = obj.get("highlight").and_then(Value::as_object) {
        if let Some(active) = highlight.get("active").and_then(Value::as_bool) {
            room.highlight = active;
        }
        if let [first, second] = array(highlight.get("colors")) {
            // An invalid colour leaves the room's own.
            room.highlight_color = read_color(Some(first)).unwrap_or(room.highlight_color);
            room.highlight_color2 = read_color(Some(second)).unwrap_or(room.highlight_color2);
        }
        room.highlight_radius = to_double(highlight.get("radius")) as f32;
    }
    let hash = to_str(obj.get("hash")).to_owned();
    if read_exits(&mut room, array(obj.get("exits"))) {
        room.calc_bounds();
    }
    for stub in array(obj.get("stubExits")) {
        let Some(stub) = stub.as_object() else {
            continue;
        };
        let dir = string_to_dir_code(to_str(stub.get("name")));
        let Some(key) = dir_code_to_short_string(dir) else {
            continue;
        };
        room.exit_stubs.push(dir);
        if let Some(door) = door_from_name(to_str(stub.get("door"))) {
            room.doors.insert(key.to_owned(), door);
        }
        if to_bool(stub.get("locked")) {
            room.exit_locks.push(dir);
        }
    }
    (room, hash)
}

/// `TArea::readJsonLabel`.
fn read_label(obj: &Object<String, Value>, user_data: &BTreeMap<String, String>) -> (i32, MapLabel) {
    let id = to_int(obj.get("id"));
    let mut label = MapLabel::default();
    if let [x, y, z] = array(obj.get("coordinates")) {
        label.pos = (
            to_double(Some(x)) as f32,
            to_double(Some(y)) as f32,
            to_double(Some(z)) as f32,
        );
    }
    if let [width, height] = array(obj.get("size")) {
        label.size = (to_double(Some(width)), to_double(Some(height)));
    }
    label.text = to_str(obj.get("text")).to_owned();
    if let [foreground, background] = array(obj.get("colors")) {
        label.fg_color = read_color(Some(foreground)).unwrap_or(Color::BLACK);
        label.bg_color = read_color(Some(background)).unwrap_or(Color::BLACK);
    }
    let image: String = array(obj.get("image")).iter().map(|line| to_str(Some(line))).collect();
    label.pix = base64_decode(&image);
    label.show_on_top = to_bool(obj.get("showOnTop"));
    label.no_scaling = !obj.get("scaledels").and_then(Value::as_bool).unwrap_or(true);
    if let Some(color) = read_color(obj.get("outlineColor")) {
        label.outline_color = color;
    } else if let Some(outline) = user_data.get(&format!("{}{id}", file::LABEL_OUTLINE_PREFIX)) {
        let parts: Vec<u8> = outline
            .split('|')
            .map(|part| part.parse::<i32>().unwrap_or(0).clamp(0, 255) as u8)
            .collect();
        if let [r, g, b, a] = parts[..] {
            label.outline_color = Color { r, g, b, a };
        }
    }
    if let Some(font) = obj.get("font").and_then(Value::as_object) {
        let family = to_str(font.get("family"));
        if !family.is_empty() {
            label.font = format!(
                "{family}|{}|{}|{}",
                to_int(font.get("pointSize")),
                to_int(font.get("weight")),
                i32::from(to_bool(font.get("italic")))
            );
        }
    }
    (id, label)
}

/// `TArea::readJsonArea`: the area's rooms go into `db`; gives the id and
/// name the file has for the area.
fn read_area(obj: &Object<String, Value>, db: &mut RoomDB, dropped: &mut Vec<String>) -> (i32, String, Area) {
    let id = to_int(obj.get("id"));
    let mut area = Area::new();
    area.grid_mode = to_bool(obj.get("gridMode"));
    area.zone_area_ref = to_int(obj.get("parentArea"));
    area.user_data = read_user_data(obj.get("userData"));
    let fallback_zoom = area.user_data.remove(file::FALLBACK_2D_ZOOM).unwrap_or_default();
    let zoom = match obj.get("zoom2D").and_then(Value::as_f64) {
        Some(zoom) => Some(zoom),
        None if !fallback_zoom.is_empty() => Some(file::qt_to_double(&fallback_zoom)),
        None => None,
    };
    if let Some(zoom) = zoom.filter(|zoom| *zoom >= super::MIN_XY_ZOOM) {
        area.last_2d_map_zoom = zoom;
    }

    for room_value in array(obj.get("rooms")) {
        let empty = Object::new();
        let room_obj = room_value.as_object().unwrap_or(&empty);
        let (room, hash) = read_room(room_obj, id);
        let room_id = room.id;
        if db.restore_single_room(room_id, room) {
            if !hash.is_empty() {
                db.set_room_hash(room_id, &hash);
            }
        } else if room_id != 0 && is_number(room_obj.get("id")) {
            dropped.push(format!(
                "[ WARN ]  - The map file has more than one room with id {room_id}, so the one in area {id} has been left out."
            ));
        } else {
            dropped.push(format!(
                "[ WARN ]  - The map file has more than one room without a valid id, so one in area {id} has been left out."
            ));
        }
    }
    for label in array(obj.get("labels")) {
        if let Some(label) = label.as_object() {
            let (label_id, label) = read_label(label, &area.user_data);
            area.labels.insert(label_id, label);
        }
    }
    file::drop_file_only_user_data(&mut area.user_data);
    (id, to_str(obj.get("name")).to_owned(), area)
}

/// Byte offset of a serde_json error position.
fn offset_of(data: &[u8], line: usize, column: usize) -> usize {
    let before: usize = data
        .split_inclusive(|byte| *byte == b'\n')
        .take(line.saturating_sub(1))
        .map(<[u8]>::len)
        .sum();
    (before + column.saturating_sub(1)).min(data.len())
}

// Count structural punctuation without allocating. One unit approximates
// 64 bytes on 64-bit targets: allow for Vec growth, its four-slot minimum,
// object nodes (632 bytes even for one member), and additional members.
// The separate byte limit bounds string payloads. serde_json still checks
// syntax, escapes and nesting depth.
fn check_structure(data: &[u8]) -> Result<usize, String> {
    // The 100k-room fixture uses about 19.6 million units. Keep an independent
    // ceiling on separators so a flat array cannot use the object allowance.
    const LIMIT: usize = 24 * 1024 * 1024;
    let mut budget = LIMIT;
    let mut separators = 8usize * 1024 * 1024;
    let mut quoted = false;
    let mut bytes = data.iter();
    while let Some(&byte) = bytes.next() {
        let cost = match byte {
            b'\\' if quoted => {
                bytes.next();
                continue;
            }
            b'"' => {
                quoted = !quoted;
                continue;
            }
            _ if quoted => continue,
            b'{' => 12,
            b'[' | b':' => 2,
            b',' => {
                separators = separators.checked_sub(1).ok_or("map exceeds JSON structure limit")?;
                1
            }
            _ => continue,
        };
        budget = budget.checked_sub(cost).ok_or("map exceeds JSON structure limit")?;
    }
    Ok(LIMIT - budget)
}

/// Replaces `map` by the map in the JSON text `data`
/// (`TMap::importJsonMapFile`); `source` names the file in an error. On an
/// error the map is as it was. The error texts are the ones Mudlet gives
/// its Lua functions.
pub fn load(map: &mut Map, data: &[u8], source: &str) -> Result<LoadReport, String> {
    if data.len() > MAX_JSON_BYTES {
        return Err(format!("map exceeds {MAX_JSON_BYTES} bytes"));
    }
    load_with_room_limit(map, data, source, file::MAX_ROOM_RECORDS)
}

fn load_with_room_limit(map: &mut Map, data: &[u8], source: &str, limit: usize) -> Result<LoadReport, String> {
    // Bound the shape of the entire Value tree, including unknown fields.
    // A byte cap alone permits millions of tiny one-entry BTreeMaps.
    check_structure(data)?;
    let doc: Value = serde_json::from_slice(data).map_err(|e| {
        let text = e.to_string();
        let reason = text
            .rsplit_once(" at line ")
            .map_or(text.as_str(), |(reason, _)| reason);
        format!(
            "could not parse file \"{source}\", reason: \"{reason}\" at offset {}",
            offset_of(data, e.line(), e.column())
        )
    })?;
    if !(doc.is_object() || doc.is_array()) {
        // Qt takes only an object or an array for a document.
        return Err(format!(
            "could not parse file \"{source}\", reason: \"illegal value\" at offset 0"
        ));
    }
    let empty = Object::new();
    let top = doc.as_object().unwrap_or(&empty);
    match top.get("formatVersion").and_then(Value::as_f64) {
        Some(1.0) => {}
        Some(version) => return Err(format!("invalid format version \"{version:.3}\" detected")),
        None => return Err("no format version detected".to_owned()),
    }
    let Some(areas) = top.get("areas").and_then(Value::as_array) else {
        return Err("no areas detected".to_owned());
    };
    if areas.len() > file::MAX_AREAS + 1 {
        return Err(format!("map exceeds {} areas", file::MAX_AREAS));
    }

    // roomCount is a progress estimate. Bound actual records before
    // allocating rooms, even when several areas reuse the same room IDs.
    let mut remaining = limit;
    for area in areas {
        remaining = remaining
            .checked_sub(array(area.get("rooms")).len())
            .ok_or_else(|| format!("map exceeds {limit} room records"))?;
    }

    let only_symbol_font = to_bool(top.get("onlyMapSymbolFontToBeUsed"));
    let mut symbol_font = Map::default().symbol_font;
    symbol_font.set_from_description(to_str(top.get("mapSymbolFontDetails")));
    symbol_font.style_strategy = file::symbol_font_style_strategy(only_symbol_font);
    let fudge = file::usable_fudge((to_double(top.get("mapSymbolFontFudgeFactor")) * 1000.0).round() / 1000.0);

    let mut player_room_colors = (None, None);
    if let [outer, inner] = array(top.get("playerRoomColors")) {
        if outer.is_object() && inner.is_object() {
            player_room_colors = (read_color(Some(outer)), read_color(Some(inner)));
        }
    }
    let mut env_colors = BTreeMap::new();
    if let Some(mapping) = top.get("envToColorMapping").and_then(Value::as_object) {
        for (key, value) in mapping {
            if let (Ok(env), true) = (key.trim().parse::<i32>(), value.is_number()) {
                env_colors.insert(env, to_int(Some(value)));
            }
        }
    }
    let mut custom_env_colors = BTreeMap::new();
    for entry in array(top.get("customEnvColors")) {
        if let (true, Some(color)) = (is_number(entry.get("id")), read_color(Some(entry))) {
            custom_env_colors.insert(to_int(entry.get("id")), color);
        }
    }
    let mut player_rooms = BTreeMap::new();
    if let Some(rooms) = top.get("playersRoomId").and_then(Value::as_object) {
        for (profile, room) in rooms {
            if room.is_number() {
                player_rooms.insert(profile.clone(), to_int(Some(room)));
            }
        }
    }

    let mut db = RoomDB::new();
    let mut messages = Vec::new();
    let mut dropped = Vec::new();
    let mut unnamed = Vec::new();
    let mut named_ids = BTreeSet::new();
    for area in areas {
        let area_obj = area.as_object().unwrap_or(&empty);
        let (id, name, area) = read_area(area_obj, &mut db, &mut dropped);
        if name.is_empty() {
            unnamed.push((id, area));
        } else {
            db.restore_area(id, area, &name);
            named_ids.insert(id);
        }
    }
    // The names given below are never the default one.
    let default_name_free = !db
        .area_names()
        .iter()
        .any(|(id, name)| *id != -1 && name == DEFAULT_AREA_NAME);
    for (id, area) in unnamed {
        if named_ids.contains(&id) {
            messages.push(format!(
                "[ WARN ]  - The map file has an area with id {id} and no name as well as a named one with that id, only the named one has been kept."
            ));
            continue;
        }
        let name = if id == -1 && default_name_free {
            DEFAULT_AREA_NAME.to_owned()
        } else {
            db.unused_unnamed_area_name()
        };
        messages.push(format!(
            "[ WARN ]  - The area with id {id} has no name in the map file, so it has been called \"{name}\"."
        ));
        db.restore_area(id, area, &name);
    }
    messages.extend(dropped);

    let audit = db.audit();
    for room in player_rooms.values_mut() {
        // 0 stands for no room.
        if *room != 0 {
            *room = audit.room_remapping.get(room).copied().unwrap_or(*room);
        }
    }
    messages.extend(audit.into_lines());
    // A file names only the parent of an area: what is a zone follows from
    // that, and `finish_load` keeps no parent that is none.
    db.update_all_is_zone();
    db.finish_load();
    messages.extend(db.take_errors());
    // What was read is in no binary map file yet.
    db.unsaved = true;

    map.rooms.replace_with(db);
    map.views.clear();
    map.embedded_zoom = None;
    map.env_colors = env_colors;
    map.custom_env_colors = custom_env_colors;
    map.user_data = read_user_data(top.get("userData"));
    map.other_player_rooms = player_rooms;
    map.player_room = map.other_player_rooms.remove(&map.profile_name);
    map.player_room_confirmed = false;
    map.symbol_font = symbol_font;
    map.symbol_font_fudge = fudge;
    map.only_symbol_font = only_symbol_font;
    map.player_room_style = json_int(top.get("playerRoomStyle")) as u8;
    map.player_room_outer_diameter = json_int(top.get("playerRoomOuterDiameterPercentage")) as u8;
    map.player_room_inner_diameter = json_int(top.get("playerRoomInnerDiameterPercentage")) as u8;
    // Mudlet takes over an invalid colour, which draws black; the colours
    // the map has stay here.
    map.player_room_outer_color = player_room_colors.0.unwrap_or(map.player_room_outer_color);
    map.player_room_inner_color = player_room_colors.1.unwrap_or(map.player_room_inner_color);
    map.version = DEFAULT_MAP_VERSION;
    Ok(LoadReport {
        version: DEFAULT_MAP_VERSION,
        messages,
    })
}

pub fn load_file(map: &mut Map, path: &Path) -> Result<LoadReport, String> {
    load_file_limited(map, path, MAX_JSON_BYTES)
}

fn load_file_limited(map: &mut Map, path: &Path, limit: usize) -> Result<LoadReport, String> {
    let source = path.display().to_string();
    let data = file::read_limited(path, limit).map_err(|e| {
        if e.kind() == std::io::ErrorKind::InvalidData {
            format!("could not read file \"{source}\": {e}")
        } else {
            format!("could not open file \"{source}\"")
        }
    })?;
    load(map, &data, &source)
}

/// Mudlet: `loadJsonMap()`. A relative path is inside the profile
/// directory (Mudlet: the working directory).
pub fn load_from(map: &mut Map, location: &str) -> Result<LoadReport, String> {
    load_file(map, &file::resolve(map, location))
}

#[cfg(test)]
mod tests {
    use super::super::file::tests::{png, same_bytes, sample};
    use super::*;

    #[test]
    fn a_saved_map_replaces_the_old_file_in_one_step() {
        let dir = tempfile::tempdir().unwrap();
        let (path, other) = (dir.path().join("map.json"), dir.path().join("other"));
        std::fs::write(&path, "old").unwrap();
        // A second name for the same file shows if it was written over in place.
        std::fs::hard_link(&path, &other).unwrap();
        save_to(&Map::new(), path.to_str().unwrap(), "").unwrap();
        assert_eq!(std::fs::read(&other).unwrap(), b"old");
        assert!(std::fs::read(&path).unwrap().starts_with(b"{"));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    fn read(text: &str) -> (Map, LoadReport) {
        let mut map = Map::new();
        map.profile_name = "me".to_owned();
        let report = load(&mut map, text.as_bytes(), "x.json").unwrap_or_else(|e| panic!("{e}"));
        (map, report)
    }

    /// What a file does not keep of a room: the order of its stub exits
    /// (a file has them by name), and that an exit is a special one if its
    /// command is the name of a direction.
    fn as_a_file_keeps_it(map: &mut Map) {
        let ids: Vec<i32> = map.rooms.rooms().keys().copied().collect();
        for id in ids {
            let room = map.rooms.room_mut(id).unwrap();
            room.exit_stubs.sort_by_key(|dir| dir_code_to_string(*dir));
            let named: Vec<String> = room
                .special_exits
                .keys()
                .filter(|name| string_to_dir_code(name) != DIR_OTHER)
                .cloned()
                .collect();
            for name in named {
                let dir = string_to_dir_code(&name);
                let short = dir_code_to_short_string(dir).unwrap().to_owned();
                room.exits[(dir - 1) as usize] = room.special_exits.remove(&name).unwrap();
                if room.special_exit_locks.remove(&name) {
                    room.exit_locks.push(dir);
                }
                if let Some(door) = room.doors.remove(&name) {
                    room.doors.insert(short.clone(), door);
                }
                if let Some(weight) = room.exit_weights.remove(&name) {
                    room.exit_weights.insert(short.clone(), weight);
                }
                if let Some(line) = room.custom_lines.remove(&name) {
                    room.custom_lines.insert(short, line);
                }
            }
            map.rooms.exits_changed_by_hand(id);
        }
    }

    fn error(text: &str) -> String {
        let mut map = sample();
        let before = save(&map);
        let error = load(&mut map, text.as_bytes(), "x.json").unwrap_err();
        assert_eq!(save(&map), before, "a failed load leaves the map alone");
        error
    }

    #[test]
    fn map_limit_sparse_json_preserves_active_map() {
        let file = tempfile::NamedTempFile::new().unwrap();
        file.as_file().set_len(65_537).unwrap();
        let mut map = sample();
        let before = save(&map);
        let generation = map.rooms.map_generation();
        let error = load_file_limited(&mut map, file.path(), 65_536).unwrap_err();
        assert!(error.contains("exceeds"), "{error}");
        assert_eq!(save(&map), before);
        assert_eq!(map.rooms.map_generation(), generation);
        std::fs::write(file.path(), &before).unwrap();
        load_file_limited(&mut map, file.path(), before.len()).unwrap();
    }

    #[test]
    fn map_limit_json_area_count_preserves_active_map() {
        let areas = vec!["{}"; file::MAX_AREAS + 2].join(",");
        let error = error(&format!(r#"{{"formatVersion":1,"areas":[{areas}]}}"#));
        assert!(error.contains("10000 areas"), "{error}");
    }

    #[test]
    fn map_limit_json_bounds_unknown_fields_before_building_values() {
        let mut map = Map::new();
        map.rooms.add_room(77);
        let data = format!(
            r#"{{"formatVersion":1,"areas":[],"ignored":[{}0]}}"#,
            "0,".repeat(8_388_608)
        );
        let error = load(&mut map, data.as_bytes(), "dense.json").unwrap_err();
        assert!(error.contains("structure limit"));
        assert!(map.rooms.room(77).is_some());
    }

    #[test]
    #[ignore = "large JSON round trip; run separately under prlimit --as"]
    fn map_limit_json_exported_hundred_thousand_rooms() {
        let mut map = Map::new();
        for id in 1..=100_000 {
            assert!(map.rooms.add_room(id));
            let room = map.rooms.room_mut(id).unwrap();
            room.x = id % 25;
            room.y = id / 25 % 20;
            room.z = id / 500;
            for (offset, target) in room.exits.iter_mut().take(8).enumerate() {
                *target = (id + offset as i32) % 100_000 + 1;
            }
            for key in ["region", "terrain", "note"] {
                room.user_data.insert(key.into(), id.to_string());
            }
            assert!(map.rooms.set_room_area(id, 1 + (id - 1) / 500));
        }
        let data = save(&map);
        drop(map);
        let units = check_structure(data.as_bytes()).unwrap();
        eprintln!("{} bytes, {units} units", data.len());
        let mut restored = Map::new();
        load(&mut restored, data.as_bytes(), "large.json").unwrap();
        assert_eq!(restored.rooms.room_count(), 100_000);
        assert_eq!(restored.rooms.room(100_000).unwrap().user_data["note"], "100000");
        assert_eq!(restored.rooms.room(1).unwrap().exits[..8], [2, 3, 4, 5, 6, 7, 8, 9]);
    }

    #[test]
    #[ignore = "128 MiB RSS probe; run separately under prlimit --as"]
    fn map_limit_json_rss_probe() {
        const PROBE_BYTES: usize = 128 * 1024 * 1024;
        let mut data = Vec::with_capacity(PROBE_BYTES);
        data.push(b'[');
        while data.len() + 8 < PROBE_BYTES {
            data.extend_from_slice(br#"{"":0},"#);
        }
        data.extend_from_slice(b"0]");
        data.resize(PROBE_BYTES, b' ');
        let error = load(&mut Map::new(), &data, "dense.json").unwrap_err();
        assert!(error.contains("structure limit"));
    }

    #[test]
    fn map_limit_json_counts_actual_rooms_across_areas() {
        let data = br#"{"formatVersion":1,"roomCount":0,"areas":[
            {"id":1,"rooms":[{"id":1}]},{"id":2,"rooms":[{"id":2}]}
        ]}"#;
        let mut map = Map::new();
        map.rooms.add_room(77);
        let generation = map.rooms.map_generation();
        assert!(load_with_room_limit(&mut map, data, "x.json", 1).is_err());
        assert!(map.rooms.room(77).is_some());
        assert_eq!(map.rooms.map_generation(), generation);
        load_with_room_limit(&mut map, data, "x.json", 2).unwrap();
        assert_eq!(map.rooms.room_count(), 2);
    }

    #[test]
    fn base64() {
        for (plain, encoded) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64_encode(plain.as_bytes()), encoded);
            assert_eq!(base64_decode(encoded), plain.as_bytes());
        }
        assert_eq!(base64_encode(&[0xfb, 0xff, 0xfe]), "+//+");
        assert_eq!(base64_decode("Zm9v\n Ym-Fy!"), b"foobar");
    }

    #[test]
    fn the_text_is_laid_out_as_qt_does() {
        let mut map = Map::new();
        map.profile_name = "me".to_owned();
        map.player_room = Some(1);
        assert!(map.rooms.add_area_with_name(1, "Town"));
        assert!(map.rooms.add_room(1));
        map.rooms.set_room_area(1, 1);
        let text = save(&map);
        assert!(text.starts_with("{\n    \"anonymousAreaName\": \"Unnamed Area\",\n    \"areaCount\": 2,\n    \"areas\": [\n        {\n            \"id\": -1,\n"), "{text}");
        assert!(
            text.ends_with("    \"playersRoomId\": {\n        \"me\": 1\n    },\n    \"roomCount\": 1\n}\n"),
            "{text}"
        );
        for part in [
            "\"formatVersion\": 1,\n",
            "\"mapSymbolFontFudgeFactor\": 1,\n",
            "\"coordinates\": [\n                        0,\n                        0,\n                        0\n                    ],\n",
            "\"playerRoomColors\": [\n        {\n            \"color24RGB\": [\n                255,\n                0,\n                0\n            ]\n        },\n",
            "\"playerRoomInnerDiameterPercentage\": 70,\n    \"playerRoomOuterDiameterPercentage\": 120,\n",
            "\"playerRoomStyle\": 0,\n",
            "\"labelCount\": 0,\n",
            "\"defaultAreaName\": \"Default Area\",\n",
        ] {
            assert!(text.contains(part), "{part} is not in {text}");
        }
        // what has its default value is left out
        for key in [
            "userData",
            "envToColorMapping",
            "zoom2D",
            "gridMode",
            "weight",
            "stubExits",
            "labels",
            "hash",
        ] {
            assert!(!text.contains(&format!("\"{key}\"")), "{key}");
        }
    }

    #[test]
    fn a_map_comes_back_as_it_was_written() {
        let mut map = sample();
        map.player_room_style = 2;
        map.player_room_outer_diameter = 150;
        map.player_room_inner_diameter = 40;
        map.player_room_outer_color = Color { r: 1, g: 2, b: 3, a: 4 };
        map.player_room_inner_color = Color::rgb(5, 6, 7);
        let text = save(&map);
        let (again, report) = read(&text);
        assert_eq!(report.messages, Vec::<String>::new());
        assert_eq!(report.version, DEFAULT_MAP_VERSION);
        same_bytes(save(&again).as_bytes(), text.as_bytes(), "text");
        assert!(again.rooms.unsaved);
        assert_eq!(again.player_room, Some(1));
        assert_eq!(again.other_player_rooms, map.other_player_rooms);
        assert_eq!(again.rooms.room_hash(2), Some("hash-of-2"));
        let label = &again.rooms.area(1).unwrap().labels[&0];
        assert_eq!(label, &map.rooms.area(1).unwrap().labels[&0]);
        assert_eq!(label.pix, png());
        // the label that is temporary is not written
        assert_eq!(again.rooms.area(1).unwrap().labels.len(), 1);
        assert_eq!(again.symbol_font, map.symbol_font);
        assert_eq!((again.player_room_style, again.player_room_outer_diameter), (2, 150));
        assert_eq!(again.player_room_outer_color, map.player_room_outer_color);
        // the binary format holds the same but for that label
        map.rooms.area_mut(1).unwrap().labels.remove(&3);
        as_a_file_keeps_it(&mut map);
        same_bytes(
            &file::save(&again, DEFAULT_MAP_VERSION).unwrap(),
            &file::save(&map, DEFAULT_MAP_VERSION).unwrap(),
            "sample",
        );
    }

    const ODD: &str = r#"{"formatVersion": 1.0, "areas": [
        {"id": 7, "rooms": [
            {"id": 1, "coordinates": [1.5, 2, 3], "weight": 0, "environment": 4, "name": 5,
             "symbol": {"text": "x", "color32RGBA": [1, 2, 3, 4]},
             "border": {"color24RGB": [300, 0, 0], "thickness": 11},
             "exits": [
                {"name": "north", "exitId": 2, "door": "closed", "weight": 3, "locked": true,
                 "customLine": {"coordinates": [[1, 2], [3], [4, 5.5]], "color24RGB": [9, 9, 9.4],
                                "endsInArrow": true, "style": "dash line"}},
                {"name": "pull rope", "exitId": 2, "door": "none", "weight": 0, "locked": "yes"},
                {"name": "south", "exitId": 0},
                {"name": "east", "exitId": 2.5},
                {"name": "", "exitId": 2}],
             "stubExits": [{"name": "west", "door": "open", "locked": true}, {"name": "sideways"}],
             "highlight": {"active": true, "radius": 1.5,
                           "colors": [{"color24RGB": [1, 1, 1]}, {"color32RGBA": [2, 2, 2]}]},
             "hash": "h1", "userData": {"a": "b", "n": 5, "room.ui_borderColor": "x"}},
            {"id": 1, "name": "second"},
            {"id": 2, "border": {"color24RGB": [1, 2, 3], "thickness": 10}, "weight": 2.5},
            {"id": "x"},
            {}],
         "labels": [{"id": 4, "coordinates": [1, 2], "size": [3, 4.5], "image": ["Zm9v", 7, "YmFy"],
                     "scaledels": false, "font": {"family": "Serif", "pointSize": 9, "weight": 50, "italic": true}}],
         "userData": {"system.labelOutlineColor_4": "1|2|3|4", "system.fallback_map2DZoom": "9.5", "k": "v"}},
        {"id": 7, "name": "Named", "zoom2D": 1, "parentArea": 9, "rooms": []},
        {"id": -1, "rooms": []},
        {"id": 9, "gridMode": true, "userData": {"system.fallback_map2DZoom": "9.5"}, "rooms": []}],
        "playersRoomId": {"me": 2, "you": 1.5, "they": "3"},
        "envToColorMapping": {"3": 4, "x": 5, "6": "7"},
        "customEnvColors": [{"id": 20, "color24RGB": [1, 2, 3]}, {"id": "21", "color24RGB": [1, 2, 3]},
                            {"id": 22, "color24RGB": [1, 2, -1]}],
        "userData": {"k": "v", "n": 1},
        "mapSymbolFontFudgeFactor": 0.61349, "onlyMapSymbolFontToBeUsed": true,
        "playerRoomStyle": 2.6, "playerRoomOuterDiameterPercentage": 1e12,
        "playerRoomColors": [{"color24RGB": [1, 2, 3]}, {"color24RGB": [1, 2]}]}"#;

    #[test]
    fn what_is_odd_in_a_file() {
        let (map, report) = read(ODD);
        let has = |text: &str| report.messages.iter().any(|line| line == text);
        assert!(
            has("[ WARN ]  - The map file has more than one room with id 1, so the one in area 7 has been left out."),
            "{:#?}",
            report.messages
        );
        assert!(has(
            "[ WARN ]  - The map file has more than one room without a valid id, so one in area 7 has been left out."
        ));
        assert!(has("[ WARN ]  - The map file has an area with id 7 and no name as well as a named one with that id, only the named one has been kept."));
        assert!(has(
            "[ WARN ]  - The area with id -1 has no name in the map file, so it has been called \"Default Area\"."
        ));
        assert!(has(
            "[ WARN ]  - The area with id 9 has no name in the map file, so it has been called \"Unnamed Area\"."
        ));

        let db = &map.rooms;
        // the rooms of the area without a name are in the named one
        assert_eq!(db.area_names()[&7], "Named");
        assert!(db.area(7).unwrap().rooms.contains(&1) && db.area(7).unwrap().rooms.contains(&2));
        assert!(db.area(7).unwrap().labels.is_empty());
        // a zoom below the least one is not taken
        assert_eq!(db.area(7).unwrap().last_2d_map_zoom, DEFAULT_XY_ZOOM);
        assert_eq!(db.area(7).unwrap().zone_area_ref, 9);
        let nine = db.area(9).unwrap();
        assert!(nine.grid_mode && nine.user_data.is_empty());
        assert_eq!(nine.last_2d_map_zoom, 9.5);

        let room = db.room(1).unwrap();
        assert_eq!((room.x, room.y, room.z), (0, 2, 3));
        assert_eq!((room.weight, room.environment, room.name.as_str()), (1, 4, ""));
        assert_eq!(room.symbol, "x");
        assert_eq!(room.symbol_color, Some(Color { r: 1, g: 2, b: 3, a: 4 }));
        assert_eq!((room.border_color, room.border_thickness), (None, 0));
        assert_eq!(room.exits[(string_to_dir_code("north") - 1) as usize], 2);
        assert_eq!(room.exits.iter().filter(|target| **target > 0).count(), 1);
        assert_eq!(room.special_exits, BTreeMap::from([("pull rope".to_owned(), 2)]));
        assert!(room.special_exit_locks.is_empty());
        let (north, west) = (string_to_dir_code("north"), string_to_dir_code("west"));
        assert_eq!(room.exit_locks, vec![north, west]);
        assert_eq!(room.exit_stubs, vec![west]);
        assert_eq!(room.exit_weights, BTreeMap::from([("n".to_owned(), 3)]));
        assert_eq!(room.doors, BTreeMap::from([("n".to_owned(), 2), ("w".to_owned(), 1)]));
        let line = &room.custom_lines["n"];
        assert_eq!(line.points, vec![(1.0, 2.0), (4.0, 5.5)]);
        assert_eq!(
            (line.color, line.style, line.arrow),
            (Color::rgb(9, 9, 9), LineStyle::Dash, true)
        );
        assert_eq!((room.min_x, room.max_x, room.min_y, room.max_y), (0.0, 4.0, 2.0, 5.5));
        assert!(room.highlight);
        assert_eq!(room.highlight_radius, 1.5);
        assert_eq!(
            (room.highlight_color, room.highlight_color2),
            (Color::rgb(1, 1, 1), Color::rgb(2, 2, 2))
        );
        assert_eq!(room.user_data, BTreeMap::from([("a".to_owned(), "b".to_owned())]));
        assert_eq!(db.room_hash(1), Some("h1"));
        let two = db.room(2).unwrap();
        assert_eq!(
            (two.border_color, two.border_thickness, two.weight),
            (Some(Color::rgb(1, 2, 3)), 10, 1)
        );

        assert_eq!(map.player_room, Some(2));
        assert_eq!(map.other_player_rooms, BTreeMap::from([("you".to_owned(), 0)]));
        assert_eq!(map.env_colors, BTreeMap::from([(3, 4)]));
        assert_eq!(map.custom_env_colors, BTreeMap::from([(20, Color::rgb(1, 2, 3))]));
        assert_eq!(map.user_data, BTreeMap::from([("k".to_owned(), "v".to_owned())]));
        assert_eq!(map.symbol_font_fudge, 0.613);
        assert!(map.only_symbol_font);
        assert_eq!(map.symbol_font.style_strategy, file::symbol_font_style_strategy(true));
        assert_eq!(
            (
                map.player_room_style,
                map.player_room_outer_diameter,
                map.player_room_inner_diameter
            ),
            (3, 0, 0)
        );
        // of the two colours the one that is none leaves the map's
        assert_eq!(map.player_room_outer_color, Color::rgb(1, 2, 3));
        assert_eq!(map.player_room_inner_color, Color::rgb(255, 255, 255));
    }

    #[test]
    fn a_label_of_a_file() {
        let text = ODD.replacen(
            "{\"id\": 7, \"name\": \"Named\", \"zoom2D\": 1, \"parentArea\": 9, \"rooms\": []},",
            "",
            1,
        );
        assert_ne!(text, ODD);
        let (map, report) = read(&text);
        assert!(report
            .messages
            .iter()
            .any(|line| line.contains("The area with id 7 has no name")));
        let area = map.rooms.area(7).unwrap();
        assert_eq!(area.last_2d_map_zoom, 9.5);
        assert_eq!(area.user_data, BTreeMap::from([("k".to_owned(), "v".to_owned())]));
        let label = &area.labels[&4];
        // three coordinates or none
        assert_eq!((label.pos, label.size), ((0.0, 0.0, 0.0), (3.0, 4.5)));
        assert_eq!(label.pix, b"foobar");
        assert!(label.no_scaling && !label.show_on_top);
        assert_eq!(label.outline_color, Color { r: 1, g: 2, b: 3, a: 4 });
        assert_eq!(label.font, "Serif|9|50|1");
        assert_eq!(
            (label.fg_color, label.bg_color, label.text.as_str()),
            (Color::BLACK, Color::BLACK, "")
        );
    }

    #[test]
    fn what_is_no_map() {
        assert_eq!(error("{\"formatVersion\": 1.0}"), "no areas detected");
        assert_eq!(error("{\"formatVersion\": 1.0, \"areas\": {}}"), "no areas detected");
        assert_eq!(error("{\"areas\": []}"), "no format version detected");
        assert_eq!(error("[1, 2]"), "no format version detected");
        assert_eq!(
            error("{\"formatVersion\": \"1.0\", \"areas\": []}"),
            "no format version detected"
        );
        assert_eq!(
            error("{\"formatVersion\": 1.0005, \"areas\": []}"),
            "invalid format version \"1.000\" detected"
        );
        assert_eq!(
            error("{\"formatVersion\": 2, \"areas\": []}"),
            "invalid format version \"2.000\" detected"
        );
        assert_eq!(
            error("7"),
            "could not parse file \"x.json\", reason: \"illegal value\" at offset 0"
        );
        let message = error("{\n  \"formatVersion\": 1.0,\n  \"areas\": [}");
        assert!(
            message.starts_with("could not parse file \"x.json\", reason: \""),
            "{message}"
        );
        assert!(message.ends_with("\" at offset 38"), "{message}");
        assert!(error("").ends_with("at offset 0"));
    }

    #[test]
    fn files() {
        let dir = std::env::temp_dir().join(format!("mud-core-json-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut map = sample();
        map.profile_dir = Some(dir.clone());
        assert_eq!(save_to(&map, "", "stamp").unwrap(), dir.join("map/stampmap.json"));
        assert_eq!(save_to(&map, "a", "").unwrap(), dir.join("a.json"));
        assert_eq!(save_to(&map, "b.Json", "").unwrap(), dir.join("b.Json"));
        let error = save_to(&map, "no/dir/c", "").unwrap_err();
        assert!(
            error.starts_with(&format!(
                "could not open save file \"{}\", reason: ",
                crate::script_path(&dir.join("no/dir/c.json"))
            )),
            "{error}"
        );
        let text = save(&map);
        map.rooms.room_mut(1).unwrap().name = "changed".to_owned();
        map.embedded_zoom = Some((1, 12.));
        load_from(&mut map, "a.json").unwrap();
        assert_eq!(map.embedded_zoom, None);
        same_bytes(save(&map).as_bytes(), text.as_bytes(), "text");
        assert_eq!(
            load_from(&mut map, "none.json").unwrap_err(),
            format!("could not open file \"{}\"", crate::script_path(&dir.join("none.json")))
        );
        map.profile_dir = None;
        assert_eq!(
            save_to(&map, "", "stamp").unwrap_err(),
            "no profile directory to save the map in"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// The Mudlet map files named in `MUD_CORE_REAL_MAPS`, through JSON and
    /// back: the binary file of what comes back is the one of what went in.
    #[test]
    fn real_mudlet_maps() {
        let Ok(paths) = std::env::var("MUD_CORE_REAL_MAPS") else {
            return;
        };
        for path in paths.split(':').filter(|p| !p.is_empty()) {
            let data = std::fs::read(path).unwrap();
            let mut map = Map::new();
            file::load(&mut map, &data).unwrap_or_else(|e| panic!("{path}: {e}"));
            let text = save(&map);
            let mut again = Map::new();
            let report = load(&mut again, text.as_bytes(), path).unwrap_or_else(|e| panic!("{e}"));
            assert_eq!(report.messages, Vec::<String>::new(), "{path}");
            assert_eq!(save(&again), text, "{path}");
            // The description of a font, which is what the file has of
            // it, is not all of the font.
            assert_eq!(again.symbol_font.to_description(), map.symbol_font.to_description());
            map.symbol_font = again.symbol_font.clone();
            as_a_file_keeps_it(&mut map);
            same_bytes(
                &file::save(&again, DEFAULT_MAP_VERSION).unwrap(),
                &file::save(&map, DEFAULT_MAP_VERSION).unwrap(),
                path,
            );
        }
    }
}
