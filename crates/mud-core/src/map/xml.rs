// Ported from Mudlet src/XMLimport.cpp (readMap, readRoom) at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2014 by Ahmed Charles, 2016-2023 by
// Stephen Lyons, 2016-2017 by Ian Adkins. GPL-2.0-or-later upstream; this
// port GPL-3.0-or-later.

//! IRE-style XML maps (Mudlet XMLimport::readMap). Read into a fresh database
//! so a failed import leaves the active map and its route graph untouched.
use super::{
    dir_code_to_short_string,
    file::{LoadReport, MAX_AREAS},
    string_to_dir_code, Area, Map, Room, RoomDB, DEFAULT_AREA_NAME, DEFAULT_MAP_VERSION, UNNAMED_AREA_NAME,
};
use roxmltree::{Document, Node, ParsingOptions};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    path::Path,
};

const MAX_BYTES: usize = 32 * 1024 * 1024;
const MAX_ROOMS: usize = 100_000;

fn number(node: Node<'_, '_>, key: &str) -> i32 {
    node.attribute(key).and_then(|s| s.trim().parse().ok()).unwrap_or(0)
}

fn exit(room: &mut Room, node: Node<'_, '_>) {
    let target = number(node, "target");
    let direction = node.attribute("direction").unwrap_or_default();
    let dir = string_to_dir_code(direction);
    let command = if let Some(key) = dir_code_to_short_string(dir) {
        room.exits[(dir - 1) as usize] = target;
        key
    } else if direction.is_empty() && number(node, "special") == 1 && target > 0 {
        let Some(cmd) = node.attribute("command").filter(|s| !s.is_empty()) else {
            return;
        };
        room.special_exits.insert(cmd.to_owned(), target);
        cmd
    } else {
        return;
    };
    let door = match (number(node, "hidden"), number(node, "door")) {
        (1, _) => 3,
        (_, status @ 1..=3) => status,
        _ => 0,
    };
    room.set_door(command, door);
}

fn read_room(node: Node<'_, '_>, id: i32) -> Room {
    let mut room = Room::new(id);
    room.area = number(node, "area");
    room.name = node.attribute("title").unwrap_or_default().to_owned();
    room.environment = number(node, "environment");
    for child in node.children().filter(Node::is_element) {
        match child.tag_name().name() {
            "coord" if child.attribute("x").is_some_and(|x| !x.is_empty()) => {
                room.x = number(child, "x");
                room.y = number(child, "y");
                room.z = number(child, "z");
            }
            "exit" => exit(&mut room, child),
            "features" => {
                for feature in child.children().filter(|n| n.has_tag_name("feature")) {
                    if let Some(kind) = feature.attribute("type") {
                        room.user_data.insert(format!("feature-{kind}"), "true".to_owned());
                    }
                }
            }
            _ => {}
        }
    }
    room
}

// Repeated names get _001, _002, ... in document order. Keep a cursor per
// base name so even a map full of unnamed areas needs only one pass.
#[derive(Default)]
struct Names {
    used: BTreeSet<String>,
    suffix: BTreeMap<String, usize>,
}

impl Names {
    fn assign(&mut self, db: &mut RoomDB, id: i32, name: &str) -> Result<(), String> {
        if db.area(id).is_some() {
            return Ok(());
        }
        if self.used.len() > MAX_AREAS {
            return Err("too many XML map areas".into());
        }
        let base = if name.is_empty() { UNNAMED_AREA_NAME } else { name };
        let mut candidate = base.to_owned();
        while !self.used.insert(candidate.clone()) {
            let suffix = self.suffix.entry(base.to_owned()).or_default();
            *suffix += 1;
            candidate = format!("{base}_{suffix:03}");
        }
        db.restore_area(id, Area::new(), &candidate);
        Ok(())
    }
}

pub fn load(map: &mut Map, data: &[u8]) -> Result<LoadReport, String> {
    if data.len() > MAX_BYTES {
        return Err("XML map exceeds 32 MiB".into());
    }
    const DAMAGED: &str = "failure to import XML map file: XML is damaged or unreadable";
    let text = std::str::from_utf8(data).map_err(|_| format!("{DAMAGED} (expected UTF-8)"))?;
    if !crate::xml_cost::affordable(text) {
        return Err(format!("{DAMAGED} (too many attributes or namespaces)"));
    }
    let doc = Document::parse_with_options(
        text,
        ParsingOptions {
            nodes_limit: 1_000_000,
            ..Default::default()
        },
    )
    .map_err(|e| format!("{DAMAGED} ({e})"))?;
    let root = doc.root_element();
    if !root.has_tag_name("map") {
        return Err("XML file does not contain a map".into());
    }
    let mut db = RoomDB::new();
    let mut colors = BTreeMap::new();
    let mut names = Names::default();
    names.used.insert(DEFAULT_AREA_NAME.to_owned());
    let mut referenced = BTreeSet::new();
    let mut accepted = 0;
    let mut skipped = 0;
    for section in root.children().filter(Node::is_element) {
        for item in section.children().filter(Node::is_element) {
            let id = number(item, "id");
            match (section.tag_name().name(), item.tag_name().name()) {
                ("areas", "area") if id > 0 => names.assign(&mut db, id, item.attribute("name").unwrap_or_default())?,
                ("environments", "environment") => {
                    colors.insert(id, number(item, "color"));
                }
                ("rooms", "room") => {
                    if id <= 0 || db.room(id).is_some() {
                        skipped += 1;
                        continue;
                    }
                    accepted += 1;
                    if accepted > MAX_ROOMS {
                        return Err("too many XML map rooms".into());
                    }
                    let room = read_room(item, id);
                    referenced.insert(room.area);
                    db.restore_single_room(id, room);
                }
                _ => {}
            }
        }
    }
    if accepted == 0 {
        return Err("no valid rooms in XML map".into());
    }
    for id in referenced {
        names.assign(&mut db, id, "")?;
    }
    let mut messages = db.audit().into_lines();
    if skipped != 0 {
        messages.push(format!("Skipped {skipped} duplicate or invalid room ids"));
    }
    db.finish_load();
    messages.extend(db.take_errors());
    db.unsaved = true;
    map.rooms.replace_with(db);
    map.views.clear();
    map.embedded_zoom = None;
    map.env_colors = colors;
    map.user_data.clear();
    map.custom_env_colors.clear();
    map.other_player_rooms.clear();
    map.player_room = None;
    map.player_room_confirmed = false;
    map.version = DEFAULT_MAP_VERSION;
    Ok(LoadReport {
        version: DEFAULT_MAP_VERSION,
        messages,
    })
}

pub fn load_file(map: &mut Map, path: &Path) -> Result<LoadReport, String> {
    let mut data = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(MAX_BYTES as u64 + 1).read_to_end(&mut data))
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => format!(
                "loadMap: bad argument #1 value (filename used: \"{}\" was not found).",
                path.to_string_lossy().replace(['\r', '\n'], " ")
            ),
            _ => format!("cannot read {}: {e}", path.display()),
        })?;
    load(map, &data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_errors_leave_the_existing_map_untouched() {
        let mut map = Map::new();
        map.rooms.add_room(9);
        map.player_room = Some(9);
        map.env_colors.insert(1, 2);
        for input in [
            "<map><rooms><room id='1'/></rooms>",
            "<notmap><rooms><room id='1'/></rooms></notmap>",
            "<map><rooms><room id='0'/></rooms></map>",
            "<!DOCTYPE map><map><rooms><room id='1'/></rooms></map>",
        ] {
            assert!(load(&mut map, input.as_bytes()).is_err(), "{input}");
            assert_eq!(map.rooms.map_generation(), 0);
            assert!(map.rooms.room(9).is_some());
            assert_eq!(map.player_room, Some(9));
            assert_eq!(map.env_colors[&1], 2);
        }
    }

    #[test]
    fn a_map_that_takes_the_parser_minutes_is_refused() {
        let names: String = (0..20_000).map(|i| format!(" xmlns:a{i}='u'")).collect();
        let xml = format!("<map{names}>{}</map>", "<a xmlns='u'/>".repeat(20_000));
        let mut map = Map::new();
        let Err(error) = load(&mut map, xml.as_bytes()) else {
            panic!("loaded")
        };
        assert!(error.contains("too many attributes"), "{error}");
    }

    #[test]
    fn xml_import_audits_exits_and_rebuilds_indexes_from_kept_rooms() {
        let mut map = Map::new();
        map.player_room = Some(10);
        let report = load(
            &mut map,
            br#"<map>
            <rooms>
                <room id="10" area="7"><coord x="-3" y="4" z="1"/><exit direction="north" target="11"/></room>
                <room id="10" area="8"><exit direction="south" target="12"/></room>
                <room id="11" area="8"><exit direction="south" target="404"/></room>
                <room id="12" area="0"/>
            </rooms>
            <areas><area id="7" name="Port"/></areas>
        </map>"#,
        )
        .unwrap();
        assert!(report.messages.iter().any(|s| s.contains("duplicate")));
        assert_eq!(map.player_room, None);
        assert_eq!(map.rooms.map_generation(), 1);
        assert!(map.rooms.unsaved);
        assert_eq!(map.rooms.entrances(11), [10]);
        assert!(map.rooms.entrances(12).is_empty());
        assert_eq!(map.rooms.area_names()[&7], "Port");
        // Referenced areas are restored in ID order. Area 0 takes the first
        // generated name before audit gives it a valid ID.
        let repaired = map.rooms.room(12).unwrap().area();
        assert!(repaired > 0);
        assert_eq!(map.rooms.area_names()[&repaired], UNNAMED_AREA_NAME);
        assert_eq!(map.rooms.area_names()[&8], format!("{UNNAMED_AREA_NAME}_001"));
        assert_eq!(map.rooms.area(7).unwrap().rooms_by_position(-3, 4, 1), vec![10]);
        assert!(map.rooms.room(11).unwrap().has_exit_stub(super::super::DIR_SOUTH));
    }
}
