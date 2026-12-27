// Ported from Mudlet src/TMap.cpp (restore, serialize), src/TRoomDB.cpp
// (restoreAreaMap), src/TRoom.cpp (restore), src/TArea.cpp at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2014-2017 by Ahmed Charles,
// 2014-2026 by Stephen Lyons, 2025 by Lecker Kebap. GPL-2.0-or-later
// upstream; this port GPL-3.0-or-later.

//! Mudlet's binary map file: reading every format version up to
//! [`MAX_MAP_VERSION`] and writing versions [`MIN_SAVE_MAP_VERSION`] to
//! [`MAX_MAP_VERSION`]. Ported from `TMap::restore`, `TMap::serialize`,
//! `TRoomDB::restoreAreaMap`, `TRoom::restore` and the label and fallback
//! helpers in `TMap.cpp` and `TArea.cpp`.
//!
//! What a file stores but the model derives (an area's room list, levels,
//! extent and exits) is read past and written from the model. A room
//! belongs to the area its own record names.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};

use super::qdatastream::{QFont, Read, Reader, Writer};
use super::tmap::{DEFAULT_MAP_VERSION, MAX_MAP_VERSION, MIN_SAVE_MAP_VERSION};
use super::{
    Area, CustomLine, LineStyle, Map, MapLabel, Room, RoomDB, DIR_DOWN, DIR_EAST, DIR_IN, DIR_NORTH, DIR_NORTHEAST,
    DIR_NORTHWEST, DIR_OUT, DIR_SOUTH, DIR_SOUTHEAST, DIR_SOUTHWEST, DIR_UP, DIR_WEST, MIN_XY_ZOOM,
    ROOM_UI_BORDERCOLOR, ROOM_UI_BORDERTHICKNESS,
};
use crate::tchar::Color;

const MAX_BINARY_BYTES: usize = 256 * 1024 * 1024;
// Match the XML importer. Count input records, including duplicates.
pub(super) const MAX_ROOM_RECORDS: usize = 100_000;
// An area takes far more memory than its few bytes in a file. All importers
// share this limit.
pub(super) const MAX_AREAS: usize = 10_000;

fn too_large(limit: usize) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, format!("map exceeds {limit} bytes"))
}

/// Reject sparse files before allocating. The file can grow after the
/// metadata check, so also bound what we read from the same handle.
pub(super) fn read_limited(path: &Path, limit: usize) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    if len > limit as u64 {
        return Err(too_large(limit));
    }
    let mut bytes = Vec::with_capacity(len as usize + 1);
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(too_large(limit));
    }
    Ok(bytes)
}

/// Order in which a room record lists its normal exits.
const FILE_EXIT_ORDER: [i32; 12] = [
    DIR_NORTH,
    DIR_NORTHEAST,
    DIR_EAST,
    DIR_SOUTHEAST,
    DIR_SOUTH,
    DIR_SOUTHWEST,
    DIR_WEST,
    DIR_NORTHWEST,
    DIR_UP,
    DIR_DOWN,
    DIR_IN,
    DIR_OUT,
];

/// Custom line keys of the normal exits, as the model and format 20 have
/// them; before format 20 they were upper case.
const LINE_KEYS: [&str; 12] = ["n", "e", "s", "w", "up", "down", "ne", "se", "sw", "nw", "in", "out"];

// User data keys that carry what an older format has no field for.
const FALLBACK_SYMBOL_FONT: &str = "system.fallback_mapSymbolFont";
const FALLBACK_SYMBOL_FONT_FUDGE: &str = "system.fallback_mapSymbolFontFudgeFactor";
const FALLBACK_ONLY_SYMBOL_FONT: &str = "system.fallback_onlyUseMapSymbolFont";
pub(super) const FALLBACK_2D_ZOOM: &str = "system.fallback_map2DZoom";
const FALLBACK_HIDDEN: &str = "system.fallback_hidden";
const FALLBACK_SYMBOL: &str = "system.fallback_symbol";
const FALLBACK_SYMBOL_COLOR: &str = "system.fallback_symbol_color";
const LABEL_FONT_PREFIX: &str = "system.labelFont_";
pub(super) const LABEL_OUTLINE_PREFIX: &str = "system.labelOutlineColor_";

const RED: Color = Color::rgb(255, 0, 0);

// QFont::StyleStrategy
const PREFER_OUTLINE: u16 = 0x0008;
const PREFER_QUALITY: u16 = 0x0040;
const PREFER_ANTIALIAS: u16 = 0x0080;
const NO_FONT_MERGING: u16 = 0x8000;

#[derive(Debug)]
pub enum LoadError {
    Io(std::io::Error),
    /// A stored JSON candidate failed to open or decode.
    Json(String),
    /// The first four bytes are not a format version (1 to 127).
    NotAMap {
        version: i32,
    },
    TooNew {
        version: i32,
        max: i32,
    },
    /// Truncated or damaged; nothing was loaded.
    Damaged,
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::Json(message) => f.write_str(message),
            LoadError::Io(e) => write!(f, "unable to read the map file: {e}"),
            LoadError::NotAMap { version } => write!(
                f,
                "file does not seem to be a Mudlet map file: its format version reads as \"{version}\""
            ),
            LoadError::TooNew { version, max } => {
                write!(
                    f,
                    "map file is too new: its format version {version} is higher than the {max} this client reads"
                )
            }
            LoadError::Damaged => write!(
                f,
                "the map file is truncated or damaged, so it could not be read completely"
            ),
        }
    }
}

impl std::error::Error for LoadError {}

/// What a successful load has to say.
#[derive(Debug, Default)]
pub struct LoadReport {
    pub version: i32,
    /// Repairs made while reading, for the user.
    pub messages: Vec<String>,
}

/// `QString::number(double)`: six significant digits, no trailing zeros.
fn qt_number(v: f64) -> String {
    fn trim(s: &str) -> &str {
        if s.contains('.') {
            s.trim_end_matches('0').trim_end_matches('.')
        } else {
            s
        }
    }
    if v.is_nan() {
        return "nan".to_owned();
    }
    if v.is_infinite() {
        return if v > 0.0 { "inf" } else { "-inf" }.to_owned();
    }
    if v == 0.0 {
        return "0".to_owned();
    }
    let scientific = format!("{v:.5e}");
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    if !(-4..6).contains(&exponent) {
        let sign = if exponent < 0 { '-' } else { '+' };
        format!("{}e{sign}{:02}", trim(mantissa), exponent.abs())
    } else {
        trim(&format!("{v:.*}", (5 - exponent) as usize)).to_owned()
    }
}

/// `QString::toDouble()`: 0 for what is no number.
pub(super) fn qt_to_double(text: &str) -> f64 {
    text.trim().parse().unwrap_or(0.0)
}

pub(super) fn symbol_font_style_strategy(only_symbol_font: bool) -> u16 {
    PREFER_OUTLINE | PREFER_ANTIALIAS | PREFER_QUALITY | if only_symbol_font { NO_FONT_MERGING } else { 0 }
}

pub(super) fn usable_fudge(fudge: f64) -> f64 {
    if fudge.is_finite() {
        fudge.clamp(0.5, 2.0)
    } else {
        1.0
    }
}

/// Whether `key` is `prefix` followed by a label id as Mudlet writes one.
fn is_label_key(key: &str, prefix: &str) -> bool {
    key.strip_prefix(prefix)
        .is_some_and(|n| n.parse::<i32>().is_ok_and(|v| v.to_string() == n))
}

/// `TArea::dropFileOnlyUserData`: keys that only exist in a file.
pub(super) fn drop_file_only_user_data(user_data: &mut BTreeMap<String, String>) {
    user_data.retain(|key, _| {
        key != FALLBACK_2D_ZOOM && !is_label_key(key, LABEL_FONT_PREFIX) && !is_label_key(key, LABEL_OUTLINE_PREFIX)
    });
}

fn line_style_from_pen(pen: i32) -> LineStyle {
    match pen {
        2 => LineStyle::Dash,
        3 => LineStyle::Dot,
        4 => LineStyle::DashDot,
        5 => LineStyle::DashDotDot,
        _ => LineStyle::Solid,
    }
}

fn pen_of(style: LineStyle) -> i32 {
    match style {
        LineStyle::Solid => 1,
        LineStyle::Dash => 2,
        LineStyle::Dot => 3,
        LineStyle::DashDot => 4,
        LineStyle::DashDotDot => 5,
    }
}

fn old_style_name(style: LineStyle) -> &'static str {
    match style {
        LineStyle::Solid => "solid line",
        LineStyle::Dash => "dash line",
        LineStyle::Dot => "dot line",
        LineStyle::DashDot => "dash dot line",
        LineStyle::DashDotDot => "dash dot dot line",
    }
}

fn style_from_old_name(name: &str) -> LineStyle {
    match name {
        "dash line" => LineStyle::Dash,
        "dot line" => LineStyle::Dot,
        "dash dot line" => LineStyle::DashDot,
        "dash dot dot line" => LineStyle::DashDotDot,
        _ => LineStyle::Solid,
    }
}

/// Custom line key of formats before 20 -> the model's.
fn line_key_from_old(key: String) -> String {
    match LINE_KEYS.iter().find(|k| k.to_ascii_uppercase() == key) {
        Some(k) => (*k).to_owned(),
        None => key,
    }
}

fn line_key_to_old(key: &str) -> String {
    if LINE_KEYS.contains(&key) {
        key.to_ascii_uppercase()
    } else {
        key.to_owned()
    }
}

// ---- reading -----------------------------------------------------------

/// Everything a file holds, built aside so a damaged file changes nothing.
struct Loaded {
    db: RoomDB,
    env_colors: BTreeMap<i32, i32>,
    custom_env_colors: BTreeMap<i32, Color>,
    user_data: BTreeMap<String, String>,
    player_rooms: BTreeMap<String, i32>,
    symbol_font: QFont,
    symbol_font_fudge: f64,
    only_symbol_font: bool,
    messages: Vec<String>,
}

fn read_label(r: &mut Reader, version: i32) -> Read<(i32, MapLabel)> {
    let id = r.i32()?;
    let pos = if version >= 12 {
        r.vector3d()?
    } else {
        let (x, y) = r.point()?;
        (x as f32, y as f32, 0.0)
    };
    if version < 21 {
        r.point()?;
    }
    let size = r.point()?;
    let text = r.string()?;
    let fg_color = r.color()?.unwrap_or(Color::BLACK);
    let bg_color = r.color()?.unwrap_or(Color::BLACK);
    let pix = r.pixmap()?;
    let (no_scaling, show_on_top) = if version >= 15 {
        (r.bool()?, r.bool()?)
    } else {
        (false, false)
    };
    Ok((
        id,
        MapLabel {
            pos,
            size,
            text,
            fg_color,
            bg_color,
            pix,
            no_scaling,
            show_on_top,
            ..MapLabel::default()
        },
    ))
}

/// Moves a label's font and outline colour out of its area's user data.
fn take_label_extras(id: i32, label: &mut MapLabel, user_data: &mut BTreeMap<String, String>) {
    if let Some(font) = user_data.remove(&format!("{LABEL_FONT_PREFIX}{id}")) {
        if font.split('|').count() == 4 {
            label.font = font;
        }
    }
    if let Some(outline) = user_data.remove(&format!("{LABEL_OUTLINE_PREFIX}{id}")) {
        let parts: Vec<u8> = outline
            .split('|')
            .map(|p| p.parse::<i32>().unwrap_or(0).clamp(0, 255) as u8)
            .collect();
        if let [r, g, b, a] = parts[..] {
            label.outline_color = Color { r, g, b, a };
        }
    }
}

fn read_area(r: &mut Reader, version: i32) -> Read<(i32, Area, Vec<i32>)> {
    let id = r.i32()?;
    let mut area = Area::new();
    let recorded = r.int_list()?;
    r.int_list()?; // levels
    r.pairs(Reader::i32, |r| Ok((r.i32()?, r.i32()?)))?; // area exits
    area.grid_mode = r.bool()?;
    for _ in 0..6 {
        r.i32()?; // extent
    }
    r.vector3d()?; // span
    for _ in 0..(if version >= 17 { 4 } else { 6 }) {
        r.int_map()?; // extent per level
    }
    r.vector3d()?; // position
    area.is_zone = r.bool()?;
    area.zone_area_ref = r.i32()?;
    let mut zoom = None;
    if version >= 21 {
        zoom = Some(r.f64()?);
        area.user_data = r.string_map()?;
        let count = r.i32()?;
        for _ in 0..count {
            let (label_id, label) = read_label(r, version)?;
            area.labels.insert(label_id, label);
        }
    } else if version >= 17 {
        area.user_data = r.string_map()?;
        zoom = area.user_data.remove(FALLBACK_2D_ZOOM).map(|z| qt_to_double(&z));
    }
    if let Some(zoom) = zoom.filter(|z| z.is_finite() && *z >= MIN_XY_ZOOM) {
        area.last_2d_map_zoom = zoom;
    }
    Ok((id, area, recorded))
}

fn read_room(r: &mut Reader, id: i32, version: i32) -> Read<Room> {
    let mut room = Room::new(id);
    room.area = r.i32()?;
    room.x = r.i32()?;
    room.y = r.i32()?;
    room.z = r.i32()?;
    for dir in FILE_EXIT_ORDER {
        // Kept as stored: the audit renumbers or removes what is no room id.
        room.exits[(dir - 1) as usize] = r.i32()?;
    }
    room.environment = r.i32()?;
    room.weight = r.i32()?.max(1);
    if version < 8 {
        for _ in 0..4 {
            r.f64()?;
        }
    }
    room.name = r.room_name()?;
    room.is_locked = r.bool()?;

    if version >= 21 {
        room.hidden = r.bool()?;
        room.special_exits = r.string_int_map()?;
    } else if version >= 6 {
        // Target -> command, the command led by '1' (locked) or '0'; very
        // old files have neither. Where a command is there twice Mudlet's
        // multimap leaves the one to the higher room id.
        let mut exits = r.pairs(Reader::i32, Reader::string)?;
        exits.sort_by_key(|(to, _)| *to);
        for (to, text) in exits {
            let (locked, cmd) = match text.strip_prefix('1') {
                Some(cmd) => (true, cmd),
                None => (false, text.strip_prefix('0').unwrap_or(&text)),
            };
            if cmd.is_empty() {
                continue;
            }
            room.special_exits.insert(cmd.to_owned(), to);
            if locked {
                room.special_exit_locks.insert(cmd.to_owned());
            } else {
                room.special_exit_locks.remove(cmd);
            }
        }
    }

    let mut symbol_code = 0i8;
    if version >= 19 {
        room.symbol = r.string()?;
    } else if version >= 9 {
        symbol_code = r.i8()?;
    }
    if version >= 21 {
        room.symbol_color = r.color()?;
    }
    if version >= 10 {
        room.user_data = r.string_map()?;
    }
    let user_data = &mut room.user_data;
    let hidden = user_data.remove(FALLBACK_HIDDEN);
    let symbol = user_data.remove(FALLBACK_SYMBOL);
    let symbol_color = user_data.remove(FALLBACK_SYMBOL_COLOR);
    if version < 21 {
        if let Some(hidden) = hidden {
            room.hidden = hidden.eq_ignore_ascii_case("true");
        }
        if let Some(name) = symbol_color {
            room.symbol_color = Color::from_hex(&name);
        }
    }
    if version < 19 {
        match symbol {
            Some(s) if !s.is_empty() => room.symbol = s,
            _ if symbol_code > 32 => room.symbol = char::from(symbol_code as u8).to_string(),
            _ => {}
        }
    }
    // The border lives in the user data in every format.
    if let Some(name) = user_data.remove(ROOM_UI_BORDERCOLOR) {
        room.border_color = Color::from_hex(&name);
    }
    if let Some(thickness) = user_data.remove(ROOM_UI_BORDERTHICKNESS) {
        if let Some(t) = thickness.trim().parse::<i32>().ok().filter(|t| (1..=10).contains(t)) {
            room.border_thickness = t;
        }
    }

    if version >= 11 {
        let points = r.map(Reader::string, |r| r.list(Reader::point))?;
        let arrows = r.map(Reader::string, Reader::bool)?;
        let (colors, styles): (BTreeMap<String, Color>, BTreeMap<String, LineStyle>) = if version >= 20 {
            let colors = r.map(Reader::string, Reader::color)?;
            let styles = r.map(Reader::string, Reader::i32)?;
            (
                colors.into_iter().filter_map(|(k, c)| Some((k, c?))).collect(),
                styles
                    .into_iter()
                    .map(|(k, pen)| (k, line_style_from_pen(pen)))
                    .collect(),
            )
        } else {
            let colors = r.map(Reader::string, Reader::int_list)?;
            let styles = r.map(Reader::string, Reader::string)?;
            let channel = |v: i32| v.clamp(0, 255) as u8;
            (
                colors
                    .into_iter()
                    .filter(|(_, c)| c.len() > 2)
                    .map(|(k, c)| {
                        (
                            line_key_from_old(k),
                            Color::rgb(channel(c[0]), channel(c[1]), channel(c[2])),
                        )
                    })
                    .collect(),
                styles
                    .into_iter()
                    .map(|(k, name)| (line_key_from_old(k), style_from_old_name(&name)))
                    .collect(),
            )
        };
        let old_keys = version < 20;
        let arrows: BTreeMap<String, bool> = arrows
            .into_iter()
            .map(|(k, v)| (if old_keys { line_key_from_old(k) } else { k }, v))
            .collect();
        for (key, points) in points {
            let key = if old_keys { line_key_from_old(key) } else { key };
            let line = CustomLine {
                points,
                color: colors.get(&key).copied().unwrap_or(RED),
                style: styles.get(&key).copied().unwrap_or_default(),
                arrow: arrows.get(&key).copied().unwrap_or(false),
            };
            room.custom_lines.insert(key, line);
        }
        if version >= 21 {
            room.special_exit_locks = r.list(Reader::string)?.into_iter().collect();
        }
        room.exit_locks = normal_dirs(r.int_list()?);
    }
    if version >= 13 {
        room.exit_stubs = normal_dirs(r.int_list()?);
    }
    if version >= 16 {
        room.exit_weights = r.string_int_map()?;
        room.doors = r.string_int_map()?;
    }
    room.calc_bounds();
    Ok(room)
}

/// Direction codes of normal exits, each once, in the order given.
fn normal_dirs(list: Vec<i32>) -> Vec<i32> {
    let mut seen = BTreeSet::new();
    list.into_iter()
        .filter(|d| (DIR_NORTH..=DIR_OUT).contains(d) && seen.insert(*d))
        .collect()
}

fn read_map(r: &mut Reader, version: i32, current: &Map, mut rooms_left: usize) -> Read<Loaded> {
    let mut loaded = Loaded {
        db: RoomDB::new(),
        env_colors: BTreeMap::new(),
        custom_env_colors: BTreeMap::new(),
        user_data: BTreeMap::new(),
        player_rooms: BTreeMap::new(),
        symbol_font: current.symbol_font.clone(),
        symbol_font_fudge: current.symbol_font_fudge,
        only_symbol_font: current.only_symbol_font,
        messages: Vec::new(),
    };
    let db = &mut loaded.db;

    if version >= 4 {
        loaded.env_colors = r.int_map()?;
        // One name more than areas: the reserved area -1 has one too.
        let names = r.area_names(MAX_AREAS + 1)?;
        loaded.messages.extend(db.restore_area_names(names));
    }
    if version >= 5 {
        let colors = r.map(Reader::i32, Reader::color)?;
        loaded.custom_env_colors = colors.into_iter().filter_map(|(k, c)| Some((k, c?))).collect();
    }
    let room_hashes = if version >= 7 {
        r.map(Reader::string, Reader::i32)?
    } else {
        BTreeMap::new()
    };

    if version >= 17 {
        let user_data = &mut loaded.user_data;
        *user_data = r.string_map()?;
        let font = user_data.remove(FALLBACK_SYMBOL_FONT);
        let fudge = user_data.remove(FALLBACK_SYMBOL_FONT_FUDGE);
        let only = user_data.remove(FALLBACK_ONLY_SYMBOL_FONT);
        if version >= 19 {
            loaded.symbol_font = r.font()?;
            loaded.symbol_font_fudge = r.f64()?;
            loaded.only_symbol_font = r.bool()?;
        } else {
            if let Some(font) = font.filter(|f| !f.is_empty()) {
                // A description written by Qt 6 has more fields than the
                // ten Qt 5 knows; its weight is then on the 1 to 1000 scale.
                let fields: Vec<&str> = font.split(',').collect();
                let is_qt6 = fields.len() >= 5 && fields[4].trim().parse::<i32>().is_ok_and(|w| w > 99);
                let usable = if is_qt6 {
                    font.clone()
                } else {
                    fields[..fields.len().min(10)].join(",")
                };
                loaded.symbol_font.set_from_description(&usable);
            }
            if let Some(fudge) = fudge.filter(|f| !f.is_empty()) {
                loaded.symbol_font_fudge = qt_to_double(&fudge);
            }
            if let Some(only) = only.filter(|o| !o.is_empty()) {
                loaded.only_symbol_font = only != "false";
            }
        }
        loaded.symbol_font.style_strategy = symbol_font_style_strategy(loaded.only_symbol_font);
        loaded.symbol_font_fudge = usable_fudge(loaded.symbol_font_fudge);
    }

    let mut areas: BTreeMap<i32, Area> = BTreeMap::new();
    let mut memberships = BTreeMap::new();
    if version >= 14 {
        let count = r.i32()?;
        if count > MAX_AREAS as i32 + 1 {
            return Err(super::qdatastream::ReadError::TooManyAreas);
        }
        for _ in 0..count {
            let (id, area, ids) = read_area(r, version)?;
            memberships.insert(id, ids);
            // One with an id that cannot be used is kept for the audit to
            // renumber.
            areas.insert(id, area);
        }
    }

    if version >= 18 {
        loaded.player_rooms = r.map(Reader::string, Reader::i32)?;
    } else if version >= 12 {
        let room = r.i32()?;
        if room > 0 {
            loaded.player_rooms.insert(current.profile_name.clone(), room);
        }
    }

    if (11..=20).contains(&version) {
        let areas_with_labels = r.i32()?;
        for _ in 0..areas_with_labels {
            let count = r.i32()?;
            let area_id = r.i32()?;
            for _ in 0..count {
                let (label_id, label) = read_label(r, version)?;
                // Labels of an area the file does not have are dropped.
                if let Some(area) = areas.get_mut(&area_id) {
                    area.labels.insert(label_id, label);
                }
            }
        }
    }
    for (id, mut area) in areas {
        for (label_id, label) in &mut area.labels {
            take_label_extras(*label_id, label, &mut area.user_data);
        }
        drop_file_only_user_data(&mut area.user_data);
        db.restore_file_area(id, area);
    }

    // An area that only rooms name is made as well.
    let mut used: BTreeSet<i32> = db.areas().keys().copied().collect();
    while !r.at_end() {
        rooms_left = rooms_left
            .checked_sub(1)
            .ok_or(super::qdatastream::ReadError::TooManyRooms)?;
        let id = r.i32()?;
        let room = read_room(r, id, version)?;
        if used.insert(room.area()) && used.len() > MAX_AREAS + 1 {
            return Err(super::qdatastream::ReadError::TooManyAreas);
        }
        // Ids below 1 are kept for the audit to renumber.
        let added = if id > 0 {
            db.add_room_with(id, room, true)
        } else {
            db.restore_single_room(id, room)
        };
        if !added {
            loaded.messages.push(format!(
                "Room {id} is in the file more than once, the first one is kept."
            ));
        }
    }

    // The room record determines membership. Compare the redundant lists
    // before renumbering or rebuilding the areas loses the original IDs.
    if !memberships.is_empty() {
        let mut actual = BTreeMap::<i32, Vec<i32>>::new();
        for (&id, room) in db.rooms() {
            actual.entry(room.area()).or_default().push(id);
        }
        for (area, mut recorded) in memberships {
            recorded.sort_unstable();
            recorded.dedup();
            let mut expected = actual.remove(&area).unwrap_or_default();
            expected.sort_unstable();
            for (all, other, kind) in [(&expected, &recorded, "missing"), (&recorded, &expected, "extra")] {
                let mut diff = all.iter().filter(|id| other.binary_search(id).is_err());
                let Some(first) = diff.next() else { continue };
                let count = 1 + diff.count();
                let details = match (count, kind) {
                    (1, "missing") => format!(
                        "there was 1 room missing from those it should be recorded as possessing.  It is: {first}."
                    ),
                    (1, _) => format!(
                        "there was 1 extra room that it should not be recorded as possessing.  It was: {first}."
                    ),
                    _ => format!("there were {count} {kind} rooms. First ID: {first}."),
                };
                loaded.messages.push(format!("Area id: {area}: {details}"));
            }
        }
    }
    let mut dangling = 0;
    for (hash, id) in room_hashes {
        // Negative keys are hidden by room() until audit renumbers them.
        if db.rooms().contains_key(&id) {
            db.set_room_hash(id, &hash);
        } else {
            dangling += 1;
        }
    }
    if dangling > 0 {
        loaded
            .messages
            .push(format!("{dangling} room hash(es) of rooms that do not exist left out."));
    }
    let audit = db.audit();
    for room in loaded.player_rooms.values_mut() {
        // 0 stands for no room.
        if *room != 0 {
            *room = audit.room_remapping.get(room).copied().unwrap_or(*room);
        }
    }
    loaded.messages.extend(audit.into_lines());
    db.finish_load();
    loaded.messages.extend(db.take_errors());
    Ok(loaded)
}

/// Replaces `map` by the map in `data` (`TMap::restore`). On an error the
/// map is as it was.
pub fn load(map: &mut Map, data: &[u8]) -> Result<LoadReport, LoadError> {
    if data.len() > MAX_BINARY_BYTES {
        return Err(LoadError::Io(too_large(MAX_BINARY_BYTES)));
    }
    load_with_room_limit(map, data, MAX_ROOM_RECORDS)
}

fn load_with_room_limit(map: &mut Map, data: &[u8], limit: usize) -> Result<LoadReport, LoadError> {
    let mut r = Reader::new(data);
    let version = r.i32().unwrap_or(0);
    if !(1..=127).contains(&version) {
        return Err(LoadError::NotAMap { version });
    }
    if version > MAX_MAP_VERSION {
        return Err(LoadError::TooNew {
            version,
            max: MAX_MAP_VERSION,
        });
    }
    let loaded = read_map(&mut r, version, map, limit).map_err(|err| match err {
        super::qdatastream::ReadError::TooManyRooms => LoadError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("map exceeds {limit} room records"),
        )),
        super::qdatastream::ReadError::TooManyAreas => LoadError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("map exceeds {MAX_AREAS} areas"),
        )),
        _ => LoadError::Damaged,
    })?;

    map.rooms.replace_with(loaded.db);
    map.views.clear();
    map.embedded_zoom = None;
    map.env_colors = loaded.env_colors;
    map.custom_env_colors = loaded.custom_env_colors;
    map.user_data = loaded.user_data;
    map.other_player_rooms = loaded.player_rooms;
    map.player_room = map.other_player_rooms.remove(&map.profile_name);
    map.player_room_confirmed = false;
    map.symbol_font = loaded.symbol_font;
    map.symbol_font_fudge = loaded.symbol_font_fudge;
    map.only_symbol_font = loaded.only_symbol_font;
    map.version = version;
    map.save_version = DEFAULT_MAP_VERSION;
    Ok(LoadReport {
        version,
        messages: loaded.messages,
    })
}

pub fn load_file(map: &mut Map, path: &Path) -> Result<LoadReport, LoadError> {
    load_file_limited(map, path, MAX_BINARY_BYTES)
}

fn load_file_limited(map: &mut Map, path: &Path, limit: usize) -> Result<LoadReport, LoadError> {
    let data = read_limited(path, limit).map_err(LoadError::Io)?;
    load(map, &data)
}

/// The file a script means by `location`: a relative path is inside the
/// profile directory (Mudlet: `Host::loadMapFile()`, `Host::saveMapFile()`).
pub fn resolve(map: &Map, location: &str) -> PathBuf {
    let path = Path::new(location);
    match &map.profile_dir {
        Some(dir) if path.is_relative() => crate::script_path(&dir.join(path)).into(),
        _ => crate::script_path(path).into(),
    }
}

/// Binary and JSON maps in the profile's `map` directory, newest first.
/// Both formats compete by modification time, regardless of filename case.
pub fn stored_maps(map: &Map) -> Vec<PathBuf> {
    let Some(dir) = &map.profile_dir else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir.join("map")) else {
        return Vec::new();
    };
    let mut files: Vec<_> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("dat") || e.eq_ignore_ascii_case("json"))
        })
        .filter_map(|path| {
            let meta = std::fs::metadata(&path).ok().filter(|meta| meta.is_file())?;
            Some((meta.modified().ok()?, path))
        })
        .collect();
    files.sort_by(|a, b| b.cmp(a));
    files.into_iter().map(|(_, path)| path).collect()
}

/// Mudlet: `Host::loadMapFile()`. An empty `location` asks for the newest
/// stored map that loads (`TMap::restore("")`); the report then begins
/// with a line for each newer file that did not. Explicit paths always use
/// the binary reader, even if a script saved a binary with a JSON suffix.
pub fn load_from(map: &mut Map, location: &str) -> Result<LoadReport, LoadError> {
    if !location.is_empty() {
        return load_file(map, &resolve(map, location));
    }
    let mut skipped = Vec::new();
    let mut last_error = None;
    for path in stored_maps(map) {
        // The directory entry already includes the profile directory. Do
        // not resolve it again when the profile itself has a relative path.
        let json = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("json"));
        let result = if json {
            super::json::load_file(map, &path).map_err(LoadError::Json)
        } else {
            load_file(map, &path)
        };
        match result {
            Ok(mut report) => {
                // Restoring a saved profile map is distinct from importing
                // a new JSON map with loadJsonMap(), which marks it dirty.
                map.rooms.unsaved = false;
                report.messages.splice(0..0, skipped);
                return Ok(report);
            }
            Err(e) => {
                skipped.push(format!(
                    "[ INFO ]  - Unable to load the map file \"{}\": {e}. Trying the next newest map file instead.",
                    path.display()
                ));
                last_error = Some(e);
            }
        }
    }
    Err(last_error
        .unwrap_or_else(|| LoadError::Io(std::io::Error::new(std::io::ErrorKind::NotFound, "no stored map file"))))
}

// ---- writing -----------------------------------------------------------

fn write_label(w: &mut Writer, id: i32, label: &MapLabel, version: i32) {
    w.i32(id);
    w.vector3d(label.pos);
    if version < 21 {
        w.point((0.0, 0.0));
    }
    w.point(label.size);
    w.string(&label.text);
    w.color(Some(label.fg_color));
    w.color(Some(label.bg_color));
    w.pixmap(&label.pix);
    w.bool(label.no_scaling);
    w.bool(label.show_on_top);
}

fn permanent_labels(area: &Area) -> impl Iterator<Item = (&i32, &MapLabel)> {
    area.labels.iter().filter(|(_, l)| !l.temporary)
}

fn write_area(w: &mut Writer, id: i32, area: &Area, version: i32) {
    w.i32(id);
    w.int_list(area.rooms().iter());
    w.int_list(area.z_levels.iter());
    w.count(area.area_exits().values().map(Vec::len).sum());
    for (room, exits) in area.area_exits() {
        for (to, dir) in exits {
            w.i32(*room);
            w.i32(*to);
            w.i32(*dir);
        }
    }
    w.bool(area.grid_mode);
    for v in [area.max_x, area.max_y, area.max_z, area.min_x, area.min_y, area.min_z] {
        w.i32(v);
    }
    w.vector3d((
        (i64::from(area.max_x) - i64::from(area.min_x)) as f32,
        (i64::from(area.max_y) - i64::from(area.min_y)) as f32,
        (i64::from(area.max_z) - i64::from(area.min_z)) as f32,
    ));
    w.int_map(&area.x_max_for_z);
    w.int_map(&area.y_max_for_z);
    w.int_map(&area.x_min_for_z);
    w.int_map(&area.y_min_for_z);
    w.vector3d((0.0, 0.0, 0.0));
    w.bool(area.is_zone);
    w.i32(area.zone_area_ref);

    let mut user_data = area.user_data.clone();
    drop_file_only_user_data(&mut user_data);
    if version >= 21 {
        w.f64(area.last_2d_map_zoom);
    } else {
        user_data.insert(FALLBACK_2D_ZOOM.to_owned(), qt_number(area.last_2d_map_zoom));
    }
    for (label_id, label) in permanent_labels(area) {
        if !label.font.is_empty() {
            user_data.insert(format!("{LABEL_FONT_PREFIX}{label_id}"), label.font.clone());
        }
        let c = label.outline_color;
        user_data.insert(
            format!("{LABEL_OUTLINE_PREFIX}{label_id}"),
            format!("{}|{}|{}|{}", c.r, c.g, c.b, c.a),
        );
    }
    w.string_map(&user_data);
    if version >= 21 {
        w.count(permanent_labels(area).count());
        for (label_id, label) in permanent_labels(area) {
            write_label(w, *label_id, label, version);
        }
    }
}

/// A symbol as the single byte formats before 19 have for it.
fn symbol_code(symbol: &str) -> i8 {
    let mut chars = symbol.chars();
    match (chars.next(), chars.next()) {
        (None, _) => 0,
        (Some(c), None) if (33..=255).contains(&(c as u32)) => c as u32 as u8 as i8,
        _ => b'?' as i8,
    }
}

fn write_room(w: &mut Writer, room: &Room, version: i32) {
    w.i32(room.id);
    w.i32(room.area);
    w.i32(room.x);
    w.i32(room.y);
    w.i32(room.z);
    for dir in FILE_EXIT_ORDER {
        w.i32(room.exits[(dir - 1) as usize]);
    }
    w.i32(room.environment);
    w.i32(room.weight);
    w.string(&room.name);
    w.bool(room.is_locked);
    if version >= 21 {
        w.bool(room.hidden);
        w.string_int_map(&room.special_exits);
    } else {
        let mut exits: Vec<(i32, String)> = room
            .special_exits
            .iter()
            .map(|(cmd, to)| {
                (
                    *to,
                    format!(
                        "{}{cmd}",
                        if room.special_exit_locks.contains(cmd) {
                            '1'
                        } else {
                            '0'
                        }
                    ),
                )
            })
            .collect();
        exits.sort();
        w.count(exits.len());
        for (to, text) in exits {
            w.i32(to);
            w.string(&text);
        }
    }
    if version >= 19 {
        w.string(&room.symbol);
    } else {
        w.i8(symbol_code(&room.symbol));
    }
    if version >= 21 {
        w.color(room.symbol_color);
    }

    let mut user_data = room.user_data.clone();
    if version < 21 {
        if room.hidden {
            user_data.insert(FALLBACK_HIDDEN.to_owned(), "true".to_owned());
        }
        if let Some(color) = room.symbol_color {
            user_data.insert(FALLBACK_SYMBOL_COLOR.to_owned(), color.hex_rgb());
        }
    }
    if version < 19 && !room.symbol.is_empty() {
        user_data.insert(FALLBACK_SYMBOL.to_owned(), room.symbol.clone());
    }
    match room.border_color {
        Some(color) => user_data.insert(ROOM_UI_BORDERCOLOR.to_owned(), color.hex_argb()),
        None => user_data.remove(ROOM_UI_BORDERCOLOR),
    };
    if room.border_thickness > 0 {
        user_data.insert(ROOM_UI_BORDERTHICKNESS.to_owned(), room.border_thickness.to_string());
    } else {
        user_data.remove(ROOM_UI_BORDERTHICKNESS);
    }
    w.string_map(&user_data);

    let lines = &room.custom_lines;
    let key = |k: &str| {
        if version >= 20 {
            k.to_owned()
        } else {
            line_key_to_old(k)
        }
    };
    w.count(lines.len());
    for (k, line) in lines {
        w.string(&key(k));
        w.count(line.points.len());
        for p in &line.points {
            w.point(*p);
        }
    }
    w.count(lines.len());
    for (k, line) in lines {
        w.string(&key(k));
        w.bool(line.arrow);
    }
    w.count(lines.len());
    for (k, line) in lines {
        w.string(&key(k));
        if version >= 20 {
            w.color(Some(line.color));
        } else {
            w.int_list([line.color.r as i32, line.color.g as i32, line.color.b as i32].iter());
        }
    }
    w.count(lines.len());
    for (k, line) in lines {
        w.string(&key(k));
        if version >= 20 {
            w.i32(pen_of(line.style));
        } else {
            w.string(old_style_name(line.style));
        }
    }
    if version >= 21 {
        w.count(room.special_exit_locks.len());
        for cmd in &room.special_exit_locks {
            w.string(cmd);
        }
    }
    w.int_list(room.exit_locks.iter());
    w.int_list(room.exit_stubs.iter());
    w.string_int_map(&room.exit_weights);
    w.string_int_map(&room.doors);
}

/// The map as a file of format `version`, 0 for the map's own
/// [`Map::save_version`] (`TMap::serialize`).
pub fn save(map: &Map, version: i32) -> Result<Vec<u8>, String> {
    if version > MAX_MAP_VERSION {
        return Err(format!(
            "the map format version {version} asked for is higher than the highest this client writes ({MAX_MAP_VERSION})"
        ));
    }
    if version != 0 && version < MIN_SAVE_MAP_VERSION {
        return Err(format!(
            "the map format version {version} asked for is lower than the lowest this client writes ({MIN_SAVE_MAP_VERSION})"
        ));
    }
    let version = if version == 0 { map.save_version } else { version };
    let db = &map.rooms;
    let mut w = Writer::new();
    w.i32(version);
    w.int_map(&map.env_colors);
    w.count(db.area_names().len());
    for (id, name) in db.area_names() {
        w.i32(*id);
        w.string(name);
    }
    w.count(map.custom_env_colors.len());
    for (id, color) in &map.custom_env_colors {
        w.i32(*id);
        w.color(Some(*color));
    }
    let hashes: BTreeMap<&String, &i32> = db.room_hashes().iter().collect();
    w.count(hashes.len());
    for (hash, id) in hashes {
        w.string(hash);
        w.i32(*id);
    }
    if version < 19 {
        let mut user_data = map.user_data.clone();
        user_data.insert(FALLBACK_SYMBOL_FONT.to_owned(), map.symbol_font.to_description());
        user_data.insert(FALLBACK_SYMBOL_FONT_FUDGE.to_owned(), qt_number(map.symbol_font_fudge));
        user_data.insert(FALLBACK_ONLY_SYMBOL_FONT.to_owned(), map.only_symbol_font.to_string());
        w.string_map(&user_data);
    } else {
        w.string_map(&map.user_data);
        w.font(&map.symbol_font);
        w.f64(map.symbol_font_fudge);
        w.bool(map.only_symbol_font);
    }

    w.count(db.areas().len());
    for (id, area) in db.areas() {
        write_area(&mut w, *id, area, version);
    }

    if version >= 18 {
        let mut player_rooms = map.other_player_rooms.clone();
        if let Some(room) = map.player_room {
            player_rooms.insert(map.profile_name.clone(), room);
        }
        w.string_int_map(&player_rooms);
    } else {
        w.i32(map.player_room.unwrap_or(0));
    }

    if version < 21 {
        let with_labels: Vec<(&i32, &Area)> = db
            .areas()
            .iter()
            .filter(|(_, a)| permanent_labels(a).next().is_some())
            .collect();
        w.count(with_labels.len());
        for (id, area) in with_labels {
            w.count(permanent_labels(area).count());
            w.i32(*id);
            for (label_id, label) in permanent_labels(area) {
                write_label(&mut w, *label_id, label, version);
            }
        }
    }

    let mut rooms: Vec<&Room> = db.rooms().values().collect();
    rooms.sort_by_key(|r| r.id);
    for room in rooms {
        write_room(&mut w, room, version);
    }
    Ok(w.into_bytes())
}

/// Writes the map to `path` through a temporary file beside it, so a
/// failed save leaves an older file alone; then the map counts as saved.
pub fn save_file(map: &mut Map, path: &Path, version: i32) -> Result<(), String> {
    // The loaders refuse more than this, and the older file is still good.
    if map.rooms.rooms().len() > MAX_ROOM_RECORDS {
        return Err(format!(
            "the map has more than {MAX_ROOM_RECORDS} rooms, so Mist could not open it again"
        ));
    }
    if map.rooms.areas().len() > MAX_AREAS + 1 {
        return Err(format!(
            "the map has more than {MAX_AREAS} areas, so Mist could not open it again"
        ));
    }
    let data = save(map, version)?;
    if data.len() > MAX_BINARY_BYTES {
        return Err(too_large(MAX_BINARY_BYTES).to_string());
    }
    replace(path, &data).map_err(|e| format!("unable to write the map file \"{}\": {e}", path.display()))?;
    map.rooms.unsaved = false;
    Ok(())
}

/// Writes a file through a temporary one beside it. A failure leaves an older file alone.
pub(super) fn replace(path: &Path, data: &[u8]) -> std::io::Result<()> {
    // Two programs may save the same file at once.
    let mut partial = path.as_os_str().to_owned();
    partial.push(format!(".{}.part", std::process::id()));
    let partial = Path::new(&partial);
    let written = std::fs::write(partial, data).and_then(|()| std::fs::rename(partial, path));
    if written.is_err() {
        let _ = std::fs::remove_file(partial);
    }
    written
}

/// Mudlet: `Host::saveMapFile()`. An empty `location` stands for
/// `map/<timestamp>map.dat` in the profile directory, whose `map`
/// directory is made when missing; Mudlet's `timestamp` is the local time
/// as `yyyy-MM-dd#HH-mm-ss`. Gives the file that was written.
pub fn save_to(map: &mut Map, location: &str, timestamp: &str, version: i32) -> Result<PathBuf, String> {
    let path = if location.is_empty() {
        let Some(dir) = &map.profile_dir else {
            return Err("no profile directory to save the map in".to_owned());
        };
        dir.join("map").join(format!("{timestamp}map.dat"))
    } else {
        resolve(map, location)
    };
    let mut own = None;
    if let Some(dir) = &map.profile_dir {
        let dir = dir.join("map");
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("unable to create the map directory \"{}\": {e}", dir.display()))?;
        if path == dir.join(AUTOSAVE) {
            own = Some(dir);
        }
    }
    let Some(dir) = own else {
        save_file(map, &path, version)?;
        return Ok(path);
    };
    if map.autosave.aside.is_none() && Stamp::of(&path) != map.autosave.known {
        map.autosave.aside = Some(free_name(&dir));
    }
    let path = map.autosave.aside.clone().unwrap_or(path);
    save_file(map, &path, version)?;
    if map.autosave.aside.is_none() {
        map.autosave.known = Stamp::of(&path);
    }
    Ok(path)
}

/// The file in the profile's `map` directory that a session keeps its map in.
pub const AUTOSAVE: &str = "autosave.dat";

/// What a session knows of [`AUTOSAVE`]. Another session of the same profile
/// may write it too. The one that finds a file it does not know leaves it
/// alone and saves under a name of its own from then on.
#[derive(Clone, Debug, Default)]
pub struct Autosave {
    known: Option<Stamp>,
    aside: Option<PathBuf>,
}

impl Autosave {
    /// The file this session saves to instead.
    pub fn aside(&self) -> Option<&Path> {
        self.aside.as_deref()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Stamp(Option<std::time::SystemTime>, u64);

impl Stamp {
    fn of(path: &Path) -> Option<Stamp> {
        let meta = path.metadata().ok()?;
        Some(Stamp(meta.modified().ok(), meta.len()))
    }
}

/// `autosave-2.dat` or the next number that no file has.
fn free_name(dir: &Path) -> PathBuf {
    (2u32..)
        .map(|n| dir.join(format!("autosave-{n}.dat")))
        .find(|path| path.symlink_metadata().is_err())
        .unwrap()
}

/// The session has seen the present [`AUTOSAVE`] and may replace it.
pub fn know_autosave(map: &mut Map) {
    let Some(dir) = &map.profile_dir else { return };
    map.autosave.known = Stamp::of(&dir.join("map").join(AUTOSAVE));
}

/// Moves an [`AUTOSAVE`] that cannot be read out of the way of the next save.
/// When that fails, the session saves under another name.
pub fn set_autosave_aside(map: &mut Map, path: &Path) -> std::io::Result<PathBuf> {
    map.autosave.known = None;
    let to = free_name(path.parent().unwrap_or(Path::new("")));
    std::fs::rename(path, &to)?;
    Ok(to)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A file with the chunk structure of a PNG, which is all the reader looks at.
    pub(crate) fn png() -> Vec<u8> {
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend_from_slice(&[0, 0, 0, 2, b'I', b'D', b'A', b'T', 7, 7, 1, 2, 3, 4]);
        png.extend_from_slice(&[0, 0, 0, 0, b'I', b'E', b'N', b'D', 1, 2, 3, 4]);
        png
    }

    pub(crate) fn sample() -> Map {
        let mut map = Map::new();
        map.profile_name = "me".to_owned();
        map.user_data.insert("author".to_owned(), "someone".to_owned());
        map.env_colors.insert(1, 3);
        map.env_colors.insert(270, 12);
        map.custom_env_colors.insert(270, Color::rgb(10, 20, 30));
        map.other_player_rooms.insert("other".to_owned(), 2);
        map.player_room = Some(1);
        map.symbol_font = QFont::new("DejaVu Sans Mono", 14.0);
        map.symbol_font_fudge = 0.75;
        map.only_symbol_font = true;
        map.symbol_font.style_strategy = symbol_font_style_strategy(true);

        let db = &mut map.rooms;
        assert!(db.add_area_with_name(1, "Town"));
        assert!(db.add_area_with_name(2, "Sewer"));
        assert!(db.add_area_with_name(5, "Empty"));
        for id in [1, 2, 3, 40] {
            assert!(db.add_room(id));
        }
        db.set_room_area(1, 1);
        db.set_room_area(2, 1);
        db.set_room_area(3, 2);
        db.set_room_area(40, 2);
        db.set_room_coordinates(1, 0, 0, 0);
        db.set_room_coordinates(2, 0, 2, 0);
        db.set_room_coordinates(3, 5, -3, -1);
        db.set_room_coordinates(40, 7, -3, -1);
        assert!(db.set_exit(1, 2, DIR_NORTH));
        assert!(db.set_exit(2, 1, DIR_SOUTH));
        assert!(db.set_exit(2, 3, DIR_DOWN));
        assert!(db.set_exit(3, 40, DIR_EAST));
        assert!(db.set_special_exit(1, 3, "open grate"));
        assert!(db.set_special_exit(3, 1, "climb"));
        db.set_special_exit_lock(1, "open grate", true);
        db.set_exit_lock(2, DIR_DOWN, true);
        db.set_exit_stub(40, DIR_WEST, true);
        db.set_exit_stub(40, DIR_OUT, true);
        db.set_room_weight(3, 7);
        db.set_exit_weight(1, "n", 4);
        db.set_exit_weight(1, "open grate", 9);
        db.set_door(1, "n", 2);
        db.set_door(3, "climb", 3);
        db.set_room_locked(40, true);
        db.set_room_hash(2, "hash-of-2");
        let line = CustomLine {
            points: vec![(0.5, 1.5), (2.0, -3.25)],
            color: Color::rgb(1, 2, 3),
            style: LineStyle::DashDot,
            arrow: true,
        };
        assert!(db.set_custom_line(1, "n", Some(line.clone())));
        assert!(db.set_custom_line(
            1,
            "open grate",
            Some(CustomLine {
                style: LineStyle::Dot,
                arrow: false,
                ..line
            })
        ));
        {
            let room = db.room_mut(1).unwrap();
            room.name = "Market \u{2603} square".to_owned();
            room.environment = 270;
            room.symbol = "\u{2603}".to_owned();
            room.symbol_color = Some(Color::rgb(200, 100, 50));
            room.border_color = Some(Color::rgb(9, 8, 7));
            room.border_thickness = 3;
            room.user_data.insert("note".to_owned(), "shop here".to_owned());
        }
        {
            let room = db.room_mut(3).unwrap();
            room.name = "Drain".to_owned();
            room.symbol = "D".to_owned();
            room.hidden = true;
        }
        db.set_2d_map_zoom(1, 12.5);
        db.set_grid_mode(2, true);
        db.set_area_parent(2, Some(1));
        {
            let area = db.area_mut(1).unwrap();
            area.user_data.insert("climate".to_owned(), "wet".to_owned());
            area.labels.insert(
                0,
                MapLabel {
                    pos: (1.5, -2.5, 0.0),
                    size: (4.0, 1.25),
                    text: "Town".to_owned(),
                    fg_color: Color::rgb(255, 255, 0),
                    bg_color: Color::rgb(0, 0, 80),
                    outline_color: Color::rgb(5, 6, 7),
                    font: "Serif|20|700|0".to_owned(),
                    pix: png(),
                    highlight: false,
                    show_on_top: true,
                    no_scaling: true,
                    ..MapLabel::default()
                },
            );
            area.labels.insert(
                3,
                MapLabel {
                    text: "gone".to_owned(),
                    temporary: true,
                    ..MapLabel::default()
                },
            );
        }
        map
    }

    /// Names the first difference, as a failed `assert_eq!` prints both files.
    pub(crate) fn same_bytes(left: &[u8], right: &[u8], what: &str) {
        if left != right {
            let at = left
                .iter()
                .zip(right)
                .position(|(a, b)| a != b)
                .unwrap_or(left.len().min(right.len()));
            let end = |d: &[u8]| {
                String::from_utf8_lossy(&d[at.saturating_sub(40).min(d.len())..(at + 40).min(d.len())])
                    .replace('\0', "")
            };
            panic!(
                "{what}: lengths {} and {}, first difference at {at}: {:?} / {:?}",
                left.len(),
                right.len(),
                end(left),
                end(right)
            );
        }
    }

    fn reloaded(data: &[u8]) -> (Map, LoadReport) {
        let mut map = Map::new();
        map.profile_name = "me".to_owned();
        let report = load(&mut map, data).expect("loads");
        (map, report)
    }

    #[test]
    fn embedded_zero_in_room_names_survives_binary_resave() {
        let mut map = sample();
        map.rooms.room_mut(1).unwrap().name = "prefix\0after".into();
        let (restored, _) = reloaded(&save(&map, 0).unwrap());
        let saved = save(&restored, 0).unwrap();
        let expected: Vec<_> = "prefix\0after".encode_utf16().flat_map(u16::to_be_bytes).collect();
        assert!(saved.windows(expected.len()).any(|v| v == expected));
    }

    #[test]
    fn area_extent_spans_the_full_coordinate_range() {
        let mut map = sample();
        assert!(map.rooms.set_room_coordinates(1, i32::MIN, 0, 0));
        assert!(map.rooms.set_room_coordinates(2, i32::MAX, 0, 0));
        let (copy, _) = reloaded(&save(&map, 0).unwrap());
        assert_eq!(copy.rooms.room(1).unwrap().x(), i32::MIN);
        assert_eq!(copy.rooms.room(2).unwrap().x(), i32::MAX);
    }

    #[test]
    fn round_trip_every_version() {
        let original = sample();
        let reference = save(&original, 20).unwrap();
        for version in MIN_SAVE_MAP_VERSION..=MAX_MAP_VERSION {
            let data = save(&original, version).unwrap();
            assert_eq!(&data[..4], &version.to_be_bytes());
            let (map, report) = reloaded(&data);
            assert_eq!(report.version, version);
            assert_eq!(report.messages, Vec::<String>::new(), "version {version}");
            assert_eq!(map.version, version);
            assert_eq!(map.save_version, DEFAULT_MAP_VERSION);
            same_bytes(
                &save(&map, version).unwrap(),
                &data,
                &format!("second save, version {version}"),
            );
            if version >= 18 {
                same_bytes(
                    &save(&map, 20).unwrap(),
                    &reference,
                    &format!("content after version {version}"),
                );
            } else {
                // Format 17 holds the room of one profile only.
                assert!(map.other_player_rooms.is_empty());
                let mut expected = sample();
                expected.other_player_rooms.clear();
                same_bytes(
                    &save(&map, 20).unwrap(),
                    &save(&expected, 20).unwrap(),
                    "content after version 17",
                );
            }
        }
    }

    #[test]
    fn loaded_map_has_the_saved_content() {
        let (map, _) = reloaded(&save(&sample(), 0).unwrap());
        assert_eq!(map.version, 20);
        assert_eq!(map.player_room, Some(1));
        assert_eq!(map.other_player_rooms.get("other"), Some(&2));
        assert!(!map.other_player_rooms.contains_key("me"));
        assert_eq!(map.user_data.get("author").map(String::as_str), Some("someone"));
        assert_eq!(map.env_colors.get(&270), Some(&12));
        assert_eq!(map.custom_env_colors.get(&270), Some(&Color::rgb(10, 20, 30)));
        assert_eq!(map.symbol_font.family, "DejaVu Sans Mono");
        assert_eq!(map.symbol_font_fudge, 0.75);
        assert!(map.only_symbol_font);

        let db = &map.rooms;
        assert!(!db.unsaved);
        assert_eq!(db.room_count(), 4);
        assert_eq!(db.area_names().get(&2).map(String::as_str), Some("Sewer"));
        assert!(db.areas().contains_key(&5));
        assert_eq!(
            db.area(1).unwrap().rooms().iter().copied().collect::<Vec<_>>(),
            vec![1, 2]
        );
        assert_eq!(
            db.area(2).unwrap().rooms().iter().copied().collect::<Vec<_>>(),
            vec![3, 40]
        );
        assert_eq!(db.area_parent(2), Some(1));
        assert!(db.area(1).unwrap().is_zone);
        assert!(db.area(2).unwrap().grid_mode);
        assert_eq!(db.get_2d_map_zoom(1), 12.5);
        assert_eq!(db.room_by_hash("hash-of-2"), Some(2));
        assert_eq!(db.entrances(3), vec![1, 2]);

        let room = db.room(1).unwrap();
        assert_eq!(room.name, "Market \u{2603} square");
        assert_eq!((room.x(), room.y(), room.z()), (0, 0, 0));
        assert_eq!(room.exit(DIR_NORTH), 2);
        assert_eq!(room.exit(DIR_SOUTH), -1);
        assert_eq!(room.special_exits().get("open grate"), Some(&3));
        assert!(room.has_special_exit_lock("open grate"));
        assert_eq!(room.exit_weight("open grate"), 9);
        assert_eq!(room.door("n"), 2);
        assert_eq!(room.environment, 270);
        assert_eq!(room.symbol, "\u{2603}");
        assert_eq!(room.symbol_color, Some(Color::rgb(200, 100, 50)));
        assert_eq!(room.border_color, Some(Color::rgb(9, 8, 7)));
        assert_eq!(room.border_thickness, 3);
        assert_eq!(room.user_data.get("note").map(String::as_str), Some("shop here"));
        let line = &room.custom_lines()["n"];
        assert_eq!(line.points, vec![(0.5, 1.5), (2.0, -3.25)]);
        assert_eq!(
            (line.color, line.style, line.arrow),
            (Color::rgb(1, 2, 3), LineStyle::DashDot, true)
        );
        assert_eq!(room.custom_lines()["open grate"].style, LineStyle::Dot);

        assert!(db.room(2).unwrap().has_exit_lock(DIR_DOWN));
        let room = db.room(3).unwrap();
        assert!(room.hidden);
        assert_eq!((room.x(), room.y(), room.z()), (5, -3, -1));
        assert_eq!(room.weight(), 7);
        assert_eq!(room.door("climb"), 3);
        let room = db.room(40).unwrap();
        assert!(room.is_locked());
        assert_eq!(room.exit_stubs(), &[DIR_WEST, DIR_OUT]);

        let labels = &db.area(1).unwrap().labels;
        assert_eq!(labels.len(), 1, "temporary labels are not saved");
        let label = &labels[&0];
        assert_eq!(label.text, "Town");
        assert_eq!(label.pos, (1.5, -2.5, 0.0));
        assert_eq!(label.size, (4.0, 1.25));
        assert_eq!(label.fg_color, Color::rgb(255, 255, 0));
        assert_eq!(label.outline_color, Color::rgb(5, 6, 7));
        assert_eq!(label.font, "Serif|20|700|0");
        assert_eq!(label.pix, png());
        assert!(label.show_on_top && label.no_scaling && !label.highlight);
        assert!(!db.area(1).unwrap().user_data.keys().any(|k| k.starts_with("system.")));
        assert!(!map.user_data.keys().any(|k| k.starts_with("system.")));
    }

    #[test]
    fn loading_audits_the_map() {
        let mut map = Map::new();
        map.profile_name = "me".to_owned();
        assert!(map.rooms.add_area_with_name(1, "Town"));
        let mut room = Room::new(0);
        room.area = 1;
        room.exits[(DIR_NORTH - 1) as usize] = -3;
        room.exits[(DIR_SOUTH - 1) as usize] = 40;
        assert!(map.rooms.add_room_with(1, room, true));
        let mut room = Room::new(0);
        room.area = 1;
        map.rooms.restore_single_room(-3, room);
        map.player_room = Some(-3);
        map.other_player_rooms.insert("other".to_owned(), -3);
        map.other_player_rooms.insert("nowhere".to_owned(), 0);

        let (map, report) = reloaded(&save(&map, 20).unwrap());
        assert!(map.rooms.room(-3).is_none());
        let room = map.rooms.room(1).unwrap();
        assert_eq!(room.exits[(DIR_NORTH - 1) as usize], 2);
        assert_eq!(room.exits[(DIR_SOUTH - 1) as usize], -1);
        assert_eq!(room.exit_stubs, vec![DIR_SOUTH]);
        assert_eq!(map.rooms.room(2).unwrap().user_data["audit.remapped_id"], "-3");
        assert_eq!(map.rooms.entrances(2), vec![1]);
        assert_eq!(map.player_room, Some(2));
        assert_eq!(map.other_player_rooms["other"], 2);
        assert_eq!(map.other_player_rooms["nowhere"], 0);
        assert!(
            report.messages.iter().any(|m| m.starts_with("Room id: -3: [ INFO ]")),
            "{:#?}",
            report.messages
        );
        assert!(!map.rooms.unsaved);

        // What the audit repaired stays repaired.
        let (_, report) = reloaded(&save(&map, 20).unwrap());
        assert_eq!(report.messages, Vec::<String>::new());
    }

    #[test]
    fn map_limit_sparse_binary_preserves_active_map() {
        let file = tempfile::NamedTempFile::new().unwrap();
        file.as_file().set_len(65_537).unwrap();
        let mut map = sample();
        let before = save(&map, 20).unwrap();
        let generation = map.rooms.map_generation();
        let error = load_file_limited(&mut map, file.path(), 65_536).unwrap_err();
        assert!(matches!(error, LoadError::Io(ref e) if e.kind() == std::io::ErrorKind::InvalidData));
        assert_eq!(save(&map, 20).unwrap(), before);
        assert_eq!(map.rooms.map_generation(), generation);
        std::fs::write(file.path(), &before).unwrap();
        load_file_limited(&mut map, file.path(), before.len()).unwrap();
    }

    #[test]
    fn map_limit_binary_room_count_preserves_active_map() {
        let data = save(&sample(), 20).unwrap();
        let mut map = Map::new();
        map.rooms.add_room(77);
        let generation = map.rooms.map_generation();
        assert!(load_with_room_limit(&mut map, &data, 3)
            .unwrap_err()
            .to_string()
            .contains("3 room records"));
        assert!(map.rooms.room(77).is_some());
        assert_eq!(map.rooms.map_generation(), generation);
        load_with_room_limit(&mut map, &data, 4).unwrap();
        assert_eq!(map.rooms.room_count(), 4);
    }

    #[test]
    fn map_limit_binary_area_count_preserves_active_map() {
        let count = MAX_AREAS as i32 + 2;
        // Version 20: no environments, then the names of the areas.
        let mut names = Vec::new();
        for n in [20, 0, count] {
            names.extend(n.to_be_bytes());
        }
        for id in 1..=count {
            names.extend(id.to_be_bytes());
            names.extend(u32::MAX.to_be_bytes());
        }
        // The areas themselves, in a file that gives none a name.
        let mut areas = Vec::new();
        for n in [14, 0, 0, 0, 0, count] {
            areas.extend(n.to_be_bytes());
        }
        for data in [names, areas] {
            let mut map = Map::new();
            map.rooms.add_room(77);
            let error = load(&mut map, &data).unwrap_err().to_string();
            assert!(error.contains("10000 areas"), "{error}");
            assert!(map.rooms.room(77).is_some());
        }
        // The most areas a map can have load again.
        let mut map = Map::new();
        for id in 1..=MAX_AREAS as i32 {
            assert!(map.rooms.add_area_with_name(id, &format!("Area {id}")));
        }
        let (map, _) = reloaded(&save(&map, 20).unwrap());
        assert_eq!(map.rooms.area_names().len(), MAX_AREAS + 1);
    }

    #[test]
    fn damaged_file_leaves_the_map_alone() {
        let data = save(&sample(), 20).unwrap();
        let mut map = Map::new();
        map.rooms.add_room(77);
        map.user_data.insert("keep".to_owned(), "me".to_owned());
        let generation = map.rooms.map_generation();
        for cut in [5, data.len() / 3, data.len() / 2, data.len() - 1] {
            assert!(
                matches!(load(&mut map, &data[..cut]), Err(LoadError::Damaged)),
                "cut at {cut}"
            );
            assert!(map.rooms.room(77).is_some());
            assert_eq!(map.rooms.room_count(), 1);
            assert_eq!(map.user_data.len(), 1);
            assert_eq!(map.version, DEFAULT_MAP_VERSION);
            assert_eq!(map.rooms.map_generation(), generation);
        }
        load(&mut map, &data).unwrap();
        assert!(map.rooms.room(77).is_none());
        assert_ne!(map.rooms.map_generation(), generation);
    }

    #[test]
    fn version_limits() {
        let mut map = Map::new();
        assert!(matches!(load(&mut map, &[]), Err(LoadError::NotAMap { version: 0 })));
        assert!(matches!(
            load(&mut map, b"<?xml version"),
            Err(LoadError::NotAMap { .. })
        ));
        assert!(matches!(
            load(&mut map, &21i32.to_be_bytes()),
            Err(LoadError::TooNew { version: 21, max: 20 })
        ));
        assert!(matches!(
            load(&mut map, &128i32.to_be_bytes()),
            Err(LoadError::NotAMap { version: 128 })
        ));
        assert!(save(&map, 16).is_err());
        assert!(save(&map, 21).is_err());
        assert_eq!(&save(&map, 0).unwrap()[..4], &20i32.to_be_bytes());
        map.save_version = 18;
        assert_eq!(&save(&map, 0).unwrap()[..4], &18i32.to_be_bytes());
    }

    #[test]
    fn qt_number_matches_qstring_number() {
        for (v, text) in [
            (1.0, "1"),
            (0.75, "0.75"),
            (12.5, "12.5"),
            (1.0 / 3.0, "0.333333"),
            (123456.0, "123456"),
            (1234567.0, "1.23457e+06"),
            (0.0001, "0.0001"),
            (0.00001234, "1.234e-05"),
            (-2.5, "-2.5"),
            (0.0, "0"),
        ] {
            assert_eq!(qt_number(v), text);
        }
    }

    #[test]
    fn stored_json_reports_skipped_candidates_and_failed_search_is_transactional() {
        use std::time::{Duration, UNIX_EPOCH};

        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("map");
        std::fs::create_dir(&dir).unwrap();
        let store = |name: &str, bytes: &[u8], seconds: u64| {
            let path = dir.join(name);
            std::fs::write(&path, bytes).unwrap();
            std::fs::File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_modified(UNIX_EPOCH + Duration::from_secs(1_700_000_000 + seconds))
                .unwrap();
        };
        store("recent.JsOn", br#"{"formatVersion":2}"#, 30);
        store("truncated.DAT", &20i32.to_be_bytes(), 20);
        store("ignored.xml", b"<map/>", 60);
        std::fs::create_dir(dir.join("folder.json")).unwrap();

        let mut map = sample();
        map.profile_dir = Some(temp.path().to_owned());
        let before = save(&map, 20).unwrap();
        assert!(matches!(load_from(&mut map, ""), Err(LoadError::Damaged)));
        assert!(map.rooms.unsaved);
        same_bytes(&before, &save(&map, 20).unwrap(), "failed restore");

        store(
            "older.JSON",
            br#"{"formatVersion":1,"areas":[],"userData":{"source":"stored"}}"#,
            10,
        );
        let report = load_from(&mut map, "").unwrap();
        assert!(report.messages[0].contains("recent.JsOn"));
        assert!(report.messages[0].contains("invalid format version"));
        assert!(report.messages[1].contains("truncated.DAT"));
        assert_eq!(map.user_data["source"], "stored");
        assert!(!map.rooms.unsaved);
    }

    #[test]
    fn save_file_replaces_the_file_and_marks_the_map_saved() {
        let dir = std::env::temp_dir().join(format!("mud-core-mapfile-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("map.dat");
        std::fs::write(&path, b"old").unwrap();
        let mut map = sample();
        assert!(map.rooms.unsaved);
        save_file(&mut map, &path, 0).unwrap();
        assert!(!map.rooms.unsaved);
        assert!(!dir.join("map.dat.part").exists());
        let mut back = Map::new();
        back.profile_name = "me".to_owned();
        load_file(&mut back, &path).unwrap();
        same_bytes(&save(&back, 20).unwrap(), &save(&map, 20).unwrap(), "saved file");
        assert!(matches!(
            load_file(&mut back, &dir.join("missing.dat")),
            Err(LoadError::Io(_))
        ));
        assert!(save_file(&mut map, &dir.join("no-such-dir").join("map.dat"), 0).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_map_too_large_to_open_again_is_not_saved_over_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("map.dat");
        let mut map = Map::new();
        map.rooms.add_area_named("Sea");
        for id in 1..=MAX_ROOM_RECORDS as i32 {
            assert!(map.rooms.add_room(id));
        }
        save_file(&mut map, &path, 0).unwrap();
        let good = std::fs::read(&path).unwrap();
        assert!(map.rooms.add_room(MAX_ROOM_RECORDS as i32 + 1));
        map.rooms.unsaved = true;
        let error = save_file(&mut map, &path, 0).unwrap_err();
        assert!(error.contains("100000 rooms"), "{error}");
        assert!(map.rooms.unsaved);
        assert!(std::fs::read(&path).unwrap() == good);
        load_file(&mut Map::new(), &path).unwrap();
    }

    #[test]
    fn sessions_of_one_profile_do_not_replace_each_others_autosave() {
        let temp = tempfile::tempdir().unwrap();
        let session = || {
            let mut map = sample();
            map.profile_dir = Some(temp.path().to_owned());
            know_autosave(&mut map);
            map
        };
        let dir = temp.path().join("map");
        let (mut first, mut second, mut third) = (session(), session(), session());
        let save = |map: &mut Map| save_to(map, "map/autosave.dat", "", 0).unwrap();
        assert_eq!(save(&mut first), dir.join(AUTOSAVE));
        assert_eq!(save(&mut first), dir.join(AUTOSAVE), "its own file");
        let kept = std::fs::read(dir.join(AUTOSAVE)).unwrap();
        second.user_data.insert("who".into(), "second".into());
        assert_eq!(save(&mut second), dir.join("autosave-2.dat"));
        assert_eq!(
            save(&mut second),
            dir.join("autosave-2.dat"),
            "one file for each session"
        );
        assert_eq!(save(&mut third), dir.join("autosave-3.dat"));
        assert_eq!(std::fs::read(dir.join(AUTOSAVE)).unwrap(), kept);
        assert_eq!(save(&mut session()), dir.join(AUTOSAVE), "a later session has seen it");
    }

    /// Reads the Mudlet map files named in `MUD_CORE_REAL_MAPS` (paths
    /// separated by `:`), which stay outside the repository. A re-saved
    /// file has the size of Mudlet's but not its bytes: Mudlet writes rooms
    /// and room sets in the order of its hash tables.
    #[test]
    fn real_mudlet_maps() {
        let Ok(paths) = std::env::var("MUD_CORE_REAL_MAPS") else {
            return;
        };
        for path in paths.split(':').filter(|p| !p.is_empty()) {
            let data = std::fs::read(path).unwrap();
            let mut map = Map::new();
            let report = load(&mut map, &data).unwrap_or_else(|e| panic!("{path}: {e}"));
            let saved = save(&map, report.version).unwrap();
            let mut again = Map::new();
            let second = load(&mut again, &saved).unwrap_or_else(|e| panic!("{path} (re-saved): {e}"));
            assert_eq!(second.messages, Vec::<String>::new(), "{path}");
            same_bytes(&save(&again, report.version).unwrap(), &saved, path);
            assert_eq!(again.rooms.room_count(), map.rooms.room_count());
            assert_eq!(saved.len(), data.len(), "{path}");
            eprintln!(
                "{path}: v{} {} rooms {} areas, {} -> {} bytes, messages {:?}",
                report.version,
                map.rooms.room_count(),
                map.rooms.areas().len(),
                data.len(),
                saved.len(),
                report.messages
            );
        }
    }
}
