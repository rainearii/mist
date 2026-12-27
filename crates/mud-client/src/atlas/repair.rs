//! Preview a floor from a fixed anchor. Only explicitly approved room IDs can move.
use super::{Map, Session, MAX_SCAN};
use mud_core::map::{reverse_dir, unit_vector, DIR_NORTH, DIR_SOUTHWEST};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

const MAX_MOVES: usize = 256;
type XY = (i32, i32);

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub(super) enum Action {
    Preview { anchor: i32 },
    Apply { anchor: i32, stamp: String, ids: Vec<i32> },
    Undo { stamp: String },
}

#[derive(Serialize, Debug)]
pub(super) struct Preview {
    anchor: i32,
    stamp: String,
    moves: Vec<Shift>,
    conflicts: usize,
    pinned: usize,
    partial: bool,
}

#[derive(Serialize, Clone, Debug)]
struct Shift {
    id: i32,
    from: XY,
    to: XY,
}

struct Undo {
    area: i32,
    z: i32,
    stamp: String,
    moves: Vec<Shift>,
}

pub(super) fn allowed(map: &Map) -> bool {
    ["moveRoom", "moveToPosition", "configureRoom"]
        .iter()
        .all(|key| !map.menu.hidden.contains(*key))
}

// A coordinate edit need not change the area's membership or exit revisions.
// Fingerprint only floor geometry and placement guards. Never return hidden rooms.
fn stamp(map: &Map, area: i32, z: i32) -> Option<String> {
    let db = &map.rooms;
    let group = db.area(area)?;
    if !allowed(map) || group.rooms().len() > MAX_SCAN {
        return None;
    }
    let mut buf = Vec::new();
    buf.extend(db.map_generation().to_le_bytes());
    buf.extend(db.exits_revision().to_le_bytes());
    buf.extend(group.rooms_version().to_le_bytes());
    buf.extend(map.menu.revision.to_le_bytes());
    buf.extend(area.to_le_bytes());
    buf.extend(z.to_le_bytes());
    for &id in group.rooms() {
        let room = db.room(id)?;
        if room.z() == z {
            for n in [id, room.x(), room.y()] {
                buf.extend(n.to_le_bytes());
            }
            buf.extend([
                room.hidden as u8,
                room.is_locked() as u8,
                room.custom_lines().is_empty() as u8,
            ]);
        }
    }
    Some(crate::assets::digest(&buf))
}

/// The stamp for undo, only while the floor is as the repair left it.
pub(super) fn checkpoint(session: &Session, map: &Map, area: i32) -> Option<String> {
    let undo = session.lua.app_data_ref::<Undo>()?;
    (undo.area == area && stamp(map, area, undo.z)? == undo.stamp).then(|| undo.stamp.clone())
}

fn plan(map: &Map, area: i32, anchor: i32) -> Option<Preview> {
    let db = &map.rooms;
    let root = db.room(anchor)?;
    if root.hidden || root.area() != area || anchor <= 0 {
        return None;
    }
    let z = root.z();
    let mut result = Preview {
        anchor,
        stamp: stamp(map, area, z)?,
        moves: vec![],
        conflicts: 0,
        pinned: 0,
        partial: false,
    };
    let mut placed = BTreeMap::from([(anchor, (root.x(), root.y()))]);
    let mut queue = VecDeque::from([anchor]);
    let mut deferred = VecDeque::new();
    let mut destinations = BTreeSet::from([(root.x(), root.y())]);
    // Traverse each reciprocal component first. A one-way link is a weaker hint.
    loop {
        if queue.is_empty() {
            let Some((id, to)) = deferred.pop_front() else { break };
            if placed.contains_key(&id) {
                continue;
            }
            placed.insert(id, to);
            queue.push_back(id);
        }
        let id = queue.pop_front()?;
        let room = db.room(id)?;
        let from = (room.x(), room.y());
        let mut xy = placed[&id];
        if id != anchor {
            if room.is_locked() || !room.custom_lines().is_empty() || map.player_room == Some(id) {
                result.pinned += 1;
                xy = from;
            } else if from != xy {
                // Never propose overwriting a room, even if it might itself be moved.
                if destinations.contains(&xy) || !db.area(area)?.rooms_by_position(xy.0, xy.1, z).is_empty() {
                    result.conflicts += 1;
                    xy = from;
                } else {
                    result.moves.push(Shift { id, from, to: xy });
                    if result.moves.len() == MAX_MOVES {
                        result.partial = true;
                        break;
                    }
                }
            }
            destinations.insert(xy);
        }
        for dir in DIR_NORTH..=DIR_SOUTHWEST {
            let next = room.exit(dir);
            if next <= 0 || placed.contains_key(&next) {
                continue;
            }
            let Some(target) = db.room(next) else { continue };
            if target.area() != area || target.z() != z || target.hidden {
                continue;
            }
            let (dx, dy, _) = unit_vector(dir)?;
            // Atlas coordinates grow northward, unlike screen coordinates.
            let (Some(x), Some(y)) = (xy.0.checked_add(dx), xy.1.checked_sub(dy)) else {
                result.conflicts += 1;
                continue;
            };
            if target.exit(reverse_dir(dir)?) == id {
                placed.insert(next, (x, y));
                queue.push_back(next);
            } else {
                deferred.push_back((next, (x, y)));
            }
        }
    }
    let mut key = serde_json::to_vec(&result).ok()?;
    key.extend(map.player_room?.to_le_bytes());
    result.stamp = crate::assets::digest(&key);
    Some(result)
}

impl Action {
    /// Moves only the rooms named, and only if the plan is still the one previewed.
    pub(super) fn run(self, session: &Session, map: &mut Map, area: i32) -> Option<Option<Preview>> {
        match self {
            Self::Preview { anchor } => return Some(Some(plan(map, area, anchor)?)),
            Self::Apply {
                anchor,
                stamp: expected,
                ids,
            } => {
                if ids.is_empty() || ids.len() > MAX_MOVES {
                    return None;
                }
                let mut preview = plan(map, area, anchor)?;
                if expected != preview.stamp {
                    return None;
                }
                let chosen = ids.iter().copied().collect::<BTreeSet<_>>();
                preview.moves.retain(|m| chosen.contains(&m.id));
                if preview.moves.len() != ids.len() {
                    return None;
                }
                let z = map.rooms.room(anchor)?.z();
                for m in &preview.moves {
                    map.rooms.set_room_coordinates(m.id, m.to.0, m.to.1, z);
                }
                session.lua.set_app_data(Undo {
                    area,
                    z,
                    stamp: stamp(map, area, z)?,
                    moves: preview.moves,
                });
            }
            Self::Undo { stamp: expected } => {
                if checkpoint(session, map, area)? != expected {
                    return None;
                }
                let undo = session.lua.remove_app_data::<Undo>()?;
                for m in undo.moves {
                    map.rooms.set_room_coordinates(m.id, m.from.0, m.from.1, undo.z);
                }
            }
        }
        Some(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (Session, i32) {
        let mut s = Session::new("repair", ".".as_ref()).unwrap();
        s.connect("localhost", 23);
        let area = s
            .lua
            .load(
                r#"
        local a=addAreaName("Area")
        for id=1,8 do addRoom(id,a) end
        centerview(1)
        setExit(1,2,"e");setExit(2,1,"w");setExit(2,3,"n")
        setExit(1,4,"n");lockRoom(4,true)
        setExit(1,5,"s");setRoomCoordinates(5,0,0,1)
        setExit(1,6,"w");setRoomArea(6,addAreaName("Elsewhere"))
        setExit(1,7,"nw")
        return a
    "#,
            )
            .eval()
            .unwrap();
        s.profile.map.borrow_mut().rooms.room_mut(7).unwrap().hidden = true;
        (s, area)
    }
    #[test]
    fn partial_opt_in_and_single_undo() {
        let (s, area) = fixture();
        let mut map = s.profile.map.borrow_mut();
        let p = plan(&map, area, 1).unwrap();
        assert_eq!(p.pinned, 1);
        assert_eq!(
            p.moves.iter().map(|m| (m.id, m.to)).collect::<Vec<_>>(),
            [(2, (1, 0)), (3, (1, 1))]
        );
        let apply = |ids| Action::Apply {
            anchor: 1,
            stamp: p.stamp.clone(),
            ids,
        };
        assert!(apply(vec![2, 2]).run(&s, &mut map, area).is_none());
        assert!(apply(vec![2, 4]).run(&s, &mut map, area).is_none());
        assert_eq!(map.rooms.room(2).unwrap().x(), 0);
        apply(vec![2]).run(&s, &mut map, area).unwrap();
        assert_eq!(map.rooms.room(2).unwrap().x(), 1);
        assert_eq!(map.rooms.room(3).unwrap().x(), 0);
        let stamp = checkpoint(&s, &map, area).unwrap();
        Action::Undo { stamp }.run(&s, &mut map, area).unwrap();
        assert_eq!(map.rooms.room(2).unwrap().x(), 0);
        assert!(checkpoint(&s, &map, area).is_none());
    }
    #[test]
    fn reject_stale_moves_and_undo() {
        let (s, area) = fixture();
        let mut map = s.profile.map.borrow_mut();
        let action = |map: &Map| Action::Apply {
            anchor: 1,
            stamp: plan(map, area, 1).unwrap().stamp,
            ids: vec![2],
        };
        let stale = action(&map);
        map.rooms.set_room_coordinates(8, 1, 0, 0);
        assert!(stale.run(&s, &mut map, area).is_none());
        assert_eq!(plan(&map, area, 1).unwrap().conflicts, 1);
        map.rooms.set_room_coordinates(8, 5, 5, 0);
        action(&map).run(&s, &mut map, area).unwrap();
        let undo = Action::Undo {
            stamp: checkpoint(&s, &map, area).unwrap(),
        };
        map.rooms.set_room_coordinates(2, 99, 20, 0);
        assert!(undo.run(&s, &mut map, area).is_none());
        assert_eq!(map.rooms.room(2).unwrap().x(), 99);
        map.menu.hidden.insert("moveRoom".into());
        assert!(plan(&map, area, 1).is_none());
    }
}
