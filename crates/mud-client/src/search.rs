//! One-shot destination search. Keep only the best matches, even on a large map.
use mud_client::Session;
use serde_json::{json, Value};
use std::collections::{BinaryHeap, HashSet};

const LIMIT: usize = 12;

pub fn search(session: &Session, query: &str) -> Value {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return json!({"query":query, "results":[], "more":false});
    }
    let map = session.profile.map.borrow();
    let db = &map.rooms;
    let areas: HashSet<i32> = db
        .area_names()
        .iter()
        .filter(|(_, name)| name.to_lowercase().contains(&needle))
        .map(|(&id, _)| id)
        .collect();
    let mut best = BinaryHeap::with_capacity(LIMIT + 1);
    let mut more = false;
    for room in db.rooms().values() {
        if room.id() <= 0 || room.hidden || room.is_locked() {
            continue;
        }
        let name = room.name.to_lowercase();
        // Match the short labels shown for paths like [d/town/main_shop]
        // while keeping the original path searchable.
        let label = name
            .strip_prefix('[')
            .and_then(|path| path.strip_suffix(']'))
            .and_then(|path| path.rsplit_once('/'))
            .map(|(_, leaf)| leaf.replace('_', " "));
        let display = label.as_deref().unwrap_or(&name);
        let rank = if name == needle || display == needle {
            0
        } else if name.starts_with(&needle) || display.starts_with(&needle) {
            1
        } else if name.contains(&needle) || label.as_ref().is_some_and(|s| s.contains(&needle)) {
            2
        } else if areas.contains(&room.area()) {
            3
        } else {
            continue;
        };
        // Lower ranks win. The ID breaks ties independently of hash iteration.
        best.push((rank, name, room.id()));
        if best.len() > LIMIT {
            best.pop();
            more = true;
        }
    }
    let short = |s: &str| s.chars().take(100).collect::<String>();
    let results: Vec<_> = best
        .into_sorted_vec()
        .into_iter()
        .map(|(_, _, id)| {
            let room = &db.rooms()[&id];
            let area = db.area_names().get(&room.area()).map_or("", String::as_str);
            json!({"id":id, "name":short(&room.name), "area":short(area)})
        })
        .collect();
    json!({"query":query, "results":results, "more":more})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_precede_area_matches_and_inaccessible_rooms_are_excluded() {
        let session = Session::new("test", ".".as_ref()).unwrap();
        session
            .lua
            .load(
                r#"
            local a = addAreaName("North Côte")
            for id,name in ipairs({"Alley", "Old Côte", "Côte Road", "Côte", "Côte", "Côte"}) do
                addRoom(id, a)
                setRoomName(id, name)
            end
            lockRoom(5, true)
        "#,
            )
            .exec()
            .unwrap();
        session.profile.map.borrow_mut().rooms.room_mut(6).unwrap().hidden = true;
        let result = search(&session, " CÔTE ");
        assert_eq!(result["query"], " CÔTE ");
        assert_eq!(result["more"], false);
        let matches = result["results"].as_array().unwrap();
        assert_eq!(
            matches.iter().map(|r| r["id"].as_i64().unwrap()).collect::<Vec<_>>(),
            [4, 3, 2, 1]
        );
        assert_eq!(matches[3], json!({"id":1,"name":"Alley","area":"North Côte"}));
        assert_eq!(search(&session, "  ")["results"], json!([]));
    }

    #[test]
    fn accepts_short_display_names_and_original_room_paths() {
        let session = Session::new("test", ".".as_ref()).unwrap();
        session
            .lua
            .load(r#"addRoom(7); setRoomName(7, "[d/town/main_shop]")"#)
            .exec()
            .unwrap();
        for query in ["Main shop", "town/main_shop", "in sh"] {
            assert_eq!(search(&session, query)["results"][0]["id"], 7);
        }
    }

    #[test]
    fn caps_results_and_truncates_display_text_at_character_boundaries() {
        let session = Session::new("test", ".".as_ref()).unwrap();
        session
            .lua
            .load(
                r#"
            local a = addAreaName(string.rep("雪", 110))
            for id=13,1,-1 do
                addRoom(id, a)
                setRoomName(id, string.rep("é", 110) .. "path")
            end
        "#,
            )
            .exec()
            .unwrap();
        let result = search(&session, "PATH");
        assert_eq!(result["more"], true);
        let matches = result["results"].as_array().unwrap();
        assert_eq!(matches.len(), LIMIT);
        for (i, entry) in matches.iter().enumerate() {
            assert_eq!(entry["id"], i + 1);
            assert_eq!(entry["name"], "é".repeat(100));
            assert_eq!(entry["area"], "雪".repeat(100));
        }
    }
}
