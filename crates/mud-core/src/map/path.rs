// Ported from Mudlet src/TMap.cpp (initGraph, addDirectionalRoute,
// searchGraph, findPath, gotoRoom) at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2014-2017 by Ahmed Charles,
// 2014-2024, 2026 by Stephen Lyons. GPL-2.0-or-later upstream; this port
// GPL-3.0-or-later.

//! Route finding. Ported from Mudlet's `TMap::initGraph()`,
//! `addDirectionalRoute()`, `searchGraph()`, `findPath()` and `gotoRoom()`.
//!
//! The graph holds the rooms that exist, have an id of 1 or more and are not
//! locked, and between two rooms the cheapest usable exit. It is rebuilt when
//! a search is asked for after [`RoomDB::graph_needs_update`] was set.
//!
//! A build is in two steps so that the caller can change the routes in
//! between ([`Map::begin_graph`], [`Map::finish_graph`]): the Lua API calls
//! its exit weight filter there, with no borrow of the map held.
//!
//! Differences from Mudlet:
//!
//! * rooms are taken in the order of their ids, so equally cheap paths are
//!   chosen the same way every time (Mudlet: the order of a `QHash`);
//! * an exit that costs less than nothing is searched as free. Mudlet's
//!   search never ends when such exits form a circle.
//!
//! [`RoomDB::graph_needs_update`]: super::RoomDB::graph_needs_update

use std::cmp::{Ordering, Reverse};
use std::collections::{BinaryHeap, HashMap};

use super::{
    dir_code_to_short_string, Map, Room, RoomDB, DIR_DOWN, DIR_EAST, DIR_IN, DIR_NORTH, DIR_NORTHEAST, DIR_NORTHWEST,
    DIR_OTHER, DIR_OUT, DIR_SOUTH, DIR_SOUTHEAST, DIR_SOUTHWEST, DIR_UP, DIR_WEST,
};

/// The order in which Mudlet looks at a room's normal exits.
const EXIT_ORDER: [i32; 12] = [
    DIR_NORTH,
    DIR_EAST,
    DIR_SOUTH,
    DIR_WEST,
    DIR_UP,
    DIR_DOWN,
    DIR_NORTHEAST,
    DIR_SOUTHEAST,
    DIR_SOUTHWEST,
    DIR_NORTHWEST,
    DIR_IN,
    DIR_OUT,
];

/// One usable exit, as offered to the exit weight filter.
#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    pub source: i32,
    pub target: i32,
    /// Direction code, [`DIR_OTHER`] for a special exit.
    pub dir: i32,
    /// "n", "ne", … or the special exit's command: what a path lists as
    /// the step, and the key of the exit's weight.
    pub key: String,
    pub cost: i32,
}

#[derive(Clone, Debug)]
struct Edge {
    to: usize,
    cost: i32,
    key: String,
}

#[derive(Clone, Debug)]
struct Node {
    id: i32,
    x: i32,
    y: i32,
    z: i32,
    edges: Vec<Edge>,
}

/// A frontier entry: estimate of the whole path, then the negated cost so
/// far, so that ties go to the room furthest along.
#[derive(PartialEq)]
struct Entry(f64, f64, usize);

impl Eq for Entry {}

impl Ord for Entry {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0
            .total_cmp(&other.0)
            .then(self.1.total_cmp(&other.1))
            .then(self.2.cmp(&other.2))
    }
}

impl PartialOrd for Entry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

const UNREACHED: u8 = 0;
const FRONTIER: u8 = 1;
const EXPANDED: u8 = 2;

/// The route graph, the state of the last search and its result.
#[derive(Clone, Debug, Default)]
pub struct PathFinder {
    index: HashMap<i32, usize>,
    nodes: Vec<Node>,
    /// What one unit of Chebyshev and of Euclidean distance costs at least.
    scale: (f64, f64),
    predecessor: Vec<usize>,
    distance: Vec<f64>,
    state: Vec<u8>,
    touched: Vec<usize>,
    /// Set between [`Map::begin_graph`] and [`Map::finish_graph`]: no path
    /// can be found then (Mudlet: `mGraphBuildInProgress`).
    pub build_in_progress: bool,
    /// Counts the graphs built (Mudlet: `mPathGraphRevision`).
    pub revision: u64,
    /// The last path: the rooms after the start, the step into each of
    /// them and what it cost (Mudlet: `mPathList`, `mDirList`,
    /// `mWeightList`).
    pub path_list: Vec<i32>,
    start_id: Option<i32>,
    pub dir_list: Vec<String>,
    pub weight_list: Vec<i32>,
    /// Where `goto_room` was last asked to go (Mudlet: `mTargetID`).
    pub target_id: i32,
}

impl PathFinder {
    pub(super) fn forget_rooms(&mut self, removed: impl Fn(i32) -> bool) {
        if removed(self.target_id) {
            self.target_id = 0;
        }
        if self.start_id.is_some_and(&removed) || self.path_list.iter().copied().any(removed) {
            self.clear_route();
        }
    }

    fn clear_route(&mut self) {
        self.start_id = None;
        self.path_list.clear();
        self.dir_list.clear();
        self.weight_list.clear();
    }

    /// Rooms and exits in the graph.
    pub fn size(&self) -> (usize, usize) {
        (self.nodes.len(), self.nodes.iter().map(|n| n.edges.len()).sum())
    }

    /// Mudlet: `TMap::assemblePath()`'s return value.
    pub fn total_weight(&self) -> i64 {
        self.weight_list.iter().map(|w| i64::from(*w)).sum()
    }

    fn reset_search(&mut self) {
        let count = self.nodes.len();
        self.predecessor = (0..count).collect();
        self.distance = vec![f64::MAX; count];
        self.state = vec![UNREACHED; count];
        self.touched = Vec::new();
    }

    fn span(&self, a: usize, b: usize) -> (f64, f64) {
        let (a, b) = (&self.nodes[a], &self.nodes[b]);
        let dx = (f64::from(a.x) - f64::from(b.x)).abs();
        let dy = (f64::from(a.y) - f64::from(b.y)).abs();
        let dz = (f64::from(a.z) - f64::from(b.z)).abs();
        (dx.max(dy).max(dz), (dx * dx + dy * dy + dz * dz).sqrt())
    }

    fn heuristic(&self, from: usize, goal: usize) -> f64 {
        let (chebyshev, euclidean) = self.span(from, goal);
        (chebyshev * self.scale.0).max(euclidean * self.scale.1)
    }

    /// Mudlet: `TMap::searchGraph()`: A* that only resets what the search
    /// before it wrote.
    fn search(&mut self, start: usize, goal: usize) -> bool {
        if self.touched.len() > self.nodes.len() / 2 {
            self.reset_search();
        } else {
            for touched in std::mem::take(&mut self.touched) {
                self.predecessor[touched] = touched;
                self.distance[touched] = f64::MAX;
                self.state[touched] = UNREACHED;
            }
        }

        let mut frontier = BinaryHeap::new();
        self.distance[start] = 0.0;
        self.state[start] = FRONTIER;
        self.touched.push(start);
        frontier.push(Reverse(Entry(self.heuristic(start, goal), 0.0, start)));

        while let Some(Reverse(Entry(_, _, current))) = frontier.pop() {
            if self.state[current] == EXPANDED {
                // Stale duplicate: a cheaper route was queued later.
                continue;
            }
            self.state[current] = EXPANDED;
            if current == goal {
                return true;
            }
            for exit in 0..self.nodes[current].edges.len() {
                let edge = &self.nodes[current].edges[exit];
                let neighbour = edge.to;
                let through = self.distance[current] + f64::from(edge.cost.max(0));
                if through >= self.distance[neighbour] {
                    continue;
                }
                if self.state[neighbour] == UNREACHED {
                    self.touched.push(neighbour);
                }
                self.distance[neighbour] = through;
                self.predecessor[neighbour] = current;
                self.state[neighbour] = FRONTIER;
                frontier.push(Reverse(Entry(
                    through + self.heuristic(neighbour, goal),
                    -through,
                    neighbour,
                )));
            }
        }
        false
    }
}

fn usable(room: &Room) -> bool {
    room.id >= 1 && !room.is_locked
}

/// The ids of the rooms a path may use, lowest first.
fn usable_rooms(rooms: &RoomDB) -> Vec<i32> {
    let mut ids: Vec<i32> = rooms.rooms().values().filter(|r| usable(r)).map(|r| r.id).collect();
    ids.sort_unstable();
    ids
}

impl Map {
    /// First half of Mudlet's `TMap::initGraph()`: every usable exit
    /// between two usable rooms with what it costs. The caller may drop
    /// routes and change costs before handing them to
    /// [`finish_graph`](Self::finish_graph), which must follow.
    pub fn begin_graph(&mut self) -> Vec<Route> {
        self.path.build_in_progress = true;
        self.rooms.graph_needs_update = false;

        let mut routes = Vec::new();
        for source in usable_rooms(&self.rooms) {
            let Some(room) = self.rooms.room(source) else { continue };
            let mut add = |target: i32, dir: i32, key: &str, locked: bool| {
                if target <= 0 || target == source || locked {
                    return;
                }
                let Some(to) = self.rooms.room(target).filter(|r| usable(r)) else {
                    return;
                };
                let cost = room.exit_weights.get(key).copied().unwrap_or(to.weight);
                routes.push(Route {
                    source,
                    target,
                    dir,
                    key: key.to_owned(),
                    cost,
                });
            };
            for dir in EXIT_ORDER {
                let key = dir_code_to_short_string(dir).expect("a normal direction");
                add(room.exits[(dir - 1) as usize], dir, key, room.has_exit_lock(dir));
            }
            for (command, target) in &room.special_exits {
                add(*target, DIR_OTHER, command, room.has_special_exit_lock(command));
            }
        }
        routes
    }

    /// Second half of Mudlet's `TMap::initGraph()`: builds the graph from
    /// `routes`, keeping the cheapest one between two rooms (the earlier
    /// of equally cheap ones). A route whose rooms are no longer usable is
    /// left out, whatever happened since `begin_graph`.
    pub fn finish_graph(&mut self, routes: Vec<Route>) {
        let path = &mut self.path;
        path.index.clear();
        path.nodes.clear();
        for id in usable_rooms(&self.rooms) {
            let room = self.rooms.room(id).expect("a room that was just listed");
            path.index.insert(id, path.nodes.len());
            path.nodes.push(Node {
                id,
                x: room.x,
                y: room.y,
                z: room.z,
                edges: Vec::new(),
            });
        }

        // Where the edge between two rooms is in its list.
        let mut placed = HashMap::new();
        for route in routes {
            let (Some(&from), Some(&to)) = (path.index.get(&route.source), path.index.get(&route.target)) else {
                continue;
            };
            let edges = &mut path.nodes[from].edges;
            let at = *placed.entry((from, to)).or_insert(edges.len());
            match edges.get_mut(at) {
                Some(best) => {
                    if best.cost > route.cost {
                        best.cost = route.cost;
                        best.key = route.key;
                    }
                }
                None => edges.push(Edge {
                    to,
                    cost: route.cost,
                    key: route.key,
                }),
            }
        }

        // The heuristic may not promise more than the cheapest way to
        // cover a distance, and nothing when some distance is free.
        let mut most_chebyshev_per_cost = 0.0_f64;
        let mut most_euclidean_per_cost = 0.0_f64;
        let mut free_distance = false;
        for from in 0..path.nodes.len() {
            for edge in &path.nodes[from].edges {
                let (chebyshev, euclidean) = path.span(from, edge.to);
                if edge.cost > 0 {
                    most_chebyshev_per_cost = most_chebyshev_per_cost.max(chebyshev / f64::from(edge.cost));
                    most_euclidean_per_cost = most_euclidean_per_cost.max(euclidean / f64::from(edge.cost));
                } else if chebyshev > 0.0 {
                    free_distance = true;
                }
            }
        }
        path.scale = (0.0, 0.0);
        if !free_distance {
            if most_chebyshev_per_cost > 0.0 {
                path.scale.0 = 1.0 / most_chebyshev_per_cost;
            }
            if most_euclidean_per_cost > 0.0 {
                path.scale.1 = 1.0 / most_euclidean_per_cost;
            }
        }

        path.reset_search();
        path.build_in_progress = false;
        path.revision += 1;
    }

    /// Mudlet: `TMap::initGraph()` when there is no exit weight filter.
    pub fn init_graph(&mut self) {
        let routes = self.begin_graph();
        self.finish_graph(routes);
    }

    /// Mudlet: `TMap::findPath()`. On success `path.path_list`,
    /// `path.dir_list` and `path.weight_list` hold the way from `from` to
    /// `to`; they are empty when the two are the same room and when there
    /// is no path.
    pub fn find_path(&mut self, from: i32, to: i32) -> bool {
        self.path.clear_route();
        if self.path.build_in_progress {
            return false;
        }
        if self.rooms.graph_needs_update {
            self.init_graph();
        }
        if from == to {
            return true;
        }
        let (Some(start_room), Some(_)) = (self.rooms.room(from), self.rooms.room(to)) else {
            return false;
        };
        let has_usable_exit = EXIT_ORDER
            .iter()
            .any(|dir| start_room.exits[(dir - 1) as usize] > 0 && !start_room.has_exit_lock(*dir))
            || start_room
                .special_exits
                .keys()
                .any(|command| !start_room.has_special_exit_lock(command));
        if !has_usable_exit {
            return false;
        }

        let path = &mut self.path;
        let (Some(&start), Some(&goal)) = (path.index.get(&from), path.index.get(&to)) else {
            return false;
        };
        if !path.search(start, goal) {
            return false;
        }

        let mut current = goal;
        while current != start {
            let previous = path.predecessor[current];
            let Some(edge) = path.nodes[previous].edges.iter().find(|e| e.to == current) else {
                break;
            };
            path.path_list.push(path.nodes[current].id);
            path.dir_list.push(edge.key.clone());
            path.weight_list.push(edge.cost);
            current = previous;
        }
        path.start_id = Some(from);
        path.path_list.reverse();
        path.dir_list.reverse();
        path.weight_list.reverse();
        true
    }

    /// Mudlet: `TMap::gotoRoom(int)`: the path from the player's room.
    /// Without a player room the start is room 0, as in Mudlet.
    pub fn goto_room(&mut self, to: i32) -> bool {
        self.path.target_id = to;
        self.find_path(self.player_room.unwrap_or(0), to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rooms 1 to `count` in a row going east, joined both ways.
    fn row(count: i32) -> Map {
        let mut map = Map::new();
        for id in 1..=count {
            assert!(map.rooms.add_room(id));
            map.rooms.set_room_coordinates(id, id, 0, 0);
        }
        for id in 1..count {
            assert!(map.rooms.set_exit(id, id + 1, DIR_EAST));
            assert!(map.rooms.set_exit(id + 1, id, DIR_WEST));
        }
        map
    }

    fn path(map: &mut Map, from: i32, to: i32) -> Option<(Vec<i32>, Vec<String>, Vec<i32>)> {
        map.find_path(from, to).then(|| {
            (
                map.path.path_list.clone(),
                map.path.dir_list.clone(),
                map.path.weight_list.clone(),
            )
        })
    }

    fn rooms(map: &mut Map, from: i32, to: i32) -> Option<Vec<i32>> {
        path(map, from, to).map(|p| p.0)
    }

    #[test]
    fn a_row_of_rooms() {
        let mut map = row(4);
        let (rooms, dirs, weights) = path(&mut map, 1, 4).unwrap();
        assert_eq!(rooms, [2, 3, 4]);
        assert_eq!(dirs, ["e", "e", "e"]);
        assert_eq!(weights, [1, 1, 1]);
        assert_eq!(map.path.total_weight(), 3);
        assert_eq!(map.path.size(), (4, 6));
        assert_eq!(path(&mut map, 4, 2).unwrap().1, ["w", "w"]);
    }

    #[test]
    fn parallel_routes_keep_their_place_and_the_first_cheapest_key() {
        let mut map = row(3);
        let any = map.begin_graph().swap_remove(0);
        let route = |source, target, cost, key: &str| Route {
            source,
            target,
            cost,
            key: key.into(),
            ..any.clone()
        };
        let routes = vec![
            route(1, 3, 5, "a"),
            route(1, 2, 4, "b"),
            route(2, 3, 9, "other room"),
            route(1, 3, 2, "c"),
            route(1, 2, 4, "d"),
            route(1, 3, 2, "e"),
        ];
        map.finish_graph(routes);
        let edges: Vec<_> = map.path.nodes[0]
            .edges
            .iter()
            .map(|e| (e.to, e.cost, e.key.as_str()))
            .collect();
        assert_eq!(edges, [(2, 2, "c"), (1, 4, "b")]);
        assert_eq!(map.path.nodes[1].edges.len(), 1);
    }

    /// Looking through the list for each exit takes about a minute here, and
    /// the map under a second.
    #[test]
    fn a_room_with_very_many_exits_is_no_slower() {
        const ROOMS: i32 = 200_000;
        let mut map = Map::new();
        for id in 1..=ROOMS {
            assert!(map.rooms.add_room(id));
        }
        assert!(map.rooms.set_exit(1, 2, DIR_EAST));
        let first = map.begin_graph().swap_remove(0);
        let routes = (2..=ROOMS)
            .map(|target| Route {
                target,
                ..first.clone()
            })
            .collect();
        let start = std::time::Instant::now();
        map.finish_graph(routes);
        assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
        assert_eq!(map.path.nodes[0].edges.len(), ROOMS as usize - 1);
    }

    #[test]
    fn a_new_map_builds_its_graph_on_the_first_search() {
        let mut map = row(2);
        assert_eq!(map.path.revision, 0);
        assert!(map.find_path(1, 2));
        assert_eq!(map.path.revision, 1);
        assert!(map.find_path(2, 1));
        assert_eq!(map.path.revision, 1);
    }

    #[test]
    fn same_room_and_missing_rooms() {
        let mut map = row(2);
        assert_eq!(path(&mut map, 1, 1).unwrap().0, [] as [i32; 0]);
        // Mudlet answers before it looks whether the room exists.
        assert!(map.find_path(9, 9));
        assert!(!map.find_path(1, 9));
        assert!(!map.find_path(9, 1));
    }

    #[test]
    fn the_start_needs_a_usable_exit() {
        let mut map = row(2);
        map.rooms.set_exit_lock(1, DIR_EAST, true);
        map.rooms.graph_needs_update = true;
        assert!(!map.find_path(1, 2));
        assert!(map.find_path(2, 1));
    }

    #[test]
    fn the_cheaper_way_round_wins() {
        // 1 - 2 - 3 in a row, and a special exit from 1 straight to 3.
        let mut map = row(3);
        assert!(map.rooms.set_special_exit(1, 3, "jump"));
        assert_eq!(path(&mut map, 1, 3).unwrap().1, ["jump"]);

        map.rooms.set_exit_weight(1, "jump", 5);
        map.rooms.graph_needs_update = true;
        let (rooms, dirs, weights) = path(&mut map, 1, 3).unwrap();
        assert_eq!(
            (rooms, dirs, weights),
            (vec![2, 3], vec!["e".to_owned(), "e".to_owned()], vec![1, 1])
        );

        // The weight of a room is what it costs to enter it.
        map.rooms.set_room_weight(2, 10);
        map.rooms.graph_needs_update = true;
        let (rooms, dirs, weights) = path(&mut map, 1, 3).unwrap();
        assert_eq!((rooms, dirs, weights), (vec![3], vec!["jump".to_owned()], vec![5]));
    }

    #[test]
    fn two_exits_to_one_room_use_the_cheaper() {
        let mut map = row(2);
        assert!(map.rooms.set_exit(1, 2, DIR_UP));
        assert_eq!(
            path(&mut map, 1, 2).unwrap().1,
            ["e"],
            "the first of equally cheap exits"
        );
        map.rooms.set_exit_weight(1, "e", 3);
        map.rooms.graph_needs_update = true;
        assert_eq!(path(&mut map, 1, 2).unwrap(), (vec![2], vec!["up".to_owned()], vec![1]));
        assert_eq!(map.path.size(), (2, 2));
    }

    #[test]
    fn locks() {
        // A square: 1 - 2 on top, 3 - 4 below, joined down the sides.
        let mut map = row(2);
        for (id, x) in [(3, 1), (4, 2)] {
            map.rooms.add_room(id);
            map.rooms.set_room_coordinates(id, x, -1, 0);
        }
        for (from, to, dir) in [(1, 3, DIR_SOUTH), (3, 4, DIR_EAST), (4, 2, DIR_NORTH)] {
            assert!(map.rooms.set_exit(from, to, dir));
        }
        assert_eq!(rooms(&mut map, 1, 2).unwrap(), [2]);

        map.rooms.set_exit_lock(1, DIR_EAST, true);
        map.rooms.graph_needs_update = true;
        assert_eq!(rooms(&mut map, 1, 2).unwrap(), [3, 4, 2]);

        map.rooms.room_mut(3).unwrap().is_locked = true;
        map.rooms.graph_needs_update = true;
        assert_eq!(rooms(&mut map, 1, 2), None);
        assert_eq!(map.path.size().0, 3, "a locked room is not in the graph");

        map.rooms.room_mut(3).unwrap().is_locked = false;
        map.rooms.set_exit_lock(1, DIR_EAST, false);
        assert!(map.rooms.set_special_exit(1, 2, "leap"));
        map.rooms.set_exit_weight(1, "e", 4);
        map.rooms.graph_needs_update = true;
        assert_eq!(path(&mut map, 1, 2).unwrap().1, ["leap"]);
        assert!(map.rooms.set_special_exit_lock(1, "leap", true));
        map.rooms.graph_needs_update = true;
        assert_eq!(path(&mut map, 1, 2).unwrap().1, ["s", "e", "n"]);
    }

    #[test]
    fn without_an_update_the_old_graph_is_used() {
        let mut map = row(3);
        assert!(map.find_path(1, 3));
        map.rooms.room_mut(2).unwrap().is_locked = true;
        assert!(map.find_path(1, 3), "nothing said the graph is out of date");
        map.rooms.graph_needs_update = true;
        assert!(!map.find_path(1, 3));
    }

    #[test]
    fn nothing_is_found_while_a_graph_is_built() {
        let mut map = row(3);
        let mut routes = map.begin_graph();
        assert!(!map.find_path(1, 3));
        assert_eq!(routes.len(), 4);
        assert_eq!(
            routes[0],
            Route {
                source: 1,
                target: 2,
                dir: DIR_EAST,
                key: "e".into(),
                cost: 1
            }
        );
        // What an exit weight filter does: block one exit, reprice another.
        routes.retain(|r| !(r.source == 2 && r.key == "e"));
        routes[0].cost = 7;
        map.finish_graph(routes);
        assert!(!map.find_path(1, 3));
        assert_eq!(path(&mut map, 1, 2).unwrap().2, [7]);
        assert!(map.find_path(3, 1));
    }

    #[test]
    fn goto_room_starts_at_the_player() {
        let mut map = row(3);
        assert!(!map.goto_room(3));
        map.player_room = Some(1);
        assert!(map.goto_room(3));
        assert_eq!(map.path.path_list, [2, 3]);
        assert_eq!(map.path.target_id, 3);
    }

    #[test]
    fn free_and_negative_exits() {
        // A circle of exits that cost less than nothing must not hang.
        let mut map = row(3);
        for id in 1..=3 {
            // Only a map file can bring such a weight: the setters refuse it.
            map.rooms.room_mut(id).unwrap().weight = -2;
        }
        map.rooms.graph_needs_update = true;
        assert_eq!(
            path(&mut map, 1, 3).unwrap(),
            (vec![2, 3], vec!["e".to_owned(), "e".to_owned()], vec![-2, -2])
        );
        assert!(!map.find_path(1, 9));
    }

    /// A grid with random walls and weights: A* must cost what a plain
    /// search over every room finds.
    #[test]
    fn as_cheap_as_an_exhaustive_search() {
        const SIDE: i32 = 12;
        let mut seed = 0x2545_f491_4f6c_dd1d_u64;
        let mut random = move |below: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % below
        };
        let id = |x: i32, y: i32| y * SIDE + x + 1;
        let mut map = Map::new();
        for y in 0..SIDE {
            for x in 0..SIDE {
                map.rooms.add_room(id(x, y));
                // Spread out unevenly, so that distance says little.
                map.rooms
                    .set_room_coordinates(id(x, y), x * (1 + random(3) as i32), y, 0);
                map.rooms.set_room_weight(id(x, y), 1 + random(6) as i32);
            }
        }
        for y in 0..SIDE {
            for x in 0..SIDE {
                if x + 1 < SIDE && random(5) != 0 {
                    map.rooms.set_exit(id(x, y), id(x + 1, y), DIR_EAST);
                    map.rooms.set_exit(id(x + 1, y), id(x, y), DIR_WEST);
                }
                if y + 1 < SIDE && random(5) != 0 {
                    map.rooms.set_exit(id(x, y), id(x, y + 1), DIR_SOUTH);
                    map.rooms.set_exit(id(x, y + 1), id(x, y), DIR_NORTH);
                }
            }
        }

        let count = (SIDE * SIDE) as usize;
        let mut found = 0;
        for _ in 0..200 {
            let from = 1 + random(count as u64) as i32;
            let to = 1 + random(count as u64) as i32;
            // Bellman-Ford over the map itself, not the graph.
            let mut best = vec![i64::MAX; count + 1];
            best[from as usize] = 0;
            for _ in 0..count {
                let mut changed = false;
                for source in 1..=count as i32 {
                    if best[source as usize] == i64::MAX {
                        continue;
                    }
                    let room = map.rooms.room(source).unwrap();
                    for target in room.exits.into_iter().filter(|t| *t > 0) {
                        let cost = best[source as usize] + i64::from(map.rooms.room(target).unwrap().weight);
                        if cost < best[target as usize] {
                            best[target as usize] = cost;
                            changed = true;
                        }
                    }
                }
                if !changed {
                    break;
                }
            }
            let expected = (best[to as usize] != i64::MAX).then_some(best[to as usize]);
            let has_exit = map.rooms.room(from).unwrap().exits.iter().any(|t| *t > 0);
            let got = map.find_path(from, to).then(|| map.path.total_weight());
            if from != to && !has_exit {
                assert_eq!(got, None);
                continue;
            }
            assert_eq!(got, expected, "from {from} to {to}");
            if got.is_some() && from != to {
                found += 1;
                // The path is one that can be walked.
                let mut at = from;
                for (room, dir) in map.path.path_list.iter().zip(&map.path.dir_list) {
                    let code = EXIT_ORDER
                        .into_iter()
                        .find(|d| dir_code_to_short_string(*d) == Some(dir))
                        .unwrap();
                    assert_eq!(map.rooms.room(at).unwrap().exit(code), *room);
                    at = *room;
                }
                assert_eq!(at, to);
            }
        }
        assert!(found > 100, "only {found} paths: the grid is too broken to test much");
    }

    /// The Mudlet map files named in `MUD_CORE_REAL_MAPS` (every 20th):
    /// between rooms spread over the map, a path costs what a search
    /// without a heuristic finds, and it can be walked.
    #[test]
    fn real_mudlet_maps() {
        let Ok(paths) = std::env::var("MUD_CORE_REAL_MAPS") else {
            return;
        };
        let mut found = 0;
        for path in paths.split(':').filter(|p| !p.is_empty()).step_by(20) {
            let data = std::fs::read(path).unwrap();
            let mut map = Map::new();
            crate::map::file::load(&mut map, &data).unwrap_or_else(|e| panic!("{path}: {e}"));
            let routes = map.begin_graph();
            map.finish_graph(routes.clone());
            let mut exits: HashMap<i32, Vec<&Route>> = HashMap::new();
            for route in &routes {
                exits.entry(route.source).or_default().push(route);
            }
            let ids = usable_rooms(&map.rooms);
            let step = (ids.len() / 12).max(1);
            for from in ids.iter().copied().step_by(step) {
                // Dijkstra from `from` over the routes.
                let mut best: HashMap<i32, i64> = HashMap::from([(from, 0)]);
                let mut queue = BinaryHeap::from([Reverse((0_i64, from))]);
                while let Some(Reverse((cost, at))) = queue.pop() {
                    if cost > best[&at] {
                        continue;
                    }
                    for route in exits.get(&at).into_iter().flatten() {
                        let through = cost + i64::from(route.cost.max(0));
                        if best.get(&route.target).is_none_or(|known| through < *known) {
                            best.insert(route.target, through);
                            queue.push(Reverse((through, route.target)));
                        }
                    }
                }
                for to in ids.iter().copied().skip(step / 2).step_by(step) {
                    let got = map.find_path(from, to).then(|| map.path.total_weight());
                    if from == to {
                        continue;
                    }
                    assert_eq!(got, best.get(&to).copied(), "{path}: from {from} to {to}");
                    if got.is_none() {
                        continue;
                    }
                    found += 1;
                    let mut at = from;
                    for ((room, key), weight) in map
                        .path
                        .path_list
                        .iter()
                        .zip(&map.path.dir_list)
                        .zip(&map.path.weight_list)
                    {
                        let wanted = Route {
                            source: at,
                            target: *room,
                            dir: 0,
                            key: key.clone(),
                            cost: *weight,
                        };
                        assert!(
                            exits[&at].iter().any(|r| Route { dir: 0, ..(*r).clone() } == wanted),
                            "{path}: no exit {key} from {at} to {room} costing {weight}"
                        );
                        at = *room;
                    }
                    assert_eq!(at, to);
                }
            }
        }
        assert!(found > 100, "only {found} paths in the real maps");
    }
}
