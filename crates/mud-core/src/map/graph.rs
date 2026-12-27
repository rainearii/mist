// Ported from Mudlet src/TAreaGraph.cpp (radiusOf, rebuildGraph,
// rebuildLinks, readStoredLayout, forgetArea) at e78d575.
// Copyright (C) 2026 by Vadim Peretokin. GPL-2.0-or-later upstream; this port
// GPL-3.0-or-later.

//! Inter-area connectivity and Mudlet's persisted world map coordinates.
use super::{Map, DIR_NORTH, DIR_OUT};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

const KEY: &str = "system.areaGraphLayout";
#[derive(Debug)]
pub struct Node {
    pub name: String,
    pub rooms: usize,
    pub radius: f64,
    pub x: f64,
    pub y: f64,
    pub pinned: bool,
}

#[derive(Debug, Default)]
pub struct Graph {
    pub areas: BTreeMap<i32, Node>,
    hidden_default: Option<Value>,
    pub links: BTreeMap<(i32, i32), usize>,
}

#[derive(Clone, Copy)]
pub enum Layout {
    Restore,
    Reset { keep_pinned: bool },
    Pin(i32, f64, f64),
}

pub fn valid_position(x: f64, y: f64) -> bool {
    x.abs() <= 1e15 && y.abs() <= 1e15
}

pub(super) fn forget_area(map: &mut Map, id: i32) {
    let Some(layout) = map.user_data.get_mut(KEY) else {
        return;
    };
    let Ok(mut saved) = serde_json::from_str::<Value>(layout) else {
        return;
    };
    if let Some(areas) = saved.get_mut("areas").and_then(Value::as_object_mut) {
        if areas.remove(&id.to_string()).is_some() {
            *layout = saved.to_string();
        }
    }
}

impl Graph {
    pub fn build(map: &Map, layout: Layout) -> Self {
        Self::for_display(map, layout, None)
    }

    /// The browser may override default-area visibility without removing
    /// saved coordinates or changing the graph Lua uses for persistence.
    pub fn for_display(map: &Map, layout: Layout, show_default: Option<bool>) -> Self {
        let db = &map.rooms;
        let saved = map
            .user_data
            .get(KEY)
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
            .unwrap_or_default();
        let mut graph = Self::default();
        let mut fixed = BTreeSet::new();
        let mut spacing = 8.0_f64;
        for id in db
            .area_names()
            .keys()
            .chain(db.areas().keys())
            .copied()
            .collect::<BTreeSet<_>>()
        {
            let area = db.area(id);
            let rooms = area.map_or(0, |a| a.rooms().len());
            let radius = area.filter(|_| rooms > 0).map_or(2., |a| {
                let width = f64::from(a.max_x) - f64::from(a.min_x) + 1.;
                let height = f64::from(a.max_y) - f64::from(a.min_y) + 1.;
                (width.hypot(height) * 0.5).max(2.)
            });
            spacing = spacing.max(2. * radius + 4.);
            let old = &saved["areas"][id.to_string()];
            let pinned = old["pinned"].as_bool().unwrap_or(false);
            let position = match layout {
                Layout::Pin(target, x, y) if target == id => Some((x, y, true)),
                Layout::Reset { keep_pinned: false } => None,
                Layout::Restore => old["x"].as_f64().zip(old["y"].as_f64()).map(|(x, y)| (x, y, pinned)),
                _ if pinned => old["x"].as_f64().zip(old["y"].as_f64()).map(|(x, y)| (x, y, true)),
                _ => None,
            }
            .filter(|&(x, y, _)| valid_position(x, y));
            if id == -1 && !show_default.unwrap_or(rooms != 0) {
                graph.hidden_default = position.map(|(x, y, pinned)| json!({"x":x,"y":y,"pinned":pinned}));
                continue;
            }
            if position.is_some() {
                fixed.insert(id);
            }
            let (x, y, pinned) = position.unwrap_or_default();
            graph.areas.insert(
                id,
                Node {
                    name: db.area_names().get(&id).cloned().unwrap_or_default(),
                    rooms,
                    radius,
                    x,
                    y,
                    pinned,
                },
            );
        }
        for room in db.rooms().values() {
            let a = room.area();
            if !graph.areas.contains_key(&a) {
                continue;
            }
            for dest in (DIR_NORTH..=DIR_OUT)
                .map(|d| room.exit(d))
                .chain(room.special_exits().values().copied())
            {
                let Some(other) = db.room(dest) else { continue };
                let b = other.area();
                if a != b && graph.areas.contains_key(&b) {
                    *graph.links.entry((a.min(b), a.max(b))).or_default() += 1;
                }
            }
        }
        if matches!(layout, Layout::Restore) {
            // Saved positions predate edits to room coordinates. Keep pins
            // first, then reuse each automatic position that still fits.
            let mut occupied = BTreeMap::<(i64, i64), Vec<&Node>>::new();
            let mut candidates = std::mem::take(&mut fixed).into_iter().collect::<Vec<_>>();
            candidates.sort_by_key(|id| !graph.areas[id].pinned);
            for id in candidates {
                let node = &graph.areas[&id];
                // The largest pair of radii fits inside one cell width.
                let x = (node.x / spacing).floor() as i64;
                let y = (node.y / spacing).floor() as i64;
                let fits = || {
                    let mut checks = 0;
                    for i in x - 1..=x + 1 {
                        for j in y - 1..=y + 1 {
                            for other in occupied.get(&(i, j)).into_iter().flatten() {
                                // Bound work for dense or adversarial imported layouts.
                                checks += 1;
                                if checks > 256
                                    || (node.x - other.x).hypot(node.y - other.y) < node.radius + other.radius
                                {
                                    return false;
                                }
                            }
                        }
                    }
                    true
                };
                if node.pinned || fits() {
                    occupied.entry((x, y)).or_default().push(node);
                    fixed.insert(id);
                }
            }
        }
        graph.place(&fixed, spacing);
        graph
    }

    // Visit each connected component in breadth-first order on a snaking grid.
    // Exclude all cells touching a saved position, including off-grid pins.
    fn place(&mut self, fixed: &BTreeSet<i32>, spacing: f64) {
        if fixed.len() == self.areas.len() {
            return;
        }
        let mut blocked = BTreeSet::new();
        for id in fixed {
            let node = &self.areas[id];
            let (x, y) = (node.x / spacing, node.y / spacing);
            for i in [x.floor() as i64, x.ceil() as i64] {
                for j in [y.floor() as i64, y.ceil() as i64] {
                    blocked.insert((i, j));
                }
            }
        }
        let mut adjacent = BTreeMap::<_, Vec<_>>::new();
        for &(a, b) in self.links.keys() {
            adjacent.entry(a).or_default().push(b);
            adjacent.entry(b).or_default().push(a);
        }
        let mut remaining: BTreeSet<_> = self.areas.keys().copied().collect();
        let columns = (remaining.len() as f64).sqrt().ceil() as i64;
        let mut next = 0;
        while let Some(first) = remaining.pop_first() {
            let mut queue = VecDeque::from([first]);
            while let Some(id) = queue.pop_front() {
                for &neighbor in adjacent.get(&id).into_iter().flatten() {
                    if remaining.remove(&neighbor) {
                        queue.push_back(neighbor);
                    }
                }
                if fixed.contains(&id) {
                    continue;
                }
                let node = self.areas.get_mut(&id).unwrap();
                loop {
                    let row = next / columns;
                    let col = if row % 2 == 0 {
                        next % columns
                    } else {
                        columns - 1 - next % columns
                    };
                    next += 1;
                    if !blocked.contains(&(col, row)) {
                        node.x = col as f64 * spacing;
                        node.y = row as f64 * spacing;
                        break;
                    }
                }
            }
        }
    }

    pub fn save(&self, map: &mut Map) {
        let mut areas: BTreeMap<_, _> = self
            .areas
            .iter()
            .map(|(id, n)| (id.to_string(), json!({"x":n.x,"y":n.y,"pinned":n.pinned})))
            .collect();
        if let Some(entry) = &self.hidden_default {
            areas.insert("-1".to_owned(), entry.clone());
        }
        if areas.is_empty() {
            if map.user_data.remove(KEY).is_some() {
                map.rooms.unsaved = true;
            }
            return;
        }
        let layout = json!({"version":1,"areas":areas}).to_string();
        if map.user_data.get(KEY) != Some(&layout) {
            map.user_data.insert(KEY.into(), layout);
            map.rooms.unsaved = true;
        }
    }
}
