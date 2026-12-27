//! One-shot area survey. Avoid attaching the entire area to every frame.
mod labels;
mod lines;
mod repair;
use crate::walking::Walk;
use mud_client::Session;
use mud_core::map::{
    dir_code_to_short_string,
    look::{Look, Resolver, Target},
    models::{self, Model},
    shaders::{self, Shader},
    Map, Room, DIR_NORTH, DIR_OUT,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const MAX_ROOMS: usize = 8192;
const MAX_SCAN: usize = 65536;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    profile: u64,
    generation: u32,
    area: i32,
    from: i32,
    // The player's area stays fixed for the lifetime of the dialog.
    browse: Option<i32>,
    focus: Option<i32>,
    search: Option<String>,
    preview: Option<Selection>,
    line: Option<lines::Edit>,
    change: Option<labels::Change>,
    repair: Option<repair::Action>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    revision: String,
    room: Point,
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
struct Point {
    id: i32,
    name: String,
    x: i32,
    y: i32,
    z: i32,
    environment: i32,
    color: String,
    weight: i32,
    locked: bool,
    // Standard exits only. Keep commands and hidden targets private.
    exits: Vec<(String, i32, i32)>,
}

#[derive(Serialize)]
struct Hit {
    area: i32,
    name: String,
    room: Option<(i32, String)>,
}

#[derive(Default, Serialize)]
pub struct Survey {
    name: String,
    hits: Vec<Hit>,
    revision: String,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    models: BTreeMap<i32, Model>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    shaders: BTreeMap<i32, Shader>,
    rooms: Vec<Point>,
    truncated: bool,
    paths: Option<Vec<lines::Path>>,
    draw: bool,
    labels: Option<labels::Sheet>,
    repair: Option<repair::Preview>,
    repairable: bool,
    rollback: Option<String>,
    // Only rooms with a look, so an unstyled map costs nothing. Kept out of
    // Point, which previews and edits compare with what the page sends back.
    looks: BTreeMap<i32, Look>,
    #[serde(rename = "areaLook")]
    area_look: Option<Look>,
}

pub(crate) fn looks(map: &Map, rooms: impl IntoIterator<Item = i32>) -> BTreeMap<i32, Look> {
    let resolver = Resolver::new(map);
    rooms
        .into_iter()
        .filter_map(|id| Some((id, resolver.resolve(map.rooms.room(id)?, Look::new)?)))
        .collect()
}

/// Paths leave here absolute, as /art knows them.
pub(crate) fn models(map: &Map, rooms: impl IntoIterator<Item = i32>) -> BTreeMap<i32, Model> {
    let Some(home) = &map.profile_dir else {
        return BTreeMap::new();
    };
    let mut found = models::resolve(map, rooms.into_iter().filter_map(|id| map.rooms.room(id)));
    for model in found.values_mut() {
        model.path = format!("{}/{}", home.to_string_lossy(), model.path);
    }
    found
}

fn point(map: &Map, room: &Room) -> Point {
    let exits = (DIR_NORTH..=DIR_OUT)
        .filter_map(|dir| {
            let other = map.rooms.room(room.exit(dir))?;
            (other.id() > 0 && !other.hidden).then_some((
                dir_code_to_short_string(dir)?.to_owned(),
                other.id(),
                other.area(),
            ))
        })
        .collect();
    Point {
        id: room.id(),
        name: room.name.chars().take(120).collect(),
        x: room.x(),
        y: room.y(),
        z: room.z(),
        environment: room.environment,
        color: map.environment_color(room.environment).0.hex_rgb(),
        weight: room.weight(),
        locked: room.is_locked(),
        exits,
    }
}

fn area_name(map: &Map, id: i32) -> String {
    map.rooms
        .area_names()
        .get(&id)
        .map(|s| s.chars().take(120).collect())
        .unwrap_or_default()
}

fn search(map: &Map, query: &str) -> Option<Survey> {
    if query.len() > 512 {
        return None;
    }
    let term = query.trim().to_lowercase();
    let exact = term.trim_start_matches('#').parse::<i32>().ok();
    let mut result = Survey::default();
    let hit = |r: &Room| Hit {
        area: r.area(),
        name: area_name(map, r.area()),
        room: Some((r.id(), r.name.chars().take(120).collect())),
    };
    if let Some(room) = exact
        .and_then(|id| map.rooms.room(id))
        .filter(|r| r.id() > 0 && !r.hidden)
    {
        result.hits.push(hit(room));
    }
    let mut remaining = MAX_SCAN;
    // Walk the ordered area membership lists to bound work, skip empty
    // areas and avoid exposing names of hidden rooms.
    for (&id, area) in map.rooms.areas().iter().take(4096) {
        let name = area_name(map, id);
        let mut include_area = term.is_empty() || exact == Some(id) || name.to_lowercase().contains(&term);
        for &rid in area.rooms() {
            if remaining == 0 || result.hits.len() >= 200 {
                result.truncated = true;
                return Some(result);
            }
            remaining -= 1;
            let Some(r) = map.rooms.room(rid).filter(|r| rid > 0 && !r.hidden && r.area() == id) else {
                continue;
            };
            if include_area {
                result.hits.push(Hit {
                    area: id,
                    name: name.clone(),
                    room: None,
                });
                include_area = false;
                if term.is_empty() {
                    break;
                }
            }
            if Some(rid) != exact
                && r.name
                    .chars()
                    .take(120)
                    .collect::<String>()
                    .to_lowercase()
                    .contains(&term)
            {
                if result.hits.len() >= 200 {
                    result.truncated = true;
                    return Some(result);
                }
                result.hits.push(hit(r));
            }
        }
    }
    result.truncated = map.rooms.areas().len() > 4096;
    Some(result)
}

impl Request {
    /// None during hidden input, while disconnected, or if the map or room changed since the request.
    pub fn run(self, session: &Session, profile: u64, walk: &mut Walk) -> Option<Survey> {
        if session.remote_echo || !session.profile.automation.borrow().connected || profile != self.profile {
            return None;
        }
        let mut map = session.profile.map.borrow_mut();
        let db = &map.rooms;
        let here = db.room(self.from)?;
        if db.map_generation() != self.generation
            || map.player_room != Some(self.from)
            || here.hidden
            || here.area() != self.area
        {
            return None;
        }
        if let Some(action) = self.repair {
            if self.search.is_some()
                || self.line.is_some()
                || self.change.is_some()
                || self.preview.is_some()
                || self.focus.is_some()
                || self.browse.unwrap_or(self.area) != self.area
            {
                return None;
            }
            if let Some(plan) = action.run(session, &mut map, self.area)? {
                return Some(Survey {
                    repair: Some(plan),
                    ..Survey::default()
                });
            }
        }
        let db = &map.rooms;
        if let Some(query) = self.search {
            if self.preview.is_some() || self.change.is_some() || self.line.is_some() || self.focus.is_some() {
                return None;
            }
            return search(&map, &query);
        }
        let viewed = self.browse.unwrap_or(self.area);
        if self.change.is_some() && (viewed != self.area || self.focus.is_some()) {
            return None;
        }
        let area = db.area(viewed)?;
        let revision = format!("{}-{}-{}", viewed, area.rooms_version(), db.exits_revision());
        if let Some(selection) = self.preview {
            if self.change.is_some() || self.line.is_some() || self.focus.is_some() {
                return None;
            }
            let id = selection.room.id;
            let target = db.room(id)?;
            if revision != selection.revision
                || id == self.from
                || target.hidden
                || target.is_locked()
                || target.area() != viewed
                || point(&map, target) != selection.room
            {
                return None;
            }
            drop(map);
            walk.preview(session, self.from, id);
            return Some(Survey {
                revision,
                rooms: vec![],
                truncated: false,
                ..Survey::default()
            });
        }
        if let Some(edit) = self.line {
            if viewed != self.area || self.focus.is_some() || self.change.is_some() {
                return None;
            }
            edit.apply(session, &mut map, viewed, self.from, &revision)?;
        }
        let editing = self.change.is_some();
        if let Some(change) = self.change {
            change.apply(&mut map, self.area, &revision)?;
        }
        let db = &map.rooms;
        let area = db.area(viewed)?;
        let here = db.room(self.from)?;
        let labels = if map.menu.hidden.contains("createLabel") {
            None
        } else {
            labels::sheet(area)
        };
        if editing {
            return Some(Survey {
                revision,
                rooms: vec![],
                labels,
                ..Survey::default()
            });
        }
        let mut rooms = Vec::new();
        if let Some(id) = self.focus {
            let r = db.room(id).filter(|r| id > 0 && !r.hidden && r.area() == viewed)?;
            rooms.push(point(&map, r));
        }
        if viewed == self.area && self.focus != Some(self.from) {
            rooms.push(point(&map, here));
        }
        let mut truncated = area.rooms().len() > MAX_SCAN;
        for &id in area.rooms().iter().take(MAX_SCAN) {
            if id <= 0 || id == self.from || Some(id) == self.focus {
                continue;
            }
            let Some(room) = db.room(id).filter(|r| !r.hidden && r.area() == viewed) else {
                continue;
            };
            if rooms.len() == MAX_ROOMS {
                truncated = true;
                break;
            }
            rooms.push(point(&map, room));
        }
        if rooms.is_empty() {
            return None;
        }
        Some(Survey {
            repair: None,
            repairable: viewed == self.area && repair::allowed(&map) && area.rooms().len() <= MAX_SCAN,
            rollback: if viewed == self.area {
                repair::checkpoint(session, &map, viewed)
            } else {
                None
            },
            models: models(&map, rooms.iter().map(|p| p.id)),
            shaders: shaders::resolve(&map, rooms.iter().filter_map(|p| map.rooms.room(p.id))),
            paths: lines::paths(&map, &rooms),
            looks: looks(&map, rooms.iter().map(|p| p.id)),
            area_look: Target::Area(viewed).get(&map).filter(|look| !look.is_empty()),
            draw: viewed == self.area && lines::allowed(&map),
            name: area_name(&map, viewed),
            hits: vec![],
            revision,
            rooms,
            truncated,
            labels,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn player_is_always_first_even_when_the_area_is_truncated() {
        let mut s = Session::new("town", ".".as_ref()).unwrap();
        s.connect("localhost", 23);
        let from = MAX_ROOMS as i32 + 1;
        s.lua.globals().set("last", from).unwrap();
        s.lua
            .load(
                r#"
                local area=addAreaName("Town")
                for i=1,last do addRoom(i,area) end
                centerview(last)
                setRoomName(last,string.rep("海",150))
            "#,
            )
            .exec()
            .unwrap();
        let request = {
            let m = s.profile.map.borrow();
            Request {
                profile: 1,
                generation: m.rooms.map_generation(),
                area: m.rooms.room(from).unwrap().area(),
                from,
                search: None,
                browse: None,
                focus: None,
                preview: None,
                line: None,
                change: None,
                repair: None,
            }
        };
        let survey = request.run(&s, 1, &mut Walk::default()).unwrap();
        assert!(survey.truncated);
        assert_eq!(survey.rooms.len(), MAX_ROOMS);
        assert_eq!(survey.rooms[0].id, from);
        assert_eq!(survey.rooms[0].name, "海".repeat(120));
    }

    #[test]
    fn surveys_carry_models_and_shaders_for_shown_rooms_only() {
        let mut s = Session::new("island", "home".as_ref()).unwrap();
        s.connect("localhost", 23);
        s.lua
            .load(
                r#"
                area=addAreaName("Island") other=addAreaName("Sea")
                for i=1,12 do addRoom(i,area) end
                setRoomArea(12,other) centerview(1)
                for i=1,2 do setRoomEnv(i,42) end
                assert(setEnvModel(42,"Pack/env.glb",{scale=2}))
                assert(setRoomModel(2,getMudletHomeDir().."/Pack/own.glb",{rotation=90}))
                assert(setRoomModel(3,"Pack/private.glb"))
                assert(setRoomModel(12,"Pack/private.glb"))
                for i=4,11 do assert(setRoomModel(i,"Pack/"..i..".glb")) end
                assert(setEnvShader(42,getMudletHomeDir().."/Pack/sea.frag",{speed=2}))
                setRoomEnv(3,43) setRoomEnv(12,43)
                assert(setEnvShader(43,"Pack/private.frag"))
            "#,
            )
            .exec()
            .unwrap();
        s.profile.map.borrow_mut().rooms.room_mut(3).unwrap().hidden = true;
        let request = {
            let m = s.profile.map.borrow();
            Request {
                profile: 1,
                generation: m.rooms.map_generation(),
                area: m.rooms.room(1).unwrap().area(),
                from: 1,
                search: None,
                browse: None,
                focus: None,
                preview: None,
                line: None,
                change: None,
                repair: None,
            }
        };
        let survey = serde_json::to_value(request.run(&s, 1, &mut Walk::default()).unwrap()).unwrap();
        assert!(!survey.to_string().contains("private"));
        let models = survey["models"].as_object().unwrap();
        assert_eq!(
            models["1"],
            serde_json::json!({"path": "home/Pack/env.glb", "scale": 2.0, "rotation": 0.0})
        );
        assert_eq!(models["2"]["path"], "home/Pack/own.glb");
        assert_eq!(models["2"]["rotation"], 90.0);
        // Rooms 1, 2 and 4 to 9 use the eight files a scene may have.
        assert_eq!(models.len(), models::MAX_FILES);
        assert!(models.contains_key("9") && !models.contains_key("10"));
        let sea = serde_json::json!({"path": "Pack/sea.frag", "speed": 2.0});
        assert_eq!(survey["shaders"], serde_json::json!({"1": sea, "2": sea}));
    }

    #[test]
    fn surveys_carry_resolved_looks_for_shown_rooms_only() {
        let mut s = Session::new("island", ".".as_ref()).unwrap();
        s.connect("localhost", 23);
        s.lua
            .load(
                r#"
                area=addAreaName("Island") other=addAreaName("Sea")
                for i=1,6 do addRoom(i,area) end
                setRoomArea(5,other)
                for i=1,3 do setRoomEnv(i,42) end
                setRoomEnv(4,43) setRoomEnv(6,43)
                centerview(1)
                assert(setEnvLook(42,{shape="cone",opacity=0.5}))
                assert(setRoomLook(2,{shape="sphere"}))
                assert(setRoomLook(3,{glow=1}))
                assert(setRoomLook(5,{glow=1}))
                setRoomUserData(4,"mist.look",'{"shape":"private"}')
                setRoomUserData(1,"diary","private")
            "#,
            )
            .exec()
            .unwrap();
        s.profile.map.borrow_mut().rooms.room_mut(3).unwrap().hidden = true;
        let survey = |browse: Option<i32>| {
            let m = s.profile.map.borrow();
            let request = Request {
                profile: 1,
                generation: m.rooms.map_generation(),
                area: m.rooms.room(1).unwrap().area(),
                from: 1,
                search: None,
                browse,
                focus: None,
                preview: None,
                line: None,
                change: None,
                repair: None,
            };
            drop(m);
            serde_json::to_value(request.run(&s, 1, &mut Walk::default()).unwrap()).unwrap()
        };
        let plain = survey(None);
        assert_eq!(
            plain["looks"],
            serde_json::json!({
                "1": {"shape": "cone", "opacity": 0.5},
                "2": {"shape": "sphere", "opacity": 0.5},
            })
        );
        assert_eq!(plain["areaLook"], serde_json::Value::Null);
        assert!(!plain.to_string().contains("private"));
        let other: i32 = s.lua.globals().get("other").unwrap();
        s.lua
            .load("assert(setAreaLook(other,{fog=0.5,background={1,2,3}}))")
            .exec()
            .unwrap();
        assert_eq!(survey(None)["areaLook"], serde_json::Value::Null);
        let sea = survey(Some(other));
        assert_eq!(sea["looks"], serde_json::json!({"5": {"glow": 1}}));
        assert_eq!(
            sea["areaLook"],
            serde_json::json!({"fog": 0.5, "background": [1, 2, 3]})
        );
    }

    #[test]
    fn distant_floors_hide_invisible_rooms_and_reject_stale_previews() {
        let mut s = Session::new("ship", ".".as_ref()).unwrap();
        s.connect("localhost", 23);
        s.lua
            .load(
                r#"
            local a=addAreaName("A")
            for i=1,4 do addRoom(i,a) end
            setRoomArea(4,addAreaName("B"))
            centerview(1)
            setRoomCoordinates(2,-80,40,2)
            setExit(1,2,"up"); setExit(1,3,"n");setExit(1,4,"e")
        "#,
            )
            .exec()
            .unwrap();
        s.profile.map.borrow_mut().rooms.room_mut(3).unwrap().hidden = true;
        let (generation, area) = {
            let m = s.profile.map.borrow();
            (m.rooms.map_generation(), m.rooms.room(1).unwrap().area())
        };
        let make = |preview| Request {
            profile: 1,
            generation,
            area,
            from: 1,
            search: None,
            browse: None,
            focus: None,
            preview,
            line: None,
            change: None,
            repair: None,
        };
        let mut walk = Walk::default();
        let survey = make(None).run(&s, 1, &mut walk).unwrap();
        assert_eq!(survey.rooms.len(), 2);
        assert_eq!(survey.rooms[0].exits.len(), 2);
        assert!(survey.rooms[0].exits.iter().any(|e| e.1 == 2));
        assert_eq!(survey.rooms[1].z, 2);
        let other = s.profile.map.borrow().rooms.room(4).unwrap().area();
        let mut find = make(None);
        find.search = Some("#4".into());
        let hits = find.run(&s, 1, &mut walk).unwrap().hits;
        assert_eq!(hits[0].area, other);
        assert_eq!(hits[0].room.as_ref().unwrap().0, 4);
        let mut hidden = make(None);
        hidden.search = Some("#3".into());
        assert!(hidden
            .run(&s, 1, &mut walk)
            .unwrap()
            .hits
            .iter()
            .all(|hit| hit.room.is_none()));
        let mut remote = make(None);
        remote.browse = Some(other);
        remote.focus = Some(4);
        let mut view = remote.run(&s, 1, &mut walk).unwrap();
        assert_eq!(view.name, "B");
        assert_eq!(view.rooms.len(), 1);
        let mut preview = make(Some(Selection {
            revision: view.revision,
            room: view.rooms.pop().unwrap(),
        }));
        preview.browse = Some(other);
        assert!(preview.run(&s, 1, &mut walk).is_some());
        assert_eq!(walk.snapshot()["rooms"], serde_json::json!([1, 4]));
        assert_eq!(s.profile.map.borrow().player_room, Some(1));
        let mut stale = make(None);
        stale.browse = Some(other);
        stale.focus = Some(2);
        assert!(stale.run(&s, 1, &mut walk).is_none());
        let choose = |mut survey: Survey| {
            make(Some(Selection {
                revision: survey.revision,
                room: survey.rooms.pop().unwrap(),
            }))
        };
        s.lua.load("setRoomName(2,'Changed')").exec().unwrap();
        assert!(choose(survey).run(&s, 1, &mut walk).is_none());
        let fresh = make(None).run(&s, 1, &mut walk).unwrap();
        assert!(choose(fresh).run(&s, 1, &mut walk).is_some());
        assert_eq!(walk.snapshot()["status"], "preview");
        assert!(make(None).run(&s, 2, &mut walk).is_none());
        s.mark_remote_echo(true);
        assert!(make(None).run(&s, 1, &mut walk).is_none());
    }
}
