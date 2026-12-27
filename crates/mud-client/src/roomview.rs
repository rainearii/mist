//! A same-floor, player-centred preview of the profile map.
use std::collections::BTreeSet;

use mud_client::Session;
use mud_core::map::tmap::MapView;
use mud_core::map::{
    dir_code_to_short_string, look::Target, Area, Map, Room, RoomDB, DIR_DOWN, DIR_NORTH, DIR_OUT, DIR_UP,
};
use serde_json::{json, Value};

// Only offer ordinary directions, never a special exit's arbitrary command.
fn direction(player: &Room, target: &Room) -> Option<&'static str> {
    if player.id() == target.id() || target.is_locked() || target.hidden {
        return None;
    }
    (DIR_NORTH..=DIR_OUT).find_map(|dir| {
        let command = dir_code_to_short_string(dir)?;
        (player.exit(dir) == target.id() && !player.has_exit_lock(dir) && player.door(command) <= 1).then_some(command)
    })
}

// Resolve again when the input queue drains. The server or a script may
// have moved the player or changed the map since the last rendered frame.
pub fn step(session: &Session, from: i32, to: i32, command: &str) -> Option<&'static str> {
    let map = session.profile.map.borrow();
    if session.remote_echo || map.player_room != Some(from) {
        return None;
    }
    let player = map.rooms.room(from)?;
    let target = map.rooms.room(to)?;
    if player.area() != target.area()
        || player.z() != target.z()
        || player.x().abs_diff(target.x()) > 4
        || player.y().abs_diff(target.y()) > 4
    {
        return None;
    }
    direction(player, target).filter(|&dir| dir == command)
}

#[cfg(test)]
fn map(session: &Session) -> Value {
    snapshot(session, &mut crate::map_images::Images::default().frame())
}

/// How a map or script wants the player's room marked. None for Mudlet's
/// original style, which every map starts with: the page has its own look for it.
fn marker(map: &Map) -> Option<Value> {
    let color = |c: mud_core::Color| format!("{}{:02x}", c.hex_rgb(), c.a);
    matches!(map.player_room_style, 1..=3).then(|| {
        json!([
            map.player_room_style,
            map.player_room_outer_diameter,
            map.player_room_inner_diameter,
            color(map.player_room_outer_color),
            color(map.player_room_inner_color)
        ])
    })
}

/// Use absolute coordinates (north is positive Y). At most one room is
/// displayed per cell. Prefer the player, then the lowest visible room ID.
pub fn snapshot(session: &Session, frame: &mut crate::map_images::Frame<'_>) -> Value {
    let info = session.profile.map_info_lines(&session.lua);
    let map = session.profile.map.borrow();
    let mut windows = session.profile.windows.borrow_mut();
    windows.sync_map_view(&map);
    if session.remote_echo {
        windows.map_mouse = None;
    }
    let db = &map.rooms;
    let Some(player) = map.player_room.and_then(|id| db.room(id)) else {
        return Value::Null;
    };

    let labels = nearby_labels(db, player, NEARBY, frame);
    let (rooms, edges, lines) = geometry(&map, player, true, NEARBY);
    let area = db.area_names().get(&player.area()).map_or("", String::as_str);
    let title = windows
        .widgets
        .mapper
        .as_ref()
        .filter(|m| m.visible)
        .map(|m| m.title.chars().take(160).collect::<String>());
    // Mudlet stores the number of visible units, so a lower value zooms in.
    let units = db.get_2d_map_zoom(player.area());
    let percent = |units: f64| {
        (mud_core::map::DEFAULT_XY_ZOOM * 100.0 / units)
            .round()
            .clamp(100., 250.) as u16
    };
    let config = session.profile.config.borrow();
    let perspective = config.perspective_enabled().then(|| {
        let mut camera = config.camera;
        if db.area(player.area()).is_some_and(|a| a.grid_mode) {
            camera = [camera[0], 0., 270., 0.]
        }
        let (levels, links, paths) = geometry(&map, player, false, Extent::Camera(camera[0]));
        let mut scene =
            json!({"camera":camera,"rooms":levels,"edges":links,"tiles":config.switch("mistTerrainTiles")==Some(true)});
        // Left out when there is none, like the package art below.
        if !paths.is_empty() {
            scene["lines"] = json!(paths);
        }
        let signs = nearby_labels(db, player, Extent::Camera(camera[0]), frame);
        if !signs.is_empty() {
            scene["labels"] = json!(signs);
        }
        let ids = || {
            levels
                .iter()
                .filter_map(|room| i32::try_from(room["id"].as_i64()?).ok())
        };
        let looks = crate::atlas::looks(&map, ids());
        if !looks.is_empty() {
            scene["looks"] = json!(looks);
        }
        let models = crate::atlas::models(&map, ids());
        if !models.is_empty() {
            scene["models"] = json!(models);
        }
        if let Some(look) = Target::Area(player.area()).get(&map).filter(|look| !look.is_empty()) {
            scene["areaLook"] = json!(look);
        }
        if let Some(kit) = crate::room_sources::terrain(session, &map, player) {
            scene["liveTerrain"] = json!({"id":player.id(),"kit":kit});
        }
        if let Some(counts) = crate::room_sources::occupants(session, player) {
            scene["occupants"] = counts;
        }
        if let Some(atmosphere) = crate::room_sources::atmosphere(session, player) {
            scene["atmosphere"] = atmosphere;
        }
        scene
    });
    let batch = if session.remote_echo || map.menu.hidden.contains("configureRoom") {
        None
    } else {
        crate::map_tools::selection_stamp(db, player, &windows.map_selection)
    };
    let movable = !map.menu.hidden.contains("moveRoom") && !map.menu.hidden.contains("moveToPosition");
    json!({
        "perspective":perspective,
        "info":info,
        "area":area.chars().take(160).collect::<String>(), "areaId":player.area(), "z":player.z(),
        "tools":crate::map_tools::entries(&map.menu),"revision":map.menu.revision,
        "exitsRevision":db.exits_revision(),
        "freeCells":(!map.menu.hidden.contains("createRoom") && !session.remote_echo)
            .then(||crate::map_tools::free_cells(db,player)),
        "undo":if session.remote_echo {None} else {crate::map_tools::undo::snapshot(session,&map)},
        "removal":if session.remote_echo {None}
            else {crate::map_tools::removal(&map,player,&windows.map_selection)},
        "batchStamp":batch,
        "batchMove":movable,
        "layout":(movable && batch.is_some())
            .then(||crate::map_tools::layout::preview(db,player,&windows.map_selection)),
        "moveAllowed":!map.menu.hidden.contains("moveToPosition"),
        "generation":db.map_generation(),"selected":windows.map_selection,
        "title":title,"zoom":percent(units),
        "embeddedZoom":percent(map.embedded_zoom.filter(|(area,_)|*area==player.area()).map_or(units,|(_,z)|z)),
        "background":windows.map_background.map(|c|format!("{}{:02x}",c.hex_rgb(),c.a)),
        "exitColor":windows.map_exits.map(|c|c.hex_rgb()),"marker":marker(&map),
        "rooms":rooms, "edges":edges, "customLines":lines, "labels":labels
    })
}

/// How much of the map around its centre room a drawing covers.
#[derive(Clone, Copy)]
enum Extent {
    /// This many cells each way on the centre's own floor.
    Flat(i32),
    /// What the 3D camera sees at this distance, on several floors.
    Camera(f64),
}

const NEARBY: Extent = Extent::Flat(4);

impl Extent {
    /// Cells each way, and floors each way.
    fn reach(self) -> (i32, i32) {
        match self {
            Extent::Flat(cells) => (cells, 0),
            Extent::Camera(distance) => {
                let zoom = distance.clamp(1., 2.);
                ((4. * zoom).ceil() as i32, zoom.ceil() as i32)
            }
        }
    }

    fn levels(self) -> bool {
        matches!(self, Extent::Camera(_))
    }
}

/// Labels around a room. For the 3D camera they come from every floor it
/// shows, and each one says which floor that is.
fn nearby_labels(db: &RoomDB, center: &Room, extent: Extent, frame: &mut crate::map_images::Frame<'_>) -> Vec<Value> {
    let mut labels = Vec::new();
    let (cells, floors) = extent.reach();
    let range = f64::from(cells + 2);
    let levels = extent.levels();
    let limit = if levels || cells > 4 { 128 } else { 64 };

    if let Some(area) = db.area(center.area()) {
        let rgba = |c: mud_core::Color| format!("{}{:02x}", c.hex_rgb(), c.a);
        for label in area.labels.values() {
            let (x, y, z) = label.pos;
            if !z.is_finite()
                || (z.round() as i32).abs_diff(center.z()) > floors as u32
                || !x.is_finite()
                || !y.is_finite()
                || (f64::from(x) - f64::from(center.x())).abs() > range
                || (f64::from(y) - f64::from(center.y())).abs() > range
            {
                continue;
            }
            if label.text.is_empty() || (label.text == "no text" && !label.pix.is_empty()) {
                let (width, height) = label.size;
                if !(width.is_finite() && height.is_finite() && width > 0. && height > 0.) {
                    continue;
                }
                let id = if levels {
                    frame.add_spare(&label.pix)
                } else {
                    frame.add(&label.pix)
                };
                if let Some(id) = id {
                    let mut image = json!({"image":id,"x":x,"y":y,"width":width.min(128.),"height":height.min(128.),"top":label.show_on_top});
                    if levels {
                        image["z"] = json!(z.round() as i32);
                    }
                    labels.push(image);
                    if labels.len() == limit {
                        break;
                    }
                }
                continue;
            }
            let points = label
                .font
                .split('|')
                .nth(1)
                .and_then(|n| n.parse::<u16>().ok())
                .unwrap_or(12)
                .clamp(1, 100);
            let height = if label.size.1.is_finite() {
                label.size.1.clamp(0., 10.)
            } else {
                0.
            };
            let mut words = json!({
                "text":label.text.chars().take(256).collect::<String>(), "x":x,"y":y,
                "top":label.show_on_top, "fixed":label.no_scaling,"height":height,"points":points,
                "fg":rgba(label.fg_color),"bg":rgba(label.bg_color),"outline":rgba(label.outline_color)
            });
            if levels {
                words["z"] = json!(z.round() as i32);
            }
            labels.push(words);
            if labels.len() == limit {
                break;
            }
        }
    }
    labels
}

type Geometry = (Vec<Value>, BTreeSet<[i32; 2]>, Vec<Value>);

/// Project only geometry and style. Exit command strings stay with the host.
/// Only suppress a straight edge after a complete replacement fits.
/// The 3D map gets the rooms at both ends too. It replaces the edge itself.
fn custom_paths(visible: &[&Room], mut edges: Option<&mut BTreeSet<[i32; 2]>>) -> Vec<Value> {
    use mud_core::map::{short_string_to_dir_code, LineStyle};
    let mut paths = Vec::new();
    let mut budget = 2048;
    for room in visible {
        if room.hidden {
            continue;
        }
        let id = room.id();
        let origin = (f64::from(room.x()), f64::from(room.y()));
        for (key, line) in room.custom_lines().iter().take(128) {
            if paths.len() == 128 || budget < 2 {
                return paths;
            }
            if line.points.is_empty() || line.points.len() > 128 || line.points.len() + 1 > budget || line.color.a == 0
            {
                continue;
            }
            let Some(to) = short_string_to_dir_code(key)
                .map(|dir| room.exit(dir))
                .filter(|id| *id > 0)
                .or_else(|| room.special_exits().get(key).copied())
            else {
                continue;
            };
            let pair = [id.min(to), id.max(to)];
            let Some(dest) = visible.iter().find(|r| r.id() == to && !r.hidden) else {
                continue;
            };
            if !line
                .points
                .iter()
                .all(|&(x, y)| (x - origin.0).abs() <= 64. && (y - origin.1).abs() <= 64.)
            {
                continue;
            }
            let mut points = vec![origin];
            points.extend_from_slice(&line.points);
            points.dedup();
            if points.len() < 2 {
                continue;
            }
            let style = match line.style {
                LineStyle::Solid => "solid",
                LineStyle::Dot => "dot",
                LineStyle::Dash => "dash",
                LineStyle::DashDot => "dashDot",
                LineStyle::DashDotDot => "dashDotDot",
            };
            let at_room = dest.z() == room.z() && points.last() == Some(&(f64::from(dest.x()), f64::from(dest.y())));
            budget -= points.len();
            let mut path = json!({"points":points, "color":line.color.hex_rgb(), "alpha":line.color.a,
                "style":style,"arrow":line.arrow,"atRoom":at_room});
            if let Some(edges) = &mut edges {
                edges.remove(&pair);
            } else {
                path["from"] = json!(id);
                path["to"] = json!(to);
            }
            paths.push(path);
        }
    }
    paths
}

/// The same indexed neighbourhood for both interactive and read-only maps.
fn geometry(map: &Map, player: &Room, interactive: bool, extent: Extent) -> Geometry {
    let levels = extent.levels();
    // The 3D camera sees more cells as it backs away. Bound even a
    // maximum-distance projection to 17 × 17 × 5 spatial index lookups.
    let (range, radius) = extent.reach();
    let db = &map.rooms;
    let mut visible = vec![player];
    if let Some(area) = db.area(player.area()) {
        for z in player.z().saturating_sub(radius)..=player.z().saturating_add(radius) {
            for y in player.y().saturating_sub(range)..=player.y().saturating_add(range) {
                for x in player.x().saturating_sub(range)..=player.x().saturating_add(range) {
                    if (x, y, z) == (player.x(), player.y(), player.z()) {
                        continue;
                    }
                    if let Some(room) = area
                        .rooms_by_position(x, y, z)
                        .into_iter()
                        .filter_map(|id| db.room(id))
                        .find(|r| !r.hidden)
                    {
                        visible.push(room);
                    }
                }
            }
        }
    }
    let ids: BTreeSet<_> = visible.iter().map(|room| room.id()).collect();
    let mut edges = BTreeSet::new();
    let mut directed = BTreeSet::new();
    let mut truncated = false;
    let kits = levels.then(|| mud_core::map::environment::stored(map));
    let mut rooms = Vec::with_capacity(visible.len());
    for &room in &visible {
        let id = room.id();
        let (color, defined) = map.environment_color(room.environment);
        if let Some(kits) = &kits {
            let kit = kits
                .get(&room.environment)
                .copied()
                .or_else(|| defined.then(|| mud_core::map::environment::guess(color)));
            rooms.push(json!({
                "id":id,"x":room.x(),"y":room.y(),"z":room.z(),"color":color.hex_rgb(),"kit":kit,
                "name":room.name.chars().take(80).collect::<String>(), "environment":room.environment
            }));
        } else {
            let symbol_color = room.symbol_color.unwrap_or_else(|| {
                // RoomAppearance::symbolColor uses HSL lightness for contrast.
                let high = color.r.max(color.g).max(color.b);
                let low = color.r.min(color.g).min(color.b);
                if u16::from(high) + u16::from(low) > 254 {
                    mud_core::Color::BLACK
                } else {
                    mud_core::Color::rgb(255, 255, 255)
                }
            });
            let mut point = json!({
                "environment":room.environment, "color":color.hex_rgb(), "alpha":color.a,
                "symbol":room.symbol.chars().take(32).collect::<String>(), "symbolColor":symbol_color.hex_rgb(),
                "up":room.has_exit(DIR_UP), "down":room.has_exit(DIR_DOWN),
                "id":id, "x":room.x(), "y":room.y(), "current":id == player.id(),
                "name":room.name.chars().take(160).collect::<String>()
            });
            if room.highlight && room.highlight_radius.is_finite() && room.highlight_radius > 0. {
                let rgba = |c: mud_core::Color| format!("{}{:02x}", c.hex_rgb(), c.a);
                point["highlight"] = json!([
                    room.highlight_radius.min(10.),
                    rgba(room.highlight_color),
                    rgba(room.highlight_color2)
                ]);
            }
            // Exit editing can be disabled or blocked by metadata. Keep
            // unexplored directions visible independently of edit permissions.
            if !room.exit_stubs().is_empty() {
                let stubs: Vec<_> = (DIR_NORTH..=DIR_OUT)
                    .filter(|&dir| room.has_exit_stub(dir) && !room.has_exit(dir))
                    .filter_map(|dir| {
                        let name = mud_core::map::dir_code_to_string(dir)?;
                        let (dx, dy, _) = mud_core::map::unit_vector(dir).unwrap_or_default();
                        Some((name, dx, dy))
                    })
                    .collect();
                point["stubs"] = json!(stubs);
            }
            // Draw transitions to other areas or floors without creating
            // off-screen hit targets or exposing hidden destinations.
            let mut transitions = Vec::new();
            let mut barriers = Vec::new();
            for dir in DIR_NORTH..=DIR_OUT {
                let target = db.room(room.exit(dir));
                if room.has_exit_stub(dir) || target.is_some_and(|dest| !dest.hidden) {
                    let key = dir_code_to_short_string(dir).unwrap();
                    let door = room.door(key);
                    let locked = room.has_exit_lock(dir);
                    if door != 0 || locked {
                        let (dx, dy, _) = mud_core::map::unit_vector(dir).unwrap_or_default();
                        barriers.push((mud_core::map::dir_code_to_string(dir), dx, dy, door, locked));
                    }
                }
                let Some(dest) = target else { continue };
                if dest.hidden || (dest.area() == room.area() && dest.z() == room.z()) {
                    continue;
                }
                let (dx, dy, _) = mud_core::map::unit_vector(dir).unwrap_or_default();
                let area = if dest.area() == room.area() {
                    None
                } else {
                    Some(
                        db.area_names()
                            .get(&dest.area())
                            .map(|s| s.chars().take(80).collect::<String>())
                            .unwrap_or_else(|| format!("Area {}", dest.area())),
                    )
                };
                transitions.push((mud_core::map::dir_code_to_string(dir), dx, dy, area, dest.z()));
            }
            if !barriers.is_empty() {
                point["barriers"] = json!(barriers);
            }
            if !transitions.is_empty() {
                point["transitions"] = json!(transitions);
            }
            if interactive && !room.hidden && !map.menu.hidden.contains("setExits") {
                let slots = crate::map_tools::exits(room);
                if slots.contains(&None) {
                    let reasons: Vec<_> = (DIR_NORTH..=DIR_OUT)
                        .map(|dir| crate::map_tools::protection(room, dir))
                        .collect();
                    point["exitProtection"] = json!(reasons);
                }
                point["exits"] = json!(slots);
            }
            if interactive && !map.menu.hidden.contains("configureRoom") {
                point["edit"] = json!(crate::map_tools::Fields::read(room));
            }
            if let Some(dir) = interactive.then(|| direction(player, room)).flatten() {
                point["direction"] = json!(dir);
            }
            rooms.push(point);
        }
        // A line represents adjacency only, not a guaranteed walking route.
        let exits = (DIR_NORTH..=DIR_OUT).map(|dir| room.exit(dir));
        for to in exits.chain(room.special_exits().values().copied()) {
            // Don't let dense special-exit graphs dominate the frame.
            if edges.len() >= 16_384 {
                truncated = true;
                break;
            }
            if to != id && ids.contains(&to) {
                edges.insert([id.min(to), id.max(to)]);
                directed.insert((id, to));
            }
        }
    }
    let paths = custom_paths(&visible, (!levels).then_some(&mut edges));
    // Custom paths supply their own arrow setting. For straight links
    // send only destination IDs, never special-exit commands.
    for (room, point) in visible.iter().zip(&mut rooms) {
        let id = room.id();
        if levels && !room.hidden {
            let doors: Vec<_> = (DIR_NORTH..=DIR_OUT)
                .filter_map(|dir| {
                    let to = room.exit(dir);
                    if !edges.contains(&[id.min(to), id.max(to)]) || db.room(to)?.hidden {
                        return None;
                    }
                    let door = room.door(dir_code_to_short_string(dir)?);
                    let locked = room.has_exit_lock(dir);
                    (door != 0 || locked).then(|| (to, mud_core::map::dir_code_to_string(dir), door, locked))
                })
                .collect();
            if !doors.is_empty() {
                point["doors"] = json!(doors);
            }
        }
        // A truncated graph can omit a return link. Don't guess its direction.
        if !truncated {
            let one_way: Vec<_> = directed
                .range((id, i32::MIN)..=(id, i32::MAX))
                .filter_map(|&(_, to)| {
                    (!directed.contains(&(to, id)) && edges.contains(&[id.min(to), id.max(to)])).then_some(to)
                })
                .collect();
            if !one_way.is_empty() {
                point["oneWay"] = json!(one_way);
            }
        }
    }
    (rooms, edges, paths)
}

/// Cells shared by all open secondary views, so zooming out in several of
/// them cannot make every console snapshot larger without limit.
const VIEW_CELLS: usize = 1600;

/// How far a secondary view reaches: further as it zooms out, never less
/// than the main map, and within its share of [`VIEW_CELLS`].
fn view_range(percent: f64, views: usize) -> i32 {
    let share = (VIEW_CELLS / views.max(1)).isqrt() as i32;
    let wanted = (4. * 100. / percent).ceil() as i32;
    wanted.min((share - 1) / 2).max(4)
}

/// The nearest level above or below that has a visible room, as the room to
/// centre on there: the one closest to where the view already is.
fn beyond(db: &RoomDB, from: &Room, up: bool) -> Option<i32> {
    let area = db.area(from.area())?;
    let at = (i64::from(from.x()), i64::from(from.y()));
    area.levels_beyond(from.z(), up).find_map(|z| nearest(db, area, z, at))
}

fn shown<'a>(db: &'a RoomDB, area: &'a Area, z: i32) -> impl Iterator<Item = &'a Room> + 'a {
    area.rooms_on_level(z)
        .filter_map(|id| db.room(id))
        .filter(|r| !r.hidden)
}

fn nearest(db: &RoomDB, area: &Area, z: i32, at: (i64, i64)) -> Option<i32> {
    let far = |r: &&Room| {
        let (dx, dy) = (i64::from(r.x()) - at.0, i64::from(r.y()) - at.1);
        (dx.saturating_mul(dx).saturating_add(dy.saturating_mul(dy)), r.id())
    };
    shown(db, area, z).min_by_key(far).map(Room::id)
}

/// Where a view goes when its area is chosen, as in Mudlet: the player's
/// room in the player's area, otherwise the middle of the same level, or of
/// the lowest level with the most rooms when that one is empty.
fn entrance(map: &Map, area: i32, z: Option<i32>) -> Option<i32> {
    let db = &map.rooms;
    let player = map.player_room.and_then(|id| db.room(id));
    if let Some(room) = player.filter(|r| r.area() == area && !r.hidden) {
        return Some(room.id());
    }
    let area = db.area(area)?;
    let z = z.filter(|&z| shown(db, area, z).next().is_some()).or_else(|| {
        area.levels()
            .map(|z| (shown(db, area, z).count(), std::cmp::Reverse(z)))
            .max()
            .map(|(_, z)| z.0)
    })?;
    let middle = |of: fn(&Room) -> i32| {
        let ends = shown(db, area, z).map(of).map(i64::from);
        let (low, high) = ends.fold((i64::MAX, i64::MIN), |(low, high), n| (low.min(n), high.max(n)));
        low.saturating_add(high) / 2
    };
    nearest(db, area, z, (middle(Room::x), middle(Room::y)))
}

/// The areas a secondary view can be switched to, in Mudlet's list order.
/// Areas with nothing to show are left out. Empty without an open view.
pub fn view_areas(session: &Session) -> Vec<(i32, String)> {
    let map = session.profile.map.borrow();
    if map.views.is_empty() || session.remote_echo {
        return Vec::new();
    }
    let db = &map.rooms;
    let visible = |id: i32| {
        db.area(id)
            .is_some_and(|area| area.rooms().iter().any(|&id| db.room(id).is_some_and(|r| !r.hidden)))
    };
    let show_default = session.profile.config.borrow().default_area_visible != Some(false);
    db.areas_in_list_order(show_default)
        .into_iter()
        .map(|entry| entry.area_id)
        .filter(|&id| visible(id))
        .take(4096)
        .map(|id| (id, db.area_names()[&id].chars().take(80).collect()))
        .collect()
}

/// Secondary views have independent centres, including when the player
/// position is unknown. Keep commands and editing tools on the primary view.
pub fn secondary(session: &Session, frame: &mut crate::map_images::Frame<'_>) -> Vec<Value> {
    let map = session.profile.map.borrow();
    let windows = session.profile.windows.borrow();
    map.views
        .iter()
        .map(|(id, view)| {
            let center = view.room(&map.rooms);
            let area = center.map_or(view.area, |r| r.area());
            let name = map.rooms.area_names().get(&area).map_or("", String::as_str);
            let chart = center.map(|room| {
                let zoom = percent(view.zoom);
                let range = view_range(zoom, map.views.len());
                let (mut rooms, edges, lines) = geometry(&map, room, false, Extent::Flat(range));
                let labels = nearby_labels(&map.rooms, room, Extent::Flat(range), frame);
                if let Some(player) = map.player_room {
                    for point in rooms.iter_mut().filter(|r| r["id"] == player) {
                        point["player"] = json!(true);
                    }
                }
                json!({
                    "title":format!("Map view {id}"),"z":room.z(),"areaId":area,
                    "area":name.chars().take(160).collect::<String>(),
                    "zoom":zoom,"range":range,
                    "above":beyond(&map.rooms, room, true).is_some(),
                    "below":beyond(&map.rooms, room, false).is_some(),
                    "background":windows.map_background.map(|c|format!("{}{:02x}",c.hex_rgb(),c.a)),
                    "exitColor":windows.map_exits.map(|c|c.hex_rgb()),"marker":marker(&map),
                    "rooms":rooms,"edges":edges,"customLines":lines,"labels":labels,"info":[],"selected":[]
                })
            });
            json!({"id":id,"generation":map.rooms.map_generation(),"chart":chart})
        })
        .collect()
}

/// Pointer coordinates are map units relative to the location shown when
/// the event was emitted. Selection never invokes aliases or sends commands.
pub fn point(
    session: &Session,
    generation: u32,
    from: i32,
    position: Option<[f64; 2]>,
    toggle: Option<i32>,
    clear: bool,
) {
    let map = session.profile.map.borrow();
    if session.remote_echo || map.player_room != Some(from) || map.rooms.map_generation() != generation {
        return;
    }
    let Some(here) = map.rooms.room(from) else {
        return;
    };
    let mut windows = session.profile.windows.borrow_mut();
    windows.sync_map_view(&map);
    if clear {
        windows.map_selection.clear();
    }
    let Some([dx, dy]) = position else {
        windows.map_mouse = None;
        return;
    };
    if !(dx.abs() <= 64. && dy.abs() <= 64.) {
        return;
    }
    let x = f64::from(here.x()) + dx;
    let y = f64::from(here.y()) + dy;
    windows.map_mouse = Some((x, y, here.z()));
    let Some(id) = toggle else {
        return;
    };
    let Some(room) = map.rooms.room(id) else {
        return;
    };
    if room.hidden
        || room.area() != here.area()
        || room.z() != here.z()
        || room.x().abs_diff(here.x()) > 4
        || room.y().abs_diff(here.y()) > 4
        || (f64::from(room.x()) - x).abs() > 0.3
        || (f64::from(room.y()) - y).abs() > 0.3
    {
        return;
    }
    if !windows.map_selection.remove(&id) && windows.map_selection.len() < 81 {
        windows.map_selection.insert(id);
    }
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CameraAction {
    In,
    Out,
    Reset,
    Player,
    Above,
    Below,
    /// Close the view, like `closeMapView`.
    Close,
    Area(i32),
}

fn percent(units: f64) -> f64 {
    (mud_core::map::DEFAULT_XY_ZOOM * 100. / units).clamp(25., 400.)
}

/// Share camera state with Lua. Re-evaluate the current zoom for queued
/// clicks and never invoke player movement or a package callback.
pub fn adjust_view(session: &Session, generation: u32, id: i32, action: CameraAction) {
    let mut map = session.profile.map.borrow_mut();
    if session.remote_echo || map.rooms.map_generation() != generation {
        return;
    }
    let player = map
        .player_room
        .and_then(|room| map.rooms.room(room))
        .filter(|r| !r.hidden)
        .map(|r| (r.id(), r.area()));
    let Some(view) = map.views.get(&id) else { return };
    let shown = view.room(&map.rooms);
    let target = match action {
        CameraAction::Above => shown.and_then(|room| beyond(&map.rooms, room, true)),
        CameraAction::Below => shown.and_then(|room| beyond(&map.rooms, room, false)),
        CameraAction::Area(area) => entrance(&map, area, shown.map(Room::z)),
        _ => None,
    };
    let area_zoom = match action {
        CameraAction::Area(area) => map.rooms.get_2d_map_zoom(area),
        _ => view.zoom,
    };
    let Some(view) = map.views.get_mut(&id) else { return };
    let scale = mud_core::map::DEFAULT_XY_ZOOM;
    match action {
        CameraAction::Player => {
            if let Some((room, area)) = player {
                view.center = Some(room);
                view.area = area;
            }
        }
        CameraAction::Above | CameraAction::Below => {
            if target.is_some() {
                view.center = target;
            }
        }
        CameraAction::Area(area) => {
            if target.is_some() {
                *view = MapView {
                    area,
                    center: target,
                    zoom: area_zoom,
                };
            }
        }
        CameraAction::Close => {
            map.views.remove(&id);
        }
        CameraAction::Reset => view.zoom = scale,
        CameraAction::In | CameraAction::Out => {
            let delta = if matches!(action, CameraAction::In) { 25. } else { -25. };
            view.zoom = scale * 100. / (percent(view.zoom) + delta).clamp(25., 400.);
        }
    }
}

/// A queued zoom gesture must never affect a different area after movement.
pub fn zoom(session: &Session, area: i32, percent: u16) {
    if !(100..=250).contains(&percent) {
        return;
    }
    let mut map = session.profile.map.borrow_mut();
    if map
        .player_room
        .and_then(|id| map.rooms.room(id))
        .is_some_and(|room| room.area() == area)
    {
        if map.embedded_zoom.map(|(id, _)| id) != Some(area) {
            map.embedded_zoom = Some((area, map.rooms.get_2d_map_zoom(area)));
        }
        map.rooms
            .set_2d_map_zoom(area, mud_core::map::DEFAULT_XY_ZOOM * 100.0 / f64::from(percent));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn the_sidebar_scene_carries_art_for_its_own_rooms_only() {
        let s = Session::new("island", "home".as_ref()).unwrap();
        s.lua
            .load(
                r#"
            area=addAreaName("Island") other=addAreaName("Sea")
            for i=1,4 do addRoom(i,area) end
            setRoomCoordinates(2,1,0,0) setRoomCoordinates(3,60,0,0) setRoomCoordinates(4,2,0,0)
            addRoom(5,other)
            setExit(1,2,"e") setExit(2,3,"e") setExit(2,4,"e")
            centerview(1)
            assert(setConfig("show3dMapView",true))
        "#,
            )
            .exec()
            .unwrap();
        let plain = map(&s)["perspective"].clone();
        assert!(plain["rooms"].as_array().unwrap().len() >= 3);
        for key in ["looks", "models", "areaLook"] {
            assert!(plain.get(key).is_none(), "{key} without any art");
        }
        s.lua
            .load(
                r#"
            assert(setRoomLook(2,{shape="cone"}))
            assert(setRoomModel(1,"Pack/hut.glb",{scale=2}))
            assert(setAreaLook(area,{fog=0.5}))
            for _,id in ipairs{3,4,5} do
                assert(setRoomLook(id,{shape="sphere"}))
                assert(setRoomModel(id,"Pack/private.glb"))
            end
            assert(setAreaLook(other,{fog=0.9}))
        "#,
            )
            .exec()
            .unwrap();
        s.profile.map.borrow_mut().rooms.room_mut(4).unwrap().hidden = true;
        let scene = map(&s)["perspective"].clone();
        assert_eq!(scene["looks"], json!({"2": {"shape": "cone"}}));
        assert_eq!(
            scene["models"],
            json!({"1": {"path": "home/Pack/hut.glb", "scale": 2.0, "rotation": 0.0}})
        );
        assert_eq!(scene["areaLook"], json!({"fog": 0.5}));
        assert!(!scene.to_string().contains("private"));
    }

    #[test]
    fn unexplored_exits_survive_read_only_views_until_linked() {
        let s = Session::new("test", Path::new(".")).unwrap();
        s.lua
            .load(
                r#"
            local area = addAreaName("Cave")
            addRoom(1,area); centerview(1)
            setExitStub(1,"e",true)
            setExitStub(1,"nw",true)
            setExitStub(1,"down",true)
        "#,
            )
            .exec()
            .unwrap();
        {
            let m = s.profile.map.borrow();
            for interactive in [false, true] {
                let (rooms, edges, _) = geometry(&m, m.rooms.room(1).unwrap(), interactive, NEARBY);
                assert_eq!(
                    rooms[0]["stubs"],
                    json!([["northwest", -1, -1], ["east", 1, 0], ["down", 0, 0]])
                );
                assert!(edges.is_empty());
                assert!(rooms[0].get("direction").is_none());
            }
        }
        s.lua
            .load(
                r#"
            addRoom(2,getRoomArea(1)); setRoomCoordinates(2,1,0,0)
            setExit(1,2,"e")
        "#,
            )
            .exec()
            .unwrap();
        let view = map(&s);
        assert_eq!(
            view["rooms"][0]["stubs"],
            json!([["northwest", -1, -1], ["down", 0, 0]])
        );
        assert_eq!(view["edges"], json!([[1, 2]]));
        assert_eq!(view["rooms"][0]["oneWay"], json!([2]));
        s.lua.load("addSpecialExit(2,1,'return by ferry')").exec().unwrap();
        let linked = map(&s);
        assert!(linked["rooms"][0].get("oneWay").is_none());
        assert!(!linked.to_string().contains("return by ferry"));
    }

    #[test]
    fn highlight_and_door_state_follow_lua_without_exposing_special_commands() {
        let s = Session::new("test", Path::new(".")).unwrap();
        s.lua
            .load(
                r#"
            local a=addAreaName("Pier")
            addRoom(1,a);addRoom(2,a);centerview(1)
            setRoomCoordinates(2,1,0,0);setExit(1,2,"e")
            addSpecialExit(1,2,"secret command")
            setDoor(1,"secret command",3)
            assert(setDoor(1,"e",2))
            assert(setConfig("show3dMapView",true))
            assert(highlightRoom(1,255,32,192,10,20,30,1.5,240,0))
            assert(createMapView())
        "#,
            )
            .exec()
            .unwrap();
        let state = map(&s);
        let here = &state["rooms"][0];
        assert_eq!(here["highlight"], json!([1.5, "#ff20c0f0", "#0a141e00"]));
        assert_eq!(here["barriers"], json!([["east", 1, 0, 2, false]]));
        let home = &state["perspective"]["rooms"][0];
        assert_eq!(home["doors"], json!([[2, "east", 2, false]]));
        assert_eq!(home["oneWay"], json!([2]));
        assert!(!state.to_string().contains("secret command"));
        assert!(step(&s, 1, 2, "e").is_none());
        let images = crate::map_images::Images::default();
        let views = secondary(&s, &mut images.frame());
        let remote = &views[0]["chart"]["rooms"][0];
        assert_eq!(remote["highlight"], here["highlight"]);
        assert_eq!(remote["barriers"], here["barriers"]);
        s.lua
            .load("setDoor(1,'e',1); lockExit(1,'e',true); unHighlightRoom(1)")
            .exec()
            .unwrap();
        let state = map(&s);
        assert!(state["rooms"][0].get("highlight").is_none());
        assert_eq!(state["rooms"][0]["barriers"], json!([["east", 1, 0, 1, true]]));
        assert_eq!(state["perspective"]["rooms"][0]["doors"], json!([[2, "east", 1, true]]));
        s.lua.load("setExit(2,1,'w')").exec().unwrap();
        assert!(map(&s)["perspective"]["rooms"][0].get("oneWay").is_none());
        assert!(step(&s, 1, 2, "e").is_none());
        s.lua.load("lockExit(1,'e',false);setDoor(1,'e',0)").exec().unwrap();
        assert!(map(&s)["rooms"][0].get("barriers").is_none());
        assert_eq!(step(&s, 1, 2, "e"), Some("e"));
    }

    #[test]
    fn transitions_do_not_offer_steps_or_leak_hidden_destinations() {
        let s = Session::new("test", Path::new(".")).unwrap();
        s.lua
            .load(
                r#"
            local a,b=addAreaName("Coast"),addAreaName("Market")
            addRoom(1,a);addRoom(2,b);addRoom(3,a);centerview(1)
            setRoomCoordinates(3,0,0,1)
            setExit(1,2,"e");setExit(1,3,"up")
        "#,
            )
            .exec()
            .unwrap();
        let state = map(&s);
        assert_eq!(
            state["rooms"][0]["transitions"],
            json!([["east", 1, 0, "Market", 0], ["up", 0, 0, null, 1]])
        );
        assert_eq!(state["edges"], json!([]));
        assert!(step(&s, 1, 2, "e").is_none());
        s.profile.map.borrow_mut().rooms.room_mut(2).unwrap().hidden = true;
        assert_eq!(map(&s)["rooms"][0]["transitions"], json!([["up", 0, 0, null, 1]]));
    }

    #[test]
    fn custom_paths_replace_straight_edges_only_when_visible_and_complete() {
        let s = Session::new("test", Path::new(".")).unwrap();
        s.lua
            .load(
                r#"
            local a=addAreaName("Coast")
            for i=1,4 do addRoom(i,a) end
            centerview(1)
            setRoomCoordinates(2,2,0,0)
            setRoomCoordinates(3,0,1,0)
            setRoomCoordinates(4,1,1,1)
            setExit(1,2,"e");setExit(2,1,"w")
            setExit(1,3,"n");setExit(1,4,"up")
            assert(addCustomLine(1,{{1,1.5,0},{2,0,0}},"e","dash dot line",{10,20,30},true))
            assert(addCustomLine(1,{{70,0,0}},"n","dot line",{10,20,30},false))
            assert(addCustomLine(1,4,"up","dot line",{10,20,30},false))
        "#,
            )
            .exec()
            .unwrap();
        let result = map(&s);
        assert_eq!(result["edges"], json!([[1, 3]]));
        assert_eq!(result["rooms"][0]["oneWay"], json!([3]));
        s.lua.load("assert(createMapView())").exec().unwrap();
        let images = crate::map_images::Images::default();
        let views = secondary(&s, &mut images.frame());
        let chart = &views[0]["chart"];
        assert_eq!(chart["customLines"], result["customLines"]);
        assert_eq!(chart["edges"], result["edges"]);
        assert!(chart["rooms"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r.get("direction").is_none() && r.get("edit").is_none()));
        assert_eq!(
            result["customLines"],
            json!([{"points":[[0.,0.],[1.,1.5],[2.,0.]],"style":"dashDot",
            "color":"#0a141e","alpha":255,"arrow":true,"atRoom":true}])
        );
        s.profile.map.borrow_mut().rooms.room_mut(2).unwrap().hidden = true;
        assert_eq!(map(&s)["customLines"], json!([]));
    }

    #[test]
    fn local_maps_bound_the_scene_in_a_dense_fourteen_thousand_room_area() {
        let s = Session::new("test", Path::new(".")).unwrap();
        let id = |x, y, z| 1 + x + 40 * (y + 50 * z);
        {
            let mut world = s.profile.map.borrow_mut();
            let db = &mut world.rooms;
            let area = db.add_area_named("Dense city");
            for z in 0..7 {
                for y in 0..50 {
                    for x in 0..40 {
                        let room = id(x, y, z);
                        assert!(db.add_room(room));
                        assert!(db.set_room_coordinates(room, x, y, z));
                        assert!(db.set_room_area(room, area));
                        if y > 0 {
                            assert!(db.set_exit(room, id(x, y - 1, z), DIR_NORTH));
                        }
                    }
                }
            }
            assert_eq!(db.room_count(), 14_000);
            world.player_room = Some(id(20, 25, 3));
        }
        s.lua
            .load(r#"assert(setConfig("show3dMapView",true)); assert(setMapPerspective(5000,45,270))"#)
            .exec()
            .unwrap();
        let chart = map(&s);
        assert_eq!(chart["rooms"].as_array().unwrap().len(), 9 * 9);
        let scene = &chart["perspective"];
        assert_eq!(scene["rooms"].as_array().unwrap().len(), 17 * 17 * 5);
        assert_eq!(scene["edges"].as_array().unwrap().len(), 17 * 16 * 5);
        // Recenter on the opposite corner without unloading the rest of the area.
        s.profile.map.borrow_mut().player_room = Some(14_000);
        let corner = map(&s);
        assert_eq!(corner["perspective"]["rooms"][0]["id"], 14_000);
        assert_eq!(corner["perspective"]["rooms"].as_array().unwrap().len(), 9 * 9 * 3);
        assert_eq!(s.profile.map.borrow().rooms.room_count(), 14_000);
    }

    #[test]
    fn perspective_distance_expands_the_scene_but_never_movement() {
        let s = Session::new("test", Path::new(".")).unwrap();
        s.lua
            .load(
                r#"
            a=addAreaName("Cliffs")
            for i=1,6 do addRoom(i,a) end
            setRoomCoordinates(2,8,0,0);setRoomCoordinates(3,0,-8,-2)
            setRoomCoordinates(4,0,0,3);setRoomCoordinates(5,0,9,0)
            setRoomCoordinates(6,-8,8,2);setExit(1,2,"e");centerview(1)
            assert(setConfig("show3dMapView",true))
            assert(setMapPerspective(1,45,270))
        "#,
            )
            .exec()
            .unwrap();
        assert_eq!(map(&s)["perspective"]["rooms"].as_array().unwrap().len(), 1);
        for distance in [2, 5000] {
            s.lua
                .load(format!("assert(setMapPerspective({distance},45,270))"))
                .exec()
                .unwrap();
            let chart = map(&s);
            assert_eq!(chart["rooms"].as_array().unwrap().len(), 1);
            assert_eq!(chart["perspective"]["rooms"].as_array().unwrap().len(), 4);
            assert_eq!(chart["perspective"]["edges"], json!([[1, 2]]));
            assert_eq!(step(&s, 1, 2, "e"), None);
        }
    }

    #[test]
    fn live_terrain_requires_a_matching_negotiated_room_and_preserves_kits() {
        let home = tempfile::tempdir().unwrap();
        let mut s = Session::new("test", home.path()).unwrap();
        crate::room_sources::register(&s, home.path()).unwrap();
        s.connect("localhost", 23);
        s.lua
            .load(r#"addRoom(42); centerview(42); setRoomEnv(42,301); assert(setConfig("show3dMapView",true))"#)
            .exec()
            .unwrap();
        let send = |s: &mut Session, body: &str| {
            s.receive(&[b"\xff\xfa\xc9Room.Info ".as_slice(), body.as_bytes(), b"\xff\xf0"].concat())
                .unwrap();
        };
        let live = |s: &Session| map(s)["perspective"]["liveTerrain"].clone();
        let save = |s: &Session, revision: u32, choices: Value| {
            let r: crate::room_sources::Request = serde_json::from_value(
                json!({"generation":4,"sources":{"revision":revision,"liveTerrain":true,"choices":choices}}),
            )
            .unwrap();
            assert!(r.apply(s, 4));
        };
        s.receive(b"\xff\xfb\xc9").unwrap();
        send(&mut s, r#"{"id":42,"terrain":"Ocean"}"#);
        assert!(live(&s).is_null());
        save(&s, 0, json!({}));
        assert_eq!(live(&s), json!({"id":42,"kit":"water"}));
        send(&mut s, r#"{"id":43,"terrain":"road"}"#);
        assert!(live(&s).is_null());
        send(&mut s, r#"{"id":42,"num":43,"terrain":"Forest"}"#);
        assert!(live(&s).is_null());
        save(&s, 1, json!({"Room ID":"GMCP · Room.Info.id"}));
        assert_eq!(live(&s)["kit"], "forest");
        send(&mut s, r#"{"num":42,"terrain":"plain"}"#);
        assert!(live(&s).is_null());
        send(&mut s, r#"{"id":42,"terrain":302}"#);
        assert!(live(&s).is_null());
        s.lua.load(r#"setMapEnvironmentKit(302,"road")"#).exec().unwrap();
        assert_eq!(live(&s)["kit"], "road");
        s.lua.load(r#"setMapEnvironmentKit(301,"building")"#).exec().unwrap();
        assert!(live(&s).is_null());
        assert_eq!(map(&s)["perspective"]["rooms"][0]["kit"], "building");
        s.lua.load(r#"setMapEnvironmentKit(301,"")"#).exec().unwrap();
        assert_eq!(live(&s)["kit"], "road");
        s.receive(b"\xff\xfc\xc9").unwrap();
        assert!(live(&s).is_null());
        assert_eq!(s.profile.map.borrow().rooms.room(42).unwrap().environment, 301);
    }

    #[test]
    fn perspective_has_the_custom_lines_and_labels_of_the_floors_it_shows() {
        let s = Session::new("test", Path::new(".")).unwrap();
        s.lua
            .load(
                r#"
            a=addAreaName("Pier"); b=addAreaName("Elsewhere")
            for i=1,3 do addRoom(i,a) end
            setRoomCoordinates(2,2,0,0); setRoomCoordinates(3,0,0,1)
            setExit(1,2,"east"); setExit(2,1,"west"); setExit(1,3,"up")
            centerview(1)
            assert(addCustomLine(1,{{1,1.5,0},{2,0,0}},"e","dash line",{255,0,0},true))
            assert(addCustomLine(1,{{0,1,0},{0,0,0}},"up","dot line",{0,255,0},false))
            local function label(area,text,x,y,z)
                createMapLabel(area,text,x,y,z,1,2,3,4,5,6,30,12,true,true)
            end
            label(a,"here",1,-1,0); label(a,"above",1,-1,1); label(a,"too high",1,-1,3)
            label(a,"too far",40,0,0); label(b,"other area",0,0,0)
        "#,
            )
            .exec()
            .unwrap();
        assert!(map(&s)["perspective"].is_null());
        s.lua
            .load(r#"assert(setConfig("show3dMapView",true)); assert(setMapPerspective(1.5,45,270))"#)
            .exec()
            .unwrap();
        let chart = map(&s);
        let scene = &chart["perspective"];
        // The straight links stay in the list, for the terrain view and the marks on exits.
        assert_eq!(scene["edges"], json!([[1, 2], [1, 3]]));
        assert_eq!(
            scene["lines"],
            json!([
                {"from":1,"to":2,"points":[[0.,0.],[1.,1.5],[2.,0.]],"color":"#ff0000","alpha":255,
                 "style":"dash","arrow":true,"atRoom":true},
                {"from":1,"to":3,"points":[[0.,0.],[0.,1.],[0.,0.]],"color":"#00ff00","alpha":255,
                 "style":"dot","arrow":false,"atRoom":false}
            ])
        );
        let signs = |labels: &Value| -> Vec<_> {
            let mut found: Vec<_> = labels
                .as_array()
                .unwrap()
                .iter()
                .map(|l| (l["text"].as_str().unwrap().to_owned(), l["z"].as_i64()))
                .collect();
            found.sort();
            found
        };
        assert_eq!(
            signs(&scene["labels"]),
            [("above".into(), Some(1)), ("here".into(), Some(0))]
        );
        // The 2D map has one floor and no use for z, from or to.
        assert_eq!(signs(&chart["labels"]), [("here".into(), None)]);
        assert_eq!(chart["edges"], json!([]));
        assert_eq!(chart["customLines"].as_array().unwrap().len(), 1);
        assert!(chart["customLines"][0].get("from").is_none());
    }

    #[test]
    fn perspective_projects_adjacent_floors_and_obeys_grid_mode() {
        let s = Session::new("test", Path::new(".")).unwrap();
        s.lua
            .load(
                r#"
            a=addAreaName("Pier")
            addRoom(1,a); addRoom(2,a); addRoom(3,a); addRoom(4)
            setRoomCoordinates(2,0,0,1); setRoomCoordinates(3,0,0,-3)
            setExit(1,2,"up"); centerview(1)
            setRoomEnv(1,301); setRoomEnv(2,302)
            setMapEnvironmentKit(301,"road"); setCustomEnvColor(302,0,120,255)
            assert(not setMapPerspective(1,10,30))
            assert(setConfig("show3dMapView",true))
            assert(setMapPerspective(2,45,270))
            assert(shiftMapPerspective(10,120,-10))
            assert(not setMapPerspective(0/0,0,0))
            assert(setDefaultAreaVisible(false))
        "#,
            )
            .exec()
            .unwrap();
        let chart = map(&s);
        assert_eq!(chart["rooms"].as_array().unwrap().len(), 1);
        let scene = &chart["perspective"];
        assert_eq!(scene["rooms"].as_array().unwrap().len(), 2);
        assert_eq!(scene["edges"], json!([[1, 2]]));
        assert_eq!(scene["tiles"], false);
        assert_eq!(scene["rooms"][0]["environment"], 301);
        s.lua
            .load(r#"assert(setConfig("mistTerrainTiles",true))"#)
            .exec()
            .unwrap();
        assert_eq!(map(&s)["perspective"]["tiles"], true);
        assert_eq!(scene["rooms"][0]["kit"], "road");
        assert_eq!(scene["rooms"][1]["kit"], "water");
        assert_eq!(scene["camera"], json!([2., 35., 30., 350.]));
        assert_eq!(crate::area_graph::browse(&s, None, 0)["graph"]["total"], 1);
        s.lua
            .load(
                r#"
            assert(setDefaultAreaVisible(true))
            assert(setGridMode(a,true))
            assert(not setMapPerspective(3,45,270))
            assert(not shiftMapPerspective(30,0,0))
        "#,
            )
            .exec()
            .unwrap();
        assert_eq!(crate::area_graph::browse(&s, None, 0)["graph"]["total"], 2);
        assert_eq!(map(&s)["perspective"]["camera"], json!([3., 0., 270., 0.]));
        s.lua.load("setConfig('show3dMapView',false)").exec().unwrap();
        assert!(map(&s)["perspective"].is_null());
    }

    #[test]
    fn secondary_camera_controls_are_bounded_and_isolated() {
        let mut s = Session::new("test", Path::new(".")).unwrap();
        s.lua
            .load(
                r#"
            local a,b = addAreaName("Coast"),addAreaName("Dunes")
            addRoom(1,a); addRoom(2,b); centerview(1)
            assert(createMapView(b)==1 and createMapView(b)==2)
        "#,
            )
            .exec()
            .unwrap();
        let generation = s.profile.map.borrow().rooms.map_generation();
        adjust_view(&s, generation.wrapping_add(1), 1, CameraAction::Player);
        s.mark_remote_echo(true);
        adjust_view(&s, generation, 1, CameraAction::Player);
        adjust_view(&s, generation, 1, CameraAction::In);
        s.lua
            .load("assert(getMapViewInfo(1).centeredRoomId == 2 and getMapZoom(0,1)==20)")
            .exec()
            .unwrap();
        s.mark_remote_echo(false);
        for _ in 0..20 {
            adjust_view(&s, generation, 1, CameraAction::In);
        }
        s.lua.load("assert(getMapZoom(0,1)==5)").exec().unwrap();
        for _ in 0..20 {
            adjust_view(&s, generation, 1, CameraAction::Out);
        }
        adjust_view(&s, generation, 1, CameraAction::Player);
        s.lua
            .load(
                r#"
            assert(getMapViewInfo(1).centeredRoomId == 1 and getMapZoom(0,1)==80)
            assert(getMapZoom(0,2)==20 and getMapViewInfo(2).centeredRoomId == 2)
            assert(getPlayerRoom()==1 and getMapZoom()==20)
        "#,
            )
            .exec()
            .unwrap();
        adjust_view(&s, generation, 1, CameraAction::Reset);
        s.lua
            .load("assert(getMapZoom(0,1)==20 and closeMapView(1))")
            .exec()
            .unwrap();
        adjust_view(&s, generation, 1, CameraAction::In);
        s.lua.load("assert(not getMapViewInfo(1))").exec().unwrap();
        adjust_view(&s, generation.wrapping_add(1), 2, CameraAction::Close);
        s.mark_remote_echo(true);
        adjust_view(&s, generation, 2, CameraAction::Close);
        s.mark_remote_echo(false);
        s.lua
            .load("assert(createMapView()==3 and getMapViewInfo(2))")
            .exec()
            .unwrap();
        adjust_view(&s, generation, 2, CameraAction::Close);
        s.lua
            .load("assert(not getMapViewInfo(2) and getMapViewInfo(3))")
            .exec()
            .unwrap();
    }

    fn view(session: &Session, index: usize) -> Value {
        let images = crate::map_images::Images::default();
        let views = secondary(session, &mut images.frame());
        views[index]["chart"].clone()
    }

    fn center(chart: &Value) -> i64 {
        let rooms = chart["rooms"].as_array().unwrap();
        rooms.iter().find(|r| r["current"] == true).unwrap()["id"]
            .as_i64()
            .unwrap()
    }

    #[test]
    fn a_secondary_view_reaches_further_as_it_zooms_out() {
        for (percent, views, range) in [
            (400., 1, 4),
            (100., 1, 4),
            (50., 1, 8),
            (25., 1, 16),
            (25., 2, 13),
            (25., 8, 6),
            (100., 8, 4),
        ] {
            assert_eq!(view_range(percent, views), range, "{percent}% in {views} views");
        }
        let s = Session::new("test", Path::new(".")).unwrap();
        s.lua
            .load(
                r#"
            local a=addAreaName("Coast")
            for id,x in pairs({[1]=0,[2]=4,[3]=5,[4]=16,[5]=17}) do
                addRoom(id,a) setRoomCoordinates(id,x,0,0)
            end
            centerview(1)
            createMapLabel(a,"Far",15,0,0,255,255,255,0,0,0)
            assert(createMapView(a)==1)
        "#,
            )
            .exec()
            .unwrap();
        let ids = |chart: &Value| -> Vec<i64> {
            let mut ids: Vec<_> = chart["rooms"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| r["id"].as_i64().unwrap())
                .collect();
            ids.sort();
            ids
        };
        let near = view(&s, 0);
        assert_eq!((ids(&near), &near["range"]), (vec![1, 2], &json!(4)));
        assert_eq!(near["labels"], json!([]));
        s.lua.load("assert(setMapZoom(80,0,1))").exec().unwrap();
        let far = view(&s, 0);
        assert_eq!((ids(&far), &far["range"]), (vec![1, 2, 3, 4], &json!(16)));
        assert_eq!(far["labels"].as_array().unwrap().len(), 1);
        // The main map keeps its own reach.
        assert_eq!(ids(&map(&s)), [1, 2]);
    }

    #[test]
    fn secondary_floor_buttons_go_to_the_nearest_visible_level() {
        let s = Session::new("test", Path::new(".")).unwrap();
        s.lua
            .load(
                r#"
            local a=addAreaName("Tower")
            for id,at in pairs({[1]={0,0,0},[2]={0,0,1},[3]={9,0,4},[4]={2,0,4},[5]={0,0,-3}}) do
                addRoom(id,a) setRoomCoordinates(id,unpack(at))
            end
            centerview(5)
            assert(createMapView(a)==1 and centerview(1,1))
        "#,
            )
            .exec()
            .unwrap();
        s.profile.map.borrow_mut().rooms.room_mut(2).unwrap().hidden = true;
        let generation = s.profile.map.borrow().rooms.map_generation();
        let ends = |chart: &Value| (chart["above"] == true, chart["below"] == true);
        assert_eq!(ends(&view(&s, 0)), (true, true));
        adjust_view(&s, generation, 1, CameraAction::Above);
        let top = view(&s, 0);
        assert_eq!((center(&top), ends(&top)), (4, (false, true)));
        adjust_view(&s, generation, 1, CameraAction::Above);
        assert_eq!(center(&view(&s, 0)), 4);
        adjust_view(&s, generation, 1, CameraAction::Below);
        assert_eq!(center(&view(&s, 0)), 1);
        adjust_view(&s, generation, 1, CameraAction::Below);
        let bottom = view(&s, 0);
        assert_eq!((center(&bottom), ends(&bottom)), (5, (true, false)));
        assert_eq!(s.profile.map.borrow().player_room, Some(5));
    }

    #[test]
    fn a_secondary_view_switches_area_and_marks_the_player() {
        let mut s = Session::new("test", Path::new(".")).unwrap();
        s.lua
            .load(
                r#"
            coast,dunes=addAreaName("Coast"),addAreaName("dunes")
            empty,secret=addAreaName("Empty"),addAreaName("Secret")
            local function room(id,area,x,z) addRoom(id,area) setRoomCoordinates(id,x,0,z) end
            room(1,coast,0,0) room(2,coast,1,0) room(3,coast,0,7)
            room(10,dunes,0,5) room(11,dunes,4,5) room(12,dunes,9,5) room(13,dunes,0,2)
            room(20,secret,0,0)
            assert(setMapZoom(40,dunes))
            centerview(2)
        "#,
            )
            .exec()
            .unwrap();
        s.profile.map.borrow_mut().rooms.room_mut(20).unwrap().hidden = true;
        assert!(view_areas(&s).is_empty(), "no list without a view");
        s.lua
            .load("assert(createMapView(coast)==1 and centerview(1,1))")
            .exec()
            .unwrap();
        let number = |name: &str| s.lua.globals().get::<i32>(name).unwrap();
        let (coast, dunes, empty) = (number("coast"), number("dunes"), number("empty"));
        assert_eq!(view_areas(&s), [(coast, "Coast".into()), (dunes, "dunes".into())]);
        let marked = |chart: &Value| -> Vec<i64> {
            let rooms = chart["rooms"].as_array().unwrap();
            let own = rooms.iter().filter(|r| r["player"] == true);
            own.map(|r| r["id"].as_i64().unwrap()).collect()
        };
        assert_eq!(marked(&view(&s, 0)), [2]);
        let generation = s.profile.map.borrow().rooms.map_generation();
        // Nothing on level 0 there, so the level with the most rooms.
        adjust_view(&s, generation, 1, CameraAction::Area(dunes));
        let chart = view(&s, 0);
        assert_eq!((center(&chart), &chart["zoom"]), (11, &json!(50.)));
        assert!(marked(&chart).is_empty());
        for nowhere in [empty, 99_999] {
            adjust_view(&s, generation, 1, CameraAction::Area(nowhere));
            assert_eq!(center(&view(&s, 0)), 11);
        }
        adjust_view(&s, generation, 1, CameraAction::Area(coast));
        assert_eq!(center(&view(&s, 0)), 2);
        // The level in view is kept when the other area has it.
        s.lua.load("centerview(12) assert(centerview(13,1))").exec().unwrap();
        s.lua.load("setRoomCoordinates(3,0,0,2)").exec().unwrap();
        adjust_view(&s, generation, 1, CameraAction::Area(coast));
        assert_eq!(center(&view(&s, 0)), 3);
        s.mark_remote_echo(true);
        adjust_view(&s, generation, 1, CameraAction::Area(dunes));
        assert!(view_areas(&s).is_empty());
        s.mark_remote_echo(false);
        assert_eq!(center(&view(&s, 0)), 3);
    }

    #[test]
    #[ignore = "timing only"]
    fn time_zoomed_out_secondary_views() {
        for views in [0, 1, 8] {
            let s = Session::new("test", Path::new(".")).unwrap();
            s.lua
                .load(
                    r#"
                local a=addAreaName("City")
                for y=0,59 do for x=0,59 do
                    local id=1+x+60*y
                    addRoom(id,a) setRoomCoordinates(id,x,y,0) setRoomName(id,"A street in the city")
                    if x>0 then setExit(id,id-1,"w") setExit(id-1,id,"e") end
                    if y>0 then setExit(id,id-60,"s") setExit(id-60,id,"n") end
                end end
                centerview(1830)
            "#,
                )
                .exec()
                .unwrap();
            for id in 1..=views {
                s.lua
                    .load(format!("createMapView() setMapZoom(80,0,{id})"))
                    .exec()
                    .unwrap();
            }
            let started = std::time::Instant::now();
            let mut bytes = 0;
            for _ in 0..20 {
                let images = crate::map_images::Images::default();
                bytes = json!([secondary(&s, &mut images.frame()), view_areas(&s)])
                    .to_string()
                    .len();
            }
            println!("{views} views: {:?} a snapshot, {bytes} bytes", started.elapsed() / 20);
        }
    }

    #[test]
    fn lua_and_sidebar_share_zoom_without_mutating_other_areas() {
        let s = Session::new("test", Path::new(".")).unwrap();
        s.lua
            .load(
                r#"
            a=addAreaName('Port')
            b=addAreaName('Island')
            addRoom(1,a)
            addRoom(2,b)
            centerview(1)
            assert(setMapZoom(10))
            assert(setMapBackgroundColor(1,2,3,64))
            assert(setMapRoomExitsColor(254,1,2))
        "#,
            )
            .exec()
            .unwrap();
        let chart = map(&s);
        assert_eq!(chart["zoom"], 200);
        assert_eq!(chart["background"], "#01020340");
        assert_eq!(chart["exitColor"], "#fe0102");
        let area = chart["areaId"].as_i64().unwrap() as i32;
        zoom(&s, area, 125);
        assert_eq!(map(&s)["embeddedZoom"], 200);
        s.lua
            .load("assert(getMapZoom()==16 and setMapZoom(16))")
            .exec()
            .unwrap();
        assert_eq!(map(&s)["embeddedZoom"], 125);
        s.lua.load("centerview(2)").exec().unwrap();
        zoom(&s, area, 250);
        s.lua
            .load("assert(getMapZoom(a)==16 and getMapZoom()==20)")
            .exec()
            .unwrap();
    }

    #[test]
    fn selection_checks_location_and_never_sends_a_command() {
        let s = Session::new("test", Path::new(".")).unwrap();
        s.lua
            .load("a=addAreaName('Port');addRoom(1,a);addRoom(2,a);setRoomCoordinates(2,1,0,0);centerview(1)")
            .exec()
            .unwrap();
        point(&s, 0, 1, Some([1., 0.]), Some(2), false);
        assert_eq!(map(&s)["selected"], json!([2]));
        point(&s, 0, 1, Some([0., 0.]), Some(2), false);
        point(&s, 1, 1, None, None, true);
        point(&s, 0, 2, None, None, true);
        s.lua
            .load("assert(getMapSelection().center==2 and getMapMousePosition()==0)")
            .exec()
            .unwrap();
        point(&s, 0, 1, None, None, false);
        s.lua
            .load("assert(not getMapMousePosition());assert(clearMapSelection())")
            .exec()
            .unwrap();
        assert!(s.profile.automation.borrow().outbox.is_empty());
    }

    #[test]
    fn only_nearby_rooms_on_this_floor_and_area_connect() {
        let session = Session::new("test", Path::new(".")).unwrap();
        assert!(map(&session).is_null());
        session
            .lua
            .load(
                r#"
            local a = addAreaName("Hall")
            for id=1,8 do assert(addRoom(id, a)) end
            centerview(2)
            setRoomName(2, "Bridge")
            setRoomChar(2, "⚓")
            setRoomEnv(2,300)
            setCustomEnvColor(300,34,85,115,200)
            setRoomCharColor(2,254,240,153)
            setRoomCoordinates(3, 4, -4, 0)
            setRoomCoordinates(4, 1, 0, 1)
            setRoomCoordinates(5, 0, 5, 0)
            setRoomCoordinates(6, 1, 0, 0)
            setRoomArea(6, addAreaName("Other"))
            setRoomCoordinates(7, 0, 1, 0)
            setRoomCoordinates(8, 4, -4, 0)
            setExit(2, 3, "e")
            setExit(3, 2, "w")
            setExit(2, 4, "up")
            setExit(2, 2, "in")
        "#,
            )
            .exec()
            .unwrap();
        session.profile.map.borrow_mut().rooms.room_mut(7).unwrap().hidden = true;
        let result = map(&session);
        assert_eq!(result["area"], "Hall");
        assert_eq!(result["rooms"].as_array().unwrap().len(), 2);
        assert_eq!(
            result["rooms"][0],
            json!({"id":2,"current":true,"x":0,"y":0,"name":"Bridge",
                "edit":{"environment":300,"locked":false,"name":"Bridge","symbol":"⚓","weight":1,"x":0,"y":0,"z":0},
                "exits":[-1,-1,-1,3,-1,-1,-1,-1,4,-1,2,-1],
                "transitions":[["up",0,0,null,1]],
                "environment":300, "color":"#225573", "alpha":200,
                "symbol":"⚓", "symbolColor":"#fef099", "up":true, "down":false})
        );
        assert_eq!(result["rooms"][1]["symbolColor"], "#ffffff");
        assert_eq!(result["edges"], json!([[2, 3]]));
        session.profile.map.borrow_mut().player_room = Some(999);
        assert!(map(&session).is_null());
    }

    #[test]
    fn steps_require_an_open_outgoing_exit_and_current_position() {
        let mut session = Session::new("test", Path::new(".")).unwrap();
        session
            .lua
            .load(
                r#"
            local area = addAreaName("Harbor")
            addRoom(1, area); addRoom(2, area)
            setRoomCoordinates(2, 1, 0, 0)
            setExit(1, 2, "e"); centerview(1)
        "#,
            )
            .exec()
            .unwrap();
        assert_eq!(map(&session)["rooms"][1]["direction"], "e");
        assert_eq!(step(&session, 1, 2, "e"), Some("e"));
        assert_eq!(step(&session, 1, 2, "w"), None);
        session.mark_remote_echo(true);
        assert_eq!(step(&session, 1, 2, "e"), None);
        session.mark_remote_echo(false);
        for change in [
            "setDoor(1,'e',2)",
            "setDoor(1,'e',1); lockExit(1,'e',true)",
            "lockExit(1,'e',false); lockRoom(2,true)",
            "lockRoom(2,false); centerview(2)",
        ] {
            session.lua.load(change).exec().unwrap();
            assert_eq!(step(&session, 1, 2, "e"), None, "{change}");
        }
        assert_eq!(step(&session, 2, 1, "w"), None);
    }

    #[test]
    fn coordinate_extremes_do_not_wrap() {
        let session = Session::new("test", Path::new(".")).unwrap();
        session
            .lua
            .load("addRoom(1); addRoom(2); centerview(1)")
            .exec()
            .unwrap();
        {
            let mut state = session.profile.map.borrow_mut();
            state.rooms.set_room_coordinates(1, i32::MIN, i32::MAX, 1);
            state.rooms.set_room_coordinates(2, i32::MAX, i32::MIN, 1);
        }
        assert_eq!(map(&session)["rooms"].as_array().unwrap().len(), 1);
    }
}
