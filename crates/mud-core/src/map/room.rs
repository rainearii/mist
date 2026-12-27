// Ported from Mudlet src/TRoom.cpp at e78d575.
// Copyright (C) 2012-2013 by Heiko Koehn, 2014 by Ahmed Charles, 2014-2016,
// 2018, 2020-2021, 2023 by Stephen Lyons, 2025 by Lecker Kebap.
// GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

//! One room of the map. Ported from Mudlet's `TRoom`.
//!
//! Only what a room can decide alone lives here. Changes that touch the
//! area, the entrance map or other rooms (exits, coordinates, area
//! membership) are [`super::RoomDB`] methods, so those fields are read-only
//! from outside the crate.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};

use super::{dir_code_to_short_string, is_normal_dir};
use crate::tchar::Color;

static LAST_SERIAL: AtomicU64 = AtomicU64::new(0);

/// Pen style of a custom exit line (`Qt::PenStyle` values Mudlet allows).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineStyle {
    #[default]
    Solid,
    Dash,
    Dot,
    DashDot,
    DashDotDot,
}

/// A custom exit line, keyed in [`Room::custom_lines`] by the exit it
/// belongs to: a short direction ("n", "up") or a special exit command.
#[derive(Clone, Debug, PartialEq)]
pub struct CustomLine {
    pub points: Vec<(f64, f64)>,
    pub color: Color,
    pub style: LineStyle,
    pub arrow: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Room {
    pub(crate) id: i32,
    pub(crate) area: i32,
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) z: i32,
    /// Normal exits, index = direction code - 1; -1 = none.
    pub(crate) exits: [i32; 12],
    /// Special exit command -> target room.
    pub(crate) special_exits: BTreeMap<String, i32>,
    pub(crate) special_exit_locks: BTreeSet<String>,
    pub(crate) exit_locks: Vec<i32>,
    pub(crate) exit_stubs: Vec<i32>,
    pub(crate) weight: i32,
    /// Keyed by short direction or special exit command.
    pub(crate) exit_weights: BTreeMap<String, i32>,
    /// 1 open, 2 closed, 3 locked; same keys as `exit_weights`.
    pub(crate) doors: BTreeMap<String, i32>,
    pub(crate) custom_lines: BTreeMap<String, CustomLine>,
    pub(crate) is_locked: bool,
    /// Bounding box of the room and its custom lines.
    pub(crate) min_x: f64,
    pub(crate) min_y: f64,
    pub(crate) max_x: f64,
    pub(crate) max_y: f64,
    serial: u64,

    pub environment: i32,
    pub hidden: bool,
    pub highlight: bool,
    pub highlight_color: Color,
    pub highlight_color2: Color,
    pub highlight_radius: f32,
    pub symbol: String,
    pub symbol_color: Option<Color>,
    pub border_color: Option<Color>,
    pub border_thickness: i32,
    pub name: String,
    pub user_data: BTreeMap<String, String>,
}

impl Room {
    pub fn new(id: i32) -> Room {
        Room {
            id,
            area: -1,
            x: 0,
            y: 0,
            z: 0,
            exits: [-1; 12],
            special_exits: BTreeMap::new(),
            special_exit_locks: BTreeSet::new(),
            exit_locks: Vec::new(),
            exit_stubs: Vec::new(),
            weight: 1,
            exit_weights: BTreeMap::new(),
            doors: BTreeMap::new(),
            custom_lines: BTreeMap::new(),
            is_locked: false,
            min_x: 0.0,
            min_y: 0.0,
            max_x: 0.0,
            max_y: 0.0,
            serial: LAST_SERIAL.fetch_add(1, Ordering::Relaxed) + 1,
            environment: -1,
            hidden: false,
            highlight: false,
            highlight_color: Color::rgb(255, 150, 0),
            highlight_color2: Color::rgb(0, 0, 0),
            highlight_radius: 0.0,
            symbol: String::new(),
            symbol_color: None,
            border_color: None,
            border_thickness: 0,
            name: String::new(),
            user_data: BTreeMap::new(),
        }
    }

    pub fn id(&self) -> i32 {
        self.id
    }
    pub fn area(&self) -> i32 {
        self.area
    }
    pub fn x(&self) -> i32 {
        self.x
    }
    pub fn y(&self) -> i32 {
        self.y
    }
    pub fn z(&self) -> i32 {
        self.z
    }
    /// Unique per `Room` value ever created in this process.
    pub fn serial(&self) -> u64 {
        self.serial
    }
    pub fn is_locked(&self) -> bool {
        self.is_locked
    }
    pub fn weight(&self) -> i32 {
        self.weight
    }
    /// (min_x, min_y, max_x, max_y) of the room and its custom lines.
    pub fn bounds(&self) -> (f64, f64, f64, f64) {
        (self.min_x, self.min_y, self.max_x, self.max_y)
    }

    /// Target of a normal exit; -1 for none or for an invalid direction.
    pub fn exit(&self, dir: i32) -> i32 {
        if is_normal_dir(dir) {
            self.exits[(dir - 1) as usize]
        } else {
            -1
        }
    }
    pub fn has_exit(&self, dir: i32) -> bool {
        self.exit(dir) != -1
    }
    pub fn special_exits(&self) -> &BTreeMap<String, i32> {
        &self.special_exits
    }
    /// `text` is a short direction with an exit, or a special exit command.
    pub fn has_exit_or_special_exit(&self, text: &str) -> bool {
        super::short_string_to_dir_code(text).is_some_and(|d| self.has_exit(d)) || self.special_exits.contains_key(text)
    }

    pub fn exit_stubs(&self) -> &[i32] {
        &self.exit_stubs
    }
    pub fn has_exit_stub(&self, dir: i32) -> bool {
        self.exit_stubs.contains(&dir)
    }
    /// A stub can only be set where there is no exit: `Err` then, with
    /// nothing changed. `Ok(changed)` otherwise.
    pub(crate) fn set_exit_stub(&mut self, dir: i32, on: bool) -> Result<bool, String> {
        if on {
            if self.has_exit(dir) {
                return Err(format!(
                    "Set exit stub in given direction in RoomID({}) - there is already an exit there!",
                    self.id
                ));
            }
            if self.exit_stubs.contains(&dir) {
                return Ok(false);
            }
            self.exit_stubs.push(dir);
            Ok(true)
        } else {
            let before = self.exit_stubs.len();
            self.exit_stubs.retain(|d| *d != dir);
            Ok(self.exit_stubs.len() != before)
        }
    }

    pub fn exit_locks(&self) -> &[i32] {
        &self.exit_locks
    }
    pub fn has_exit_lock(&self, dir: i32) -> bool {
        self.exit_locks.contains(&dir)
    }
    pub(crate) fn set_exit_lock(&mut self, dir: i32, locked: bool) -> bool {
        if locked {
            if !is_normal_dir(dir) || self.exit_locks.contains(&dir) {
                return false;
            }
            self.exit_locks.push(dir);
            true
        } else {
            let before = self.exit_locks.len();
            self.exit_locks.retain(|d| *d != dir);
            self.exit_locks.len() != before
        }
    }
    pub fn has_special_exit_lock(&self, cmd: &str) -> bool {
        self.special_exit_locks.contains(cmd)
    }
    /// `None` when there is no such special exit, else whether it changed.
    pub(crate) fn set_special_exit_lock(&mut self, cmd: &str, locked: bool) -> Option<bool> {
        if !self.special_exits.contains_key(cmd) {
            return None;
        }
        Some(if locked {
            self.special_exit_locks.insert(cmd.to_owned())
        } else {
            self.special_exit_locks.remove(cmd)
        })
    }

    pub fn exit_weights(&self) -> &BTreeMap<String, i32> {
        &self.exit_weights
    }
    pub fn has_exit_weight(&self, cmd: &str) -> bool {
        self.exit_weights.get(cmd).is_some_and(|w| *w > 0)
    }
    /// The exit's own weight, or the room's when it has none.
    pub fn exit_weight(&self, cmd: &str) -> i32 {
        self.exit_weights.get(cmd).copied().unwrap_or(self.weight)
    }
    pub(crate) fn set_weight(&mut self, weight: i32) -> bool {
        let weight = weight.max(1);
        let changed = self.weight != weight;
        self.weight = weight;
        changed
    }
    pub(crate) fn set_exit_weight(&mut self, cmd: &str, weight: i32) -> bool {
        if weight > 0 {
            self.exit_weights.insert(cmd.to_owned(), weight) != Some(weight)
        } else {
            self.exit_weights.remove(cmd).is_some()
        }
    }

    pub fn doors(&self) -> &BTreeMap<String, i32> {
        &self.doors
    }
    /// 0 none, 1 open, 2 closed, 3 locked.
    pub fn door(&self, cmd: &str) -> i32 {
        self.doors.get(cmd).copied().unwrap_or(0)
    }
    pub(crate) fn set_door(&mut self, cmd: &str, status: i32) -> bool {
        match status {
            1..=3 => self.doors.insert(cmd.to_owned(), status) != Some(status),
            0 => self.doors.remove(cmd).is_some(),
            _ => false,
        }
    }

    pub fn custom_lines(&self) -> &BTreeMap<String, CustomLine> {
        &self.custom_lines
    }

    /// Drops what hangs on a normal exit that has gone. A stub in that
    /// direction keeps its door and lock. Returns (changed, line removed).
    pub(crate) fn remove_exit_extras(&mut self, dir: i32) -> (bool, bool) {
        let Some(key) = dir_code_to_short_string(dir) else {
            return (false, false);
        };
        let mut changed = false;
        if !self.exit_stubs.contains(&dir) {
            changed |= self.doors.remove(key).is_some();
            let before = self.exit_locks.len();
            self.exit_locks.retain(|d| *d != dir);
            changed |= self.exit_locks.len() != before;
        }
        changed |= self.exit_weights.remove(key).is_some();
        let line_removed = self.custom_lines.remove(key).is_some();
        if line_removed {
            self.calc_bounds();
        }
        (changed || line_removed, line_removed)
    }

    /// Same for a special exit; nothing but the lock goes while an exit of
    /// that name still exists. Returns whether a custom line was removed.
    pub(crate) fn remove_special_exit_extras(&mut self, cmd: &str) -> bool {
        self.special_exit_locks.remove(cmd);
        if self.has_exit_or_special_exit(cmd) {
            return false;
        }
        self.exit_weights.remove(cmd);
        let line_removed = self.custom_lines.remove(cmd).is_some();
        let stub_holds_door = self
            .exit_stubs
            .iter()
            .any(|d| dir_code_to_short_string(*d) == Some(cmd));
        if !stub_holds_door {
            self.doors.remove(cmd);
        }
        line_removed
    }

    /// Recomputes the bounding box from the position and the custom lines.
    pub(crate) fn calc_bounds(&mut self) {
        self.min_x = self.x as f64;
        self.max_x = self.x as f64;
        self.min_y = self.y as f64;
        self.max_y = self.y as f64;
        for line in self.custom_lines.values() {
            for &(px, py) in &line.points {
                self.min_x = self.min_x.min(px);
                self.max_x = self.max_x.max(px);
                self.min_y = self.min_y.min(py);
                self.max_y = self.max_y.max(py);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::*;

    #[test]
    fn stub_refused_where_exit_exists() {
        let mut r = Room::new(1);
        r.exits[(DIR_NORTH - 1) as usize] = 2;
        assert!(r.set_exit_stub(DIR_NORTH, true).is_err());
        assert_eq!(r.set_exit_stub(DIR_SOUTH, true), Ok(true));
        assert_eq!(r.set_exit_stub(DIR_SOUTH, true), Ok(false));
        assert_eq!(r.exit_stubs(), &[DIR_SOUTH]);
        assert_eq!(r.set_exit_stub(DIR_SOUTH, false), Ok(true));
    }

    #[test]
    fn weights_doors_locks() {
        let mut r = Room::new(1);
        assert!(!r.set_weight(0));
        assert_eq!(r.weight(), 1);
        assert!(r.set_weight(5));
        assert_eq!(r.exit_weight("n"), 5);
        assert!(r.set_exit_weight("n", 3));
        assert!(!r.set_exit_weight("n", 3));
        assert_eq!(r.exit_weight("n"), 3);
        assert!(r.set_exit_weight("n", 0));
        assert!(!r.has_exit_weight("n"));

        assert!(r.set_door("n", 2));
        assert!(!r.set_door("n", 2));
        assert!(!r.set_door("n", 7));
        assert!(r.set_door("n", 0));
        assert_eq!(r.door("n"), 0);

        assert!(r.set_exit_lock(DIR_UP, true));
        assert!(!r.set_exit_lock(DIR_UP, true));
        assert!(!r.set_exit_lock(DIR_OTHER, true));
        assert!(r.set_exit_lock(DIR_UP, false));
        assert_eq!(r.set_special_exit_lock("climb", true), None);
    }

    #[test]
    fn exit_extras_respect_stub() {
        let mut r = Room::new(1);
        r.set_door("n", 2);
        r.set_exit_lock(DIR_NORTH, true);
        r.set_exit_weight("n", 4);
        r.set_exit_stub(DIR_NORTH, true).unwrap();
        r.remove_exit_extras(DIR_NORTH);
        assert_eq!(r.door("n"), 2);
        assert!(r.has_exit_lock(DIR_NORTH));
        assert!(!r.has_exit_weight("n"));
        r.set_exit_stub(DIR_NORTH, false).unwrap();
        r.remove_exit_extras(DIR_NORTH);
        assert_eq!(r.door("n"), 0);
        assert!(!r.has_exit_lock(DIR_NORTH));
    }

    #[test]
    fn bounds_include_custom_lines() {
        let mut r = Room::new(1);
        r.x = 2;
        r.y = 3;
        r.custom_lines.insert(
            "n".into(),
            CustomLine {
                points: vec![(-1.5, 3.0), (2.0, 9.0)],
                color: Color::BLACK,
                style: LineStyle::Dot,
                arrow: false,
            },
        );
        r.calc_bounds();
        assert_eq!(r.bounds(), (-1.5, 3.0, 2.0, 9.0));
        let (changed, line) = r.remove_exit_extras(DIR_NORTH);
        assert!(changed && line);
        assert_eq!(r.bounds(), (2.0, 3.0, 2.0, 3.0));
    }
}
