// Ported from Mudlet src/TLuaInterpreterMapper.cpp (setMapPerspective,
// getMapSelection) at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2013-2022, 2025 by Stephen Lyons,
// 2014-2017 by Ahmed Charles, 2016 by Eric Wallace, 2016 by Chris Leacy,
// 2016-2018 by Ian Adkins, 2017 by Chris Reid, 2022-2025 by Lecker Kebap.
// GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

//! Primary map appearance and per-area zoom (Mudlet TLuaInterpreter and T2DMap).
mod info;
mod views;
use crate::{
    console::{SharedWindows, Windows},
    mapper::SharedMap,
    ret, warn, Args, Registrar, Ret,
};
pub(crate) use info::Contributors;
use mlua::Lua;
use mud_core::{
    map::{Map, MIN_XY_ZOOM},
    Color,
};

// A host with its own room view starts ready. Widget-only hosts keep the
// mapper after closeMapWidget hides it. Secondary cameras never create it.
pub(crate) fn has_mapper(lua: &Lua) -> bool {
    lua.app_data_ref::<crate::profile::DeferredMapper>().is_none_or(|host| {
        host.0
            .upgrade()
            .is_some_and(|windows| windows.try_borrow().is_ok_and(|w| w.widgets.mapper.is_some()))
    })
}

pub(crate) fn register(
    lua: &Lua,
    windows: &SharedWindows,
    map: &SharedMap,
    config: &crate::config::SharedConfig,
) -> mlua::Result<()> {
    let registrar = Registrar::new(lua)?;
    registrar.add("setDefaultAreaVisible", config, |lua, c, a| {
        let visible = a.boolean(1, "isToShowDefaultArea")?;
        if !has_mapper(lua) {
            return ret(lua, false);
        }
        c.default_area_visible = Some(visible);
        ret(lua, true)
    })?;
    for name in ["setMapPerspective", "shiftMapPerspective"] {
        let config = config.clone();
        let map = map.clone();
        registrar.define(name, move |lua, args| {
            let mut config = config
                .try_borrow_mut()
                .map_err(|_| mlua::Error::runtime("config in use"))?;
            let map = map.try_borrow().map_err(|_| mlua::Error::runtime("map in use"))?;
            let grid = map
                .player_room
                .and_then(|id| map.rooms.room(id))
                .and_then(|r| map.rooms.area(r.area()))
                .is_some_and(|a| a.grid_mode);
            perspective(lua, args, &mut config, grid)
        })?;
    }
    info::register(&registrar, windows)?;
    views::register(&registrar, map)?;
    registrar.add("getMapBackgroundColor", windows, |lua, w, _| {
        let c = w.map_background.unwrap_or(Color::rgb(0, 0, 0));
        ret(lua, (c.r, c.g, c.b, c.a))
    })?;
    registrar.add("getMapRoomExitsColor", windows, |lua, w, _| {
        let c = w.map_exits.unwrap_or(Color::rgb(192, 192, 192));
        ret(lua, (c.r, c.g, c.b))
    })?;
    registrar.add("setMapBackgroundColor", windows, set_color)?;
    registrar.add("setMapRoomExitsColor", windows, set_color)?;
    registrar.add("getMapZoom", map, zoom)?;
    registrar.add("setMapZoom", map, zoom)?;
    for name in ["clearMapSelection", "getMapSelection", "getMapMousePosition"] {
        let windows = windows.clone();
        let map = map.clone();
        registrar.define(name, move |lua, args| {
            let map = map
                .try_borrow()
                .map_err(|_| mlua::Error::runtime(format!("{name}: map is in use")))?;
            if !has_mapper(lua) {
                return warn(lua, "no map present or loaded");
            }
            let mut w = windows
                .try_borrow_mut()
                .map_err(|_| mlua::Error::runtime(format!("{name}: windows are in use")))?;
            interaction(lua, &mut w, &map, args)
        })?;
    }
    Ok(())
}

// Mudlet CameraController::setPosition and shiftPerspective. Store angles
// in degrees to keep relative shifts independent of any rendering backend.
fn perspective(lua: &Lua, args: &Args, c: &mut crate::config::Config, grid: bool) -> Ret {
    let shift = args.func() == "shiftMapPerspective";
    let names = if shift {
        ["verticalAngle", "horizontalAngle", "rotationAngle"]
    } else {
        ["r", "theta", "phi"]
    };
    let (a, b, d) = (
        args.number(1, names[0])?,
        args.number(2, names[1])?,
        args.number(3, names[2])?,
    );
    if ![a, b, d].iter().all(|&n| (n as f32).is_finite()) {
        return warn(
            lua,
            if shift {
                "the angles must be finite numbers"
            } else {
                "r, theta and phi must be finite numbers"
            },
        );
    }
    if !c.perspective_enabled() {
        return warn(lua, "the modern 3D map view is not showing");
    }
    if grid {
        if shift {
            return warn(
                lua,
                "the area shown in the 3D view is in grid mode, which always looks straight down",
            );
        }
        c.camera[0] = a.clamp(0.05, 5000.);
        return warn(lua,"the area shown in the 3D view is in grid mode, which always looks straight down, so only the distance was applied");
    }
    let [r, tilt, azimuth, roll] = c.camera;
    c.camera = if shift {
        [
            r,
            (tilt - a).clamp(0.01, 82.),
            (azimuth + b).rem_euclid(360.),
            (roll + d).rem_euclid(360.),
        ]
    } else {
        [a.clamp(0.05, 5000.), b.clamp(0.01, 82.), d.rem_euclid(360.), 0.]
    };
    ret(lua, true)
}

#[derive(PartialEq)]
pub(crate) struct Anchor {
    plane: (u32, i32, i32),
    origin: (i32, i32),
    zoom: f64,
}

impl Windows {
    /// Keep a selection when moving on the same floor. A change of origin
    /// or scale invalidates the last pointer sample even on that floor.
    pub fn sync_map_view(&mut self, map: &Map) {
        let anchor = map.player_room.and_then(|id| map.rooms.room(id)).map(|room| Anchor {
            plane: (map.rooms.map_generation(), room.area(), room.z()),
            origin: (room.x(), room.y()),
            zoom: map.rooms.get_2d_map_zoom(room.area()),
        });
        if anchor.is_none() || self.map_anchor != anchor {
            self.map_mouse = None;
        }
        if let Some(view) = &anchor {
            let (_, area, z) = view.plane;
            if self.map_anchor.as_ref().is_some_and(|old| old.plane == view.plane) {
                self.map_selection.retain(|&id| {
                    map.rooms
                        .room(id)
                        .is_some_and(|room| room.area() == area && room.z() == z && !room.hidden)
                });
            } else {
                self.map_selection.clear();
            }
        } else {
            self.map_selection.clear();
        }
        self.map_anchor = anchor;
    }

    /// TMapPainter::selectionCentreRoom chooses the room nearest the mean.
    /// All selected rooms share Z. For equal distances prefer the lower ID.
    pub fn map_selection_center(&self, map: &Map) -> Option<i32> {
        let rooms = self.map_selection.iter().filter_map(|&id| map.rooms.room(id));
        let (x, y, n) = rooms.clone().fold((0., 0., 0.), |(x, y, n), r| {
            (x + f64::from(r.x()), y + f64::from(r.y()), n + 1.)
        });
        let distance =
            |r: &mud_core::map::Room| (n * f64::from(r.x()) - x).powi(2) + (n * f64::from(r.y()) - y).powi(2);
        rooms.min_by(|a, b| distance(a).total_cmp(&distance(b))).map(|r| r.id())
    }
}

fn interaction(lua: &Lua, w: &mut Windows, map: &Map, args: &Args) -> Ret {
    w.sync_map_view(map);
    let Some(anchor) = &w.map_anchor else {
        return warn(lua, "no map present or loaded");
    };
    match args.func() {
        "clearMapSelection" => {
            let changed = !w.map_selection.is_empty();
            w.map_selection.clear();
            ret(lua, changed)
        }
        "getMapSelection" => {
            let result = lua.create_table()?;
            if let Some(center) = w.map_selection_center(map) {
                result.set("center", center)?;
                result.set("rooms", lua.create_sequence_from(w.map_selection.iter().copied())?)?;
            }
            ret(lua, result)
        }
        "getMapMousePosition" => match w.map_mouse {
            Some((x, y, z)) if x.is_finite() && y.is_finite() && anchor.plane.2 == z => ret(lua, (x, y, z)),
            _ => warn(lua, "the mouse is not over the 2D map"),
        },
        _ => unreachable!(),
    }
}

fn set_color(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let background = a.func() == "setMapBackgroundColor";
    let mut channels = [255; 4];
    for (index, key) in ["red", "green", "blue", "alpha"].iter().enumerate() {
        let value = if index == 3 {
            if !background || a.len() < 4 {
                break;
            }
            a.int_optional(4, "alpha")?
        } else {
            a.int(index + 1, &format!("{key} component"))?
        };
        let Ok(channel) = u8::try_from(value) else {
            return warn(lua, format!("{key} value {value} needs to be between 0-255"));
        };
        channels[index] = channel;
    }
    let [r, g, b, a] = channels;
    let target = if background {
        &mut w.map_background
    } else {
        &mut w.map_exits
    };
    *target = Some(Color { r, g, b, a });
    ret(lua, true)
}

fn zoom(lua: &Lua, map: &mut Map, args: &Args) -> Ret {
    let setting = args.func() == "setMapZoom";
    let value = setting.then(|| args.number(1, "zoom")).transpose()?;
    let pos = if setting { 2 } else { 1 };
    let area = (args.len() >= pos)
        .then(|| args.int_optional(pos, "area id"))
        .transpose()?;
    let view = if args.len() > pos {
        args.int_optional(pos + 1, "view id")?
    } else {
        0
    };
    let mut target = None;
    let id = if view > 0 {
        let Some(camera) = map.views.get_mut(&view) else {
            return warn(lua, format!("view {view} not found"));
        };
        if !setting {
            return ret(lua, camera.zoom);
        }
        // A secondary view writes to the area it shows, regardless of
        // the area argument. Other open cameras retain their own zoom.
        let displayed = camera.room(&map.rooms).map_or(camera.area, |room| room.area());
        target = Some(camera);
        displayed
    } else {
        if !has_mapper(lua) {
            return warn(lua, "no active mapper");
        }
        area.filter(|&id| !setting || id != 0).unwrap_or_else(|| {
            map.player_room
                .and_then(|id| map.rooms.room(id))
                .map_or(-1, |r| r.area())
        })
    };
    if let Some(value) = value {
        if !value.is_finite() {
            return warn(lua, format!("zoom {value} is invalid, it must be a finite number"));
        }
        if value < MIN_XY_ZOOM {
            return warn(
                lua,
                format!("zoom {value} is invalid, it must be at least {MIN_XY_ZOOM}"),
            );
        }
        if map.rooms.set_2d_map_zoom(id, value) {
            if let Some(camera) = target {
                camera.zoom = value;
            }
            if map.embedded_zoom.is_some_and(|(area, _)| area == id) {
                map.embedded_zoom = None;
            }
            return ret(lua, true);
        }
    } else if map.rooms.area(id).is_some() {
        return ret(lua, map.rooms.get_2d_map_zoom(id));
    }
    warn(lua, format!("number {id} is not a valid areaID"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::Profile;

    #[test]
    fn selection_uses_live_rooms_sorted_by_id_and_centres_on_the_nearest_to_the_mean() {
        let lua = Lua::new();
        let profile = Profile::new("test", ".");
        profile.register(&lua).unwrap();
        lua.load(
            r#"
            for _,f in ipairs({getMapMousePosition, getMapSelection, clearMapSelection}) do
                local v,msg = f()
                assert(v == nil and msg == "no map present or loaded")
            end
            local area=addAreaName("Harbour")
            for _,id in ipairs({1,4,7,8,9,10}) do addRoom(id,area) end
            setRoomCoordinates(4, 4, 1, 0)
            setRoomCoordinates(7, 1, 1, 0)
            setRoomCoordinates(9, 1, 1, 1)
            setRoomHidden(8, true)
            centerview(1)
            assert(next(getMapSelection()) == nil and clearMapSelection() == false)
            local x,msg = getMapMousePosition()
            assert(x == nil and msg == "the mouse is not over the 2D map")
        "#,
        )
        .exec()
        .unwrap();
        {
            let mut w = profile.windows.borrow_mut();
            w.map_mouse = Some((-1.25, 0.5, 0));
            w.map_selection.extend([10, 9, 8, 7, 4, 1]);
        }
        lua.load(
            r#"
            local x,y,z = getMapMousePosition()
            assert(x == -1.25 and y == 0.5 and z == 0)
            deleteRoom(10)
            local sel = getMapSelection()
            assert(table.concat(sel.rooms, ",") == "1,4,7" and sel.center == 7)
            sel.rooms[1] = 6
            assert(getMapSelection().rooms[1] == 1)
            centerview(4)
            assert(not getMapMousePosition())
            setRoomHidden(7,true)
            assert(getMapSelection().center == 1)
            assert(clearMapSelection() and clearMapSelection() == false)
            assert(next(getMapSelection()) == nil)
        "#,
        )
        .exec()
        .unwrap();
        profile.windows.borrow_mut().map_selection.insert(4);
        lua.load("centerview(9); assert(next(getMapSelection()) == nil)")
            .exec()
            .unwrap();
    }

    #[test]
    fn replacing_map_invalidates_mouse_and_selection_even_with_matching_room_ids() {
        let lua = Lua::new();
        let profile = Profile::new("test", ".");
        profile.register(&lua).unwrap();
        let setup = "addRoom(1,addAreaName('Harbour')); centerview(1)";
        lua.load(setup).exec().unwrap();
        {
            let mut w = profile.windows.borrow_mut();
            w.sync_map_view(&profile.map.borrow());
            w.map_selection.insert(1);
            w.map_mouse = Some((0., 0., 0));
        }
        lua.load("assert(getMapSelection().center == 1 and getMapMousePosition() == 0)")
            .exec()
            .unwrap();
        profile.map.borrow_mut().clear();
        lua.load(setup).exec().unwrap();
        lua.load("assert(next(getMapSelection()) == nil and not getMapMousePosition())")
            .exec()
            .unwrap();
    }

    #[test]
    fn map_colors_validate_before_assignment_and_zoom_follows_player() {
        let lua = Lua::new();
        let profile = Profile::new("test", ".");
        profile.register(&lua).unwrap();
        lua.load(
            r#"
            assert(setMapBackgroundColor(1,2,3,4))
            assert(not setMapBackgroundColor(10,11,12,256))
            assert(table.concat({getMapBackgroundColor()},',')=='1,2,3,4')
            assert(setMapBackgroundColor(6,7,8))
            assert(table.concat({getMapBackgroundColor()},',')=='6,7,8,255')
            assert(setMapRoomExitsColor(90,100,120))
            assert(not setMapRoomExitsColor(1,-1,255))
            assert(table.concat({getMapRoomExitsColor()},',')=='90,100,120')
            local a,b=addAreaName('A'),addAreaName('B')
            assert(addRoom(1,a) and addRoom(2,b))
            centerview(1)
            assert(setMapZoom(10.5) and getMapZoom(a)==10.5)
            assert(setMapZoom(7,b) and getMapZoom()==10.5)
            centerview(2)
            assert(getMapZoom()==7 and getMapZoom(a)==10.5)
            assert(not setMapZoom(2) and not setMapZoom(0/0) and not setMapZoom(math.huge))
            assert(not getMapZoom(123456) and not setMapZoom(10,123456))
            assert(not getMapZoom(a,9) and not setMapZoom(20,a,9))
            assert(getMapZoom()==7)
        "#,
        )
        .exec()
        .unwrap();
    }
}
