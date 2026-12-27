// Ported from Mudlet src/TMap.cpp (audit), src/TRoomDB.cpp (auditRooms),
// src/TRoom.cpp (audit, auditExits, auditExit) at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2014-2017 by Ahmed Charles,
// 2014-2024, 2026 by Stephen Lyons, 2025 by Lecker Kebap. GPL-2.0-or-later
// upstream; this port GPL-3.0-or-later.

//! The map audit that follows a map load: repairs ids that cannot be used
//! and exits and exit details that contradict each other, and says what it
//! did. Ported from Mudlet's `TMap::audit`, `TRoomDB::auditRooms`,
//! `TRoom::audit`, `TRoom::auditExits` and `TRoom::auditExit`; the message
//! texts are those of Mudlet's map error log.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use super::super::room::Room;
use super::super::{
    dir_code_to_short_string, DIR_DOWN, DIR_EAST, DIR_IN, DIR_NORTH, DIR_NORTHEAST, DIR_NORTHWEST, DIR_OTHER, DIR_OUT,
    DIR_SOUTH, DIR_SOUTHEAST, DIR_SOUTHWEST, DIR_UP, DIR_WEST,
};
use super::RoomDB;

/// What an audit repaired, grouped as in Mudlet's map error log. Room and
/// area messages are under the id they are about; a renumbered one has
/// messages under its old and its new id.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AuditReport {
    pub map: Vec<String>,
    pub areas: BTreeMap<i32, Vec<String>>,
    pub rooms: BTreeMap<i32, Vec<String>>,
    /// Old (below 1) room id -> new id.
    pub room_remapping: BTreeMap<i32, i32>,
    /// Old (0 or below -1) area id -> new id.
    pub area_remapping: BTreeMap<i32, i32>,
}

impl AuditReport {
    /// Nothing had to be repaired.
    pub fn is_clean(&self) -> bool {
        self.map.is_empty() && self.areas.is_empty() && self.rooms.is_empty()
    }

    /// All messages as one list: the map's, then per area, then per room.
    ///
    /// A large damaged map has a million of them, so each one is given away
    /// and never held twice.
    pub fn into_lines(self) -> Vec<String> {
        let mut lines = self.map;
        for (id, messages) in self.areas {
            lines.extend(messages.into_iter().map(|m| format!("Area id: {id}: {m}")));
        }
        for (id, messages) in self.rooms {
            lines.extend(messages.into_iter().map(|m| format!("Room id: {id}: {m}")));
        }
        lines
    }

    fn area(&mut self, id: i32, message: String) {
        self.areas.entry(id).or_default().push(message);
    }

    fn room(&mut self, id: i32, message: String) {
        self.rooms.entry(id).or_default().push(message);
    }
}

fn usable_area_id(id: i32) -> bool {
    id > 0 || id == -1
}

/// Width and height of an encoded PNG image, 0 for anything else.
fn png_size(data: &[u8]) -> (f64, f64) {
    if data.len() < 24 || !data.starts_with(b"\x89PNG\r\n\x1a\n") {
        return (0.0, 0.0);
    }
    let be = |at: usize| f64::from(u32::from_be_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]));
    (be(16), be(20))
}

impl RoomDB {
    /// Audits the whole map. Area membership is not touched: the caller
    /// derives it afterwards ([`RoomDB::finish_load`]), from the area each
    /// room names as its own.
    pub fn audit(&mut self) -> AuditReport {
        let mut report = AuditReport::default();
        self.audit_label_sizes();
        self.audit_area_ids(&mut report);
        self.audit_room_ids(&mut report);

        let existing: HashSet<i32> = self.rooms.keys().copied().collect();
        let mut ids: Vec<i32> = existing.iter().copied().collect();
        ids.sort_unstable();
        for id in ids {
            let Some(room) = self.rooms.get_mut(&id) else {
                continue;
            };
            let mut messages = Vec::new();
            if remove_duplicates(&mut room.exit_stubs) {
                messages.push(
                    "[ INFO ]  - Duplicate exit stub identifiers found in room, this is an anomaly but has been cleaned up easily."
                        .to_owned(),
                );
            }
            if remove_duplicates(&mut room.exit_locks) {
                messages.push(
                    "[ INFO ]  - Duplicate exit lock identifiers found in room, this is an anomaly but has been cleaned up easily."
                        .to_owned(),
                );
            }
            audit_room(
                room,
                &existing,
                &report.room_remapping,
                &report.area_remapping,
                &mut messages,
            );
            if !messages.is_empty() {
                report.rooms.entry(id).or_default().extend(messages);
            }
        }

        // Exits may have gone or changed target, and renumbered rooms had no
        // entrance records at all.
        self.entrances.clear();
        self.entrances_by_source.clear();
        for id in existing {
            self.update_entrance_map(id, true);
        }

        self.audit_room_hashes(&mut report);
        report
    }

    /// A label size that is no number becomes the size of the label's image.
    fn audit_label_sizes(&mut self) {
        for label in self.areas.values_mut().flat_map(|a| a.labels.values_mut()) {
            let (width, height) = png_size(&label.pix);
            if !label.size.0.is_finite() {
                label.size.0 = width;
            }
            if !label.size.1.is_finite() {
                label.size.1 = height;
            }
        }
    }

    /// Creates the areas rooms and names refer to and gives every area with
    /// an id of 0 or below -1 a new one.
    fn audit_area_ids(&mut self, report: &mut AuditReport) {
        let mut used: BTreeSet<i32> = self.rooms.values().map(|r| r.area).collect();
        used.extend(self.area_names.keys().copied());

        let missing: Vec<i32> = used
            .iter()
            .copied()
            .filter(|id| usable_area_id(*id) && !self.areas.contains_key(id))
            .collect();
        if !missing.is_empty() {
            report.map.push(format!(
                "[ ALERT ] - {} area(s) detected as missing in map: adding it/them in. Look for further messages related to the rooms that is/are supposed to be in this/these area(s)...",
                missing.len()
            ));
            let mut names = "[ INFO ]  - The missing area(s) are now called:\n(ID) ==> \"name\"".to_owned();
            for id in missing {
                report.area(
                    id,
                    "[ ALERT ] - Area with this id expected but not found, will be created.".to_owned(),
                );
                self.add_area_id(id);
                names.push_str(&format!("\n{id} ==> \"{}\"", self.area_names[&id]));
            }
            report.map.push(names);
        }

        used.extend(self.areas.keys().copied());
        let bad: Vec<i32> = used.into_iter().filter(|id| !usable_area_id(*id)).collect();
        if bad.is_empty() {
            return;
        }
        report.map.push(format!(
            "[ ALERT ] - Bad, (less than +1 and not the reserved -1) area ids found (count: {}) in map!  Look for further messages related to this for each affected area ...",
            bad.len()
        ));
        let mut replacement = 0;
        for faulty in bad {
            replacement += 1;
            while self.areas.contains_key(&replacement) {
                replacement += 1;
            }
            report.area(
                faulty,
                format!("[ INFO ]  - The area with this bad id was renumbered to: {replacement}."),
            );
            report.area(
                replacement,
                format!("[ INFO ]  - This area was renumbered from the bad id: {faulty}."),
            );
            let mut area = self.areas.remove(&faulty).unwrap_or_default();
            let name = match self.area_names.remove(&faulty) {
                Some(name) => name,
                None => self.unused_unnamed_area_name(),
            };
            self.area_names.insert(replacement, name);
            area.user_data
                .insert("audit.remapped_id".to_owned(), faulty.to_string());
            area.is_dirty = true;
            self.areas.insert(replacement, area);
            report.area_remapping.insert(faulty, replacement);
        }
    }

    /// Gives every room with an id below 1 the lowest unused id.
    fn audit_room_ids(&mut self, report: &mut AuditReport) {
        let mut bad: Vec<i32> = self.rooms.keys().copied().filter(|id| *id < 1).collect();
        if bad.is_empty() {
            return;
        }
        bad.sort_unstable();
        report.map.push(format!(
            "[ ALERT ] - Bad, (less than +1) room ids found (count: {}) in map!  Look for further messages related to this for each affected room ...",
            bad.len()
        ));
        let mut new_id = 0;
        for old in bad {
            new_id += 1;
            while self.rooms.contains_key(&new_id) {
                new_id += 1;
            }
            report.room(
                old,
                format!("[ INFO ]  - This room with the bad id was renumbered to: {new_id}."),
            );
            report.room(
                new_id,
                format!("[ INFO ]  - This room was renumbered from the bad id: {old}."),
            );
            if let Some(mut room) = self.rooms.remove(&old) {
                room.user_data.insert("audit.remapped_id".to_owned(), old.to_string());
                room.id = new_id;
                self.rooms.insert(new_id, room);
            }
            if let Some(hash) = self.room_to_hash.remove(&old) {
                self.hash_to_room.insert(hash.clone(), new_id);
                self.room_to_hash.insert(new_id, hash);
            }
            self.room_id_freed(old);
            report.room_remapping.insert(old, new_id);
        }
    }

    /// Drops room hashes that are empty or of a room that does not exist.
    fn audit_room_hashes(&mut self, report: &mut AuditReport) {
        let dropped: Vec<String> = self
            .hash_to_room
            .iter()
            .filter(|(hash, id)| hash.is_empty() || !self.rooms.contains_key(id))
            .map(|(hash, _)| hash.clone())
            .collect();
        for hash in &dropped {
            if let Some(id) = self.hash_to_room.remove(hash) {
                if self.room_to_hash.get(&id) == Some(hash) {
                    self.room_to_hash.remove(&id);
                }
            }
        }
        if !dropped.is_empty() {
            report.map.push(format!(
                "[ INFO ]  - {} room hash(es) that named a room which does not exist, or that were empty, have been removed.",
                dropped.len()
            ));
        }
    }
}

/// Keeps the first of each value; true if there was a duplicate.
fn remove_duplicates(list: &mut Vec<i32>) -> bool {
    let before = list.len();
    let mut seen = BTreeSet::new();
    list.retain(|v| seen.insert(*v));
    list.len() != before
}

/// `TRoom::dirCodeToDisplayName`.
fn dir_display_name(dir: i32) -> &'static str {
    match dir {
        DIR_NORTH => "North",
        DIR_NORTHEAST => "North-east",
        DIR_NORTHWEST => "North-west",
        DIR_SOUTH => "South",
        DIR_SOUTHEAST => "South-east",
        DIR_SOUTHWEST => "South-west",
        DIR_EAST => "East",
        DIR_WEST => "West",
        DIR_UP => "Up",
        DIR_DOWN => "Down",
        DIR_IN => "In",
        DIR_OUT => "Out",
        DIR_OTHER => "Other",
        _ => "Unknown",
    }
}

/// `TRoom::auditExitDisplayName`: the diagonals without a hyphen.
fn audit_exit_display_name(dir: i32) -> &'static str {
    match dir {
        DIR_NORTHEAST => "Northeast",
        DIR_NORTHWEST => "Northwest",
        DIR_SOUTHEAST => "Southeast",
        DIR_SOUTHWEST => "Southwest",
        _ => dir_display_name(dir),
    }
}

/// The exit details of a room that no exit has accounted for yet; what is
/// left at the end belongs to no exit and is removed.
struct Pools {
    weights: BTreeMap<String, i32>,
    stubs: BTreeSet<i32>,
    locks: BTreeSet<i32>,
    doors: BTreeMap<String, i32>,
    lines: BTreeSet<String>,
}

impl Pools {
    fn remove_key(&mut self, key: &str) {
        self.weights.remove(key);
        self.doors.remove(key);
        self.lines.remove(key);
    }
}

/// The order `TRoom::auditExits` goes through the normal exits in.
const EXIT_ORDER: [i32; 12] = [
    DIR_NORTH,
    DIR_NORTHEAST,
    DIR_NORTHWEST,
    DIR_SOUTH,
    DIR_SOUTHEAST,
    DIR_SOUTHWEST,
    DIR_EAST,
    DIR_WEST,
    DIR_UP,
    DIR_DOWN,
    DIR_IN,
    DIR_OUT,
];

/// `TRoom::audit`: `existing` holds the ids of all rooms, renumbered ones
/// under their new id.
fn audit_room(
    room: &mut Room,
    existing: &HashSet<i32>,
    room_remapping: &BTreeMap<i32, i32>,
    area_remapping: &BTreeMap<i32, i32>,
    messages: &mut Vec<String>,
) {
    if let Some(&area) = area_remapping.get(&room.area) {
        room.user_data
            .insert("audit.remapped_area".to_owned(), room.area.to_string());
        room.area = area;
    }

    let id = room.id;
    let mut pools = Pools {
        weights: room.exit_weights.clone(),
        stubs: room.exit_stubs.iter().copied().collect(),
        locks: room.exit_locks.iter().copied().collect(),
        doors: room.doors.clone(),
        lines: room.custom_lines.keys().cloned().collect(),
    };
    let lines_before = room.custom_lines.len();

    for dir in EXIT_ORDER {
        audit_exit(room, dir, &mut pools, existing, room_remapping, messages);
    }

    let names: Vec<String> = room.special_exits.keys().cloned().collect();
    for name in &names {
        let to = room.special_exits[name];
        if name.is_empty() {
            messages.push(format!(
                "[ WARN ]  - In room ID: {id:06} removing invalid (special) exit to {to:06} (with no name!)"
            ));
            room.special_exits.remove(name);
        } else if let Some(&new) = room_remapping.get(&to) {
            room.user_data
                .insert(format!("audit.remapped_special_exit.{name}"), to.to_string());
            messages.push(format!(
                "[ INFO ]  - In room with ID: {id} correcting special exit \"{name}\" that was to room with an exit to invalid room: {to} to now go to: {new}."
            ));
            room.special_exits.insert(name.clone(), new);
        }
    }
    for name in names.iter().filter(|n| !n.is_empty()) {
        let to = room.special_exits[name];
        if to > 0 && existing.contains(&to) {
            pools.remove_key(name);
            continue;
        }
        if to > 0 {
            let key = format!("audit.removed_valid_but_missing_special_exit.{name}");
            messages.push(format!(
                "[ WARN ]  - Room with ID: {id} has a special exit \"{name}\" with an exit to: {to} but that room does not exist.  The exit will be removed (but the destination room ID will be stored in the room user data under a key: \"{key}\")."
            ));
            room.user_data.insert(key, to.to_string());
        } else {
            let key = format!("audit.removed_invalid_special_exit.{name}");
            messages.push(format!(
                "[ INFO ]  - In room with ID: {id} special exit \"{name}\" that was to room with an invalid ID: {to} that does not exist.  The exit will be removed (the bad destination room ID will be stored in the room user data under a key: \"{key}\")."
            ));
            room.user_data.insert(key, to.to_string());
        }
        room.special_exits.remove(name);
        room.remove_special_exit_extras(name);
        pools.remove_key(name);
    }

    if !pools.doors.is_empty() {
        let mut extras = Vec::new();
        for (key, status) in &pools.doors {
            room.doors.remove(key);
            let kind = match status {
                0 => "{none}",
                1 => "(open)",
                2 => "(closed)",
                3 => "(locked)",
                _ => "{invalid}",
            };
            extras.push(format!("{key} {kind}"));
        }
        messages.push(format!(
            "[ INFO ]  - In room with ID: {id} found one or more surplus door items that were removed: {}.",
            extras.join(", ")
        ));
    }
    if !pools.weights.is_empty() {
        let mut extras = Vec::new();
        for (key, weight) in &pools.weights {
            room.exit_weights.remove(key);
            extras.push(format!("\"{key}\"({weight})"));
        }
        messages.push(format!(
            "[ INFO ]  - In room with ID: {id} found one or more surplus weight items that were removed: {}.",
            extras.join(", ")
        ));
    }
    if !pools.locks.is_empty() {
        room.exit_locks.retain(|d| !pools.locks.contains(d));
        let extras: Vec<&str> = pools.locks.iter().map(|d| dir_display_name(*d)).collect();
        messages.push(format!(
            "[ INFO ]  - In room with ID: {id} found one or more surplus exit lock items that were removed: {}.",
            extras.join(", ")
        ));
    }
    if !pools.stubs.is_empty() {
        room.exit_stubs.retain(|d| !pools.stubs.contains(d));
        let extras: Vec<&str> = pools.stubs.iter().map(|d| dir_display_name(*d)).collect();
        messages.push(format!(
            "[ INFO ]  - In room with ID: {id} found one or more surplus exit stub items that were removed: {}.",
            extras.join(", ")
        ));
    }

    // Also true for a coordinate that is no number.
    let outside = |v: f64| !(v >= f64::from(i32::MIN) && v <= f64::from(i32::MAX));
    let out_of_range: Vec<String> = room
        .custom_lines
        .iter()
        .filter(|(_, line)| line.points.iter().any(|p| outside(p.0) || outside(p.1)))
        .map(|(key, _)| key.clone())
        .collect();
    if !out_of_range.is_empty() {
        for key in &out_of_range {
            room.custom_lines.remove(key);
            pools.lines.remove(key);
        }
        messages.push(format!(
            "[ INFO ]  - In room with ID: {id} found one or more custom lines with a point outside the range of room coordinates, which were removed: {}.",
            out_of_range.join(", ")
        ));
    }
    if !pools.lines.is_empty() {
        let mut extras = Vec::new();
        for key in &pools.lines {
            room.custom_lines.remove(key);
            extras.push(if key.is_empty() { "<empty string>" } else { key.as_str() });
        }
        messages.push(format!(
            "[ INFO ]  - In room with ID: {id} found one or more surplus custom line elements that were removed: {}.",
            extras.join(", ")
        ));
    }
    if room.custom_lines.len() != lines_before {
        room.calc_bounds();
    }
}

/// `TRoom::auditExit` for one normal exit.
fn audit_exit(
    room: &mut Room,
    dir: i32,
    pools: &mut Pools,
    existing: &HashSet<i32>,
    room_remapping: &BTreeMap<i32, i32>,
    messages: &mut Vec<String>,
) {
    let Some(key) = dir_code_to_short_string(dir) else {
        return;
    };
    let id = room.id;
    let name = audit_exit_display_name(dir);
    let slot = (dir - 1) as usize;
    let mut to = room.exits[slot];

    if to != -1 {
        if let Some(&new) = room_remapping.get(&to) {
            room.user_data
                .insert(format!("audit.remapped_exit.{dir}"), to.to_string());
            messages.push(format!(
                "[ INFO ]  - In room with ID: {id} correcting exit \"{name}\" that was to room with an exit to invalid room: {to} to now go to: {new}."
            ));
            to = new;
        }
    }

    if to > 0 && existing.contains(&to) {
        if room.exit_stubs.contains(&dir) {
            messages.push(format!(
                "[ ALERT ] - Room with ID: {id} has an exit \"{name}\" to: {to} but also has a stub exit in the same direction!  As a real exit precludes a stub, the latter will be removed."
            ));
            room.exit_stubs.retain(|d| *d != dir);
        }
    } else if to > 0 {
        // A stub can have a door and a lock, so those stay.
        let audit_key = format!("audit.made_stub_of_valid_but_missing_exit.{dir}");
        messages.push(format!(
            "[ WARN ]  - Room with ID: {id} has an exit \"{name}\" to: {to} but that room does not exist.  The exit will be removed (but the destination room ID will be stored in the room user data under a key: \"{audit_key}\") and the exit will be turned into a stub."
        ));
        room.user_data.insert(audit_key, to.to_string());
        if !room.exit_stubs.contains(&dir) {
            room.exit_stubs.push(dir);
        }
        to = -1;
        room.exit_weights.remove(key);
        room.custom_lines.remove(key);
    } else if to == -1 {
        if !room.exit_stubs.contains(&dir) {
            room.doors.remove(key);
            room.exit_locks.retain(|d| *d != dir);
        }
        room.exit_weights.remove(key);
        room.custom_lines.remove(key);
    } else {
        let audit_key = format!("audit.made_stub_of_invalid_exit.{dir}");
        let mut message = format!(
            "[ INFO ]  - In room with ID: {id} exit \"{name}\" that was to room with an invalid ID: {to} that does not exist.  The exit will be removed (the bad destination room ID will be stored in the room user data under a key: \"{audit_key}\") and the exit will be turned into a stub."
        );
        room.user_data.insert(audit_key, to.to_string());
        to = -1;
        if !room.exit_stubs.contains(&dir) {
            room.exit_stubs.push(dir);
        }
        if let Some(weight) = room.exit_weights.remove(key) {
            let weight_key = format!("audit.invalid_exit.{dir}.weight");
            message.push_str(&format!(
                "  It had a weight, this is recorded as user data with key: \"{weight_key}\"."
            ));
            room.user_data.insert(weight_key, weight.to_string());
        }
        messages.push(message);
        if room.custom_lines.remove(key).is_some() {
            messages.push(
                "[ WARN ]  - There was a custom exit line associated with the invalid exit but it has not been possible to salvage this, it has been lost!"
                    .to_owned(),
            );
        }
    }
    room.exits[slot] = to;
    pools.stubs.remove(&dir);
    pools.locks.remove(&dir);
    pools.remove_key(key);
}

#[cfg(test)]
mod tests {
    use super::super::super::area::Area;
    use super::super::super::room::{CustomLine, LineStyle};
    use super::super::super::MapLabel;
    use super::*;
    use crate::tchar::Color;

    fn line(points: &[(f64, f64)]) -> CustomLine {
        CustomLine {
            points: points.to_vec(),
            color: Color::rgb(255, 0, 0),
            style: LineStyle::Solid,
            arrow: false,
        }
    }

    fn room_in(area: i32) -> Room {
        let mut room = Room::new(0);
        room.area = area;
        room
    }

    fn has(messages: &[String], part: &str) -> bool {
        messages.iter().any(|m| m.contains(part))
    }

    #[test]
    fn a_sound_map_is_left_alone() {
        let mut db = RoomDB::new();
        db.add_area_id(4);
        let mut one = room_in(4);
        one.exits[(DIR_NORTH - 1) as usize] = 2;
        one.exit_weights.insert("n".to_owned(), 3);
        one.doors.insert("n".to_owned(), 2);
        one.exit_locks.push(DIR_NORTH);
        one.custom_lines.insert("n".to_owned(), line(&[(0.0, 1.0)]));
        one.special_exits.insert("climb".to_owned(), 2);
        one.doors.insert("climb".to_owned(), 1);
        one.exit_stubs.push(DIR_UP);
        one.doors.insert("up".to_owned(), 3);
        one.exit_locks.push(DIR_UP);
        db.add_room_with(1, one.clone(), true);
        db.add_room_with(2, room_in(4), true);
        db.set_room_hash(2, "abc");

        let report = db.audit();
        assert!(report.is_clean(), "{:?}", report.into_lines());
        one.id = 1;
        assert_eq!(db.room(1).unwrap(), &one);
        assert_eq!(db.entrances(2), vec![1]);
        assert_eq!(db.room_hash(2), Some("abc"));
    }

    #[test]
    fn bad_room_and_area_ids_are_renumbered() {
        let mut db = RoomDB::new();
        db.restore_file_area(0, Area::new());
        db.area_names.insert(0, "Zero".to_owned());
        let mut one = room_in(0);
        one.exits[(DIR_NORTH - 1) as usize] = 0;
        one.special_exits.insert("climb".to_owned(), -3);
        db.add_room_with(1, one, true);
        let mut zero = room_in(-5);
        zero.exits[(DIR_SOUTH - 1) as usize] = 1;
        db.restore_single_room(0, zero);
        db.restore_single_room(-3, room_in(7));
        db.hash_to_room.insert("h0".to_owned(), 0);
        db.room_to_hash.insert(0, "h0".to_owned());
        db.hash_to_room.insert("gone".to_owned(), 55);
        db.hash_to_room.insert(String::new(), 1);

        let report = db.audit();
        db.finish_load();
        assert_eq!(report.room_remapping, BTreeMap::from([(-3, 2), (0, 3)]));
        assert_eq!(report.area_remapping, BTreeMap::from([(-5, 1), (0, 2)]));

        let one = db.room(1).unwrap();
        assert_eq!(one.area, 2);
        assert_eq!(one.user_data["audit.remapped_area"], "0");
        assert_eq!(one.exits[(DIR_NORTH - 1) as usize], 3);
        assert_eq!(one.user_data["audit.remapped_exit.1"], "0");
        assert_eq!(one.special_exits["climb"], 2);
        assert_eq!(one.user_data["audit.remapped_special_exit.climb"], "-3");
        let three = db.room(3).unwrap();
        assert_eq!((three.id, three.area), (3, 1));
        assert_eq!(three.user_data["audit.remapped_id"], "0");
        assert_eq!(three.user_data["audit.remapped_area"], "-5");
        assert_eq!(db.room(2).unwrap().user_data["audit.remapped_id"], "-3");
        assert!(db.room(0).is_none() && db.room(-3).is_none());

        assert_eq!(db.room_hash(3), Some("h0"));
        assert_eq!(db.room_hashes().len(), 1);
        assert_eq!(db.entrances(3), vec![1]);
        assert_eq!(db.entrances(2), vec![1]);
        assert_eq!(db.entrances(1), vec![3]);

        assert_eq!(db.area_names()[&2], "Zero");
        // The missing area is made before the bad ones are renumbered.
        assert_eq!(db.area_names()[&7], "Unnamed Area");
        assert_eq!(db.area_names()[&1], "Unnamed Area_001");
        assert!(db.area(0).is_none() && db.area(-5).is_none());
        assert_eq!(db.area(2).unwrap().user_data["audit.remapped_id"], "0");
        assert_eq!(db.area(1).unwrap().rooms().iter().copied().collect::<Vec<_>>(), vec![3]);
        assert_eq!(db.area(2).unwrap().rooms().iter().copied().collect::<Vec<_>>(), vec![1]);
        assert_eq!(db.area(7).unwrap().rooms().iter().copied().collect::<Vec<_>>(), vec![2]);

        assert!(has(&report.map, "1 area(s) detected as missing"));
        assert!(has(&report.map, "7 ==> \"Unnamed Area\""), "{:#?}", report.map);
        assert!(has(&report.map, "area ids found (count: 2)"));
        assert!(has(&report.map, "room ids found (count: 2)"));
        assert!(has(&report.map, "2 room hash(es)"));
        assert_eq!(
            report.rooms[&0],
            vec!["[ INFO ]  - This room with the bad id was renumbered to: 3."]
        );
        assert!(has(&report.rooms[&3], "renumbered from the bad id: 0."));
        assert!(has(
            &report.rooms[&1],
            "correcting exit \"North\" that was to room with an exit to invalid room: 0 to now go to: 3."
        ));
        assert!(has(&report.areas[&0], "renumbered to: 2."));
        assert!(has(&report.into_lines(), "Room id: 0: [ INFO ]"));
    }

    #[test]
    fn exits_and_their_details_are_repaired() {
        let slot = |dir: i32| (dir - 1) as usize;
        let mut db = RoomDB::new();
        let mut room = room_in(-1);
        // To a room that does not exist: becomes a stub, door and lock stay.
        room.exits[slot(DIR_NORTH)] = 99;
        room.exit_weights.insert("n".to_owned(), 5);
        room.doors.insert("n".to_owned(), 2);
        room.exit_locks.push(DIR_NORTH);
        room.custom_lines.insert("n".to_owned(), line(&[(0.0, 5.0)]));
        // To an id no room can have.
        room.exits[slot(DIR_SOUTH)] = -7;
        room.exit_weights.insert("s".to_owned(), 3);
        room.custom_lines.insert("s".to_owned(), line(&[(0.0, -5.0)]));
        // A real exit and a stub; its line leaves the coordinate range.
        room.exits[slot(DIR_EAST)] = 2;
        room.exit_stubs.push(DIR_EAST);
        room.custom_lines.insert("e".to_owned(), line(&[(1.0e300, 0.0)]));
        room.exits[slot(DIR_NORTHEAST)] = 2;
        room.custom_lines.insert("ne".to_owned(), line(&[(4.0, f64::NAN)]));
        // No exit and no stub: nothing may hang on it.
        room.doors.insert("w".to_owned(), 1);
        room.exit_locks.push(DIR_WEST);
        room.exit_weights.insert("w".to_owned(), 9);
        // A stub keeps door and lock, not its weight.
        room.exit_stubs.extend([DIR_UP, DIR_UP]);
        room.doors.insert("up".to_owned(), 3);
        room.exit_locks.push(DIR_UP);
        room.exit_weights.insert("up".to_owned(), 2);
        room.special_exits.insert(String::new(), 2);
        room.special_exits.insert("jump".to_owned(), 77);
        room.doors.insert("jump".to_owned(), 2);
        room.exit_weights.insert("jump".to_owned(), 4);
        room.special_exit_locks.insert("jump".to_owned());
        room.special_exits.insert("bad".to_owned(), 0);
        room.special_exits.insert("good".to_owned(), 2);
        room.doors.insert("good".to_owned(), 1);
        // Details of exits that are not there at all.
        room.doors.insert("xyz".to_owned(), 7);
        room.exit_weights.insert("zzz".to_owned(), 8);
        room.exit_locks.push(DIR_OTHER);
        room.exit_stubs.push(14);
        room.custom_lines.insert("nowhere".to_owned(), line(&[(1.0, 1.0)]));
        room.calc_bounds();
        db.add_room_with(1, room, true);
        db.add_room_with(2, room_in(-1), true);

        let report = db.audit();
        assert!(
            report.map.is_empty() && report.areas.is_empty(),
            "{:?}",
            report.into_lines()
        );
        let room = db.room(1).unwrap();
        let mut exits = [-1; 12];
        exits[slot(DIR_EAST)] = 2;
        exits[slot(DIR_NORTHEAST)] = 2;
        assert_eq!(room.exits, exits);
        assert_eq!(room.exit_stubs, vec![DIR_UP, DIR_NORTH, DIR_SOUTH]);
        assert_eq!(room.exit_locks, vec![DIR_NORTH, DIR_UP]);
        assert_eq!(
            room.doors,
            BTreeMap::from([("good".to_owned(), 1), ("n".to_owned(), 2), ("up".to_owned(), 3)])
        );
        assert!(room.exit_weights.is_empty(), "{:?}", room.exit_weights);
        assert!(room.custom_lines.is_empty());
        assert_eq!((room.min_x, room.max_x, room.min_y, room.max_y), (0.0, 0.0, 0.0, 0.0));
        assert_eq!(room.special_exits, BTreeMap::from([("good".to_owned(), 2)]));
        assert!(room.special_exit_locks.is_empty());
        assert_eq!(
            room.user_data,
            BTreeMap::from([
                ("audit.invalid_exit.6.weight".to_owned(), "3".to_owned()),
                ("audit.made_stub_of_invalid_exit.6".to_owned(), "-7".to_owned()),
                (
                    "audit.made_stub_of_valid_but_missing_exit.1".to_owned(),
                    "99".to_owned()
                ),
                ("audit.removed_invalid_special_exit.bad".to_owned(), "0".to_owned()),
                (
                    "audit.removed_valid_but_missing_special_exit.jump".to_owned(),
                    "77".to_owned()
                ),
            ])
        );
        assert_eq!(db.entrances(2), vec![1]);
        assert!(db.entrances(99).is_empty() && db.entrances(77).is_empty());

        let messages = &report.rooms[&1];
        for part in [
            "Duplicate exit stub identifiers",
            "has an exit \"North\" to: 99 but that room does not exist.",
            "exit \"South\" that was to room with an invalid ID: -7",
            "recorded as user data with key: \"audit.invalid_exit.6.weight\".",
            "it has not been possible to salvage this, it has been lost!",
            "has an exit \"East\" to: 2 but also has a stub exit in the same direction!",
            "In room ID: 000001 removing invalid (special) exit to 000002 (with no name!)",
            "has a special exit \"jump\" with an exit to: 77 but that room does not exist.",
            "special exit \"bad\" that was to room with an invalid ID: 0 that",
            "surplus door items that were removed: xyz {invalid}.",
            "surplus weight items that were removed: \"zzz\"(8).",
            "surplus exit lock items that were removed: Other.",
            "surplus exit stub items that were removed: Unknown.",
            "outside the range of room coordinates, which were removed: e, ne.",
            "surplus custom line elements that were removed: nowhere.",
        ] {
            assert!(has(messages, part), "{part}: {messages:#?}");
        }
        // The south exit's message carries two of the parts.
        assert_eq!(messages.len(), 14, "{messages:#?}");
        assert!(!report.rooms.contains_key(&2));
    }

    #[test]
    fn label_sizes_that_are_no_number_come_from_the_image() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend([0, 0, 0, 40, 0, 0, 0, 12]);
        let mut db = RoomDB::new();
        let labels = &mut db.areas.get_mut(&-1).unwrap().labels;
        labels.insert(
            0,
            MapLabel {
                size: (f64::NAN, 3.0),
                pix: png,
                ..MapLabel::default()
            },
        );
        labels.insert(
            1,
            MapLabel {
                size: (2.0, f64::INFINITY),
                ..MapLabel::default()
            },
        );
        assert!(db.audit().is_clean());
        let labels = &db.area(-1).unwrap().labels;
        assert_eq!(labels[&0].size, (40.0, 3.0));
        assert_eq!(labels[&1].size, (2.0, 0.0));
    }
}
