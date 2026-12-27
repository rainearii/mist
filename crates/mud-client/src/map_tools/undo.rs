//! One in-memory checkpoint per Lua session, only for local room tools.
//! The client supplies an opaque ID, never the contents of a map.
use super::{Operation, Request};
use mud_client::Session;
use mud_core::map::{Map, RoomDB};
use std::sync::atomic::{AtomicU32, Ordering};

static NEXT: AtomicU32 = AtomicU32::new(1);

struct Fingerprint(Vec<u8>);
impl std::fmt::Write for Fingerprint {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        if self.0.len() + text.len() > 4 * 1024 * 1024 {
            return Err(std::fmt::Error);
        }
        self.0.extend_from_slice(text.as_bytes());
        Ok(())
    }
}

fn stamp(db: &RoomDB) -> Option<String> {
    if db.room_count() > 2048 || db.areas().len() > 256 {
        return None;
    }
    let mut bytes = Fingerprint(Vec::new());
    db.write_edit_state(&mut bytes).ok()?;
    Some(crate::assets::digest(&bytes.0))
}

enum Before {
    Full(Box<RoomDB>),
    Layout(super::layout::Positions),
}

pub(super) struct Undo {
    before: Before,
    after: String,
    id: u32,
    origin: i32,
    generation: u32,
    revision: u64,
    exits: u64,
    description: &'static str,
}

impl Undo {
    fn matches(&self, map: &Map) -> bool {
        map.rooms.map_generation() == self.generation
            && map.rooms.exits_revision() == self.exits
            && map.menu.revision == self.revision
            && map.player_room == Some(self.origin)
    }

    pub(super) fn apply(s: &Session, map: &mut Map, id: u32) -> mlua::Result<()> {
        if !s
            .lua
            .app_data_ref::<Undo>()
            .is_some_and(|entry| entry.id == id && entry.matches(map))
        {
            return Ok(());
        }
        let Some(entry) = s.lua.remove_app_data::<Undo>() else {
            return Ok(());
        };
        let before = match entry.before {
            Before::Full(before) => *before,
            Before::Layout(positions) => {
                positions.restore(&mut map.rooms, entry.origin, &entry.after);
                return Ok(());
            }
        };
        if stamp(&map.rooms).as_ref() != Some(&entry.after) {
            return Ok(());
        }
        // Undoing a creation removes the new ID. Protect any profile which
        // has since used it and retire references through the normal path.
        if let Some(new) = map.rooms.rooms().keys().copied().find(|&id| before.room(id).is_none()) {
            if map.other_player_rooms.values().any(|&id| id == new) {
                return Ok(());
            }
            map.remove_room(new);
        }
        map.restore_room_edit(before);
        s.profile.windows.borrow_mut().sync_map_view(map);
        for name in ["speedWalkPath", "speedWalkDir", "speedWalkWeight"] {
            s.lua.globals().raw_set(name, s.lua.create_table()?)?;
        }
        Ok(())
    }
}

pub fn snapshot(s: &Session, map: &Map) -> Option<(u32, &'static str)> {
    let entry = s.lua.app_data_ref::<Undo>()?;
    entry.matches(map).then_some((entry.id, entry.description))
}

impl Request {
    pub fn run(self, s: &Session) -> mlua::Result<()> {
        let description = match &self.command {
            Operation::Delete { .. } => "room deletion",
            Operation::Create { .. } => "room creation",
            Operation::Exit { .. } => "exit edit",
            Operation::Layout { .. } => return self.execute(s),
            Operation::Batch { .. } => "group edit",
            Operation::Edit { .. } => "room edit",
            Operation::Invoke { .. } | Operation::Undo { .. } => return self.execute(s),
        };
        if s.remote_echo || !self.valid() {
            return Ok(());
        }
        let before = capture(&s.profile.map.borrow());
        let origin = self.from;
        self.execute(s)?;
        record(s, &s.profile.map.borrow(), before, origin, description);
        Ok(())
    }
}

pub(crate) fn capture(map: &Map) -> Option<(String, RoomDB)> {
    Some((stamp(&map.rooms)?, map.rooms.clone()))
}

pub(crate) fn record(s: &Session, map: &Map, before: Option<(String, RoomDB)>, origin: i32, description: &'static str) {
    let Some((prior, before)) = before else {
        s.lua.remove_app_data::<Undo>();
        return;
    };
    let Some(after) = stamp(&map.rooms) else {
        s.lua.remove_app_data::<Undo>();
        return;
    };
    if after != prior {
        install(s, map, Before::Full(Box::new(before)), after, origin, description);
    }
}

pub(super) fn record_layout(s: &Session, map: &Map, origin: i32, prior: super::layout::Positions, after: String) {
    install(s, map, Before::Layout(prior), after, origin, "layout repair");
}

fn install(s: &Session, map: &Map, before: Before, after: String, origin: i32, description: &'static str) {
    s.lua.set_app_data(Undo {
        before,
        after,
        id: NEXT.fetch_add(1, Ordering::Relaxed),
        origin,
        generation: map.rooms.map_generation(),
        revision: map.menu.revision,
        exits: map.rooms.exits_revision(),
        description,
    });
}
