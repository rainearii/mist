// Ported from Mudlet src/TRoomDB.cpp, src/TRoom.cpp, src/TArea.cpp,
// src/TMap.cpp (setExit) at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2014-2017 by Ahmed Charles,
// 2014-2026 by Stephen Lyons, 2025 by Lecker Kebap. GPL-2.0-or-later
// upstream; this port GPL-3.0-or-later.

//! The room database: owns all rooms and areas and keeps them consistent.
//! Ported from Mudlet's `TRoomDB`, the cross-object parts of `TRoom` and
//! `TArea`, and `TMap::setExit`.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

mod area_names;
mod audit;

pub use audit::AuditReport;

use super::area::Area;
use super::room::{CustomLine, Room};
use super::{
    dir_code_to_short_string, is_normal_dir, DEFAULT_AREA_NAME, DEFAULT_XY_ZOOM, DIR_NORTH, DIR_OUT, MIN_XY_ZOOM,
    UNNAMED_AREA_NAME,
};
use area_names::AreaNames;

/// What scripts and the UI are told about; drained with
/// [`RoomDB::take_events`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MapEvent {
    RoomDeleted(i32),
    /// Mudlet's `sysAreaParentChanged`.
    AreaParentChanged {
        area: i32,
        old_parent: Option<i32>,
        new_parent: Option<i32>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AreaParentResult {
    Changed,
    Unchanged,
    NoSuchArea,
    NoSuchParent,
    OwnParent,
    /// The wanted parent is the area itself or one of its descendants.
    ParentInside,
    DefaultAreaAsParent,
    DefaultAreaNested,
}

/// One row of the area list, see [`RoomDB::areas_in_list_order`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AreaListEntry {
    pub area_id: i32,
    pub depth: i32,
    /// 0 at the top level.
    pub parent_id: i32,
    pub has_children: bool,
}

#[derive(Clone, Debug)]
pub struct RoomDB {
    rooms: HashMap<i32, Room>,
    areas: BTreeMap<i32, Area>,
    area_names: AreaNames,
    /// Target room -> rooms with an exit to it, and the reverse.
    entrances: HashMap<i32, BTreeSet<i32>>,
    entrances_by_source: HashMap<i32, BTreeSet<i32>>,
    hash_to_room: HashMap<String, i32>,
    room_to_hash: HashMap<i32, String>,
    next_area_id_hint: i32,
    lowest_free_room_id_hint: i32,
    map_generation: u32,
    exits_revision: u64,
    removing_area: bool,
    events: Vec<MapEvent>,
    errors: Vec<String>,

    /// The map changed since it was last saved; the owner clears it.
    pub unsaved: bool,
    /// Routes must be recomputed; the pathfinder clears it.
    pub graph_needs_update: bool,
    /// Exits into a deleted room become stubs (Mudlet's
    /// `mMapperDeletedRoomExitsAsStubs` profile option). Not applied while a
    /// whole area is removed.
    pub deleted_room_exits_as_stubs: bool,
}

impl super::Map {
    /// Restore a checked room-tools checkpoint. Invalidate outstanding UI
    /// requests and routes, and never replay previously consumed events.
    pub fn restore_room_edit(&mut self, mut previous: RoomDB) {
        previous.events = std::mem::take(&mut self.rooms.events);
        previous.errors = std::mem::take(&mut self.rooms.errors);
        previous.exits_revision = self.rooms.exits_revision.wrapping_add(1);
        previous.graph_needs_update = true;
        previous.unsaved = true;
        self.rooms.replace_with(previous);
        self.path.forget_rooms(|_| true);
    }

    /// TMap::audit on a live profile. Keep queued events and pending edits.
    pub fn audit_areas(&mut self) {
        let report = self.rooms.audit();
        let remap_room = |id: &mut i32| {
            if *id != 0 {
                if let Some(&new) = report.room_remapping.get(id) {
                    *id = new;
                }
            }
        };
        for id in self.player_room.iter_mut().chain(self.other_player_rooms.values_mut()) {
            remap_room(id);
        }
        for view in self.views.values_mut() {
            if let Some(id) = &mut view.center {
                remap_room(id)
            }
            if let Some(&area) = report.area_remapping.get(&view.area) {
                view.area = area
            }
        }
        if !report.room_remapping.is_empty() || !report.area_remapping.is_empty() {
            self.rooms.map_generation += 1;
        }
        self.rooms.rebuild_areas();
        self.rooms.unsaved |= !report.is_clean();
        self.rooms.errors.extend(report.into_lines());
    }
}

impl Default for RoomDB {
    fn default() -> Self {
        RoomDB::new()
    }
}

impl RoomDB {
    pub fn new() -> RoomDB {
        let mut db = RoomDB {
            rooms: HashMap::new(),
            areas: BTreeMap::new(),
            area_names: AreaNames::default(),
            entrances: HashMap::new(),
            entrances_by_source: HashMap::new(),
            hash_to_room: HashMap::new(),
            room_to_hash: HashMap::new(),
            next_area_id_hint: 1,
            lowest_free_room_id_hint: 1,
            map_generation: 0,
            exits_revision: 0,
            removing_area: false,
            events: Vec::new(),
            errors: Vec::new(),
            unsaved: false,
            graph_needs_update: true,
            deleted_room_exits_as_stubs: false,
        };
        db.add_default_area();
        db
    }

    fn add_default_area(&mut self) {
        self.areas.insert(-1, Area::new());
        self.area_names.insert(-1, DEFAULT_AREA_NAME.to_owned());
    }

    pub fn take_events(&mut self) -> Vec<MapEvent> {
        std::mem::take(&mut self.events)
    }

    /// Messages Mudlet writes to the map's error log.
    pub fn take_errors(&mut self) -> Vec<String> {
        std::mem::take(&mut self.errors)
    }

    /// Changes whenever the whole map is replaced or cleared.
    pub fn map_generation(&self) -> u32 {
        self.map_generation
    }

    /// Changes whenever any room's exits may have.
    pub fn exits_revision(&self) -> u64 {
        self.exits_revision
    }

    // ---- rooms ---------------------------------------------------------

    pub fn room(&self, id: i32) -> Option<&Room> {
        if id < 0 {
            return None;
        }
        self.rooms.get(&id)
    }

    /// For the plain data fields (name, symbol, user data, …); marks the
    /// map unsaved.
    pub fn room_mut(&mut self, id: i32) -> Option<&mut Room> {
        if id < 0 {
            return None;
        }
        let room = self.rooms.get_mut(&id)?;
        self.unsaved = true;
        Some(room)
    }

    pub fn rooms(&self) -> &HashMap<i32, Room> {
        &self.rooms
    }

    pub fn room_count(&self) -> usize {
        self.rooms.len()
    }

    /// A new room in no area's room list yet (its area id is -1).
    pub fn add_room(&mut self, id: i32) -> bool {
        if id <= 0 {
            self.errors.push(format!(
                "Room not created. RoomID {id} is not allowed as room numbers must be greater than zero!"
            ));
            return false;
        }
        if self.rooms.contains_key(&id) {
            return false;
        }
        self.rooms.insert(id, Room::new(id));
        true
    }

    /// Takes a room built elsewhere (a map loader, an import). `loading`
    /// skips clearing old entrance records, as there are none.
    pub fn add_room_with(&mut self, id: i32, mut room: Room, loading: bool) -> bool {
        if id <= 0 || self.rooms.contains_key(&id) {
            return false;
        }
        room.id = id;
        self.rooms.insert(id, room);
        self.update_entrance_map(id, loading);
        true
    }

    /// `TRoomDB::restoreSingleRoom`: keeps ids below 1 for the audit to
    /// renumber; a duplicate id is dropped.
    pub fn restore_single_room(&mut self, id: i32, mut room: Room) -> bool {
        if self.rooms.contains_key(&id) {
            return false;
        }
        room.id = id;
        self.rooms.insert(id, room);
        true
    }

    /// Rooms with an exit into `id`, ascending.
    pub fn entrances(&self, id: i32) -> Vec<i32> {
        self.entrances
            .get(&id)
            .map_or_else(Vec::new, |s| s.iter().copied().collect())
    }

    fn forget_source(&mut self, source: i32) {
        if let Some(targets) = self.entrances_by_source.remove(&source) {
            for target in targets {
                if let Some(sources) = self.entrances.get_mut(&target) {
                    sources.remove(&source);
                    if sources.is_empty() {
                        self.entrances.remove(&target);
                    }
                }
            }
        }
    }

    pub(crate) fn update_entrance_map(&mut self, id: i32, loading: bool) {
        self.exits_revision += 1;
        if !loading {
            self.forget_source(id);
        }
        let Some(room) = self.rooms.get(&id) else {
            return;
        };
        let targets = room
            .exits
            .iter()
            .copied()
            .filter(|to| *to != -1)
            .chain(room.special_exits.values().copied());
        for to in targets {
            self.entrances.entry(to).or_default().insert(id);
            self.entrances_by_source.entry(id).or_default().insert(to);
        }
    }

    fn room_id_freed(&mut self, id: i32) {
        self.lowest_free_room_id_hint = id.clamp(1, self.lowest_free_room_id_hint);
    }

    /// Lowest unused room id that is at least `minimum`; 0 when there is
    /// none.
    pub fn lowest_free_room_id(&mut self, minimum: i32) -> i32 {
        let from_hint = minimum <= self.lowest_free_room_id_hint;
        let mut id = if from_hint {
            self.lowest_free_room_id_hint
        } else {
            minimum
        };
        while self.rooms.contains_key(&id) {
            if id == i32::MAX {
                return 0;
            }
            id += 1;
        }
        if from_hint {
            self.lowest_free_room_id_hint = id;
        }
        id
    }

    /// `also_going`: other rooms being deleted in the same call, whose
    /// exits need no repair.
    fn remove_room_inner(&mut self, id: i32, also_going: &BTreeSet<i32>) {
        let Some(room_area) = self.rooms.get(&id).map(|r| r.area) else {
            return;
        };
        let as_stubs = self.deleted_room_exits_as_stubs && !self.removing_area;
        for source in self.entrances(id) {
            if source == id || also_going.contains(&source) {
                continue;
            }
            let Some(r) = self.rooms.get_mut(&source) else {
                continue;
            };
            for dir in DIR_NORTH..=DIR_OUT {
                if r.exit(dir) != id {
                    continue;
                }
                r.exits[(dir - 1) as usize] = -1;
                if as_stubs {
                    let _ = r.set_exit_stub(dir, true);
                }
                r.remove_exit_extras(dir);
            }
            let cmds: Vec<String> = r
                .special_exits
                .iter()
                .filter(|(_, to)| **to == id)
                .map(|(c, _)| c.clone())
                .collect();
            let mut line_removed = false;
            for cmd in cmds {
                r.special_exits.remove(&cmd);
                line_removed |= r.remove_special_exit_extras(&cmd);
            }
            if line_removed {
                r.calc_bounds();
            }
            let source_area = r.area;
            if let Some(a) = self.areas.get_mut(&source_area) {
                a.determine_area_exits_of_room(source, &self.rooms);
            }
        }
        if let Some(a) = self.areas.get_mut(&room_area) {
            a.remove_room(id, self.rooms.get(&id));
        }
        self.rooms.remove(&id);
        self.room_id_freed(id);
        if let Some(hash) = self.room_to_hash.remove(&id) {
            self.hash_to_room.remove(&hash);
        }
        if let Some(sources) = self.entrances.remove(&id) {
            for source in sources {
                if let Some(targets) = self.entrances_by_source.get_mut(&source) {
                    targets.remove(&id);
                    if targets.is_empty() {
                        self.entrances_by_source.remove(&source);
                    }
                }
            }
        }
        self.forget_source(id);
        self.exits_revision += 1;
        self.events.push(MapEvent::RoomDeleted(id));
        self.graph_needs_update = true;
        self.unsaved = true;
    }

    /// Deletes a room; exits into it go (or become stubs, see
    /// [`RoomDB::deleted_room_exits_as_stubs`]).
    pub fn remove_room(&mut self, id: i32) -> bool {
        if id <= 0 || !self.rooms.contains_key(&id) {
            return false;
        }
        self.remove_room_inner(id, &BTreeSet::new());
        true
    }

    /// Deletes many rooms at once without repairing exits between them.
    pub fn remove_rooms(&mut self, ids: &BTreeSet<i32>) {
        let mut remaining = ids.clone();
        for id in ids {
            self.remove_room_inner(*id, &remaining);
            remaining.remove(id);
        }
    }

    /// Moves a room to an area, creating the area if need be.
    pub fn set_room_area(&mut self, id: i32, area_id: i32) -> bool {
        let Some(old_area) = self.rooms.get(&id).map(|r| r.area) else {
            return false;
        };
        if self.area(area_id).is_none() {
            self.add_area_id(area_id);
            if self.area(area_id).is_none() {
                self.errors.push(format!(
                    "Requested AreaID {area_id} did not exist and could not be created. Note: Area numbers must be greater than zero!"
                ));
                return false;
            }
        }
        if let Some(a) = self.areas.get_mut(&old_area) {
            a.remove_room(id, self.rooms.get(&id));
        }
        self.rooms.get_mut(&id).unwrap().area = area_id;
        let a = self.areas.get_mut(&area_id).unwrap();
        a.add_room(id, &self.rooms);
        a.determine_area_exits_of_room(id, &self.rooms);
        self.refresh_area_exits_to_room(area_id, id);
        if old_area != area_id {
            self.refresh_area_exits_to_room(old_area, id);
        }
        self.unsaved = true;
        true
    }

    /// Rooms of `area_id` that lead to `id` re-derive their area exits.
    fn refresh_area_exits_to_room(&mut self, area_id: i32, id: i32) {
        let sources = self.entrances(id);
        let Some(a) = self.areas.get_mut(&area_id) else {
            return;
        };
        for source in sources {
            if source != id && a.rooms.contains(&source) {
                a.determine_area_exits_of_room(source, &self.rooms);
            }
        }
    }

    pub fn set_room_coordinates(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let Some(r) = self.rooms.get_mut(&id) else {
            return false;
        };
        let from = (r.x, r.y, r.z);
        (r.x, r.y, r.z) = (x, y, z);
        r.calc_bounds();
        let area_id = r.area;
        if let Some(a) = self.areas.get_mut(&area_id) {
            a.move_room(id, from, (x, y, z));
        }
        self.unsaved = true;
        true
    }

    /// Moves a room and its custom lines by a delta (`TRoom::offset`).
    pub fn offset_room(&mut self, id: i32, dx: i32, dy: i32, dz: i32) -> bool {
        let Some(r) = self.rooms.get_mut(&id) else {
            return false;
        };
        for line in r.custom_lines.values_mut() {
            for p in &mut line.points {
                p.0 += dx as f64;
                p.1 += dy as f64;
            }
        }
        let (x, y, z) = (r.x.saturating_add(dx), r.y.saturating_add(dy), r.z.saturating_add(dz));
        self.set_room_coordinates(id, x, y, z)
    }

    /// Sets (`to` > 0) or clears a normal exit, as `TMap::setExit` does:
    /// the stub in that direction goes, a cleared exit loses its door,
    /// lock, weight and custom line.
    pub fn set_exit(&mut self, from: i32, to: i32, dir: i32) -> bool {
        if !self.rooms.contains_key(&from) || (to > 0 && !self.rooms.contains_key(&to)) {
            return false;
        }
        let to = if to < 1 { -1 } else { to };
        let r = self.rooms.get_mut(&from).unwrap();
        let area_id = r.area;
        if to > 0 && r.exit(dir) == to && !r.has_exit_stub(dir) {
            return self.area(area_id).is_some();
        }
        let valid = is_normal_dir(dir);
        if valid {
            r.exits[(dir - 1) as usize] = to;
        }
        let _ = r.set_exit_stub(dir, false);
        if valid && to == -1 {
            r.remove_exit_extras(dir);
        }
        self.graph_needs_update = true;
        if self.area(area_id).is_none() {
            return false;
        }
        self.areas
            .get_mut(&area_id)
            .unwrap()
            .determine_area_exits_of_room(from, &self.rooms);
        self.update_entrance_map(from, false);
        self.unsaved = true;
        valid
    }

    /// Sets (`to` > 0) or removes the special exit `cmd` of a room.
    pub fn set_special_exit(&mut self, from: i32, to: i32, cmd: &str) -> bool {
        let Some(r) = self.rooms.get_mut(&from) else {
            return false;
        };
        if cmd.is_empty() {
            return true;
        }
        if to > 0 {
            if r.special_exits.get(cmd) == Some(&to) {
                return true;
            }
            r.special_exits.insert(cmd.to_owned(), to);
        } else {
            r.special_exits.remove(cmd);
            if r.remove_special_exit_extras(cmd) {
                r.calc_bounds();
            }
        }
        self.after_special_exits_changed(from);
        true
    }

    pub fn clear_special_exits(&mut self, from: i32) -> bool {
        let Some(r) = self.rooms.get_mut(&from) else {
            return false;
        };
        if r.special_exits.is_empty() {
            return true;
        }
        let cmds: Vec<String> = r.special_exits.keys().cloned().collect();
        r.special_exits.clear();
        let mut line_removed = false;
        for cmd in cmds {
            line_removed |= r.remove_special_exit_extras(&cmd);
        }
        if line_removed {
            r.calc_bounds();
        }
        self.after_special_exits_changed(from);
        true
    }

    /// For a test that moved exits of a room by hand.
    #[cfg(test)]
    pub(crate) fn exits_changed_by_hand(&mut self, id: i32) {
        self.after_special_exits_changed(id);
    }

    fn after_special_exits_changed(&mut self, id: i32) {
        let area_id = self.rooms[&id].area;
        if let Some(a) = self.areas.get_mut(&area_id) {
            a.determine_area_exits_of_room(id, &self.rooms);
        }
        self.update_entrance_map(id, false);
        self.graph_needs_update = true;
        self.unsaved = true;
    }

    /// Applies a change to one room and records it; `None` if no such room.
    fn change<T>(
        &mut self,
        id: i32,
        graph: bool,
        f: impl FnOnce(&mut Room) -> T,
        changed: impl FnOnce(&T) -> bool,
    ) -> Option<T> {
        let result = f(self.rooms.get_mut(&id)?);
        if changed(&result) {
            self.unsaved = true;
            self.graph_needs_update |= graph;
        }
        Some(result)
    }

    /// False when the room is unknown or has an exit in that direction
    /// (logged), else true.
    pub fn set_exit_stub(&mut self, id: i32, dir: i32, on: bool) -> bool {
        match self.change(id, false, |r| r.set_exit_stub(dir, on), |r| *r == Ok(true)) {
            Some(Ok(_)) => true,
            Some(Err(e)) => {
                self.errors.push(e);
                false
            }
            None => false,
        }
    }

    /// The setters below return whether anything changed.
    pub fn set_room_weight(&mut self, id: i32, weight: i32) -> bool {
        self.change(id, true, |r| r.set_weight(weight), |c| *c).unwrap_or(false)
    }

    /// `cmd` is a short direction or a special exit command; a weight of 0
    /// or less removes the exit's own weight.
    pub fn set_exit_weight(&mut self, id: i32, cmd: &str, weight: i32) -> bool {
        self.change(id, true, |r| r.set_exit_weight(cmd, weight), |c| *c)
            .unwrap_or(false)
    }

    pub fn set_door(&mut self, id: i32, cmd: &str, status: i32) -> bool {
        self.change(id, false, |r| r.set_door(cmd, status), |c| *c)
            .unwrap_or(false)
    }

    pub fn set_room_locked(&mut self, id: i32, locked: bool) -> bool {
        let set = |r: &mut Room| std::mem::replace(&mut r.is_locked, locked) != locked;
        self.change(id, true, set, |c| *c).unwrap_or(false)
    }

    pub fn set_exit_lock(&mut self, id: i32, dir: i32, locked: bool) -> bool {
        self.change(id, true, |r| r.set_exit_lock(dir, locked), |c| *c)
            .unwrap_or(false)
    }

    /// False when the room has no such special exit.
    pub fn set_special_exit_lock(&mut self, id: i32, cmd: &str, locked: bool) -> bool {
        self.change(id, true, |r| r.set_special_exit_lock(cmd, locked), |c| *c == Some(true))
            .flatten()
            .is_some()
    }

    /// Sets (`Some`) or removes the custom line of an exit; `key` is a
    /// short direction or a special exit command.
    pub fn set_custom_line(&mut self, id: i32, key: &str, line: Option<CustomLine>) -> bool {
        let Some(r) = self.rooms.get_mut(&id) else {
            return false;
        };
        match line {
            Some(line) => {
                r.custom_lines.insert(key.to_owned(), line);
            }
            None => {
                r.custom_lines.remove(key);
            }
        }
        r.calc_bounds();
        self.unsaved = true;
        true
    }

    /// Returns whether anything changed. A hash belongs to one room: it is
    /// taken from any other room that had it. An empty hash clears.
    pub fn set_room_hash(&mut self, id: i32, hash: &str) -> bool {
        if !self.rooms.contains_key(&id) {
            return false;
        }
        if self.room_to_hash.get(&id).map_or("", String::as_str) == hash {
            return false;
        }
        if let Some(old) = self.room_to_hash.remove(&id) {
            self.hash_to_room.remove(&old);
        }
        if !hash.is_empty() {
            if let Some(other) = self.hash_to_room.insert(hash.to_owned(), id) {
                self.room_to_hash.remove(&other);
            }
            self.room_to_hash.insert(id, hash.to_owned());
        }
        self.unsaved = true;
        true
    }

    pub fn room_hash(&self, id: i32) -> Option<&str> {
        self.room_to_hash.get(&id).map(String::as_str)
    }

    pub fn room_by_hash(&self, hash: &str) -> Option<i32> {
        self.hash_to_room.get(hash).copied()
    }

    // ---- areas ---------------------------------------------------------

    /// Only -1 (the default area) and ids above 0 are areas.
    pub fn area(&self, id: i32) -> Option<&Area> {
        if id > 0 || id == -1 {
            self.areas.get(&id)
        } else {
            None
        }
    }

    /// For labels, user data, grid mode and zoom; marks the map unsaved.
    pub fn area_mut(&mut self, id: i32) -> Option<&mut Area> {
        if id > 0 || id == -1 {
            let area = self.areas.get_mut(&id)?;
            self.unsaved = true;
            Some(area)
        } else {
            None
        }
    }

    pub fn areas(&self) -> &BTreeMap<i32, Area> {
        &self.areas
    }

    pub fn area_names(&self) -> &BTreeMap<i32, String> {
        &self.area_names
    }

    pub fn has_area_name(&self, name: &str) -> bool {
        self.area_names.is_used(name)
    }

    pub fn area_id_by_name(&self, name: &str) -> Option<i32> {
        self.area_names.iter().find(|(_, n)| *n == name).map(|(id, _)| *id)
    }

    pub(crate) fn unused_unnamed_area_name(&mut self) -> String {
        if self.has_area_name(UNNAMED_AREA_NAME) {
            self.area_names.with_free_suffix(UNNAMED_AREA_NAME)
        } else {
            UNNAMED_AREA_NAME.to_owned()
        }
    }

    /// Creates the area for an id; it gets a placeholder name if the id has
    /// none. False (logged) if it exists or the id cannot be an area.
    pub fn add_area_id(&mut self, id: i32) -> bool {
        if !(id > 0 || id == -1) {
            self.errors.push(format!(
                "Area not added. AreaID {id} is not allowed, area numbers must be greater than zero!"
            ));
            return false;
        }
        if self.areas.contains_key(&id) {
            self.errors
                .push(format!("Area not added. An area with AreaID {id} already exists!"));
            return false;
        }
        self.areas.insert(id, Area::new());
        if !self.area_names.contains_key(&id) {
            let name = self.unused_unnamed_area_name();
            self.area_names.insert(id, name);
        }
        true
    }

    fn create_new_area_id(&mut self) -> i32 {
        while self.areas.contains_key(&self.next_area_id_hint) || self.area_names.contains_key(&self.next_area_id_hint)
        {
            self.next_area_id_hint += 1;
        }
        self.next_area_id_hint += 1;
        self.next_area_id_hint - 1
    }

    /// Creates an area with a new id, which is returned; 0 (logged) for an
    /// empty or used name.
    pub fn add_area_named(&mut self, name: &str) -> i32 {
        if name.is_empty() {
            self.errors.push("An Unnamed Area is (no longer) permitted!".to_owned());
            return 0;
        }
        if self.has_area_name(name) {
            self.errors.push(format!(
                "An area called {name} already exists, area names must be unique!"
            ));
            return 0;
        }
        let id = self.create_new_area_id();
        if !self.add_area_id(id) {
            return 0;
        }
        self.area_names.insert(id, name.to_owned());
        self.unsaved = true;
        id
    }

    /// Creates area `id` under `name`. False if the name is in use or the id
    /// already has one.
    pub fn add_area_with_name(&mut self, id: i32, name: &str) -> bool {
        if (!name.is_empty() && self.has_area_name(name)) || self.area_names.contains_key(&id) {
            return false;
        }
        if !self.add_area_id(id) {
            return false;
        }
        if !name.is_empty() {
            self.area_names.insert(id, name.to_owned());
        }
        true
    }

    /// Takes an area built by a loader; it replaces any at that id and is
    /// derived by the next [`RoomDB::clean_areas`].
    pub fn restore_area(&mut self, id: i32, mut area: Area, name: &str) {
        area.is_dirty = true;
        self.areas.insert(id, area);
        self.area_names.insert(id, name.to_owned());
    }

    /// Hands rooms to an area; they must exist. Their `area` field is not
    /// touched (the loader set it).
    pub fn set_area_rooms(&mut self, area_id: i32, ids: &BTreeSet<i32>) {
        if let Some(a) = self.areas.get_mut(&area_id) {
            a.add_rooms(ids, &self.rooms);
        }
    }

    /// Makes sure every area id a room or a name mentions has an area.
    pub fn build_areas(&mut self) {
        let mut ids: BTreeSet<i32> = self.rooms.values().map(|r| r.area).collect();
        ids.extend(self.area_names.keys().copied());
        for id in ids {
            if !self.areas.contains_key(&id) && (id > 0 || id == -1) {
                self.add_area_id(id);
            }
        }
    }

    /// Derives span and area exits of every area marked dirty.
    pub fn clean_areas(&mut self) {
        for a in self.areas.values_mut() {
            a.clean(&self.rooms);
        }
    }

    /// `TRoomDB::restoreAreaMap`: replaces all area names by those of a map
    /// file. An area without a name becomes "Unnamed Area"; a name already
    /// used gets a `_001`-style suffix (in place of one it already has).
    /// Returns what was changed, as text for the load report.
    pub(crate) fn restore_area_names(&mut self, names: BTreeMap<i32, String>) -> Vec<String> {
        let mut report = Vec::new();
        self.area_names.clear();
        for (id, original) in names {
            let mut name = if original.is_empty() {
                UNNAMED_AREA_NAME.to_owned()
            } else {
                original.clone()
            };
            if self.has_area_name(&name) {
                // QRegularExpression's \d also matches non-ASCII digits.
                let tail: Vec<char> = name.chars().rev().take(4).collect();
                if tail.len() == 4 && tail[3] == '_' && tail[..3].iter().all(|c| c.is_numeric()) {
                    name.truncate(name.len() - tail.iter().map(|c| c.len_utf8()).sum::<usize>());
                }
                name = self.area_names.with_free_suffix(&name);
            }
            if name != original {
                report.push(format!("Area {id}: name \"{original}\" replaced by \"{name}\"."));
            }
            self.area_names.insert(id, name);
        }
        if !self.area_names.contains_key(&-1) {
            self.area_names.insert(-1, DEFAULT_AREA_NAME.to_owned());
            report.push(format!(
                "The reserved area id -1 had no name, it is now \"{DEFAULT_AREA_NAME}\"."
            ));
        }
        report
    }

    /// Takes an area read from a map file. One the file gave no name gets a
    /// placeholder; its rooms and derived data come with
    /// [`RoomDB::finish_load`].
    pub(crate) fn restore_file_area(&mut self, id: i32, mut area: Area) {
        area.is_dirty = true;
        self.areas.insert(id, area);
        if !self.area_names.contains_key(&id) {
            let name = self.unused_unnamed_area_name();
            self.area_names.insert(id, name);
        }
    }

    /// Last step of a map load, after rooms, areas and names are in: gives
    /// every area the rooms that name it as theirs, derives spans and area
    /// exits and repairs the area tree.
    pub(crate) fn finish_load(&mut self) {
        self.rebuild_areas();
        self.events.clear();
        self.unsaved = false;
    }

    fn rebuild_areas(&mut self) {
        self.build_areas();
        let mut members: BTreeMap<i32, BTreeSet<i32>> = BTreeMap::new();
        for (&id, room) in &self.rooms {
            members.entry(room.area).or_default().insert(id);
        }
        for (id, area) in &mut self.areas {
            area.replace_members(members.remove(id).unwrap_or_default());
        }
        self.clean_areas();
        self.drop_parents_that_are_no_zone();
        self.repair_area_parents();
        self.update_all_is_zone();
        self.graph_needs_update = true;
    }

    /// Process-local edit comparison only. Include the complete room and
    /// area records and identifiers. Event and diagnostic queues are transient.
    pub fn write_edit_state(&self, dst: &mut impl std::fmt::Write) -> std::fmt::Result {
        // Sparse tables can still have a large allocation after bulk deletion.
        // Bound them and queued diagnostics before cloning for undo.
        if self.rooms.capacity() > 8192
            || self.entrances.capacity() > 16384
            || self.entrances_by_source.capacity() > 16384
            || self.hash_to_room.capacity() > 16384
            || self.room_to_hash.capacity() > 16384
            || self.events.len() > 4096
            || self.errors.len() > 4096
            || self.errors.iter().map(String::len).sum::<usize>() > 256 * 1024
        {
            return Err(std::fmt::Error);
        }
        write!(
            dst,
            "{:?}",
            (
                &self.rooms,
                &self.areas,
                &*self.area_names,
                &self.room_to_hash,
                &self.hash_to_room,
                self.map_generation,
                self.exits_revision,
                self.deleted_room_exits_as_stubs
            )
        )
    }

    /// Puts a freshly loaded database in the place of this one
    /// (`TRoomDB::continueGenerationOf`): the profile option and the
    /// generation counter carry over.
    pub(crate) fn replace_with(&mut self, mut loaded: RoomDB) {
        loaded.deleted_room_exits_as_stubs = self.deleted_room_exits_as_stubs;
        loaded.map_generation = self.map_generation + 1;
        *self = loaded;
    }

    /// Room hash -> room, for the map file.
    pub(crate) fn room_hashes(&self) -> &HashMap<String, i32> {
        &self.hash_to_room
    }

    /// False for ids below 1, an empty name, or a name another area has.
    pub fn set_area_name(&mut self, id: i32, name: &str) -> bool {
        if id < 1 || name.is_empty() {
            return false;
        }
        if self.has_area_name(name) {
            return self.area_names.get(&id).is_some_and(|n| n == name);
        }
        self.area_names.insert(id, name.to_owned());
        self.unsaved = true;
        true
    }

    /// Removes an area and its rooms; its child areas move up to its
    /// parent.
    pub fn remove_area(&mut self, id: i32) -> bool {
        self.remove_area_with_rooms(id).is_some()
    }

    pub(super) fn remove_area_with_rooms(&mut self, id: i32) -> Option<BTreeSet<i32>> {
        if let Some(area) = self.areas.get(&id) {
            let room_ids = area.rooms.clone();
            let parent = self.area_parent(id);
            let moved = self.reparent_children_of(id);
            self.removing_area = true;
            self.remove_rooms(&room_ids);
            self.removing_area = false;
            self.area_names.remove(&id);
            self.areas.remove(&id);
            self.graph_needs_update = true;
            self.unsaved = true;
            self.after_area_removed(id, parent, &moved);
            return Some(room_ids);
        }
        if self.area_names.contains_key(&id) {
            let moved = self.reparent_children_of(id);
            self.area_names.remove(&id);
            self.unsaved = true;
            self.after_area_removed(id, None, &moved);
            return Some(BTreeSet::new());
        }
        None
    }

    pub fn remove_area_named(&mut self, name: &str) -> bool {
        self.area_id_by_name(name).is_some_and(|id| self.remove_area(id))
    }

    fn reparent_children_of(&mut self, id: i32) -> Vec<i32> {
        let grand_parent = self.area_parent(id).unwrap_or(0);
        let mut moved = Vec::new();
        for (child, a) in &mut self.areas {
            if a.zone_area_ref == id {
                a.zone_area_ref = grand_parent;
                moved.push(*child);
            }
        }
        moved
    }

    fn after_area_removed(&mut self, id: i32, parent: Option<i32>, moved: &[i32]) {
        if let Some(p) = parent {
            self.update_is_zone(p);
        }
        for &child in moved {
            self.events.push(MapEvent::AreaParentChanged {
                area: child,
                old_parent: Some(id),
                new_parent: parent,
            });
        }
    }

    /// The area this one is nested in, if that area (still) has a name.
    pub fn area_parent(&self, id: i32) -> Option<i32> {
        let parent = self.areas.get(&id)?.zone_area_ref;
        (parent >= 1 && self.area_names.contains_key(&parent)).then_some(parent)
    }

    /// Nests an area in another (`Some`) or moves it to the top level.
    pub fn set_area_parent(&mut self, id: i32, parent: Option<i32>) -> AreaParentResult {
        use AreaParentResult::*;
        if !self.area_names.contains_key(&id) {
            return NoSuchArea;
        }
        if let Some(p) = parent {
            if id < 1 {
                return DefaultAreaNested;
            }
            if !self.area_names.contains_key(&p) {
                return NoSuchParent;
            }
            if p < 1 {
                return DefaultAreaAsParent;
            }
            if p == id {
                return OwnParent;
            }
            let mut seen = HashSet::new();
            let mut ancestor = Some(p);
            while let Some(a) = ancestor {
                if !seen.insert(a) {
                    break;
                }
                if a == id {
                    return ParentInside;
                }
                ancestor = self.area_parent(a);
            }
        }
        let old = self.area_parent(id);
        if old == parent {
            return Unchanged;
        }
        for needed in [Some(id), parent].into_iter().flatten() {
            if !self.areas.contains_key(&needed) {
                self.add_area_id(needed);
            }
        }
        self.areas.get_mut(&id).unwrap().zone_area_ref = parent.unwrap_or(0);
        for touched in [old, parent].into_iter().flatten() {
            self.update_is_zone(touched);
        }
        self.unsaved = true;
        self.events.push(MapEvent::AreaParentChanged {
            area: id,
            old_parent: old,
            new_parent: parent,
        });
        Changed
    }

    fn update_is_zone(&mut self, id: i32) {
        let is_zone = self.areas.values().any(|a| a.zone_area_ref == id);
        if let Some(a) = self.areas.get_mut(&id) {
            a.is_zone = is_zone;
        }
    }

    /// Recomputes every area's `is_zone` from the parent references.
    pub fn update_all_is_zone(&mut self) {
        let parents: HashSet<i32> = self
            .areas
            .values()
            .map(|a| a.zone_area_ref)
            .filter(|p| *p > 0)
            .collect();
        for (id, a) in &mut self.areas {
            a.is_zone = parents.contains(id);
        }
    }

    /// For maps from before nesting: a parent reference only counts if the
    /// area it names was flagged as a zone.
    pub fn drop_parents_that_are_no_zone(&mut self) {
        let zones: HashSet<i32> = self
            .areas
            .iter()
            .filter(|(_, a)| a.is_zone)
            .map(|(id, _)| *id)
            .collect();
        for a in self.areas.values_mut() {
            if a.zone_area_ref > 0 && !zones.contains(&a.zone_area_ref) {
                a.zone_area_ref = 0;
            }
        }
    }

    /// Clears parent references that name a missing area or sit on the
    /// default area, and cuts loops (at the lowest id in each).
    pub fn repair_area_parents(&mut self) {
        let names = &self.area_names;
        for (id, a) in &mut self.areas {
            if a.zone_area_ref > 0 && (*id < 1 || !names.contains_key(&a.zone_area_ref)) {
                a.zone_area_ref = 0;
            }
        }
        // Each area is walked over once: it keeps the start of the walk that
        // reached it, so a walk that meets its own mark has gone round a loop.
        let ids: Vec<i32> = self.areas.keys().copied().collect();
        let mut walked = HashMap::new();
        for id in ids {
            let mut next = Some(id);
            while let Some(a) = next.filter(|a| !walked.contains_key(a)) {
                walked.insert(a, id);
                next = self.area_parent(a);
            }
            let Some(first) = next.filter(|a| walked[a] == id) else {
                continue;
            };
            let mut lowest = first;
            let mut ancestor = self.area_parent(first);
            while let Some(a) = ancestor.filter(|&a| a != first) {
                lowest = lowest.min(a);
                ancestor = self.area_parent(a);
            }
            self.areas.get_mut(&lowest).unwrap().zone_area_ref = 0;
        }
    }

    /// Areas nested directly in `id` (`None`: top-level areas), ascending;
    /// `recursive` gives each child followed by its whole subtree.
    pub fn area_children(&self, id: Option<i32>, recursive: bool) -> Vec<i32> {
        let children: Vec<i32> = self
            .area_names
            .keys()
            .copied()
            .filter(|a| self.area_parent(*a) == id)
            .collect();
        if !recursive {
            return children;
        }
        let mut children_of: HashMap<i32, Vec<i32>> = HashMap::new();
        for &a in self.area_names.keys() {
            if let Some(p) = self.area_parent(a) {
                children_of.entry(p).or_default().push(a);
            }
        }
        let mut listed: HashSet<i32> = id.into_iter().collect();
        let mut subtree = Vec::new();
        for child in children {
            let mut pending = vec![child];
            while let Some(a) = pending.pop() {
                if !listed.insert(a) {
                    continue;
                }
                subtree.push(a);
                if let Some(c) = children_of.get(&a) {
                    pending.extend(c.iter().rev());
                }
            }
        }
        subtree
    }

    /// Areas as an area list shows them: parents before their children,
    /// each level by name (case-insensitive) then id. Areas only reachable
    /// through a parent loop are listed at the top level, after the rest.
    pub fn areas_in_list_order(&self, show_default_area: bool) -> Vec<AreaListEntry> {
        let mut children_of: HashMap<i32, Vec<i32>> = HashMap::new();
        for &id in self.area_names.keys() {
            if id == -1 && !show_default_area {
                continue;
            }
            children_of
                .entry(self.area_parent(id).unwrap_or(0))
                .or_default()
                .push(id);
        }
        let key = |id: &i32| (self.area_names[id].to_lowercase(), *id);
        for children in children_of.values_mut() {
            children.sort_by_cached_key(key);
        }
        let mut entries = Vec::with_capacity(self.area_names.len());
        let mut listed = HashSet::new();
        let mut walk = |mut pending: Vec<AreaListEntry>, entries: &mut Vec<AreaListEntry>| {
            while let Some(mut entry) = pending.pop() {
                if !listed.insert(entry.area_id) {
                    continue;
                }
                let children = children_of.get(&entry.area_id);
                entry.has_children = children.is_some();
                entries.push(entry);
                for &child in children.into_iter().flatten().rev() {
                    pending.push(AreaListEntry {
                        area_id: child,
                        depth: entry.depth + 1,
                        parent_id: entry.area_id,
                        has_children: false,
                    });
                }
            }
        };
        let top = |area_id| AreaListEntry {
            area_id,
            depth: 0,
            parent_id: 0,
            has_children: false,
        };
        let roots = children_of
            .get(&0)
            .into_iter()
            .flatten()
            .rev()
            .map(|id| top(*id))
            .collect();
        walk(roots, &mut entries);
        let mut unreached: Vec<i32> = children_of.values().flatten().copied().collect();
        unreached.sort_by_cached_key(key);
        for id in unreached {
            walk(vec![top(id)], &mut entries);
        }
        entries
    }

    /// Mudlet: `setGridMode()`: switches the area's grid mode and recalculates its span.
    pub fn set_grid_mode(&mut self, area_id: i32, on: bool) -> bool {
        let Some(area) = self.areas.get_mut(&area_id) else {
            return false;
        };
        area.grid_mode = on;
        area.calc_span(&self.rooms);
        self.unsaved = true;
        true
    }

    /// False if there is no such area or the zoom is below the minimum.
    pub fn set_2d_map_zoom(&mut self, area_id: i32, zoom: f64) -> bool {
        match self.areas.get_mut(&area_id) {
            Some(a) if zoom >= MIN_XY_ZOOM => {
                a.last_2d_map_zoom = zoom;
                true
            }
            _ => false,
        }
    }

    pub fn get_2d_map_zoom(&self, area_id: i32) -> f64 {
        self.areas.get(&area_id).map_or(DEFAULT_XY_ZOOM, |a| a.last_2d_map_zoom)
    }

    /// Empties the map; only the default area remains.
    pub fn clear_map_db(&mut self) {
        let keep = (self.deleted_room_exits_as_stubs, self.map_generation + 1);
        *self = RoomDB::new();
        (self.deleted_room_exits_as_stubs, self.map_generation) = keep;
    }

    /// Key under which an exit's weight, door and custom line are stored.
    pub fn exit_key(dir: i32) -> Option<&'static str> {
        dir_code_to_short_string(dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::*;

    /// Rooms 1-2-3 in a west-east row in area 1, room 4 north of 2 in
    /// area 2, all linked both ways.
    fn sample() -> RoomDB {
        let mut db = RoomDB::new();
        for (id, x, y, area) in [(1, 0, 0, 1), (2, 1, 0, 1), (3, 2, 0, 1), (4, 1, -1, 2)] {
            assert!(db.add_room(id));
            assert!(db.set_room_coordinates(id, x, y, 0));
            assert!(db.set_room_area(id, area));
        }
        for (a, b, dir) in [(1, 2, DIR_EAST), (2, 3, DIR_EAST), (2, 4, DIR_NORTH)] {
            assert!(db.set_exit(a, b, dir));
            assert!(db.set_exit(b, a, reverse_dir(dir).unwrap()));
        }
        db
    }

    #[test]
    fn rooms_need_positive_ids() {
        let mut db = RoomDB::new();
        assert!(!db.add_room(0));
        assert_eq!(db.take_errors().len(), 1);
        assert!(db.add_room(7));
        assert!(!db.add_room(7));
        assert_eq!(db.room(7).unwrap().area(), -1);
        assert!(db.area(-1).unwrap().rooms().is_empty());
    }

    #[test]
    fn exits_feed_entrances_and_area_exits() {
        let db = sample();
        assert_eq!(db.entrances(2), vec![1, 3, 4]);
        let a1 = db.area(1).unwrap();
        assert_eq!(a1.area_exits().get(&2), Some(&vec![(4, DIR_NORTH)]));
        assert_eq!(a1.area_exit_room_data(db.rooms()), vec![(2, "north".to_owned(), 4)]);
        assert_eq!(db.area(2).unwrap().area_exit_room_ids(), vec![4]);
        assert_eq!((a1.min_x, a1.max_x), (0, 2));
    }

    #[test]
    fn moving_a_room_between_areas_updates_both() {
        let mut db = sample();
        assert!(db.set_room_area(4, 1));
        assert!(db.area(1).unwrap().area_exits().is_empty());
        assert!(db.area(2).unwrap().rooms().is_empty());
        assert_eq!(db.area(1).unwrap().max_y, 1); // -y of room 4

        assert!(db.set_room_area(3, 2));
        assert_eq!(db.area(1).unwrap().area_exits().get(&2), Some(&vec![(3, DIR_EAST)]));
        assert_eq!(db.area(2).unwrap().area_exits().get(&3), Some(&vec![(2, DIR_WEST)]));
        assert!(!db.set_room_area(3, 0));
        assert_eq!(db.room(3).unwrap().area(), 2);
    }

    #[test]
    fn set_exit_clears_stub_and_extras() {
        let mut db = sample();
        assert!(!db.set_exit_stub(1, DIR_EAST, true));
        assert!(db.set_exit_stub(1, DIR_WEST, true));
        assert!(db.set_exit(1, 3, DIR_WEST));
        assert!(!db.room(1).unwrap().has_exit_stub(DIR_WEST));
        assert!(!db.set_exit(1, 99, DIR_UP));
        assert!(!db.set_exit(1, 2, DIR_OTHER));

        db.set_door(1, "e", 2);
        db.set_exit_weight(1, "e", 9);
        db.set_exit_lock(1, DIR_EAST, true);
        assert!(db.set_exit(1, -1, DIR_EAST));
        let r = db.room(1).unwrap();
        assert_eq!(
            (r.door("e"), r.has_exit_weight("e"), r.has_exit_lock(DIR_EAST)),
            (0, false, false)
        );
        assert_eq!(db.entrances(2), vec![3, 4]);
    }

    #[test]
    fn special_exits() {
        let mut db = sample();
        assert!(db.set_special_exit(1, 4, "climb wall"));
        assert_eq!(db.entrances(4), vec![1, 2]);
        assert_eq!(
            db.area(1).unwrap().area_exit_room_data(db.rooms()),
            vec![(1, "climb wall".to_owned(), 4), (2, "north".to_owned(), 4)]
        );
        assert!(db.set_special_exit_lock(1, "climb wall", true));
        assert!(!db.set_special_exit_lock(1, "dig", true));
        db.set_exit_weight(1, "climb wall", 5);
        assert!(db.set_special_exit(1, 0, "climb wall"));
        let r = db.room(1).unwrap();
        assert!(!r.has_special_exit_lock("climb wall") && !r.has_exit_weight("climb wall"));
        assert_eq!(db.entrances(4), vec![2]);
        assert!(db.area(1).unwrap().area_exits().get(&1).is_none());
    }

    #[test]
    fn removing_a_room_repairs_its_neighbours() {
        let mut db = sample();
        db.set_special_exit(4, 2, "jump");
        db.set_door(1, "e", 3);
        db.take_events();
        db.graph_needs_update = false;
        assert!(db.remove_room(2));
        assert!(!db.remove_room(2));
        assert_eq!(db.take_events(), vec![MapEvent::RoomDeleted(2)]);
        assert!(db.graph_needs_update);
        assert!(db.room(1).unwrap().exit(DIR_EAST) == -1 && db.room(1).unwrap().door("e") == 0);
        assert!(db.room(4).unwrap().special_exits().is_empty());
        assert!(db.entrances(2).is_empty() && db.entrances(1).is_empty());
        assert_eq!(
            db.area(1).unwrap().rooms().iter().copied().collect::<Vec<_>>(),
            vec![1, 3]
        );
        assert!(db.area(2).unwrap().area_exits().is_empty());
        assert_eq!(db.lowest_free_room_id(1), 2);
        assert_eq!(db.lowest_free_room_id(4), 5);
    }

    #[test]
    fn removed_room_can_leave_stubs() {
        let mut db = sample();
        db.deleted_room_exits_as_stubs = true;
        db.set_door(1, "e", 3);
        db.remove_room(2);
        let r = db.room(1).unwrap();
        assert!(r.has_exit_stub(DIR_EAST));
        assert_eq!(r.door("e"), 3);

        assert_eq!(db.room(4).unwrap().exit_stubs(), [DIR_SOUTH]);

        // Not when the whole area goes.
        let mut db = sample();
        db.deleted_room_exits_as_stubs = true;
        assert!(db.remove_area(1));
        assert!(db.room(1).is_none() && db.room(3).is_none());
        let r = db.room(4).unwrap();
        assert!(r.exit(DIR_SOUTH) == -1 && r.exit_stubs().is_empty());
        assert!(db.area(1).is_none() && !db.area_names().contains_key(&1));
    }

    #[test]
    fn area_names_and_ids() {
        let mut db = RoomDB::new();
        assert_eq!(db.area_names()[&-1], DEFAULT_AREA_NAME);
        assert_eq!(db.add_area_named("Town"), 1);
        assert_eq!(db.add_area_named("Town"), 0);
        assert_eq!(db.add_area_named(""), 0);
        assert!(db.add_area_id(5));
        assert!(db.add_area_id(6));
        assert_eq!(db.area_names()[&5], "Unnamed Area");
        assert_eq!(db.area_names()[&6], "Unnamed Area_001");
        assert!(!db.add_area_id(5));
        assert!(!db.add_area_id(0));
        assert!(db.set_area_name(5, "Forest"));
        assert!(db.set_area_name(5, "Forest"));
        assert!(!db.set_area_name(6, "Forest"));
        assert!(!db.set_area_name(-1, "Nowhere"));
        assert!(db.remove_area_named("Town"));
        // The id hint does not go back.
        assert_eq!(db.add_area_named("Docks"), 2);
        assert!(!db.add_area_with_name(2, "Other"));
        assert!(db.add_area_with_name(9, "Other"));
    }

    #[test]
    fn area_parents() {
        use AreaParentResult::*;
        let mut db = RoomDB::new();
        let world = db.add_area_named("World");
        let town = db.add_area_named("town");
        let inn = db.add_area_named("Inn");
        let alley = db.add_area_named("alley");
        assert_eq!(db.set_area_parent(town, Some(world)), Changed);
        assert_eq!(db.set_area_parent(town, Some(world)), Unchanged);
        assert_eq!(db.set_area_parent(inn, Some(town)), Changed);
        assert_eq!(db.set_area_parent(alley, Some(town)), Changed);
        assert_eq!(db.set_area_parent(world, Some(inn)), ParentInside);
        assert_eq!(db.set_area_parent(world, Some(world)), OwnParent);
        assert_eq!(db.set_area_parent(world, Some(77)), NoSuchParent);
        assert_eq!(db.set_area_parent(77, None), NoSuchArea);
        assert_eq!(db.set_area_parent(-1, Some(world)), DefaultAreaNested);
        assert_eq!(db.set_area_parent(inn, Some(-1)), DefaultAreaAsParent);
        assert!(db.area(world).unwrap().is_zone && db.area(town).unwrap().is_zone);
        assert!(!db.area(inn).unwrap().is_zone);

        assert_eq!(db.area_children(None, false), vec![-1, world]);
        assert_eq!(db.area_children(Some(world), true), vec![town, inn, alley]);
        let order: Vec<(i32, i32)> = db
            .areas_in_list_order(false)
            .iter()
            .map(|e| (e.area_id, e.depth))
            .collect();
        assert_eq!(order, vec![(world, 0), (town, 1), (alley, 2), (inn, 2)]);
        assert_eq!(db.areas_in_list_order(true)[0].area_id, -1);

        db.take_events();
        assert!(db.remove_area(town));
        assert_eq!(db.area_parent(inn), Some(world));
        assert_eq!(
            db.take_events(),
            vec![
                MapEvent::AreaParentChanged {
                    area: inn,
                    old_parent: Some(town),
                    new_parent: Some(world)
                },
                MapEvent::AreaParentChanged {
                    area: alley,
                    old_parent: Some(town),
                    new_parent: Some(world)
                },
            ]
        );
        assert_eq!(db.set_area_parent(inn, None), Changed);
        assert_eq!(db.set_area_parent(alley, None), Changed);
        assert!(!db.area(world).unwrap().is_zone);
    }

    #[test]
    fn parent_loops_are_cut_and_listed() {
        let mut db = RoomDB::new();
        let a = db.add_area_named("A");
        let b = db.add_area_named("B");
        db.areas.get_mut(&a).unwrap().zone_area_ref = b;
        db.areas.get_mut(&b).unwrap().zone_area_ref = a;
        let listed: Vec<i32> = db.areas_in_list_order(false).iter().map(|e| e.area_id).collect();
        assert_eq!(listed, vec![a, b]);
        db.repair_area_parents();
        assert_eq!((db.area_parent(a), db.area_parent(b)), (None, Some(a)));
    }

    /// How loops were cut before it took one pass: a walk to the top from each area.
    fn repair_by_walking_each_chain(db: &mut RoomDB) {
        for id in db.areas.keys().copied().collect::<Vec<_>>() {
            let mut seen = HashSet::from([id]);
            let mut ancestor = db.area_parent(id);
            while let Some(a) = ancestor {
                if a == id {
                    db.areas.get_mut(&id).unwrap().zone_area_ref = 0;
                    break;
                }
                if !seen.insert(a) {
                    break;
                }
                ancestor = db.area_parent(a);
            }
        }
    }

    #[test]
    fn one_pass_cuts_the_same_loops_as_a_walk_from_each_area() {
        let mut seed = 1_u64;
        let mut random = |below: i32| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((seed >> 33) % below as u64) as i32
        };
        let mut cut = 0;
        for _ in 0..5000 {
            let count = 1 + random(9);
            let mut db = RoomDB::new();
            for id in 1..=count {
                db.add_area_with_name(id, &id.to_string());
            }
            // An area can have a name and no record.
            db.areas.remove(&(1 + random(count * 3)));
            for a in db.areas.values_mut() {
                a.zone_area_ref = random(count + 1);
            }
            let parents = |db: &RoomDB| {
                db.areas
                    .iter()
                    .map(|(id, a)| (*id, a.zone_area_ref))
                    .collect::<Vec<_>>()
            };
            let mut old = RoomDB::new();
            old.areas.clone_from(&db.areas);
            old.areas.get_mut(&-1).unwrap().zone_area_ref = 0;
            old.area_names.clone_from(&db.area_names);
            let before = parents(&old);
            repair_by_walking_each_chain(&mut old);
            db.repair_area_parents();
            assert_eq!(parents(&db), parents(&old), "{before:?}");
            cut += usize::from(parents(&old) != before);
        }
        assert!(cut > 1000, "{cut}");
    }

    /// A walk from each area takes minutes here, one pass well under a second.
    #[test]
    fn a_long_chain_of_areas_is_repaired_at_once() {
        const AREAS: i32 = 30_000;
        for last in [0, 1] {
            let mut db = RoomDB::new();
            for id in 1..=AREAS {
                db.area_names.insert(id, id.to_string());
                let area = db.areas.entry(id).or_default();
                area.zone_area_ref = if id == AREAS { last } else { id + 1 };
            }
            let start = std::time::Instant::now();
            db.repair_area_parents();
            assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
            assert_eq!(db.area_parent(1), (last == 0).then_some(2));
            assert_eq!(db.area_parent(AREAS), (last == 1).then_some(1));
        }
    }

    #[test]
    fn room_hashes_are_unique() {
        let mut db = sample();
        assert!(db.set_room_hash(1, "abc"));
        assert!(!db.set_room_hash(1, "abc"));
        assert!(db.set_room_hash(2, "abc"));
        assert_eq!((db.room_hash(1), db.room_by_hash("abc")), (None, Some(2)));
        assert!(db.set_room_hash(2, ""));
        assert_eq!(db.room_by_hash("abc"), None);
        db.set_room_hash(3, "x");
        db.remove_room(3);
        assert_eq!(db.room_by_hash("x"), None);
    }

    #[test]
    fn loader_path_and_clear() {
        let mut db = RoomDB::new();
        let mut r1 = Room::new(0);
        r1.area = 3;
        r1.exits[(DIR_UP - 1) as usize] = 2;
        let mut r2 = Room::new(0);
        r2.area = 4;
        assert!(db.add_room_with(1, r1, true));
        assert!(db.add_room_with(2, r2.clone(), true));
        assert!(!db.add_room_with(2, r2, true));
        db.build_areas();
        db.restore_area(3, Area::new(), "Loaded");
        db.set_area_rooms(3, &BTreeSet::from([1]));
        db.set_area_rooms(4, &BTreeSet::from([2]));
        db.clean_areas();
        assert_eq!(db.area(3).unwrap().area_exits().get(&1), Some(&vec![(2, DIR_UP)]));
        assert_eq!(db.entrances(2), vec![1]);
        assert!(db.set_2d_map_zoom(3, 5.0) && !db.set_2d_map_zoom(3, 1.0));
        assert_eq!((db.get_2d_map_zoom(3), db.get_2d_map_zoom(8)), (5.0, DEFAULT_XY_ZOOM));

        db.clear_map_db();
        assert_eq!((db.room_count(), db.areas().len(), db.map_generation()), (0, 1, 1));
        assert_eq!(db.add_area_named("Fresh"), 1);
    }

    #[test]
    fn bulk_removal_and_user_data_bool() {
        let mut db = sample();
        db.remove_rooms(&BTreeSet::from([1, 2, 99]));
        assert_eq!(db.room_count(), 2);
        assert_eq!(db.room(3).unwrap().exit(DIR_WEST), -1);
        assert_eq!(db.room(4).unwrap().exit(DIR_SOUTH), -1);
        assert!(db.entrances(3).is_empty() && db.entrances(2).is_empty());

        let ud = &mut db.room_mut(3).unwrap().user_data;
        assert!(user_data_bool(ud, ROOM_UI_SHOWNAME, true));
        set_user_data_bool(ud, ROOM_UI_SHOWNAME, false);
        assert!(!user_data_bool(ud, ROOM_UI_SHOWNAME, true));
        ud.insert("k".into(), "Yes".into());
        assert!(user_data_bool(ud, "k", false));
    }
}
