// Ported from Mudlet src/TArea.cpp, src/TAreaZLevelIndex.cpp,
// src/TAreaGridIndex.cpp, src/TAreaSpanIndex.cpp at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2014 by Ahmed Charles, 2014-2016,
// 2020-2023, 2025 by Stephen Lyons, 2025 by Lecker Kebap, 2026 by Mudlet
// Makers, 2026 by Vadim Peretokin. GPL-2.0-or-later upstream; this port
// GPL-3.0-or-later.

//! One area of the map. Ported from Mudlet's `TArea` (with the per-Z,
//! grid and span indexes of `TAreaZLevelIndex`, `TAreaGridIndex` and
//! `TAreaSpanIndex`).
//!
//! An area does not own rooms; methods that need them take the room table.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};

use super::room::Room;
use super::{dir_code_to_string, DEFAULT_XY_ZOOM, DIR_OTHER};
use super::{
    DIR_DOWN, DIR_EAST, DIR_IN, DIR_NORTH, DIR_NORTHEAST, DIR_NORTHWEST, DIR_OUT, DIR_SOUTH, DIR_SOUTHEAST,
    DIR_SOUTHWEST, DIR_UP, DIR_WEST,
};
use crate::tchar::Color;

static LAST_ROOMS_VERSION: AtomicU64 = AtomicU64::new(0);

/// Order in which Mudlet records a room's normal exits out of the area.
const AREA_EXIT_ORDER: [i32; 12] = [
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

/// A text or image label on the map (`TMapLabel`).
#[derive(Clone, Debug, PartialEq)]
pub struct MapLabel {
    pub pos: (f32, f32, f32),
    pub size: (f64, f64),
    pub click_size: (f64, f64),
    pub text: String,
    pub fg_color: Color,
    pub bg_color: Color,
    pub outline_color: Color,
    /// Font description; the UI decides what it means.
    pub font: String,
    /// Encoded image (PNG), empty when the label is drawn from its text.
    pub pix: Vec<u8>,
    pub highlight: bool,
    pub show_on_top: bool,
    pub no_scaling: bool,
    pub temporary: bool,
}

impl MapLabel {
    /// Estimate text bounds in map units without a native font engine.
    /// Use 96 dpi with a 0.6 em cell and 1.2 em line spacing.
    pub fn text_size(text: &str, points: i32, zoom: f32) -> (f64, f64) {
        use unicode_width::UnicodeWidthStr;
        let mut columns = 1;
        let mut lines = 0;
        for line in text.split('\n') {
            columns = columns.max(line.width());
            lines += 1;
        }
        let em = f64::from(points) * 96. / 72. / f64::from(zoom);
        (columns as f64 * 0.6 * em, f64::from(lines) * 1.2 * em)
    }
}

impl Default for MapLabel {
    fn default() -> Self {
        MapLabel {
            pos: (0.0, 0.0, 0.0),
            size: (0.0, 0.0),
            click_size: (0.0, 0.0),
            text: String::new(),
            fg_color: Color::BLACK,
            bg_color: Color::BLACK,
            outline_color: Color::BLACK,
            font: String::new(),
            pix: Vec::new(),
            highlight: false,
            show_on_top: false,
            no_scaling: false,
            temporary: false,
        }
    }
}

/// Mudlet keeps the area's y extremes on a flipped axis.
fn span_y(y: i32) -> i32 {
    y.checked_neg().unwrap_or(i32::MAX)
}

fn inc(counts: &mut BTreeMap<i32, u32>, v: i32) {
    *counts.entry(v).or_insert(0) += 1;
}

fn dec(counts: &mut BTreeMap<i32, u32>, v: i32) {
    if let Some(n) = counts.get_mut(&v) {
        *n -= 1;
        if *n == 0 {
            counts.remove(&v);
        }
    }
}

fn first(counts: &BTreeMap<i32, u32>) -> i32 {
    counts.keys().next().copied().unwrap_or(0)
}

fn last(counts: &BTreeMap<i32, u32>) -> i32 {
    counts.keys().next_back().copied().unwrap_or(0)
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Counts {
    xs: BTreeMap<i32, u32>,
    ys: BTreeMap<i32, u32>,
}

/// How many rooms sit at each x and (flipped) y, per level and overall, so
/// the extremes survive a room leaving without a rescan.
#[derive(Clone, Debug, Default, PartialEq)]
struct SpanIndex {
    all: Counts,
    levels: BTreeMap<i32, Counts>,
}

impl SpanIndex {
    fn add(&mut self, x: i32, y: i32, z: i32) {
        inc(&mut self.all.xs, x);
        inc(&mut self.all.ys, y);
        let level = self.levels.entry(z).or_default();
        inc(&mut level.xs, x);
        inc(&mut level.ys, y);
    }

    fn remove(&mut self, x: i32, y: i32, z: i32) {
        let Some(level) = self.levels.get_mut(&z) else {
            return;
        };
        if !level.xs.contains_key(&x) || !level.ys.contains_key(&y) {
            return;
        }
        dec(&mut level.xs, x);
        dec(&mut level.ys, y);
        if level.xs.is_empty() {
            self.levels.remove(&z);
        }
        dec(&mut self.all.xs, x);
        dec(&mut self.all.ys, y);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Area {
    pub(crate) rooms: BTreeSet<i32>,
    /// Extremes over all rooms; the y ones are of -y. An emptied area keeps
    /// its last values.
    pub min_x: i32,
    pub min_y: i32,
    pub min_z: i32,
    pub max_x: i32,
    pub max_y: i32,
    pub max_z: i32,
    /// Extremes per level (y again of -y); a level without rooms has none.
    pub x_min_for_z: BTreeMap<i32, i32>,
    pub x_max_for_z: BTreeMap<i32, i32>,
    pub y_min_for_z: BTreeMap<i32, i32>,
    pub y_max_for_z: BTreeMap<i32, i32>,
    /// Levels that have rooms, ascending.
    pub z_levels: Vec<i32>,
    pub grid_mode: bool,
    pub is_zone: bool,
    /// Id of the parent area, 0 for none.
    pub zone_area_ref: i32,
    /// Set on a loaded area until [`Area::clean`] has derived its span and
    /// exits.
    pub is_dirty: bool,
    pub user_data: BTreeMap<String, String>,
    pub labels: BTreeMap<i32, MapLabel>,
    pub last_2d_map_zoom: f64,
    /// Room in this area -> (room outside it, direction code) per exit.
    area_exits: BTreeMap<i32, Vec<(i32, i32)>>,
    rooms_version: u64,
    z_index: BTreeMap<i32, BTreeSet<i32>>,
    grid: HashMap<(i32, i32, i32), BTreeSet<i32>>,
    span: SpanIndex,
}

impl Default for Area {
    fn default() -> Self {
        Area::new()
    }
}

impl Area {
    pub fn new() -> Area {
        Area {
            rooms: BTreeSet::new(),
            min_x: 0,
            min_y: 0,
            min_z: 0,
            max_x: 0,
            max_y: 0,
            max_z: 0,
            x_min_for_z: BTreeMap::new(),
            x_max_for_z: BTreeMap::new(),
            y_min_for_z: BTreeMap::new(),
            y_max_for_z: BTreeMap::new(),
            z_levels: Vec::new(),
            grid_mode: false,
            is_zone: false,
            zone_area_ref: 0,
            is_dirty: false,
            user_data: BTreeMap::new(),
            labels: BTreeMap::new(),
            last_2d_map_zoom: DEFAULT_XY_ZOOM,
            area_exits: BTreeMap::new(),
            rooms_version: 0,
            z_index: BTreeMap::new(),
            grid: HashMap::new(),
            span: SpanIndex::default(),
        }
    }

    pub fn rooms(&self) -> &BTreeSet<i32> {
        &self.rooms
    }

    /// Changes whenever a room joins or leaves; unique across areas.
    pub fn rooms_version(&self) -> u64 {
        self.rooms_version
    }

    fn bump_rooms_version(&mut self) {
        self.rooms_version = LAST_ROOMS_VERSION.fetch_add(1, Ordering::Relaxed) + 1;
    }

    /// Rooms of this area on level `z`, ascending.
    pub fn rooms_on_level(&self, z: i32) -> impl Iterator<Item = i32> + '_ {
        self.z_index.get(&z).into_iter().flatten().copied()
    }

    /// Levels with rooms, nearest first, strictly above or below `z`.
    pub fn levels_beyond(&self, z: i32, up: bool) -> impl Iterator<Item = i32> + '_ {
        use std::ops::Bound::{Excluded, Unbounded};
        let above = up.then(|| self.z_index.range((Excluded(z), Unbounded)));
        let below = (!up).then(|| self.z_index.range(..z).rev());
        let above = above.into_iter().flatten();
        above.chain(below.into_iter().flatten()).map(|(&z, _)| z)
    }

    /// Every level with rooms, ascending.
    pub fn levels(&self) -> impl Iterator<Item = i32> + '_ {
        self.z_index.keys().copied()
    }

    /// Rooms of this area at a cell, ascending.
    pub fn rooms_by_position(&self, x: i32, y: i32, z: i32) -> Vec<i32> {
        self.grid
            .get(&(z, x, y))
            .map_or_else(Vec::new, |s| s.iter().copied().collect())
    }

    /// Every (x, y, z) that more than one room occupies, ordered by z, y, x.
    pub fn collision_nodes(&self) -> Vec<(i32, i32, i32)> {
        let mut nodes: Vec<_> = self
            .grid
            .iter()
            .filter(|(_, ids)| ids.len() > 1)
            .map(|(&(z, x, y), _)| (z, y, x))
            .collect();
        nodes.sort_unstable();
        nodes.into_iter().map(|(z, y, x)| (x, y, z)).collect()
    }

    fn index_add(&mut self, id: i32, x: i32, y: i32, z: i32) {
        self.z_index.entry(z).or_default().insert(id);
        self.grid.entry((z, x, y)).or_default().insert(id);
        self.span.add(x, span_y(y), z);
    }

    fn index_remove(&mut self, id: i32, x: i32, y: i32, z: i32) {
        if let Some(level) = self.z_index.get_mut(&z) {
            level.remove(&id);
            if level.is_empty() {
                self.z_index.remove(&z);
            }
        }
        if let Some(cell) = self.grid.get_mut(&(z, x, y)) {
            cell.remove(&id);
            if cell.is_empty() {
                self.grid.remove(&(z, x, y));
            }
        }
        self.span.remove(x, span_y(y), z);
    }

    fn publish_span_for_z(&mut self, z: i32) {
        if let Some(level) = self.span.levels.get(&z) {
            self.x_min_for_z.insert(z, first(&level.xs));
            self.x_max_for_z.insert(z, last(&level.xs));
            self.y_min_for_z.insert(z, first(&level.ys));
            self.y_max_for_z.insert(z, last(&level.ys));
            if let Err(at) = self.z_levels.binary_search(&z) {
                self.z_levels.insert(at, z);
            }
        } else {
            self.x_min_for_z.remove(&z);
            self.x_max_for_z.remove(&z);
            self.y_min_for_z.remove(&z);
            self.y_max_for_z.remove(&z);
            self.z_levels.retain(|l| *l != z);
        }
        self.publish_overall_span();
    }

    fn publish_overall_span(&mut self) {
        if self.span.levels.is_empty() {
            return;
        }
        self.min_x = first(&self.span.all.xs);
        self.max_x = last(&self.span.all.xs);
        self.min_y = first(&self.span.all.ys);
        self.max_y = last(&self.span.all.ys);
        self.min_z = *self.span.levels.keys().next().unwrap();
        self.max_z = *self.span.levels.keys().next_back().unwrap();
    }

    /// Rebuilds the indexes and the span from the rooms.
    pub(crate) fn calc_span(&mut self, rooms: &HashMap<i32, Room>) {
        self.z_index.clear();
        self.grid.clear();
        self.span = SpanIndex::default();
        let ids: Vec<i32> = self.rooms.iter().copied().collect();
        for id in ids {
            if let Some(r) = rooms.get(&id) {
                self.index_add(id, r.x, r.y, r.z);
            }
        }
        self.x_min_for_z.clear();
        self.x_max_for_z.clear();
        self.y_min_for_z.clear();
        self.y_max_for_z.clear();
        self.z_levels.clear();
        let levels: Vec<i32> = self.span.levels.keys().copied().collect();
        for z in levels {
            self.publish_span_for_z(z);
        }
    }

    /// False when the room is unknown or already here.
    pub(crate) fn add_room(&mut self, id: i32, rooms: &HashMap<i32, Room>) -> bool {
        let Some(r) = rooms.get(&id) else {
            return false;
        };
        if !self.rooms.insert(id) {
            return false;
        }
        self.bump_rooms_version();
        self.index_add(id, r.x, r.y, r.z);
        self.publish_span_for_z(r.z);
        true
    }

    /// Replace membership from the room records. Derived indexes are rebuilt
    /// by clean() after every area has been assigned.
    pub(super) fn replace_members(&mut self, ids: BTreeSet<i32>) {
        if self.rooms != ids {
            self.rooms = ids;
            self.bump_rooms_version();
        }
        self.is_dirty = true;
    }

    /// Adds every known room of `ids` not yet here, then rebuilds the span.
    pub(crate) fn add_rooms(&mut self, ids: &BTreeSet<i32>, rooms: &HashMap<i32, Room>) {
        let mut added = false;
        for id in ids {
            if rooms.contains_key(id) {
                added |= self.rooms.insert(*id);
            }
        }
        if added {
            self.bump_rooms_version();
        }
        self.calc_span(rooms);
    }

    /// Tells the indexes a room of this area changed position.
    pub(crate) fn move_room(&mut self, id: i32, from: (i32, i32, i32), to: (i32, i32, i32)) {
        if !self.rooms.contains(&id) {
            return;
        }
        self.index_remove(id, from.0, from.1, from.2);
        self.index_add(id, to.0, to.1, to.2);
        self.publish_span_for_z(from.2);
        self.publish_span_for_z(to.2);
    }

    /// `room` is the leaving room as it still is, when it still exists.
    pub(crate) fn remove_room(&mut self, id: i32, room: Option<&Room>) {
        if let Some(r) = room {
            if self.rooms.contains(&id) {
                self.index_remove(id, r.x, r.y, r.z);
                self.publish_span_for_z(r.z);
            }
        }
        if self.rooms.remove(&id) {
            self.bump_rooms_version();
        }
        self.area_exits.remove(&id);
    }

    /// Re-derives which exits of room `id` leave this area.
    pub(crate) fn determine_area_exits_of_room(&mut self, id: i32, rooms: &HashMap<i32, Room>) {
        self.area_exits.remove(&id);
        let Some(r) = rooms.get(&id) else {
            return;
        };
        let mut out = Vec::new();
        for dir in AREA_EXIT_ORDER {
            let to = r.exit(dir);
            if to > 0 && !self.rooms.contains(&to) {
                out.push((to, dir));
            }
        }
        for &to in r.special_exits.values() {
            if let Some(target) = rooms.get(&to) {
                if target.area != r.area {
                    out.push((to, DIR_OTHER));
                }
            }
        }
        if !out.is_empty() {
            self.area_exits.insert(id, out);
        }
    }

    pub(crate) fn determine_area_exits(&mut self, rooms: &HashMap<i32, Room>) {
        self.area_exits.clear();
        let ids: Vec<i32> = self.rooms.iter().copied().collect();
        for id in ids {
            self.determine_area_exits_of_room(id, rooms);
        }
    }

    /// Derives span and exits of a freshly loaded area, once.
    pub(crate) fn clean(&mut self, rooms: &HashMap<i32, Room>) {
        if self.is_dirty {
            self.determine_area_exits(rooms);
            self.calc_span(rooms);
            self.is_dirty = false;
        }
    }

    /// Room in this area -> its (outside room, direction code) exits.
    pub fn area_exits(&self) -> &BTreeMap<i32, Vec<(i32, i32)>> {
        &self.area_exits
    }

    /// Rooms of this area that have an exit out of it, ascending.
    pub fn area_exit_room_ids(&self) -> Vec<i32> {
        self.area_exits.keys().copied().collect()
    }

    /// (room, exit name, outside room): the long direction name for normal
    /// exits, the command for special ones.
    pub fn area_exit_room_data(&self, rooms: &HashMap<i32, Room>) -> Vec<(i32, String, i32)> {
        let mut results = Vec::new();
        for (&from, exits) in &self.area_exits {
            let mut has_special = false;
            for &(to, dir) in exits {
                match dir_code_to_string(dir) {
                    Some(name) => results.push((from, name.to_owned(), to)),
                    None => has_special |= dir == DIR_OTHER,
                }
            }
            if !has_special {
                continue;
            }
            let Some(r) = rooms.get(&from) else {
                continue;
            };
            for (cmd, &to) in &r.special_exits {
                let outside = rooms.get(&to).is_some_and(|t| !self.rooms.contains(&t.id));
                if outside && !cmd.is_empty() {
                    results.push((from, cmd.clone(), to));
                }
            }
        }
        results
    }

    /// Lowest label id not in use, from 0.
    pub fn create_label_id(&self) -> i32 {
        let mut id = 0;
        for &key in self.labels.range(0..).map(|(k, _)| k) {
            if key != id {
                break;
            }
            id += 1;
        }
        id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(id: i32, x: i32, y: i32, z: i32) -> Room {
        let mut r = Room::new(id);
        r.x = x;
        r.y = y;
        r.z = z;
        r.area = 1;
        r
    }

    fn table(list: Vec<Room>) -> HashMap<i32, Room> {
        list.into_iter().map(|r| (r.id, r)).collect()
    }

    #[test]
    fn span_flips_y_and_tracks_levels() {
        let rooms = table(vec![room(1, 0, 0, 0), room(2, 5, 3, 0), room(3, -2, -7, 4)]);
        let mut a = Area::new();
        for id in 1..=3 {
            assert!(a.add_room(id, &rooms));
        }
        assert!(!a.add_room(3, &rooms));
        assert!(!a.add_room(9, &rooms));
        assert_eq!((a.min_x, a.max_x), (-2, 5));
        assert_eq!((a.min_y, a.max_y), (-3, 7));
        assert_eq!((a.min_z, a.max_z), (0, 4));
        assert_eq!(a.z_levels, vec![0, 4]);
        assert_eq!(a.y_min_for_z[&0], -3);
        assert_eq!(a.y_max_for_z[&0], 0);

        a.remove_room(3, rooms.get(&3));
        assert_eq!(a.z_levels, vec![0]);
        assert!(!a.x_min_for_z.contains_key(&4));
        assert_eq!((a.min_x, a.max_x, a.max_z), (0, 5, 0));

        a.remove_room(1, rooms.get(&1));
        a.remove_room(2, rooms.get(&2));
        assert!(a.z_levels.is_empty());
        // An emptied area keeps its last extremes.
        assert_eq!((a.min_x, a.max_x), (5, 5));
    }

    #[test]
    fn incremental_span_matches_rebuild() {
        let mut rooms = table(vec![room(1, 0, 0, 0), room(2, 5, 3, 0), room(3, 5, 3, 0)]);
        let mut a = Area::new();
        for id in 1..=3 {
            a.add_room(id, &rooms);
        }
        assert_eq!(a.collision_nodes(), vec![(5, 3, 0)]);
        assert_eq!(a.rooms_by_position(5, 3, 0), vec![2, 3]);
        rooms.get_mut(&3).unwrap().x = 9;
        rooms.get_mut(&3).unwrap().z = 1;
        a.move_room(3, (5, 3, 0), (9, 3, 1));
        assert!(a.collision_nodes().is_empty());
        let mut rebuilt = a.clone();
        rebuilt.calc_span(&rooms);
        assert_eq!(a, rebuilt);
        assert_eq!(a.max_x, 9);
        assert_eq!(a.rooms_on_level(1).collect::<Vec<_>>(), vec![3]);
    }

    #[test]
    fn label_ids_fill_gaps() {
        let mut a = Area::new();
        assert_eq!(a.create_label_id(), 0);
        a.labels.insert(0, MapLabel::default());
        a.labels.insert(1, MapLabel::default());
        assert_eq!(a.create_label_id(), 2);
        a.labels.remove(&0);
        assert_eq!(a.create_label_id(), 0);
        a.labels.insert(-5, MapLabel::default());
        assert_eq!(a.create_label_id(), 0);
    }
}
