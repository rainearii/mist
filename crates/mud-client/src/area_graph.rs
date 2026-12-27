//! On-demand area browser. Bound both the diagram and room page sent in state.
use mud_client::Session;
use mud_core::map::graph::{Graph, Layout};
use serde_json::{json, Value};
use std::collections::BTreeSet;

const NODES: usize = 64;
const ROOMS: usize = 40;
const LINKS: usize = 256;

pub fn browse(session: &Session, area: Option<i32>, page: u32) -> Value {
    let map = session.profile.map.borrow();
    let db = &map.rooms;
    let Some(player) = map.player_room.and_then(|id| db.room(id)) else {
        return Value::Null;
    };
    let mut show = session.profile.config.borrow().default_area_visible;
    // Keep the current area available as the starting point for navigation.
    if player.area() == -1 {
        show = Some(true);
    }
    let graph = Graph::for_display(&map, Layout::Restore, show);
    let selected = area.filter(|id| graph.areas.contains_key(id)).unwrap_or(player.area());
    let Some(node) = graph.areas.get(&selected) else {
        return Value::Null;
    };
    let short = |name: &str| name.chars().take(80).collect::<String>();
    let mut ids = BTreeSet::from([selected]);
    // Prefer direct neighbours, then fill in nearby areas by layout distance.
    let mut nearby: Vec<_> = graph
        .areas
        .iter()
        .map(|(&id, n)| {
            let key = (id.min(selected), id.max(selected));
            let distance = (n.x - node.x).hypot(n.y - node.y);
            (!graph.links.contains_key(&key), distance.to_bits(), id)
        })
        .collect();
    nearby.sort_unstable();
    for (_, _, id) in nearby {
        if ids.len() >= NODES {
            break;
        }
        ids.insert(id);
    }
    let nodes: Vec<_> = ids
        .iter()
        .map(|&id| {
            let n = &graph.areas[&id];
            json!({"id":id,"name":short(&n.name),"x":n.x,"y":n.y,"rooms":n.rooms,"pinned":n.pinned})
        })
        .collect();
    let mut links: Vec<_> = graph
        .links
        .iter()
        .filter(|((a, b), _)| ids.contains(a) && ids.contains(b))
        .map(|(&(a, b), &count)| (a, b, count))
        .collect();
    links.sort_by_key(|&(a, b, _)| a != selected && b != selected);
    let truncated = links.len() > LINKS;
    links.truncate(LINKS);
    let mut rooms = db
        .area(selected)
        .into_iter()
        .flat_map(|a| a.rooms())
        .filter_map(|&id| db.room(id))
        .filter(|r| r.id() > 0 && !r.hidden && !r.is_locked());
    let offset = (page as usize).saturating_mul(ROOMS);
    let results: Vec<_> = rooms
        .by_ref()
        .skip(offset)
        .take(ROOMS)
        .map(|room| json!({"id":room.id(),"name":short(&room.name),"area":short(&node.name)}))
        .collect();
    json!({"query":short(&node.name),"results":results,"more":rooms.next().is_some(),
        "graph":{"nodes":nodes,"links":links,"truncated":truncated,"total":graph.areas.len(),
        "selected":selected,"here":player.area(),"from":player.id(),"page":page}})
}
