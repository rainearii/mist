use mlua::Lua;
use mud_lua::profile::Profile;

#[test]
fn secondary_zoom_updates_only_the_displayed_area_and_camera() {
    let lua = Lua::new();
    let profile = Profile::new("test", ".");
    profile.register(&lua).unwrap();
    lua.load(
        r#"
        local a, b = addAreaName("Home"), addAreaName("Elsewhere")
        assert(addRoom(11, a) and addRoom(12, b))
        assert(centerview(11))
        local first, other = createMapView(a), createMapView(b)
        assert(centerview(12, first))
        local before, untouched = getMapZoom(a), getMapZoom(b, other)
        assert(setMapZoom(14, a, first))
        assert(getMapZoom(b) == 14 and getMapZoom(a) == before)
        assert(getMapZoom(a, first) == 14 and getMapZoom(b, other) == untouched)
        local ok, err = setMapZoom(0.5, a, first)
        assert(ok == nil and err:find("it must be at least", 1, true))
        ok, err = setMapZoom(math.huge, a, first)
        assert(ok == nil and err:find("it must be a finite number", 1, true))
        assert(getMapZoom(b) == 14 and getMapZoom(b, first) == 14)
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn secondary_camera_does_not_create_the_main_mapper() {
    let lua = Lua::new();
    let home = tempfile::tempdir().unwrap();
    let profile = Profile::new("test", home.path());
    profile.register(&lua).unwrap();
    profile.defer_mapper(&lua);
    lua.load(
        r#"
        local a = addAreaName("Harbour")
        assert(addRoom(1,a))
        local view = createMapView(a)
        assert(centerview(1,view) and setMapZoom(12,a,view))
        assert(getMapZoom(a,view)==12)
        assert(not openMapWidget("bogus"))
        local function refused(reason,value,message)
            assert(value == nil and message == reason,tostring(value).." "..tostring(message))
        end
        refused("no active mapper",getMapZoom())
        refused("no active mapper",getMapZoom(a))
        refused("no active mapper",setMapZoom(6,a))
        assert(setDefaultAreaVisible(true)==false)
        refused("you haven't opened a map yet",getPlayerRoom())
        refused("you haven't opened a map yet",centerview(1))
        local path = getMudletHomeDir().."/absent.json"
        refused("no map present or loaded",saveJsonMap(path))
        refused("no map present or loaded",loadJsonMap(path))
        refused("no map present or loaded",getMapSelection())
        refused("no map present or loaded",clearMapSelection())
        assert(closeMapView(view) and #getMapViewIds()==0)
        assert(openMapWidget() and closeMapWidget())
        assert(getMapZoom(a)==12 and setMapZoom(6,a))
        assert(centerview(1) and getPlayerRoom()==1)
        assert(setDefaultAreaVisible(true))
    "#,
    )
    .exec()
    .unwrap();
    assert!(!home.path().join("absent.json").exists());
}
