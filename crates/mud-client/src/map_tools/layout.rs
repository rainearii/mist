//! A conservative local grid fit. Every reciprocal edge is a constraint,
//! including edges back to already placed rooms.
use super::{selection_stamp, Room, RoomDB};
use mud_core::map::{reverse_dir, unit_vector, DIR_NORTH, DIR_SOUTHWEST};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Serialize)]
pub struct Layout {
    anchor: i32,
    moves: Vec<(i32, i32, i32)>,
    issue: Option<&'static str>,
}

pub fn preview(db: &RoomDB, here: &Room, ids: &BTreeSet<i32>) -> Layout {
    let anchor = if ids.contains(&here.id()) {
        here.id()
    } else {
        ids.first().copied().unwrap_or(here.id())
    };
    match plan(db, here, ids, anchor) {
        Ok(moves) => Layout {
            anchor,
            moves,
            issue: None,
        },
        Err(reason) => Layout {
            anchor,
            moves: vec![],
            issue: Some(reason),
        },
    }
}

// Called after selection_stamp has checked visibility, size and floor.
fn plan(db: &RoomDB, here: &Room, ids: &BTreeSet<i32>, anchor: i32) -> Result<Vec<(i32, i32, i32)>, &'static str> {
    let missing = "The selection changed.";
    let origin = db.room(anchor).ok_or(missing)?;
    let area = db.area(here.area()).ok_or(missing)?;
    let mut points = BTreeMap::from([(anchor, (origin.x(), origin.y()))]);
    let mut queue = VecDeque::from([anchor]);
    let outside = "This layout extends outside the local map. Select a smaller group.";
    while let Some(id) = queue.pop_front() {
        let room = db.room(id).ok_or(missing)?;
        let (x, y) = points[&id];
        for dir in DIR_NORTH..=DIR_SOUTHWEST {
            let target = room.exit(dir);
            if !ids.contains(&target) || db.room(target).ok_or(missing)?.exit(reverse_dir(dir).unwrap()) != id {
                continue;
            }
            let (dx, dy, _) = unit_vector(dir).unwrap();
            // The map editor uses north-positive Y.
            let point = (x.checked_add(dx).ok_or(outside)?, y.checked_sub(dy).ok_or(outside)?);
            if let Some(old) = points.insert(target, point) {
                if old != point {
                    return Err("Two-way exits give conflicting positions. Check the exit directions.");
                }
            } else {
                queue.push_back(target)
            }
        }
    }
    if points.len() != ids.len() {
        return Err("Select a connected group with two-way compass exits.");
    }
    let mut seen = BTreeSet::new();
    let mut moves = vec![];
    for (id, (x, y)) in points {
        if x.abs_diff(here.x()) > 4 || y.abs_diff(here.y()) > 4 {
            return Err(outside);
        }
        if !seen.insert((x, y)) {
            return Err("Two selected rooms would share the same position.");
        }
        if area
            .rooms_by_position(x, y, here.z())
            .iter()
            .any(|id| !ids.contains(id))
        {
            return Err("A required position is occupied. No rooms will move.");
        }
        let room = db.room(id).ok_or(missing)?;
        if (x, y) != (room.x(), room.y()) {
            if !room.custom_lines().is_empty() {
                return Err("A room with hand-drawn exits would move. Leave it out of the selection.");
            }
            moves.push((id, x, y))
        }
    }
    Ok(moves)
}

// Store only the affected positions, even on maps with thousands of rooms.
pub(super) struct Positions {
    ids: BTreeSet<i32>,
    original: Vec<(i32, i32, i32)>,
    area: i32,
    z: i32,
}
impl Positions {
    pub(super) fn restore(self, db: &mut RoomDB, from: i32, after: &str) {
        let Some(here) = db.room(from) else { return };
        if here.area() != self.area
            || here.z() != self.z
            || selection_stamp(db, here, &self.ids).as_deref() != Some(after)
        {
            return;
        }
        let Some(area) = db.area(self.area) else { return };
        if self.original.iter().any(|&(_, x, y)| {
            area.rooms_by_position(x, y, self.z)
                .iter()
                .any(|other| !self.ids.contains(other))
        }) {
            return;
        }
        for (id, x, y) in self.original {
            db.set_room_coordinates(id, x, y, self.z);
        }
    }
}

pub(super) fn apply(db: &mut RoomDB, from: i32, ids: &BTreeSet<i32>, stamp: &str) -> Option<(Positions, String)> {
    let here = db.room(from)?;
    if selection_stamp(db, here, ids)? != stamp {
        return None;
    }
    let review = preview(db, here, ids);
    if review.moves.is_empty() {
        return None;
    }
    let mut prior = Positions {
        ids: ids.clone(),
        original: vec![],
        area: here.area(),
        z: here.z(),
    };
    for (id, x, y) in review.moves {
        let room = db.room(id).unwrap();
        prior.original.push((id, room.x(), room.y()));
        db.set_room_coordinates(id, x, y, prior.z);
    }
    if let Some(after) = selection_stamp(db, db.room(from).unwrap(), ids) {
        return Some((prior, after));
    }
    for (id, x, y) in prior.original {
        db.set_room_coordinates(id, x, y, prior.z);
    }
    None
}
