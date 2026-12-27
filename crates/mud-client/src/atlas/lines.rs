//! Edit paths for standard same-floor exits. Keep special commands private.
use super::{point, Point};
use mud_client::Session;
use mud_core::{
    map::{short_string_to_dir_code, CustomLine, LineStyle, Map},
    Color,
};
use serde::{Deserialize, Serialize};

const STYLES: [LineStyle; 5] = [
    LineStyle::Solid,
    LineStyle::Dash,
    LineStyle::Dot,
    LineStyle::DashDot,
    LineStyle::DashDotDot,
];

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stroke {
    points: Vec<(f64, f64)>,
    color: String,
    style: usize,
    arrow: bool,
}

#[derive(Serialize)]
pub(super) struct Path {
    id: i32,
    dir: String,
    stamp: String,
    stroke: Stroke,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Edit {
    revision: String,
    source: Point,
    target: Point,
    dir: String,
    stamp: Option<String>,
    stroke: Option<Stroke>,
}

fn stamp(line: &CustomLine) -> Option<String> {
    if line.points.is_empty()
        || line.points.len() > 128
        || line.color.a != 255
        || !line.points.iter().all(|(x, y)| x.abs() <= 1e6 && y.abs() <= 1e6)
    {
        return None;
    }
    Some(crate::assets::digest(format!("{line:?}").as_bytes()))
}

pub(super) fn paths(map: &Map, rooms: &[Point]) -> Option<Vec<Path>> {
    let mut paths = Vec::new();
    let mut budget = 8192usize;
    for p in rooms {
        let room = map.rooms.room(p.id)?;
        if room.custom_lines().is_empty() {
            continue;
        }
        for (dir, to, area) in &p.exits {
            let Some(line) = room.custom_lines().get(dir) else {
                continue;
            };
            if *area != room.area() || map.rooms.room(*to)?.z() != p.z {
                continue;
            }
            budget = budget.checked_sub(line.points.len() + 1)?;
            paths.push(Path {
                id: p.id,
                dir: dir.clone(),
                stamp: stamp(line)?,
                stroke: Stroke {
                    points: line.points.clone(),
                    color: line.color.hex_rgb(),
                    style: STYLES.iter().position(|style| *style == line.style)?,
                    arrow: line.arrow,
                },
            });
        }
    }
    Some(paths)
}

pub(super) fn allowed(map: &Map) -> bool {
    !["customLine", "createCustomLine", "setExits"]
        .iter()
        .any(|key| map.menu.hidden.contains(*key))
}

impl Edit {
    /// Refused if either room, the exit or its line changed since it was shown.
    pub(super) fn apply(self, s: &Session, map: &mut Map, area: i32, origin: i32, revision: &str) -> Option<()> {
        if !allowed(map) || self.revision != revision || self.source.id == self.target.id {
            return None;
        }
        let src = map.rooms.room(self.source.id)?;
        let dst = map.rooms.room(self.target.id)?;
        if src.hidden
            || dst.hidden
            || src.area() != area
            || dst.area() != area
            || src.z() != dst.z()
            || src.exit(short_string_to_dir_code(&self.dir)?) != dst.id()
            || src.special_exits().contains_key(&self.dir)
            || point(map, src) != self.source
            || point(map, dst) != self.target
        {
            return None;
        }
        match src.custom_lines().get(&self.dir) {
            Some(line) if self.stamp.as_ref() != Some(&stamp(line)?) => return None,
            None if self.stamp.is_some() || self.stroke.is_none() => return None,
            _ => {}
        }
        let line = if let Some(stroke) = self.stroke {
            if stroke.color.len() != 7 || !stroke.color.starts_with('#') {
                return None;
            }
            let line = CustomLine {
                points: stroke.points,
                color: Color::from_hex(&stroke.color)?,
                style: *STYLES.get(stroke.style)?,
                arrow: stroke.arrow,
            };
            stamp(&line)?;
            Some(line)
        } else {
            None
        };
        let before = crate::map_tools::undo::capture(map);
        map.rooms.set_custom_line(self.source.id, &self.dir, line);
        crate::map_tools::undo::record(s, map, before, origin, "exit line edit");
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stale_strokes_hidden_exits_and_invalid_geometry_are_refused() {
        let mut s = Session::new("atlas", ".".as_ref()).unwrap();
        s.connect("localhost", 23);
        s.lua.load("local a=addAreaName('Land');addRoom(1,a);addRoom(2,a);centerview(1);setRoomCoordinates(2,3,0,0);setExit(1,2,'e')").exec().unwrap();
        let mut map = s.profile.map.borrow_mut();
        let area = map.rooms.room(1).unwrap().area();
        let edit = |map: &Map, x| Edit {
            source: point(map, map.rooms.room(1).unwrap()),
            target: point(map, map.rooms.room(2).unwrap()),
            dir: "e".into(),
            revision: "1".into(),
            stamp: None,
            stroke: Some(Stroke {
                points: vec![(x, 1.), (3., 0.)],
                color: "#ccaabb".into(),
                arrow: true,
                style: 1,
            }),
        };
        assert!(edit(&map, f64::NAN).apply(&s, &mut map, area, 1, "1").is_none());
        map.menu.hidden.insert("setExits".into());
        assert!(edit(&map, 1.).apply(&s, &mut map, area, 1, "1").is_none());
        map.menu.hidden.remove("setExits");
        edit(&map, 1.).apply(&s, &mut map, area, 1, "1").unwrap();
        assert!(edit(&map, 2.).apply(&s, &mut map, area, 1, "1").is_none());
        assert_eq!(map.rooms.room(1).unwrap().custom_lines()["e"].points[0], (1., 1.));
    }
}
