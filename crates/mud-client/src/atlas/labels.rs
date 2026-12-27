//! The editor only replaces persistent text. A position alone cannot
//! identify a label since Lua can remove and reuse IDs between frames.
use mud_core::{
    map::{Area, Map, MapLabel},
    Color,
};
use serde::{Deserialize, Serialize};
use std::hash::{DefaultHasher, Hash, Hasher};

const LIMIT: usize = 512;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Fields {
    text: String,
    x: f32,
    y: f32,
    z: f32,
    points: u8,
    fg: String,
    bg: String,
    alpha: u8,
    top: bool,
    fixed: bool,
}

#[derive(Serialize)]
struct Entry {
    id: i32,
    stamp: String,
    fields: Fields,
}

#[derive(Serialize)]
pub(super) struct Sheet {
    next: Option<i32>,
    entries: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Change {
    revision: String,
    id: i32,
    stamp: String,
    // None means remove. The frontend confirms separately before requesting it.
    value: Option<Fields>,
}

impl Fields {
    fn valid(&self) -> bool {
        !self.text.trim().is_empty()
            && self.text.chars().count() <= 256
            && self.text.lines().count() <= 8
            && !self.text.chars().any(|c| c.is_control() && c != '\n')
            && (1..=100).contains(&self.points)
            && [self.x, self.y, self.z].iter().all(|n| n.abs() <= 1_000_000.)
            && self.fg.len() == 7
            && self.bg.len() == 7
            && Color::from_hex(&self.fg).is_some()
            && Color::from_hex(&self.bg).is_some()
    }

    fn build(self, old: Option<&MapLabel>) -> Option<MapLabel> {
        if !self.valid() {
            return None;
        }
        let mut label = old.cloned().unwrap_or_default();
        let mut font = label.font.split('|').collect::<Vec<_>>();
        let points = self.points.to_string();
        if font.len() == 4 {
            font[1] = &points;
            label.font = font.join("|");
        } else {
            label.font = format!("Sans Serif|{points}|50|0");
        }
        if label.text != self.text || old.is_none_or(|prior| prior.font != label.font) {
            label.size = MapLabel::text_size(&self.text, self.points.into(), 30.);
            label.click_size = label.size;
        }
        label.text = self.text;
        label.pos = (self.x, self.y, self.z);
        label.show_on_top = self.top;
        label.no_scaling = self.fixed;
        label.fg_color = Color {
            a: old.map_or(255, |l| l.fg_color.a),
            ..Color::from_hex(&self.fg)?
        };
        label.bg_color = Color {
            a: self.alpha,
            ..Color::from_hex(&self.bg)?
        };
        Some(label)
    }
}

fn entry(id: i32, l: &MapLabel) -> Option<Entry> {
    if id < 0 || !l.pix.is_empty() || l.temporary || l.text.len() > 1024 || l.font.len() > 512 {
        return None;
    }
    let fields = Fields {
        text: l.text.clone(),
        x: l.pos.0,
        y: l.pos.1,
        z: l.pos.2,
        points: l.font.split('|').nth(1).and_then(|p| p.parse().ok()).unwrap_or(12),
        fg: l.fg_color.hex_rgb(),
        bg: l.bg_color.hex_rgb(),
        alpha: l.bg_color.a,
        top: l.show_on_top,
        fixed: l.no_scaling,
    };
    if !fields.valid() {
        return None;
    }
    // An optimistic concurrency token, independent of endpoint authorization.
    let mut h = DefaultHasher::new();
    format!("{l:?}").hash(&mut h);
    Some(Entry {
        id,
        stamp: h.finish().to_string(),
        fields,
    })
}

/// None if the area has too many labels to edit.
pub(super) fn sheet(area: &Area) -> Option<Sheet> {
    if area.labels.len() > LIMIT {
        return None;
    }
    Some(Sheet {
        next: (area.labels.len() < LIMIT).then(|| area.create_label_id()),
        entries: area.labels.iter().filter_map(|(&id, l)| entry(id, l)).collect(),
    })
}

impl Change {
    /// Refused if the label or the area changed since it was shown.
    pub(super) fn apply(self, map: &mut Map, area: i32, revision: &str) -> Option<()> {
        if self.revision != revision || map.menu.hidden.contains("createLabel") {
            return None;
        }
        let a = map.rooms.area(area)?;
        if a.labels.len() > LIMIT {
            return None;
        }
        let old = a.labels.get(&self.id);
        match old {
            None if self.stamp.is_empty()
                && a.labels.len() < LIMIT
                && self.id == a.create_label_id()
                && self.value.is_some() => {}
            Some(l) if entry(self.id, l)?.stamp == self.stamp => {}
            _ => return None,
        }
        if let Some(fields) = self.value {
            let label = fields.build(old)?;
            map.rooms.area_mut(area)?.labels.insert(self.id, label);
        } else {
            map.rooms.area_mut(area)?.labels.remove(&self.id)?;
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make(stamp: &str, text: Option<&str>) -> Change {
        Change {
            revision: "rev".into(),
            id: 0,
            stamp: stamp.into(),
            value: text.map(|text| Fields {
                text: text.into(),
                x: 1.5,
                y: -1.,
                z: 0.,
                points: 14,
                fg: "#abcdef".into(),
                bg: "#123456".into(),
                alpha: 36,
                top: true,
                fixed: false,
            }),
        }
    }

    #[test]
    fn invalid_stale_and_hidden_edits_leave_the_map_clean() {
        let mut map = Map::new();
        let area = map.rooms.add_area_named("Bay");
        let apply = |map: &mut Map, change: Change| change.apply(map, area, "rev");
        map.rooms.unsaved = false;
        for text in ["", "   ", "x\0", &"海".repeat(257)] {
            assert!(apply(&mut map, make("", Some(text))).is_none());
        }
        let mut malformed = make("", Some("Pier"));
        malformed.value.as_mut().unwrap().x = f32::INFINITY;
        assert!(apply(&mut map, malformed).is_none());
        map.menu.hidden.insert("createLabel".into());
        assert!(apply(&mut map, make("", Some("Pier"))).is_none());
        map.menu.hidden.clear();
        assert!(!map.rooms.unsaved);
        apply(&mut map, make("", Some("Pier"))).unwrap();
        assert!(map.rooms.unsaved);
        let stamp = |map: &Map| sheet(map.rooms.area(area).unwrap()).unwrap().entries.remove(0).stamp;
        let first = stamp(&map);
        let old = &map.rooms.area(area).unwrap().labels[&0];
        assert_eq!(old.pos, (1.5, -1., 0.));
        assert_eq!(old.bg_color.a, 36);
        apply(&mut map, make(&first, Some("New name"))).unwrap();
        map.rooms.unsaved = false;
        assert!(apply(&mut map, make("", Some("Duplicate"))).is_none());
        assert!(apply(&mut map, make(&first, None)).is_none());
        assert!(!map.rooms.unsaved);
        let remove = make(&stamp(&map), None);
        apply(&mut map, remove).unwrap();
        assert!(map.rooms.unsaved);
        assert!(map.rooms.area(area).unwrap().labels.is_empty());
    }

    #[test]
    fn temporary_or_image_replacements_cannot_be_deleted() {
        let mut map = Map::new();
        let area = map.rooms.add_area_named("Bay");
        make("", Some("Old")).apply(&mut map, area, "rev").unwrap();
        let stamp = sheet(map.rooms.area(area).unwrap()).unwrap().entries.remove(0).stamp;
        for image in [false, true] {
            let l = map.rooms.area_mut(area).unwrap().labels.get_mut(&0).unwrap();
            l.temporary = !image;
            if image {
                l.pix.push(1);
            }
            map.rooms.unsaved = false;
            assert!(sheet(map.rooms.area(area).unwrap()).unwrap().entries.is_empty());
            assert!(make(&stamp, None).apply(&mut map, area, "rev").is_none());
            assert!(!map.rooms.unsaved);
        }
    }
}
