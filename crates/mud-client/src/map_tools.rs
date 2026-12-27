//! Script menu projections and guarded room edits for the primary map.
pub mod layout;
pub mod tsunami;
pub mod undo;
use mlua::{MultiValue, Value};
use mud_client::Session;
use mud_core::map::{dir_code_to_short_string, reverse_dir, MapMenu, Room, RoomDB, DIR_NORTH, DIR_OUT};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Serialize)]
pub struct Entry<'a> {
    display: String,
    key: Option<&'a str>,
    children: Vec<Entry<'a>>,
}

pub fn entries(menu: &MapMenu) -> Vec<Entry<'_>> {
    // Only root-reachable entries can appear. Cycles and orphan menus
    // remain inspectable in Lua but cannot invoke an event from the UI.
    let mut ordered = menu
        .groups
        .iter()
        .map(|(k, (p, d))| (k, p, d, false))
        .chain(menu.actions.iter().map(|(k, a)| (k, &a.parent, &a.display, true)))
        .take(1024)
        .filter(|(k, _, _, _)| !k.is_empty() && k.len() <= 512)
        .collect::<Vec<_>>();
    ordered.sort_by_key(|(k, _, _, _)| menu.priorities.get(*k).copied().unwrap_or_default());
    fn children<'a>(
        parent: &str,
        depth: usize,
        list: &[(&'a String, &String, &String, bool)],
        remaining: &mut usize,
    ) -> Vec<Entry<'a>> {
        if depth >= 12 {
            return Vec::new();
        }
        let mut out = Vec::new();
        for &(key, p, display, action) in list {
            if *remaining == 0 {
                break;
            }
            if p != parent {
                continue;
            }
            *remaining -= 1;
            let nested = if action {
                vec![]
            } else {
                children(key, depth + 1, list, remaining)
            };
            if action || !nested.is_empty() {
                out.push(Entry {
                    display: display.chars().take(128).collect(),
                    key: action.then_some(key.as_str()),
                    children: nested,
                });
            }
        }
        out
    }
    children("", 0, &ordered, &mut 128)
}

fn contains(entries: &[Entry<'_>], key: &str) -> bool {
    entries.iter().any(|e| e.key == Some(key) || contains(&e.children, key))
}

#[derive(Serialize, Deserialize, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
pub struct Fields {
    name: String,
    symbol: String,
    environment: i32,
    weight: i32,
    locked: bool,
    x: i32,
    y: i32,
    z: i32,
}

impl Fields {
    pub fn read(r: &Room) -> Option<Self> {
        if r.name.len() > 640 || r.symbol.len() > 128 {
            return None;
        }
        Some(Self {
            name: r.name.clone(),
            symbol: r.symbol.clone(),
            environment: r.environment,
            weight: r.weight(),
            locked: r.is_locked(),
            x: r.x(),
            y: r.y(),
            z: r.z(),
        })
    }
    fn valid(&self) -> bool {
        self.name.len() <= 640
            && self.symbol.len() <= 128
            && self.weight > 0
            && !self.name.chars().chain(self.symbol.chars()).any(char::is_control)
    }
}

// A slot is empty (-1), an unexplored stub (0) or a room ID. Never
// overwrite metadata shared with special exits or custom rendering.
pub fn protection(room: &Room, dir: i32) -> Option<&'static str> {
    let key = dir_code_to_short_string(dir)?;
    let long = mud_core::map::dir_code_to_string(dir)?;
    if room.has_exit_lock(dir) {
        Some("Locked exit")
    } else if room.doors().contains_key(key) {
        Some("Door")
    } else if room.custom_lines().contains_key(key) {
        Some("Custom exit line")
    } else if room.exit_weights().contains_key(key) {
        Some("Custom travel cost")
    } else if room.special_exits().contains_key(key) || room.special_exits().contains_key(long) {
        Some("Special command")
    } else {
        None
    }
}

fn slot(room: &Room, dir: i32) -> Option<i32> {
    dir_code_to_short_string(dir)?;
    if protection(room, dir).is_some() {
        return None;
    }
    Some(if room.has_exit_stub(dir) { 0 } else { room.exit(dir) })
}

pub fn exits(room: &Room) -> Vec<Option<i32>> {
    (DIR_NORTH..=DIR_OUT).map(|dir| slot(room, dir)).collect()
}

fn visible(db: &RoomDB, here: &Room, id: i32) -> bool {
    let Some(room) = db.room(id) else { return false };
    if room.hidden
        || room.area() != here.area()
        || room.z() != here.z()
        || room.x().abs_diff(here.x()) > 4
        || room.y().abs_diff(here.y()) > 4
    {
        return false;
    }
    let Some(area) = db.area(here.area()) else { return false };
    // As in roomview::geometry only one room per cell is displayed.
    if (room.x(), room.y()) == (here.x(), here.y()) {
        return id == here.id();
    }
    area.rooms_by_position(room.x(), room.y(), room.z())
        .into_iter()
        .find(|&i| db.room(i).is_some_and(|r| !r.hidden))
        == Some(id)
}

/// One exit change. `before` and `reverse` must still match the map.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExitEdit {
    revision: u64,
    dir: i32,
    before: i32,
    to: i32,
    // When present this is the expected slot at the other end.
    reverse: Option<i32>,
}

impl ExitEdit {
    fn apply(self, db: &mut RoomDB, from: i32, id: i32) {
        let Some(here) = db.room(from) else { return };
        let Some(back) = reverse_dir(self.dir) else { return };
        if db.exits_revision() != self.revision
            || !visible(db, here, id)
            || db.room(id).and_then(|r| slot(r, self.dir)) != Some(self.before)
            || (self.to > 0 && (!visible(db, here, self.to) || id == self.to))
        {
            return;
        }
        // Validate both ends before mutating either. set_exit requires
        // existing rooms and a valid area, all checked by visible.
        if let Some(expected) = self.reverse {
            if self.to <= 0
                || (expected > 0 && expected != id)
                || db.room(self.to).and_then(|r| slot(r, back)) != Some(expected)
            {
                return;
            }
        }
        if self.to != self.before {
            tsunami::mark_manual(db, id, self.dir);
            db.set_exit(id, self.to, self.dir);
            if self.to == 0 {
                db.set_exit_stub(id, self.dir, true);
            }
        }
        if self.reverse.is_some_and(|expected| expected != id) {
            tsunami::mark_manual(db, self.to, back);
            db.set_exit(self.to, id, back);
        }
    }
}

// The area index includes hidden rooms. Only advertise free coordinates,
// never room IDs or attributes for undisplayed occupants.
pub fn free_cells(db: &RoomDB, here: &Room) -> Vec<(i32, i32)> {
    let mut cells = Vec::new();
    if let Some(area) = db.area(here.area()) {
        for dx in -4..=4 {
            for dy in -4..=4 {
                let (Some(x), Some(y)) = (here.x().checked_add(dx), here.y().checked_add(dy)) else {
                    continue;
                };
                if area.rooms_by_position(x, y, here.z()).is_empty() {
                    cells.push((x, y));
                }
            }
        }
    }
    cells
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewRoom {
    revision: u64,
    name: String,
    position: (i32, i32, i32),
    dir: i32,
    // None creates a disconnected room. A link needs an empty slot or stub.
    before: Option<i32>,
    reverse: bool,
}
impl NewRoom {
    fn valid(&self) -> bool {
        (1..=8).contains(&self.dir)
            && !self.name.trim().is_empty()
            && self.name.len() <= 640
            && !self.name.chars().any(char::is_control)
            && self.before.is_none_or(|v| matches!(v, -1 | 0))
            && (!self.reverse || self.before.is_some())
    }
    fn apply(self, db: &mut RoomDB, from: i32, id: i32) {
        let (Some(here), Some(source)) = (db.room(from), db.room(id)) else {
            return;
        };
        let Some((dx, dy, _)) = mud_core::map::unit_vector(self.dir) else {
            return;
        };
        let (x, y, z) = self.position;
        // The graphical map projects north towards positive Y, opposite the
        // screen-space vector. Check placement and both endpoints before adding.
        if db.exits_revision() != self.revision
            || !visible(db, here, id)
            || source.x().checked_add(dx) != Some(x)
            || source.y().checked_sub(dy) != Some(y)
            || source.z() != z
            || !free_cells(db, here).contains(&(x, y))
            || self.before.is_some_and(|v| slot(source, self.dir) != Some(v))
        {
            return;
        }
        let area = source.area();
        let new = db.lowest_free_room_id(1);
        if new == 0 || !db.add_room(new) {
            return;
        }
        db.set_room_coordinates(new, x, y, z);
        db.set_room_area(new, area);
        db.room_mut(new).unwrap().name = self.name;
        if self.before.is_some() {
            tsunami::mark_manual(db, id, self.dir);
            db.set_exit(id, new, self.dir);
            if self.reverse {
                db.set_exit(new, id, reverse_dir(self.dir).unwrap());
            }
        }
    }
}

// Keep requests bounded even when the whole 9x9 neighbourhood is selected.
// Cover room identity, the editable fields and custom line geometry without
// sending that geometry to the browser or trusting it on the way back.
pub fn selection_stamp(db: &RoomDB, here: &Room, ids: &BTreeSet<i32>) -> Option<String> {
    if !(2..=81).contains(&ids.len()) {
        return None;
    }
    let mut bytes = serde_json::to_vec(&(here.serial(), here.x(), here.y(), here.z(), db.exits_revision())).ok()?;
    for &id in ids {
        let r = db.room(id)?;
        if !visible(db, here, id) {
            return None;
        }
        serde_json::to_writer(&mut bytes, &(id, r.serial(), Fields::read(r)?, r.custom_lines().len())).ok()?;
        for (key, line) in r.custom_lines() {
            if key.len() > 512 || line.points.len() > 65536 || bytes.len() > 1024 * 1024 {
                return None;
            }
            serde_json::to_writer(&mut bytes, &(key, line.points.len())).ok()?;
            for (x, y) in &line.points {
                if !x.is_finite() || !y.is_finite() {
                    return None;
                }
                bytes.extend(x.to_le_bytes());
                bytes.extend(y.to_le_bytes());
            }
        }
    }
    (bytes.len() <= 1024 * 1024).then(|| crate::assets::digest(&bytes))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Batch {
    stamp: String,
    dx: i32,
    dy: i32,
    weight: Option<i32>,
    environment: Option<i32>,
    locked: Option<bool>,
}
impl Batch {
    fn moving(&self) -> bool {
        self.dx != 0 || self.dy != 0
    }
    fn valid(&self) -> bool {
        self.stamp.len() == 64
            && self.stamp.bytes().all(|b| b.is_ascii_hexdigit())
            && (-8..=8).contains(&self.dx)
            && (-8..=8).contains(&self.dy)
            && self.weight.is_none_or(|w| w > 0)
            && (self.moving() || self.weight.is_some() || self.environment.is_some() || self.locked.is_some())
    }
    fn apply(self, db: &mut RoomDB, from: i32, ids: &BTreeSet<i32>) {
        let Some(here) = db.room(from) else { return };
        if selection_stamp(db, here, ids).as_ref() != Some(&self.stamp) {
            return;
        }
        if self.moving() {
            let Some(area) = db.area(here.area()) else { return };
            let destination =
                |r: &Room| -> Option<(i32, i32)> { Some((r.x().checked_add(self.dx)?, r.y().checked_add(self.dy)?)) };
            let (cx, cy) = if ids.contains(&from) {
                let Some(point) = destination(here) else { return };
                point
            } else {
                (here.x(), here.y())
            };
            // A shared offset preserves distinct source positions. A selected
            // occupant will vacate its cell, but any other occupant blocks all edits.
            for &id in ids {
                let Some((x, y)) = db.room(id).and_then(destination) else {
                    return;
                };
                if x.abs_diff(cx) > 4
                    || y.abs_diff(cy) > 4
                    || area
                        .rooms_by_position(x, y, here.z())
                        .iter()
                        .any(|other| !ids.contains(other))
                {
                    return;
                }
            }
        }
        // The map is exclusively borrowed and all targets have been checked.
        for &id in ids {
            if self.moving() {
                db.offset_room(id, self.dx, self.dy, 0);
            }
            if let Some(w) = self.weight {
                db.set_room_weight(id, w);
            }
            if let Some(locked) = self.locked {
                db.set_room_locked(id, locked);
            }
            if let Some(env) = self.environment {
                db.room_mut(id).unwrap().environment = env;
            }
        }
    }
}

/// What deleting the selected rooms would affect, for review.
#[derive(Serialize)]
pub struct Removal {
    stamp: String,
    affected: usize,
    ordinary: usize,
    special: usize,
    outgoing: usize,
    stubs: bool,
}

// The stamp is compared within one running client, never saved. Cover the
// entire room (including user data, doors, locks and custom lines), without
// putting those details on the wire. Decline oversized reviews.
#[derive(Default)]
struct ReviewBytes(Vec<u8>);
impl std::fmt::Write for ReviewBytes {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        if self.0.len() + text.len() > 256 * 1024 {
            return Err(std::fmt::Error);
        }
        self.0.extend_from_slice(text.as_bytes());
        Ok(())
    }
}

/// None if it includes the current room or another player's room, or if a script hid deletion.
pub fn removal(map: &mud_core::map::Map, here: &Room, ids: &BTreeSet<i32>) -> Option<Removal> {
    use std::fmt::Write;
    if ids.is_empty()
        || ids.len() > 81
        || map.menu.hidden.contains("deleteRoom")
        || ids.contains(&here.id())
        || map.other_player_rooms.values().any(|id| ids.contains(id))
    {
        return None;
    }
    let db = &map.rooms;
    let stubs = db.deleted_room_exits_as_stubs;
    let mut bytes = ReviewBytes::default();
    write!(
        bytes,
        "{:?}",
        (here.serial(), here.x(), here.y(), here.z(), stubs, db.exits_revision())
    )
    .ok()?;
    let mut affected = BTreeSet::new();
    let mut outgoing = 0;
    for &id in ids {
        let r = db.room(id)?;
        if !visible(db, here, id) {
            return None;
        }
        write!(bytes, "{:?}", (id, r, db.room_hash(id))).ok()?;
        outgoing += (DIR_NORTH..=DIR_OUT).filter(|&dir| r.exit(dir) > 0).count() + r.special_exits().len();
        for source in db.entrances(id) {
            if !ids.contains(&source) {
                affected.insert(source);
                if affected.len() > 256 {
                    return None;
                }
            }
        }
    }
    let (mut ordinary, mut special) = (0, 0);
    for &source in &affected {
        let room = db.room(source)?;
        write!(bytes, "{:?}", (source, room)).ok()?;
        ordinary += (DIR_NORTH..=DIR_OUT)
            .filter(|&dir| ids.contains(&room.exit(dir)))
            .count();
        special += room.special_exits().values().filter(|to| ids.contains(to)).count();
    }
    Some(Removal {
        stamp: crate::assets::digest(&bytes.0),
        affected: affected.len(),
        ordinary,
        special,
        outgoing,
        stubs,
    })
}

#[derive(Deserialize)]
#[serde(tag = "operation", rename_all = "lowercase", deny_unknown_fields)]
pub enum Operation {
    Undo { id: u32 },
    Delete { stamp: String },
    Layout { stamp: String },
    Batch { edit: Batch },
    Create { room: NewRoom },
    Exit { edit: ExitEdit },
    Invoke { key: String, selected: Vec<i32> },
    Edit { before: Fields, after: Fields },
}

/// One map edit, tied to the map and position the page showed.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    generation: u32,
    from: i32,
    area: i32,
    revision: u64,
    target: Option<i32>,
    command: Operation,
}

impl Request {
    pub fn valid(&self) -> bool {
        self.from > 0
            && self.target.is_none_or(|id| id > 0)
            && match &self.command {
                Operation::Undo { .. } => self.target.is_none(),
                Operation::Layout { stamp } | Operation::Delete { stamp } => self.target.is_none() && stamp.len() == 64,
                Operation::Batch { edit } => self.target.is_none() && edit.valid(),
                Operation::Create { room } => self.target.is_some() && room.valid(),
                Operation::Exit { edit } => {
                    self.target.is_some()
                        && reverse_dir(edit.dir).is_some()
                        && edit.to >= -1
                        && edit.before >= -1
                        && edit.reverse.is_none_or(|r| r >= -1 && edit.to > 0)
                }
                Operation::Invoke { key, selected } => !key.is_empty() && key.len() <= 512 && selected.len() <= 81,
                Operation::Edit { before, after } => self.target.is_some() && before.valid() && after.valid(),
            }
    }
    fn execute(self, s: &Session) -> mlua::Result<()> {
        if s.remote_echo || !self.valid() {
            return Ok(());
        }
        let mut map = s.profile.map.borrow_mut();
        if map.rooms.map_generation() != self.generation
            || map.player_room != Some(self.from)
            || map.menu.revision != self.revision
        {
            return Ok(());
        }
        let Some(here) = map.rooms.room(self.from) else {
            return Ok(());
        };
        if here.area() != self.area {
            return Ok(());
        }
        if let Some(id) = self.target {
            let Some(r) = map.rooms.room(id) else {
                return Ok(());
            };
            if r.hidden
                || r.area() != here.area()
                || r.z() != here.z()
                || r.x().abs_diff(here.x()) > 4
                || r.y().abs_diff(here.y()) > 4
            {
                return Ok(());
            }
        }
        match self.command {
            Operation::Undo { id } => return undo::Undo::apply(s, &mut map, id),
            Operation::Delete { stamp } => {
                let mut windows = s.profile.windows.borrow_mut();
                windows.sync_map_view(&map);
                if !removal(&map, here, &windows.map_selection).is_some_and(|review| review.stamp == stamp) {
                    return Ok(());
                }
                let had_route = !map.path.path_list.is_empty();
                for id in std::mem::take(&mut windows.map_selection) {
                    map.remove_room(id);
                }
                if had_route && map.path.path_list.is_empty() {
                    for name in ["speedWalkPath", "speedWalkDir", "speedWalkWeight"] {
                        s.lua.globals().raw_set(name, s.lua.create_table()?)?;
                    }
                }
            }
            Operation::Layout { stamp } => {
                if ["configureRoom", "moveRoom", "moveToPosition"]
                    .iter()
                    .any(|key| map.menu.hidden.contains(*key))
                {
                    return Ok(());
                }
                let mut windows = s.profile.windows.borrow_mut();
                windows.sync_map_view(&map);
                if let Some((before, after)) = layout::apply(&mut map.rooms, self.from, &windows.map_selection, &stamp)
                {
                    undo::record_layout(s, &map, self.from, before, after);
                }
            }
            Operation::Batch { edit } => {
                if map.menu.hidden.contains("configureRoom")
                    || (edit.moving()
                        && (map.menu.hidden.contains("moveRoom") || map.menu.hidden.contains("moveToPosition")))
                {
                    return Ok(());
                }
                let mut windows = s.profile.windows.borrow_mut();
                windows.sync_map_view(&map);
                edit.apply(&mut map.rooms, self.from, &windows.map_selection);
            }
            Operation::Create { room } => {
                if !map.menu.hidden.contains("createRoom")
                    && (room.before.is_none() || !map.menu.hidden.contains("setExits"))
                {
                    if let Some(id) = self.target {
                        room.apply(&mut map.rooms, self.from, id);
                    }
                }
            }
            Operation::Exit { edit } => {
                if !map.menu.hidden.contains("setExits") {
                    if let Some(id) = self.target {
                        edit.apply(&mut map.rooms, self.from, id);
                    }
                }
            }
            Operation::Invoke { key, selected } => {
                if !contains(&entries(&map.menu), &key) {
                    return Ok(());
                }
                let mut w = s.profile.windows.borrow_mut();
                w.sync_map_view(&map);
                if w.map_selection.iter().copied().ne(selected) {
                    return Ok(());
                }
                if let Some(id) = self.target {
                    if !w.map_selection.contains(&id) {
                        w.map_selection.clear();
                        w.map_selection.insert(id);
                    }
                }
                let Some(action) = map.menu.actions.get(&key).cloned() else {
                    return Ok(());
                };
                let mut args = MultiValue::new();
                args.push_back(Value::String(s.lua.create_string(&key)?));
                if w.map_selection.is_empty() {
                    // Mudlet's no-selection form repeats the key and the event metadata.
                    for value in [&key, &action.event, &action.parent, &action.display]
                        .into_iter()
                        .chain(action.arguments.iter())
                    {
                        args.push_back(Value::String(s.lua.create_string(value)?));
                    }
                } else {
                    for &id in &w.map_selection {
                        args.push_back(Value::Integer(id.into()));
                    }
                }
                drop(w);
                drop(map);
                mud_lua::automation::raise_event(&s.lua, &s.profile.automation, &action.event, &args);
            }
            Operation::Edit { before, after } => {
                let Some(id) = self.target else {
                    return Ok(());
                };
                if map.menu.hidden.contains("configureRoom")
                    || map.rooms.room(id).and_then(Fields::read).as_ref() != Some(&before)
                {
                    return Ok(());
                }
                let (Some(dx), Some(dy), Some(dz)) = (
                    after.x.checked_sub(before.x),
                    after.y.checked_sub(before.y),
                    after.z.checked_sub(before.z),
                ) else {
                    return Ok(());
                };
                if (dx, dy, dz) != (0, 0, 0) {
                    if map.menu.hidden.contains("moveToPosition") {
                        return Ok(());
                    }
                    map.rooms.offset_room(id, dx, dy, dz);
                }
                if after.weight != before.weight {
                    map.rooms.set_room_weight(id, after.weight);
                }
                if after.locked != before.locked {
                    map.rooms.set_room_locked(id, after.locked);
                }
                if let Some(room) = map.rooms.room_mut(id) {
                    room.name = after.name;
                    room.symbol = after.symbol;
                    room.environment = after.environment;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> Session {
        let s = Session::new("tools", ".".as_ref()).unwrap();
        s.lua
            .load(
                r#"
        a=addAreaName("Port")
        assert(addRoom(1,a) and addRoom(2,a))
        setRoomCoordinates(2,1,0,0)
        centerview(1)
        assert(addMapMenu("group",nil,"Actions"))
        assert(addMapEvent("go","inspect","group","Inspect","custom"))
        assert(addMapEvent("first","other"))
        setMapMenuPriority("first",-1)
        assert(addMapEvent("orphan","inspect","missing"))
        called=0
        registerAnonymousEventHandler("inspect",function(...)
            received={...};called=called+1
            removeMapEvent("go")
        end)
        "#,
            )
            .exec()
            .unwrap();
        s
    }
    fn request(s: &Session, target: Option<i32>, command: Operation) -> Request {
        let map = s.profile.map.borrow();
        Request {
            generation: map.rooms.map_generation(),
            from: 1,
            area: map.rooms.room(1).unwrap().area(),
            revision: map.menu.revision,
            target,
            command,
        }
    }
    fn deletion(s: &Session, ids: &[i32]) -> Option<Request> {
        let map = s.profile.map.borrow();
        let mut w = s.profile.windows.borrow_mut();
        w.sync_map_view(&map);
        w.map_selection = ids.iter().copied().collect();
        let review = removal(&map, map.rooms.room(1)?, &w.map_selection)?;
        Some(request(s, None, Operation::Delete { stamp: review.stamp }))
    }

    #[test]
    fn remove_selection_accounts_for_incoming_exits_and_clears_routes() {
        let s = setup();
        s.lua
            .load(
                r#"
            addRoom(3,a); setRoomCoordinates(3,2,0,0)
            setExit(1,2,"e"); setExit(2,3,"e")
            addSpecialExit(1,2,"enter portal")
            assert(getPath(1,3))
        "#,
            )
            .exec()
            .unwrap();
        s.profile.map.borrow_mut().rooms.deleted_room_exits_as_stubs = true;
        {
            let map = s.profile.map.borrow();
            let r = removal(&map, map.rooms.room(1).unwrap(), &BTreeSet::from([2, 3])).unwrap();
            assert_eq!(
                (r.affected, r.ordinary, r.special, r.outgoing, r.stubs),
                (1, 1, 1, 1, true)
            );
        }
        deletion(&s, &[2, 3]).unwrap().run(&s).unwrap();
        let map = s.profile.map.borrow();
        let pier = map.rooms.room(1).unwrap();
        assert!(pier.special_exits().is_empty());
        assert!(pier.has_exit_stub(mud_core::map::DIR_EAST));
        assert!(map.rooms.room(2).is_none() && map.rooms.room(3).is_none());
        assert!(s.profile.windows.borrow().map_selection.is_empty());
        s.lua
            .load("assert(#speedWalkPath==0 and #speedWalkDir==0 and #speedWalkWeight==0)")
            .exec()
            .unwrap();
    }

    #[test]
    fn deletion_requires_current_review_and_unprotected_selection() {
        let s = setup();
        assert!(deletion(&s, &[1, 2]).is_none());
        let stale = deletion(&s, &[2]).unwrap();
        s.lua.load("setRoomUserData(2,'version','updated')").exec().unwrap();
        stale.run(&s).unwrap();
        let stale = deletion(&s, &[2]).unwrap();
        s.lua.load("setExit(1,2,'w')").exec().unwrap();
        stale.run(&s).unwrap();
        let stale = deletion(&s, &[2]).unwrap();
        s.profile.windows.borrow_mut().map_selection.clear();
        stale.run(&s).unwrap();
        let stale = deletion(&s, &[2]).unwrap();
        s.profile.map.borrow_mut().other_player_rooms.insert("second".into(), 2);
        stale.run(&s).unwrap();
        assert!(deletion(&s, &[2]).is_none());
        s.profile.map.borrow_mut().other_player_rooms.clear();
        let stale = deletion(&s, &[2]).unwrap();
        s.lua.load("hideMapMenuItem('deleteRoom')").exec().unwrap();
        stale.run(&s).unwrap();
        assert!(deletion(&s, &[2]).is_none());
        assert!(s.profile.map.borrow().rooms.room(2).is_some());
    }

    fn undo_edit(s: &Session) -> Request {
        let id = undo::snapshot(s, &s.profile.map.borrow()).unwrap().0;
        request(s, None, Operation::Undo { id })
    }

    #[test]
    fn undo_deletion_restores_entrances_hash_and_invalidates_old_requests() {
        let s = setup();
        s.lua
            .load("setExit(1,2,'e'); addSpecialExit(1,2,'climb')")
            .exec()
            .unwrap();
        s.profile.map.borrow_mut().rooms.set_room_hash(2, "unique");
        let stale = north(&s, None, false);
        deletion(&s, &[2]).unwrap().run(&s).unwrap();
        s.profile.map.borrow_mut().rooms.take_events();
        undo_edit(&s).run(&s).unwrap();
        stale.run(&s).unwrap();
        let mut m = s.profile.map.borrow_mut();
        assert_eq!(m.rooms.room_by_hash("unique"), Some(2));
        assert_eq!(m.rooms.entrances(2), vec![1]);
        assert_eq!(m.rooms.room(1).unwrap().special_exits().get("climb"), Some(&2));
        assert!(m.rooms.take_events().is_empty());
        assert!(m.rooms.room(3).is_none());
        assert!(undo::snapshot(&s, &m).is_none());
    }

    #[test]
    fn undo_checks_token_and_preserves_later_script_changes() {
        let s = setup();
        north(&s, None, false).run(&s).unwrap();
        let old = undo_edit(&s);
        deletion(&s, &[2]).unwrap().run(&s).unwrap();
        old.run(&s).unwrap();
        assert!(s.profile.map.borrow().rooms.room(2).is_none());
        let undo = undo_edit(&s);
        s.lua.load("setRoomName(3,'renamed')").exec().unwrap();
        undo.run(&s).unwrap();
        let m = s.profile.map.borrow();
        assert_eq!(m.rooms.room(3).unwrap().name, "renamed");
        assert!(m.rooms.room(2).is_none());
    }

    #[test]
    fn undo_creation_retires_new_room_and_bounded_maps_skip_checkpoint() {
        let s = setup();
        north(&s, Some(-1), true).run(&s).unwrap();
        undo_edit(&s).run(&s).unwrap();
        assert!(s.profile.map.borrow().rooms.room(3).is_none());
        for id in 100..2150 {
            s.profile.map.borrow_mut().rooms.add_room(id);
        }
        north(&s, None, false).run(&s).unwrap();
        let m = s.profile.map.borrow();
        assert!(m.rooms.room(3).is_some());
        assert!(undo::snapshot(&s, &m).is_none());
    }

    fn north(s: &Session, before: Option<i32>, reverse: bool) -> Request {
        request(
            s,
            Some(1),
            Operation::Create {
                room: NewRoom {
                    revision: s.profile.map.borrow().rooms.exits_revision(),
                    name: "Lighthouse".into(),
                    position: (0, 1, 0),
                    dir: DIR_NORTH,
                    before,
                    reverse,
                },
            },
        )
    }
    #[test]
    fn creates_room_from_stub_and_adds_return_path() {
        let s = setup();
        s.profile.map.borrow_mut().rooms.set_exit_stub(1, DIR_NORTH, true);
        let old = north(&s, Some(0), true);
        north(&s, Some(0), true).run(&s).unwrap();
        old.run(&s).unwrap();
        let map = s.profile.map.borrow();
        let db = &map.rooms;
        assert_eq!(db.room_count(), 3);
        let added = db.room(3).unwrap();
        assert_eq!(added.name, "Lighthouse");
        assert_eq!(db.room(1).unwrap().exit(DIR_NORTH), 3);
        assert!(!db.room(1).unwrap().has_exit_stub(DIR_NORTH));
        assert_eq!(added.exit(reverse_dir(DIR_NORTH).unwrap()), 1);
        assert_eq!(
            db.area(db.room(1).unwrap().area()).unwrap().rooms_by_position(0, 1, 0),
            vec![3]
        );
    }
    #[test]
    fn creation_rejects_hidden_collisions_moved_origins_and_blocked_actions() {
        let s = setup();
        let create = north(&s, None, false);
        s.profile.map.borrow_mut().rooms.set_room_coordinates(1, 0, -1, 0);
        create.run(&s).unwrap();
        s.profile.map.borrow_mut().rooms.set_room_coordinates(1, 0, 0, 0);
        s.profile.map.borrow_mut().rooms.set_room_coordinates(2, 0, 1, 0);
        s.profile.map.borrow_mut().rooms.room_mut(2).unwrap().hidden = true;
        north(&s, None, false).run(&s).unwrap();
        s.profile.map.borrow_mut().rooms.set_room_coordinates(2, 1, 0, 0);
        s.lua.load("hideMapMenuItem('createRoom')").exec().unwrap();
        north(&s, None, false).run(&s).unwrap();
        s.lua
            .load("showMapMenuItem('createRoom'); hideMapMenuItem('setExits')")
            .exec()
            .unwrap();
        north(&s, Some(-1), false).run(&s).unwrap();
        assert_eq!(s.profile.map.borrow().rooms.room_count(), 2);
        north(&s, None, false).run(&s).unwrap();
        let map = s.profile.map.borrow();
        assert_eq!(map.rooms.room_count(), 3);
        assert_eq!(map.rooms.room(1).unwrap().exit(DIR_NORTH), -1);
    }

    #[test]
    fn large_map_layout_undo_respects_new_occupants() {
        let s = setup();
        s.lua
            .load(
                r#"
        setExit(1,2,"w"); setExit(2,1,"e")
        for i=3,2051 do addRoom(i,a);setRoomCoordinates(i,i,0,0) end
        "#,
            )
            .exec()
            .unwrap();
        let Operation::Batch { edit } = batch(&s).command else {
            unreachable!()
        };
        request(&s, None, Operation::Layout { stamp: edit.stamp })
            .run(&s)
            .unwrap();
        let id = undo::snapshot(&s, &s.profile.map.borrow()).unwrap().0;
        s.lua.load("setRoomCoordinates(3,1,0,0)").exec().unwrap();
        request(&s, None, Operation::Undo { id }).run(&s).unwrap();
        assert_eq!(s.profile.map.borrow().rooms.room(2).unwrap().x(), -1);
    }

    #[test]
    fn repair_only_follows_reciprocal_compass_exits_and_rechecks_occupants() {
        let s = setup();
        s.lua.load(r#"setExit(1,2,"ne")"#).exec().unwrap();
        let proposal = || {
            let edit = batch(&s);
            let Operation::Batch { edit } = edit.command else {
                unreachable!()
            };
            request(&s, None, Operation::Layout { stamp: edit.stamp })
        };
        let point = || {
            let map = s.profile.map.borrow();
            let r = map.rooms.room(2).unwrap();
            (r.x(), r.y())
        };
        proposal().run(&s).unwrap();
        assert_eq!(point(), (1, 0));
        s.lua
            .load(r#"setExit(2,1,"sw"); addRoom(3,a);setRoomCoordinates(3,2,2,0)"#)
            .exec()
            .unwrap();
        let before = proposal();
        s.lua.load("setRoomCoordinates(3,1,1,0)").exec().unwrap();
        before.run(&s).unwrap();
        assert_eq!(point(), (1, 0));
        s.lua.load("setRoomCoordinates(3,2,2,0)").exec().unwrap();
        proposal().run(&s).unwrap();
        assert_eq!(point(), (1, 1));
        let id = undo::snapshot(&s, &s.profile.map.borrow()).unwrap().0;
        request(&s, None, Operation::Undo { id }).run(&s).unwrap();
        assert_eq!(point(), (1, 0));
        s.lua.load(r#"setExit(1,2,"w");setExit(2,1,"e")"#).exec().unwrap();
        proposal().run(&s).unwrap();
        assert_eq!(point(), (1, 0));
    }

    fn batch(s: &Session) -> Request {
        let map = s.profile.map.borrow();
        let mut windows = s.profile.windows.borrow_mut();
        windows.sync_map_view(&map);
        windows.map_selection = BTreeSet::from([1, 2]);
        let stamp = selection_stamp(&map.rooms, map.rooms.room(1).unwrap(), &windows.map_selection).unwrap();
        request(
            s,
            None,
            Operation::Batch {
                edit: Batch {
                    stamp,
                    dx: 1,
                    dy: 0,
                    weight: Some(4),
                    locked: Some(true),
                    environment: Some(8),
                },
            },
        )
    }
    #[test]
    fn batch_moves_through_selected_cells_and_offsets_custom_lines() {
        use mud_core::map::CustomLine;
        let s = setup();
        s.profile.map.borrow_mut().rooms.set_custom_line(
            1,
            "n",
            Some(CustomLine {
                points: vec![(0.5, 1.0)],
                color: mud_core::Color::BLACK,
                style: Default::default(),
                arrow: true,
            }),
        );
        batch(&s).run(&s).unwrap();
        let map = s.profile.map.borrow();
        for id in [1, 2] {
            let r = map.rooms.room(id).unwrap();
            assert_eq!(
                (r.x(), r.y(), r.weight(), r.environment, r.is_locked()),
                (id, 0, 4, 8, true)
            );
            assert_eq!(map.rooms.area(r.area()).unwrap().rooms_by_position(id, 0, 0), vec![id]);
        }
        assert_eq!(map.rooms.room(1).unwrap().custom_lines()["n"].points, [(1.5, 1.0)]);
    }
    #[test]
    fn batch_rejects_whole_change_on_collision_stale_room_or_selection() {
        let s = setup();
        let change = batch(&s);
        s.profile.map.borrow_mut().rooms.room_mut(2).unwrap().name = "Changed".into();
        change.run(&s).unwrap();
        let change = batch(&s);
        s.profile.windows.borrow_mut().map_selection.remove(&2);
        change.run(&s).unwrap();
        s.lua.load("addRoom(3,a); setRoomCoordinates(3,2,0,0)").exec().unwrap();
        s.profile.map.borrow_mut().rooms.room_mut(3).unwrap().hidden = true;
        batch(&s).run(&s).unwrap();
        s.lua
            .load("setRoomCoordinates(3,3,0,0); hideMapMenuItem('moveRoom')")
            .exec()
            .unwrap();
        batch(&s).run(&s).unwrap();
        let map = s.profile.map.borrow();
        for id in [1, 2] {
            let r = map.rooms.room(id).unwrap();
            assert_eq!((r.x(), r.weight(), r.is_locked()), (id - 1, 1, false));
        }
    }

    fn invoke(key: &str) -> Operation {
        Operation::Invoke {
            key: key.into(),
            selected: vec![],
        }
    }
    #[test]
    fn ordered_menus_drop_orphans_and_allow_self_removal() {
        let s = setup();
        {
            let map = s.profile.map.borrow();
            let menu = entries(&map.menu);
            assert_eq!(menu.len(), 2);
            assert_eq!(menu[0].key, Some("first"));
            assert_eq!(menu[1].children[0].key, Some("go"));
        }
        request(&s, None, invoke("orphan")).run(&s).unwrap();
        request(&s, None, invoke("go")).run(&s).unwrap();
        s.lua.load("assert(called==1 and table.concat(received,'/')=='inspect/go/go/inspect/group/Inspect/custom');assert(not getMapEvents().go)").exec().unwrap();
    }
    #[test]
    fn stale_action_ignored_and_target_passed_as_room_id() {
        let s = setup();
        let old = request(&s, Some(2), invoke("go"));
        s.lua.load("setMapMenuPriority('go',-2)").exec().unwrap();
        old.run(&s).unwrap();
        s.lua.load("assert(called==0)").exec().unwrap();
        request(&s, Some(2), invoke("go")).run(&s).unwrap();
        s.lua
            .load("assert(called==1 and #received==3 and received[3]==2 and getMapSelection().center==2)")
            .exec()
            .unwrap();
    }
    #[test]
    fn edit_checks_current_values_and_reindexes_room() {
        let s = setup();
        let edit = || {
            let fields = || Fields::read(s.profile.map.borrow().rooms.room(2).unwrap()).unwrap();
            request(
                &s,
                Some(2),
                Operation::Edit {
                    before: fields(),
                    after: Fields {
                        name: "Harbor".to_owned(),
                        x: 3,
                        y: -2,
                        weight: 9,
                        locked: true,
                        ..fields()
                    },
                },
            )
        };
        let old = edit();
        s.lua.load("setRoomName(2,'Pier')").exec().unwrap();
        old.run(&s).unwrap();
        s.lua.load("assert(getRoomName(2)=='Pier')").exec().unwrap();
        edit().run(&s).unwrap();
        let map = s.profile.map.borrow();
        let room = map.rooms.room(2).unwrap();
        assert!(room.is_locked());
        assert_eq!(room.weight(), 9);
        assert_eq!(room.name, "Harbor");
        assert_eq!(
            map.rooms.area(room.area()).unwrap().rooms_by_position(3, -2, 0),
            vec![2]
        );
    }
    fn exit_request(s: &Session, before: i32, to: i32, reverse: Option<i32>) -> Request {
        let revision = s.profile.map.borrow().rooms.exits_revision();
        request(
            s,
            Some(1),
            Operation::Exit {
                edit: ExitEdit {
                    revision,
                    dir: 4,
                    before,
                    to,
                    reverse,
                },
            },
        )
    }

    #[test]
    fn removing_a_legacy_exit_marks_it_as_a_manual_choice() {
        let s = setup();
        s.lua
            .load(
                r#"
            setRoomUserData(1,"tsunami.map_src","server")
            setRoomUserData(1,"tsunami.gmcp_id","64")
            setRoomUserData(2,"tsunami.map_src","server")
            setRoomUserData(2,"tsunami.gmcp_id","65")
            assert(setExit(1,2,"e"))
        "#,
            )
            .exec()
            .unwrap();
        exit_request(&s, 2, -1, None).run(&s).unwrap();
        let update = tsunami::handler(&s).unwrap();
        assert!(!update.call::<bool>((1, 4, 65, 2)).unwrap());
        assert_eq!(s.profile.map.borrow().rooms.room(1).unwrap().exit(4), -1);
    }

    #[test]
    fn corrected_pending_exit_respects_later_manual_override_and_return_path() {
        let s = setup();
        s.lua
            .load(
                r#"
            for id=1,2 do
                setRoomUserData(id,"tsunami.map_src","server")
                setRoomUserData(id,"tsunami.gmcp_id",tostring(63+id))
            end
            assert(setExit(2,1,"w"))
        "#,
            )
            .exec()
            .unwrap();
        let update = tsunami::handler(&s).unwrap();
        let east = |remote, target| update.call::<(bool, bool, i32)>((1, 4, remote, target)).unwrap();
        assert_eq!(east(66, 0), (true, true, 0));
        assert_eq!(east(65, 2), (true, false, 66));
        assert_eq!(east(67, 0), (true, true, 0));
        exit_request(&s, 0, 2, None).run(&s).unwrap();
        assert_eq!(east(67, 0), (false, false, 0));
        let db = &s.profile.map.borrow().rooms;
        assert_eq!(db.room(1).unwrap().exit(4), 2);
        assert_eq!(db.room(2).unwrap().exit(5), 1);
        assert_eq!(db.entrances(2), vec![1]);
    }

    #[test]
    fn exit_stubs_and_return_paths_update_entrances() {
        let s = setup();
        exit_request(&s, -1, 0, None).run(&s).unwrap();
        assert!(s.profile.map.borrow().rooms.room(1).unwrap().has_exit_stub(4));
        exit_request(&s, 0, 2, Some(-1)).run(&s).unwrap();
        {
            let db = &s.profile.map.borrow().rooms;
            assert_eq!(db.entrances(1), vec![2]);
            assert_eq!(db.entrances(2), vec![1]);
            assert!(!db.room(1).unwrap().has_exit_stub(4));
            assert_eq!(db.room(2).unwrap().exit(5), 1);
        }
        exit_request(&s, 2, -1, None).run(&s).unwrap();
        let db = &s.profile.map.borrow().rooms;
        assert!(db.entrances(2).is_empty());
        assert_eq!(db.entrances(1), vec![2]);
    }

    #[test]
    fn stale_or_conflicting_return_path_never_writes_the_forward_exit() {
        let s = setup();
        let old = exit_request(&s, -1, 2, Some(-1));
        s.profile.map.borrow_mut().rooms.set_exit_stub(2, 5, true);
        old.run(&s).unwrap();
        assert_eq!(s.profile.map.borrow().rooms.room(1).unwrap().exit(4), -1);
        let old = exit_request(&s, -1, 2, Some(0));
        s.profile.map.borrow_mut().rooms.set_exit(2, 2, 5);
        old.run(&s).unwrap();
        exit_request(&s, -1, 2, Some(2)).run(&s).unwrap();
        let db = &s.profile.map.borrow().rooms;
        assert_eq!(db.room(1).unwrap().exit(4), -1);
        assert_eq!(db.room(2).unwrap().exit(5), 2);
    }

    #[test]
    fn exit_editor_checks_menu_visibility_protection_and_locality() {
        let s = setup();
        for to in [1, 999] {
            exit_request(&s, -1, to, None).run(&s).unwrap();
            assert_eq!(s.profile.map.borrow().rooms.room(1).unwrap().exit(4), -1);
        }
        s.lua.load("setRoomCoordinates(2,6,0,0)").exec().unwrap();
        exit_request(&s, -1, 2, None).run(&s).unwrap();
        s.lua
            .load("setRoomCoordinates(2,1,0,0); hideMapMenuItem('setExits')")
            .exec()
            .unwrap();
        exit_request(&s, -1, 2, None).run(&s).unwrap();
        assert_eq!(s.profile.map.borrow().rooms.room(1).unwrap().exit(4), -1);
        s.lua.load("showMapMenuItem('setExits')").exec().unwrap();
        exit_request(&s, -1, 2, None).run(&s).unwrap();
        let stale = exit_request(&s, 2, -1, None);
        s.profile.map.borrow_mut().rooms.set_door(1, "e", 2);
        stale.run(&s).unwrap();
        assert_eq!(s.profile.map.borrow().rooms.room(1).unwrap().exit(4), 2);
    }
}
