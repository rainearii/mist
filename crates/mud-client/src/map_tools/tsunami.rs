//! Only update a slot that still matches its last imported state. The marker
//! stores the server ID, negative for a pending stub. Local IDs may be reused.
use super::{slot, Room, RoomDB, Session};

fn server_id(room: &Room) -> Option<i32> {
    if room.user_data.get("tsunami.map_src")? != "server" {
        return None;
    }
    room.user_data.get("tsunami.gmcp_id")?.parse().ok()
}

pub(super) fn mark_manual(db: &mut RoomDB, id: i32, dir: i32) {
    if let Some(room) = db.room_mut(id).filter(|r| server_id(r).is_some()) {
        room.user_data.insert(format!("mist.exit.{dir}"), "manual".into());
    }
}

// This function is a private argument to the preset mapper, not a global Lua API.
pub fn handler(session: &Session) -> mlua::Result<mlua::Function> {
    let map = session.profile.map.clone();
    session
        .lua
        .create_function(move |_, (id, dir, remote, target): (i32, i32, i32, i32)| {
            let db = &mut map.borrow_mut().rooms;
            Ok(update(db, id, dir, remote, target).unwrap_or_default())
        })
}

// Return (map changed, pending, previous pending server ID).
fn update(db: &mut RoomDB, id: i32, dir: i32, remote: i32, target: i32) -> Option<(bool, bool, i32)> {
    let room = db.room(id)?;
    server_id(room)?;
    let old = slot(room, dir)?;
    let key = format!("mist.exit.{dir}");
    let previous = match room.user_data.get(&key) {
        None if old == -1 => 0,
        Some(value) => {
            let last = value.parse::<i32>().ok()?;
            match old {
                0 if last < 0 => last.checked_neg()?,
                n if n > 0 && server_id(db.room(n)?)? == last => 0,
                _ => return None,
            }
        }
        _ => return None,
    };
    if remote <= 0 || target < 0 || (target > 0 && server_id(db.room(target)?)? != remote) {
        return None;
    }
    if old == target && (target > 0 || previous == remote) {
        return Some((false, target == 0, previous));
    }
    if target > 0 {
        if !db.set_exit(id, target, dir) {
            return None;
        }
    } else if old != 0 {
        if old > 0 && !db.set_exit(id, -1, dir) {
            return None;
        }
        if !db.set_exit_stub(id, dir, true) {
            return None;
        }
    }
    let marker = if target == 0 { -remote } else { remote };
    db.room_mut(id)?.user_data.insert(key, marker.to_string());
    db.unsaved = true;
    Some((true, target == 0, previous))
}
