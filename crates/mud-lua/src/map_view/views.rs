use super::*;
use mud_core::map::tmap::MapView;

/// The console draws at least 81 cells for each view, and more when zoomed out.
const LIMIT: usize = 8;

pub(super) fn register(registrar: &Registrar<'_>, map: &SharedMap) -> mlua::Result<()> {
    for name in [
        "createMapView",
        "getMapViewIds",
        "getMapViewInfo",
        "closeMapView",
        "closeAllMapViews",
    ] {
        registrar.add(name, map, call)?;
    }
    Ok(())
}

fn call(lua: &Lua, map: &mut Map, a: &Args) -> Ret {
    match a.func() {
        "createMapView" => {
            let requested = if a.is_none_or_nil(1) { 0 } else { a.int(1, "area id")? };
            if requested > 0 && !map.rooms.area_names().contains_key(&requested) {
                return warn(lua, format!("area {requested} does not exist"));
            }
            if map.views.len() >= LIMIT {
                return warn(lua, "at most eight secondary map views can be open");
            }
            let Some(id) = map.last_view_id.checked_add(1) else {
                return warn(lua, "view identifiers exhausted");
            };
            let player = map.player_room.and_then(|id| map.rooms.room(id));
            let area = if requested == 0 {
                player.map_or(-1, |r| r.area())
            } else {
                requested
            };
            let mut view = MapView {
                area,
                center: player.filter(|r| r.area() == area).map(|r| r.id()),
                zoom: map.rooms.get_2d_map_zoom(area),
            };
            view.center = view.room(&map.rooms).map(|r| r.id());
            map.last_view_id = id;
            map.views.insert(id, view);
            ret(lua, id)
        }
        "getMapViewIds" => ret(lua, lua.create_sequence_from(map.views.keys().copied())?),
        "getMapViewInfo" => {
            let id = a.int(1, "view id")?;
            let Some(view) = map.views.get(&id) else {
                return warn(lua, format!("view {id} not found"));
            };
            let center = view.room(&map.rooms);
            let info = lua.create_table()?;
            info.raw_set("areaId", center.map_or(view.area, |r| r.area()))?;
            info.raw_set("centeredRoomId", center.map_or(0, |r| r.id()))?;
            info.raw_set("zLevel", center.map_or(0, |r| r.z()))?;
            info.raw_set("zoom", view.zoom)?;
            ret(lua, info)
        }
        "closeMapView" => {
            let id = a.int(1, "view id")?;
            if map.views.remove(&id).is_none() {
                return warn(lua, format!("view {id} not found"));
            }
            ret(lua, true)
        }
        "closeAllMapViews" => {
            let count = map.views.len();
            map.views.clear();
            ret(lua, count)
        }
        _ => unreachable!(),
    }
}

#[test]
fn cameras_do_not_move_the_player_or_affect_other_views() {
    let profile = crate::profile::Profile::new("test", ".");
    let lua = Lua::new();
    profile.register(&lua).unwrap();
    lua.load(
        r#"
        local a,b=addAreaName("A"),addAreaName("B")
        addRoom(1,a); addRoom(2,b); setRoomCoordinates(2,10,20,3); centerview(1)
        assert(not createMapView(99999))
        local x,y=createMapView(),createMapView(b)
        assert(getMapViewIds()[2]==y and getMapViewInfo(x).centeredRoomId==1)
        local info=getMapViewInfo(y)
        assert(info.centeredRoomId==2 and info.zLevel==3 and info.areaId==b)
        assert(centerview(2,x) and getPlayerRoom()==1)
        assert(not setMapZoom(0,b,x))
        assert(setMapZoom(40,b,x) and getMapZoom(b,x)==40 and getMapZoom(b,y)==info.zoom)
        assert(closeMapView(x) and not closeMapView(x) and not getMapViewInfo(x))
        assert(not centerview(2,x) and getPlayerRoom()==1)
        assert(closeAllMapViews()==1 and #getMapViewIds()==0)
        for i=1,8 do assert(createMapView()>y) end
        assert(not createMapView() and closeAllMapViews()==8)
    "#,
    )
    .exec()
    .unwrap();
}
