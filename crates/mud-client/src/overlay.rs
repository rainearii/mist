//! Script markers and paths, resolved to map positions for the page.

use mud_core::map::overlay::Place;
use mud_core::map::Map;
use serde_json::{json, Value};

/// Null when there is nothing to draw. A deleted or hidden room draws
/// nothing, and leaves a gap (null) in a path.
pub fn snapshot(map: &Map) -> Value {
    let overlay = &map.menu.overlay;
    let at = |id| {
        let room = map.rooms.room(id).filter(|room| !room.hidden)?;
        Some((room.area(), room.x(), room.y(), room.z()))
    };
    let css = |[r, g, b, a]: [u8; 4]| format!("#{r:02x}{g:02x}{b:02x}{a:02x}");
    let markers: Vec<Value> = overlay
        .markers
        .values()
        .filter_map(|m| {
            let (area, x, y, z) = match m.place {
                Place::Room(id) => at(id)?,
                Place::At { area, x, y, z } => (area, x, y, z),
            };
            Some(json!({"area":area,"x":x,"y":y,"z":z,"color":css(m.color),"size":m.size,"label":m.label}))
        })
        .collect();
    let paths: Vec<Value> = overlay
        .paths
        .values()
        .map(|p| {
            let points: Vec<_> = p.rooms.iter().map(|&id| at(id)).collect();
            json!({"color":css(p.color),"width":p.width,"points":points})
        })
        .collect();
    if markers.is_empty() && paths.is_empty() {
        return Value::Null;
    }
    json!({"markers":markers,"paths":paths})
}

#[cfg(test)]
mod tests {
    use super::*;
    use mud_core::map::overlay::{MarkPath, Marker};

    #[test]
    fn a_missing_or_hidden_room_draws_nothing() {
        let mut map = Map::new();
        assert_eq!(snapshot(&map), Value::Null);
        map.rooms.add_room(1);
        map.rooms.add_room(2);
        map.rooms.room_mut(2).unwrap().hidden = true;
        for id in [1, 2, 3] {
            let marker = Marker {
                place: Place::Room(id),
                color: [1, 2, 3, 255],
                size: 1.,
                label: String::new(),
            };
            map.menu.overlay.markers.insert(id.to_string(), marker);
        }
        let path = MarkPath {
            rooms: vec![1, 3, 2],
            color: [1, 2, 3, 4],
            width: 3.,
        };
        map.menu.overlay.paths.insert("p".into(), path);
        let sent = snapshot(&map);
        assert_eq!(sent["markers"].as_array().unwrap().len(), 1);
        assert_eq!(sent["markers"][0]["color"], "#010203ff");
        assert_eq!(sent["paths"][0]["points"], json!([[-1, 0, 0, 0], null, null]));
    }
}
