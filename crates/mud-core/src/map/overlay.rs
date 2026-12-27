//! Session-only markers and paths that scripts put on the map. Never saved.

use std::collections::BTreeMap;

pub const MAX_MARKERS: usize = 1000;
pub const MAX_PATHS: usize = 100;
pub const MAX_PATH_ROOMS: usize = 1000;
/// Across all paths, since every one is sent to the page again on each change.
pub const MAX_TOTAL_PATH_ROOMS: usize = 10_000;
pub const MAX_NAME_BYTES: usize = 128;
pub const MAX_LABEL_CHARS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    Room(i32),
    At { area: i32, x: i32, y: i32, z: i32 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Marker {
    pub place: Place,
    pub color: [u8; 4],
    /// Width in map units.
    pub size: f64,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MarkPath {
    pub rooms: Vec<i32>,
    pub color: [u8; 4],
    /// Line width in pixels on the flat maps.
    pub width: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Overlay {
    pub markers: BTreeMap<String, Marker>,
    pub paths: BTreeMap<String, MarkPath>,
}
