// Ported from Mudlet src/TRoom.cpp, src/TArea.cpp, src/TRoomDB.cpp,
// src/TMap.h (direction tables) at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2014 by Ahmed Charles, 2014-2023,
// 2025 by Stephen Lyons, 2025 by Lecker Kebap. GPL-2.0-or-later upstream;
// this port GPL-3.0-or-later.

//! Map data model: rooms, areas and the room database.
//! Ported from Mudlet's `TRoom`, `TArea`, `TRoomDB` and the direction
//! tables in `TMap.h`.
//!
//! Ownership differs from Mudlet: [`RoomDB`] owns every [`Room`] and
//! [`Area`], and anything that touches more than one of them is a `RoomDB`
//! method. What Mudlet reports to `TMap` (unsaved flag, route graph
//! invalidation, error log, events) is collected on the `RoomDB`.

pub mod area;
pub mod environment;
mod export;
pub mod file;
pub mod graph;
pub mod json;
mod label_image;
mod label_png;
pub mod look;
pub mod models;
pub mod overlay;
pub mod path;
pub mod qdatastream;
pub mod room;
pub mod room_db;
pub mod shaders;
pub mod tmap;
pub mod xml;

pub use area::{Area, MapLabel};
pub use label_image::label_image;
pub use label_png::{valid_icon_png, valid_label_png, MAX_LABEL_PNG_BYTES};
pub use path::{PathFinder, Route};
pub use room::{CustomLine, LineStyle, Room};
pub use room_db::{AreaListEntry, AreaParentResult, AuditReport, MapEvent, RoomDB};
pub use tmap::{Map, MapAction, MapMenu, DEFAULT_MAP_VERSION, MAX_MAP_VERSION, MIN_SAVE_MAP_VERSION};

pub const DIR_NORTH: i32 = 1;
pub const DIR_NORTHEAST: i32 = 2;
pub const DIR_NORTHWEST: i32 = 3;
pub const DIR_EAST: i32 = 4;
pub const DIR_WEST: i32 = 5;
pub const DIR_SOUTH: i32 = 6;
pub const DIR_SOUTHEAST: i32 = 7;
pub const DIR_SOUTHWEST: i32 = 8;
pub const DIR_UP: i32 = 9;
pub const DIR_DOWN: i32 = 10;
pub const DIR_IN: i32 = 11;
pub const DIR_OUT: i32 = 12;
pub const DIR_OTHER: i32 = 13;

/// Default and minimum zoom of the 2D map (`TMap::scmDefaultXYZoom`,
/// `scmMinXYZoom`).
pub const DEFAULT_XY_ZOOM: f64 = 20.0;
pub const MIN_XY_ZOOM: f64 = 3.0;

pub const DEFAULT_AREA_NAME: &str = "Default Area";
pub const UNNAMED_AREA_NAME: &str = "Unnamed Area";

const SHORT: [&str; 12] = ["n", "ne", "nw", "e", "w", "s", "se", "sw", "up", "down", "in", "out"];
const LONG: [&str; 12] = [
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
const REVERSE: [i32; 12] = [
    DIR_SOUTH,
    DIR_SOUTHWEST,
    DIR_SOUTHEAST,
    DIR_WEST,
    DIR_EAST,
    DIR_NORTH,
    DIR_NORTHWEST,
    DIR_NORTHEAST,
    DIR_DOWN,
    DIR_UP,
    DIR_OUT,
    DIR_IN,
];

/// True for the twelve normal exit directions.
pub fn is_normal_dir(dir: i32) -> bool {
    (DIR_NORTH..=DIR_OUT).contains(&dir)
}

/// "n", "ne", … ; `None` outside the twelve normal directions.
pub fn dir_code_to_short_string(dir: i32) -> Option<&'static str> {
    is_normal_dir(dir).then(|| SHORT[(dir - 1) as usize])
}

/// "north", "northeast", … ; `None` outside the twelve normal directions.
pub fn dir_code_to_string(dir: i32) -> Option<&'static str> {
    is_normal_dir(dir).then(|| LONG[(dir - 1) as usize])
}

/// Long direction name to code; anything else is [`DIR_OTHER`].
pub fn string_to_dir_code(s: &str) -> i32 {
    LONG.iter().position(|l| *l == s).map_or(DIR_OTHER, |i| i as i32 + 1)
}

/// Short direction name ("n", "up") to code.
pub fn short_string_to_dir_code(s: &str) -> Option<i32> {
    SHORT.iter().position(|l| *l == s).map(|i| i as i32 + 1)
}

pub fn reverse_dir(dir: i32) -> Option<i32> {
    is_normal_dir(dir).then(|| REVERSE[(dir - 1) as usize])
}

/// Step in map coordinates for a direction (y grows to the south, as in
/// `TMap::scmUnitVectors`); in/out have none.
pub fn unit_vector(dir: i32) -> Option<(i32, i32, i32)> {
    Some(match dir {
        DIR_NORTH => (0, -1, 0),
        DIR_NORTHEAST => (1, -1, 0),
        DIR_NORTHWEST => (-1, -1, 0),
        DIR_EAST => (1, 0, 0),
        DIR_WEST => (-1, 0, 0),
        DIR_SOUTH => (0, 1, 0),
        DIR_SOUTHEAST => (1, 1, 0),
        DIR_SOUTHWEST => (-1, 1, 0),
        DIR_UP => (0, 0, 1),
        DIR_DOWN => (0, 0, -1),
        _ => return None,
    })
}

/// `TRoomDB::getUserDataBool`: the first character decides.
pub fn user_data_bool(user_data: &std::collections::BTreeMap<String, String>, key: &str, default: bool) -> bool {
    match user_data.get(key).and_then(|v| v.chars().next()) {
        Some('y' | 'Y' | 't' | 'T' | '1') => true,
        Some('n' | 'N' | 'f' | 'F' | '0') => false,
        _ => default,
    }
}

pub fn set_user_data_bool(user_data: &mut std::collections::BTreeMap<String, String>, key: &str, value: bool) {
    user_data.insert(key.to_owned(), if value { "1" } else { "0" }.to_owned());
}

/// Room user data keys Mudlet's 2D map reads.
pub const ROOM_UI_SHOWNAME: &str = "room.ui_showName";
pub const ROOM_UI_NAMEPOS: &str = "room.ui_nameOffset";
pub const ROOM_UI_NAMEFONT: &str = "room.ui_nameFont";
pub const ROOM_UI_NAMESIZE: &str = "room.ui_nameSize";
pub const ROOM_UI_NAMECOLOR: &str = "room.ui_nameColor";
pub const ROOM_UI_BORDERCOLOR: &str = "room.ui_borderColor";
pub const ROOM_UI_BORDERTHICKNESS: &str = "room.ui_borderThickness";
