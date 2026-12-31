//! What screen reader mode needs from the session: the room as text, and the choice that all games share.
use crate::Session;
use mud_core::map::{dir_code_to_short_string, dir_code_to_string, DIR_NORTH, DIR_OUT};
use serde_json::{json, Value};
use std::path::PathBuf;

fn file() -> Option<PathBuf> {
    std::env::var_os(crate::shared_reader::FILE).map(Into::into)
}

/// The choice for all games. A game that was started without a connection manager has only its own.
pub fn shared() -> Option<bool> {
    crate::shared_reader::read(&file()?)
}

/// The game itself keeps its choice, so the player is only told if this fails.
pub fn share(session: &Session, on: bool) {
    let Some(path) = file() else { return };
    if let Err(error) = crate::shared_reader::write(&path, on) {
        crate::attempts::notice(
            session,
            &format!(
                "Screen reader mode is saved for this game, but not for your other games.\nFile: {}\nReason: {error}\n",
                path.display()
            ),
        );
    }
}

/// The player's room on the map and the ways out of it.
pub fn place(session: &Session) -> Option<Value> {
    if session.remote_echo || !session.profile.windows.borrow().reader {
        return None;
    }
    let map = session.profile.map.borrow();
    let db = &map.rooms;
    let here = db.room(map.player_room?)?;
    let name = |id: i32| db.room(id).map_or("", |room| room.name.as_str());
    // The map does not draw these either.
    let shown = |id: i32| db.room(id).is_none_or(|room| !room.hidden);
    let exit = |way: &str, key: &str, to: i32| json!([way, name(to), here.door(key)]);
    let mut exits: Vec<Value> = (DIR_NORTH..=DIR_OUT)
        .filter(|&dir| here.has_exit(dir) && shown(here.exit(dir)))
        .filter_map(|dir| {
            Some(exit(
                dir_code_to_string(dir)?,
                dir_code_to_short_string(dir)?,
                here.exit(dir),
            ))
        })
        .collect();
    let special = here.special_exits().iter().filter(|(_, &to)| shown(to));
    exits.extend(special.map(|(command, &to)| exit(command, command, to)));
    Some(json!({
        "name":here.name,
        "area":db.area_names().get(&here.area()),
        "exits":exits,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn the_room_is_told_with_its_visible_exits_and_doors() {
        let mut s = Session::new("test", Path::new(".")).unwrap();
        s.lua
            .load(
                r#"
            for id, name in ipairs({"Square","Smithy","Cellar","Vault"}) do
                addRoom(id)
                setRoomName(id, name)
            end
            setRoomArea(1, addAreaName("Harbour"))
            setExit(1, 2, "n")
            setExit(1, 4, "e")
            setDoor(1, "n", 2)
            addSpecialExit(1, 3, "climb down")
            setRoomIDbyHash(1, "here")
            centerview(1)
        "#,
            )
            .exec()
            .unwrap();
        assert_eq!(place(&s), None);
        s.profile.windows.borrow_mut().reader = true;
        s.profile.map.borrow_mut().rooms.room_mut(4).unwrap().hidden = true;
        assert_eq!(
            place(&s).unwrap(),
            json!({"name":"Square","area":"Harbour","exits":[["north","Smithy",2],["climb down","Cellar",0]]})
        );
        s.remote_echo = true;
        assert_eq!(place(&s), None);
    }
}
