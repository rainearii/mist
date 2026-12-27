//! Bounded walking routes for the map controls. The Lua pathfinder also
//! permits special commands and closed doors, and owns script-visible state.
//! Inspect normal exits directly so a preview leaves that state intact.
use mud_client::Session;
use mud_core::map::{dir_code_to_short_string, short_string_to_dir_code, Room, RoomDB, DIR_NORTH, DIR_OUT};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

const MAX_STEPS: usize = 100;
// Each expansion inspects at most twelve exits. Cap work on the session thread.
const MAX_EXPANSIONS: usize = 25_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub from: i32,
    pub to: i32,
    pub direction: &'static str,
}

fn accessible(room: &Room) -> bool {
    room.id() > 0 && !room.hidden && !room.is_locked()
}

fn exit(db: &RoomDB, source: &Room, dir: i32) -> Option<(Step, i64)> {
    let to = source.exit(dir);
    if to <= 0 || to == source.id() || source.has_exit_lock(dir) {
        return None;
    }
    let direction = dir_code_to_short_string(dir)?;
    let target = db.room(to)?;
    if !accessible(target) || source.door(direction) > 1 {
        return None;
    }
    let cost = source.exit_weights().get(direction).copied().unwrap_or(target.weight());
    Some((
        Step {
            from: source.id(),
            to,
            direction,
        },
        i64::from(cost.max(0)),
    ))
}

/// Re-check the exact edge, including links further along a proposed walk.
/// The caller separately checks player position and input mode before sending.
pub fn valid(session: &Session, step: &Step) -> bool {
    let map = session.profile.map.borrow();
    let db = &map.rooms;
    let Some(source) = db.room(step.from).filter(|room| accessible(room)) else {
        return false;
    };
    short_string_to_dir_code(step.direction)
        .and_then(|dir| exit(db, source, dir))
        .is_some_and(|(edge, _)| edge == *step)
}

pub fn plan(session: &Session, from: i32, to: i32) -> Result<Vec<Step>, &'static str> {
    let map = session.profile.map.borrow();
    let db = &map.rooms;
    if from == to {
        return Err("Already at the destination.");
    }
    if !db.room(from).is_some_and(accessible) || !db.room(to).is_some_and(accessible) {
        return Err("Room unavailable for walking.");
    }

    // Dijkstra in ascending (cost, length) order. A cheaper but longer path
    // may exhaust the step budget, so also expand later arrivals that use
    // fewer steps. Keep their parent chains independent.
    let mut shortest = HashMap::new();
    let mut paths: Vec<(Step, Option<usize>)> = Vec::new();
    let mut queue = BinaryHeap::from([Reverse((0i64, 0usize, from, None))]);
    let mut expanded = 0;
    while let Some(Reverse((cost, depth, id, mut parent))) = queue.pop() {
        if id == to {
            let mut path = Vec::with_capacity(depth);
            while let Some(index) = parent {
                let (edge, previous): &(Step, Option<usize>) = &paths[index];
                path.push(edge.clone());
                parent = *previous;
            }
            path.reverse();
            return Ok(path);
        }
        if depth >= MAX_STEPS || shortest.get(&id).is_some_and(|&n| n <= depth) {
            continue;
        }
        if expanded == MAX_EXPANSIONS {
            return Err("Route search limit reached. Choose a closer room.");
        }
        expanded += 1;
        shortest.insert(id, depth);
        let source = db.room(id).expect("only existing rooms enter the queue");
        for dir in DIR_NORTH..=DIR_OUT {
            let Some((edge, weight)) = exit(db, source, dir) else {
                continue;
            };
            if shortest.get(&edge.to).is_some_and(|&n| n <= depth + 1) {
                continue;
            }
            queue.push(Reverse((cost + weight, depth + 1, edge.to, Some(paths.len()))));
            paths.push((edge, parent));
        }
    }
    Err("No open route within 100 steps.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn setup(script: &str) -> Session {
        let session = Session::new("map", Path::new(".")).unwrap();
        session.lua.load(script).exec().unwrap();
        session
    }

    #[test]
    fn chooses_open_weighted_exits_across_areas_without_touching_lua_path() {
        let session = setup(
            r#"
            addRoom(1); addRoom(2); addRoom(3, addAreaName("Island"))
            setExit(1,3,"e"); setExit(1,2,"n"); setExit(2,3,"up")
            setExitWeight(1,"e",7); setRoomWeight(2,10)
            addSpecialExit(1,3,"launch boat")
            assert(getPath(1,3)); assert(speedWalkDir[1]=="launch boat")
        "#,
        );
        assert_eq!(plan(&session, 1, 3).unwrap()[0].direction, "e");
        session.lua.load("setExitWeight(1,'n',2)").exec().unwrap();
        let path = plan(&session, 1, 3).unwrap();
        assert_eq!(
            path,
            [
                Step {
                    from: 1,
                    to: 2,
                    direction: "n"
                },
                Step {
                    from: 2,
                    to: 3,
                    direction: "up"
                }
            ]
        );
        session
            .lua
            .load("assert(speedWalkDir[1]=='launch boat')")
            .exec()
            .unwrap();
        assert!(plan(&session, 3, 1).is_err());
        assert!(plan(&session, 1, 1).is_err());
        assert!(plan(&session, 1, 4).is_err());
    }

    #[test]
    fn rejects_stale_steps_and_special_commands() {
        let session = setup("addRoom(1); addRoom(2); addRoom(3); setExit(1,2,'n'); addSpecialExit(1,2,'hop')");
        let edge = plan(&session, 1, 2).unwrap().remove(0);
        assert!(valid(&session, &edge));
        for script in [
            "setDoor(1,'n',2)",
            "setDoor(1,'n',3)",
            "setDoor(1,'n',1); lockRoom(2,true)",
            "lockRoom(2,false); lockExit(1,'n',true)",
            "lockExit(1,'n',false); setExit(1,3,'n')",
        ] {
            session.lua.load(script).exec().unwrap();
            assert!(!valid(&session, &edge));
            assert!(plan(&session, 1, 2).is_err());
        }
        session.lua.load("setExit(1,2,'n')").exec().unwrap();
        session.profile.map.borrow_mut().rooms.room_mut(2).unwrap().hidden = true;
        assert!(!valid(&session, &edge));
        assert!(plan(&session, 1, 2).is_err());
    }

    #[test]
    fn takes_costlier_shortcut_when_the_cheapest_walk_is_too_long() {
        let session = setup(
            r#"
            for id=1,102 do addRoom(id) end
            for id=1,101 do setExit(id,id+1,"e") end
        "#,
        );
        assert_eq!(plan(&session, 1, 101).unwrap().len(), 100);
        assert!(plan(&session, 1, 102).is_err());
        session
            .lua
            .load("setExit(1,3,'n'); setExitWeight(1,'n',5)")
            .exec()
            .unwrap();
        let path = plan(&session, 1, 102).unwrap();
        assert_eq!(path.len(), 100);
        assert_eq!(path[0].direction, "n");
    }
}
