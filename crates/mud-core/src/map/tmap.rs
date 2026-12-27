// Ported from Mudlet src/TMap.cpp at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2014-2017 by Ahmed Charles,
// 2014-2024, 2026 by Stephen Lyons. GPL-2.0-or-later upstream; this port
// GPL-3.0-or-later.

//! Map-level state around the room database (Mudlet: `TMap`).
//!
//! The room database plus what a map file holds beside it: user data,
//! environment colours, the players' rooms and the symbol font. Reading and
//! writing the file is in [`super::file`].

use std::collections::BTreeMap;
use std::path::PathBuf;

use super::qdatastream::QFont;
use super::{PathFinder, RoomDB};
use crate::tchar::Color;

/// Map file format this build writes unless told otherwise, and the range
/// it can write and read (Mudlet: `mDefaultVersion`, `mMinVersion`,
/// `mMaxVersion`).
pub const DEFAULT_MAP_VERSION: i32 = 20;
pub const MIN_SAVE_MAP_VERSION: i32 = 17;
pub const MAX_MAP_VERSION: i32 = 20;

/// Session-only script extensions to the mapper's context menu.
#[derive(Clone, Debug, Default)]
pub struct MapMenu {
    pub groups: BTreeMap<String, (String, String)>,
    pub actions: BTreeMap<String, MapAction>,
    pub priorities: BTreeMap<String, i32>,
    pub hidden: std::collections::BTreeSet<String>,
    pub revision: u64,
    /// Script markers and paths; they live and reset with the menu.
    pub overlay: super::overlay::Overlay,
}

#[derive(Debug, Clone)]
pub struct MapAction {
    pub parent: String,
    pub display: String,
    pub event: String,
    pub arguments: Vec<String>,
}

/// Session-only secondary camera. The player and route planner always use the primary camera.
#[derive(Clone, Debug)]
pub struct MapView {
    pub area: i32,
    pub center: Option<i32>,
    pub zoom: f64,
}

impl MapView {
    pub fn room<'a>(&self, db: &'a RoomDB) -> Option<&'a super::Room> {
        self.center.and_then(|id| db.room(id)).or_else(|| {
            db.area(self.area)?
                .rooms()
                .iter()
                .filter_map(|&id| db.room(id))
                .find(|r| !r.hidden)
        })
    }
}

#[derive(Clone, Debug)]
pub struct Map {
    pub views: BTreeMap<i32, MapView>,
    pub last_view_id: i32,
    pub menu: MapMenu,
    pub rooms: RoomDB,
    /// Mudlet: `TMap::mUserData`.
    pub user_data: BTreeMap<String, String>,
    /// Environment id -> colour number (`TMap::mEnvColors`).
    pub env_colors: BTreeMap<i32, i32>,
    /// Mudlet: `TMap::mCustomEnvColors`.
    pub custom_env_colors: BTreeMap<i32, Color>,
    /// Profile mapper colours, independent of the text console palette.
    /// These survive map changes. Keep the original serialized colour
    /// entries separate so opening and saving a map remains lossless.
    pub mapper_palette: [Color; 16],
    /// Embedded view's area and zoom before a sidebar gesture. Never serialized.
    pub embedded_zoom: Option<(i32, f64)>,
    /// The room this profile's player is in.
    pub player_room: Option<i32>,
    /// Whether the game or a script has set `player_room` on this connection.
    /// Until then it is where the player was when the map was saved.
    pub player_room_confirmed: bool,
    /// Name under which `player_room` is kept in a map file, which holds
    /// one such room per profile that used it.
    pub profile_name: String,
    /// The player rooms of the other profiles (`TMap::mRoomIdHash` without
    /// this profile's entry).
    pub other_player_rooms: BTreeMap<String, i32>,
    /// Font of room symbols, its size correction (0.5 to 2.0) and whether
    /// no other font may stand in for glyphs it lacks.
    pub symbol_font: QFont,
    pub symbol_font_fudge: f64,
    pub only_symbol_font: bool,
    /// How the player's room is marked (`Host::mPlayerRoomStyle`, 0 is
    /// the original look), the outer diameter of the marking in percent
    /// of the room width, the inner one in percent of the outer, and the
    /// colours of the two. Kept in a JSON map file only.
    pub player_room_style: u8,
    pub player_room_outer_diameter: u8,
    pub player_room_inner_diameter: u8,
    pub player_room_outer_color: Color,
    pub player_room_inner_color: Color,
    /// Format version of the file the map came from, and the one a save
    /// uses when none is asked for.
    pub version: i32,
    pub save_version: i32,
    /// The profile's directory: relative map file paths are inside it and
    /// its `map` directory holds the saves that were given no name.
    pub profile_dir: Option<PathBuf>,
    pub autosave: super::file::Autosave,
    /// Route graph and the last path found.
    pub path: PathFinder,
}

impl Default for Map {
    fn default() -> Self {
        Map {
            menu: MapMenu::default(),
            rooms: RoomDB::new(),
            user_data: BTreeMap::new(),
            env_colors: BTreeMap::new(),
            custom_env_colors: BTreeMap::new(),
            mapper_palette: {
                let ansi = crate::Palette::default().ansi;
                // TMap::restore16ColorSet puts black last in each half.
                [1, 2, 3, 4, 5, 6, 7, 0, 9, 10, 11, 12, 13, 14, 15, 8].map(|i| ansi[i])
            },
            views: BTreeMap::new(),
            last_view_id: 0,
            embedded_zoom: None,
            player_room: None,
            player_room_confirmed: false,
            profile_name: String::new(),
            other_player_rooms: BTreeMap::new(),
            symbol_font: QFont::new("Bitstream Vera Sans Mono", 12.0),
            symbol_font_fudge: 1.0,
            only_symbol_font: false,
            player_room_style: 0,
            player_room_outer_diameter: 120,
            player_room_inner_diameter: 70,
            player_room_outer_color: Color::rgb(255, 0, 0),
            player_room_inner_color: Color::rgb(255, 255, 255),
            version: DEFAULT_MAP_VERSION,
            save_version: DEFAULT_MAP_VERSION,
            profile_dir: None,
            autosave: Default::default(),
            path: PathFinder::default(),
        }
    }
}

impl Map {
    pub fn new() -> Map {
        Map::default()
    }

    /// Mudlet RoomAppearance::environmentColor and environmentDefined.
    /// Only an explicit remap or a registered colour defines an environment.
    /// A bare environment number isn't itself a terminal colour index.
    pub fn environment_color(&self, environment: i32) -> (Color, bool) {
        let fallback = (self.mapper_palette[0], false);
        let id = match self.env_colors.get(&environment) {
            Some(&mapped) => mapped,
            None if (257..=272).contains(&environment) || self.custom_env_colors.contains_key(&environment) => {
                environment
            }
            None => return fallback,
        };
        let color = match id {
            1..=16 => self.mapper_palette[(id - 1) as usize],
            257..=272 => self.mapper_palette[(id - 257) as usize],
            _ if self.custom_env_colors.contains_key(&id) => self.custom_env_colors[&id],
            17..=255 => crate::sgr::color_256(id as usize),
            _ => return fallback,
        };
        (color, true)
    }

    /// Remove a room and retire references before its ID can be reused.
    /// RoomDB still queues deletion events for other consumers.
    pub fn remove_room(&mut self, id: i32) -> bool {
        if !self.rooms.remove_room(id) {
            return false;
        }
        self.forget_rooms(|room| room == id);
        true
    }

    pub fn remove_area(&mut self, id: i32) -> bool {
        let Some(removed) = self.rooms.remove_area_with_rooms(id) else {
            return false;
        };
        super::graph::forget_area(self, id);
        self.forget_rooms(|room| removed.contains(&room));
        for view in self.views.values_mut().filter(|view| view.area == id) {
            view.area = view
                .center
                .and_then(|room| self.rooms.room(room))
                .map_or(-1, |r| r.area());
        }
        if self.embedded_zoom.is_some_and(|(area, _)| area == id) {
            self.embedded_zoom = None;
        }
        true
    }

    fn forget_rooms(&mut self, removed: impl Fn(i32) -> bool) {
        // TRoomDB::forgetLocationsInRooms keeps an explicit "no room"
        // distinct from a profile which has never set a location.
        for id in self.player_room.iter_mut().chain(self.other_player_rooms.values_mut()) {
            if removed(*id) {
                *id = 0;
            }
        }
        for view in self.views.values_mut() {
            view.center = view.center.filter(|id| !removed(*id));
        }
        self.path.forget_rooms(removed);
    }

    /// Mudlet: `TMap::mapClear()`: drops rooms, areas, user data, colours
    /// and every profile's player room. The symbol font and the save
    /// version stay.
    pub fn clear(&mut self) {
        self.rooms.clear_map_db();
        // A clear can run inside an exit weight filter. Preserve the guard.
        self.path.forget_rooms(|_| true);
        self.user_data.clear();
        self.env_colors.clear();
        self.custom_env_colors.clear();
        self.player_room = None;
        self.player_room_confirmed = false;
        self.views.clear();
        self.embedded_zoom = None;
        self.other_player_rooms.clear();
        self.version = DEFAULT_MAP_VERSION;
    }

    /// `TMap::setRoomArea`: moves a room to an area that exists, at least
    /// by name. Unlike [`RoomDB::set_room_area`] it never creates an area
    /// that has no name.
    pub fn set_room_area(&mut self, id: i32, area_id: i32) -> bool {
        let Some(room) = self.rooms.room(id) else {
            return false;
        };
        match self.rooms.area(area_id) {
            None if !self.rooms.area_names().contains_key(&area_id) => return false,
            // Mapping scripts set the area of every room they arrive in;
            // redoing it would only force a rebuild of the path graph.
            Some(area) if room.area() == area_id && area.rooms().contains(&id) => return true,
            _ => {}
        }
        let moved = self.rooms.set_room_area(id, area_id);
        self.rooms.graph_needs_update |= moved;
        moved
    }
}

// ---- connecting exit stubs -------------------------------------------------

fn dir_name(dir: i32) -> &'static str {
    super::dir_code_to_string(dir).unwrap_or_default()
}

impl Map {
    fn connect_both_ways(&mut self, from: i32, to: i32, dir: i32, reverse: i32) {
        self.rooms.set_exit(from, to, dir);
        self.rooms.set_exit(to, from, reverse);
        self.rooms.unsaved = true;
    }

    /// Mudlet: `TMap::connectExitStubByDirection()`. Joins the stub to the
    /// nearest room of the same area that lies in that direction and has a
    /// stub pointing back. Of rooms equally near the lowest id wins (Mudlet
    /// takes whichever its hash yields first).
    pub fn connect_exit_stub_by_direction(&mut self, from: i32, dir: i32) -> Result<(), String> {
        let Some(reverse) = super::reverse_dir(dir) else {
            return Err(format!("{dir} is not a direction code"));
        };
        let Some(room) = self.rooms.room(from) else {
            return Err(format!("fromID ({from}) does not exist"));
        };
        if !room.has_exit_stub(dir) {
            return Err(format!(
                "fromID ({from}) does not have an exit stub in the given direction '{}' ({dir})",
                dir_name(dir)
            ));
        }
        let Some(area) = self.rooms.area(room.area()) else {
            return Err(format!("fromID ({from}) room does not have an area"));
        };
        // In and out have no unit vector: they match a room at the same place.
        let (ux, uy, uz) = super::unit_vector(dir).unwrap_or((0, 0, 0));
        let same_sign = |a: i64, b: i32| (a < 0) == (b < 0);
        let mut nearest: Option<(i64, i32)> = None;
        for &id in area.rooms() {
            let Some(to) = self.rooms.room(id) else {
                continue;
            };
            if id == from || !to.has_exit_stub(reverse) {
                continue;
            }
            let dx = i64::from(to.x()) - i64::from(room.x());
            let dy = i64::from(to.y()) - i64::from(room.y());
            let dz = i64::from(to.z()) - i64::from(room.z());
            // A component the direction has must point its way; one it lacks
            // must be zero, so other rows, columns and floors take no stubs.
            let z_fits = if uz != 0 { dz != 0 && same_sign(dz, uz) } else { dz == 0 };
            let x_fits = if ux != 0 { dx != 0 && same_sign(dx, ux) } else { dx == 0 };
            // Kept as Mudlet has it: here the sign has to differ.
            let y_fits = if uy != 0 {
                dy != 0 && !same_sign(dy, uy)
            } else {
                dy == 0
            };
            if !(z_fits && x_fits && y_fits) {
                continue;
            }
            let distance = dx * dx + dy * dy + dz * dz;
            if nearest.is_none_or(|(best, _)| distance < best) {
                nearest = Some((distance, id));
            }
        }
        let Some((_, to)) = nearest else {
            return Err(format!(
                "fromID ({from}) does not have another room in the indicated direction '{}' ({dir}) with an exit stub in the reverse direction to connect to in its area",
                dir_name(dir)
            ));
        };
        self.connect_both_ways(from, to, dir, reverse);
        Ok(())
    }

    /// Mudlet: `TMap::connectExitStubByToId()`. Works when exactly one
    /// direction has a stub in `from` and its reverse a stub in `to`; the
    /// rooms may be anywhere, in any area.
    pub fn connect_exit_stub_by_to_id(&mut self, from: i32, to: i32) -> Result<(), String> {
        let Some(from_room) = self.rooms.room(from) else {
            return Err(format!("fromID ({from}) does not exist"));
        };
        if to == from {
            return Err(format!("fromID and toID are the same ({from})"));
        }
        let Some(to_room) = self.rooms.room(to) else {
            return Err(format!("toID ({to}) room does not exist"));
        };
        if from_room.exit_stubs().is_empty() {
            return Err(format!("fromID ({from}) does not have any stub exits"));
        }
        if to_room.exit_stubs().is_empty() {
            return Err(format!("toID ({to}) does not have any stub exits"));
        }
        let mut usable: Vec<i32> = from_room
            .exit_stubs()
            .iter()
            .copied()
            .filter(|dir| super::reverse_dir(*dir).is_some_and(|reverse| to_room.has_exit_stub(reverse)))
            .collect();
        usable.sort_unstable();
        usable.dedup();
        match usable[..] {
            [] => Err(format!("no pairs of reverse stubs found between rooms {from} and {to}")),
            [dir] => {
                let reverse = super::reverse_dir(dir).unwrap_or(dir);
                self.connect_both_ways(from, to, dir, reverse);
                Ok(())
            }
            _ => {
                let names: Vec<String> = usable
                    .iter()
                    .map(|dir| format!("'{}' ({dir})", dir_name(*dir)))
                    .collect();
                Err(format!(
                    "multiple pairs of reverse stubs found between rooms {from} and {to}, please try again with the three argument function and one of the follow directions: {}",
                    names.join(", ")
                ))
            }
        }
    }

    /// Mudlet: `TMap::connectExitStubByDirectionAndToId()`.
    pub fn connect_exit_stub_by_direction_and_to_id(&mut self, from: i32, dir: i32, to: i32) -> Result<(), String> {
        let Some(reverse) = super::reverse_dir(dir) else {
            return Err(format!("{dir} is not a direction code"));
        };
        let Some(from_room) = self.rooms.room(from) else {
            return Err(format!("fromID ({from}) does not exist"));
        };
        if to == from {
            return Err(format!("fromID and toID are the same ({from})"));
        }
        if !from_room.has_exit_stub(dir) {
            return Err(format!(
                "fromID ({from}) does not have an exit stub in the given direction '{}' ({dir})",
                dir_name(dir)
            ));
        }
        let Some(to_room) = self.rooms.room(to) else {
            return Err(format!("toID ({to}) room does not exist"));
        };
        if !to_room.has_exit_stub(reverse) {
            return Err(format!(
                "toID ({to}) does not have an exit stub in the reverse direction '{}' ({reverse}) of that given '{}' ({dir})",
                dir_name(reverse),
                dir_name(dir)
            ));
        }
        self.connect_both_ways(from, to, dir, reverse);
        Ok(())
    }
}

#[cfg(test)]
mod deletion_tests {
    use super::*;
    use crate::map::MapEvent;

    #[test]
    fn removed_area_retires_room_references_without_consuming_events() {
        let mut map = Map::new();
        let area = map.rooms.add_area_named("Port");
        for id in 1..=3 {
            assert!(map.rooms.add_room(id));
        }
        assert!(map.set_room_area(1, area));
        assert!(map.set_room_area(2, area));
        map.player_room = Some(1);
        map.other_player_rooms.insert("Visitor".into(), 2);
        map.other_player_rooms.insert("Elsewhere".into(), 3);
        map.views.insert(
            1,
            MapView {
                area,
                center: Some(2),
                zoom: 15.0,
            },
        );
        map.embedded_zoom = Some((area, 10.0));
        map.path.target_id = 2;
        assert!(map.remove_area(area));
        assert_eq!(map.player_room, Some(0));
        assert_eq!(map.path.target_id, 0);
        assert_eq!(
            map.other_player_rooms,
            BTreeMap::from([("Elsewhere".into(), 3), ("Visitor".into(), 0)])
        );
        assert_eq!(map.views[&1].center, None);
        assert_eq!(map.views[&1].area, -1);
        assert_eq!(map.embedded_zoom, None);
        let events = map.rooms.take_events();
        for id in 1..=2 {
            assert!(events.contains(&MapEvent::RoomDeleted(id)));
        }
        assert!(map.remove_room(3));
        assert!(map.other_player_rooms.values().all(|id| *id == 0));
    }
}
