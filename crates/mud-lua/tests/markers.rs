//! Mist's script markers and paths.

use std::cell::RefCell;
use std::rc::Rc;

use mlua::Lua;
use mud_core::map::overlay::{Place, MAX_PATH_ROOMS};
use mud_core::map::Map;
use mud_lua::mapper::{self, SharedMap};

fn run(chunk: &str) -> SharedMap {
    let lua = Lua::new();
    let map: SharedMap = Rc::new(RefCell::new(Map::new()));
    mapper::register(&lua, &map).expect("register");
    let prelude = r#"
        function two(...)
          local a, b = ...
          return tostring(a) .. "|" .. tostring(b)
        end
        function raised(f, ...)
          local ok, message = pcall(f, ...)
          assert(not ok, "expected an error")
          return message
        end
        addRoom(1) addRoom(2) addRoom(3)
    "#;
    lua.load(prelude).exec().expect("prelude");
    if let Err(error) = lua.load(chunk).set_name("=lua").exec() {
        panic!("{error}");
    }
    map
}

#[test]
fn add_replace_move_remove() {
    let map = run(r#"
        assert(addMapMarker("a", 1, {color={1,2,3}, size=2, label="Shop"}) == true)
        assert(addMapMarker("a", 2) == true)
        assert(addMapMarker("b", {area=-1, x=4, y=5, z=6}) == true)
        assert(moveMapMarker("a", 3) == true)
        assert(moveMapMarker("nobody", 3) == false)
        assert(removeMapMarker("nobody") == false and removeMapPath("nobody") == false)
        assert(addMapPath("p", {1, 2}, {width=5}) == true)
        assert(addMapPath("p", {3, 2, 1}, {color={9,8,7,6}}) == true)
        assert(addMapPath("gone", {1}) == true and removeMapPath("gone") == true)
    "#);
    let map = map.borrow();
    let overlay = &map.menu.overlay;
    assert_eq!(overlay.markers.len(), 2);
    let a = &overlay.markers["a"];
    // Replaced whole: the first call's options are gone.
    assert_eq!(
        (a.place, a.color, a.size, a.label.as_str()),
        (Place::Room(3), [255, 196, 64, 255], 0.5, "")
    );
    assert_eq!(
        overlay.markers["b"].place,
        Place::At {
            area: -1,
            x: 4,
            y: 5,
            z: 6
        }
    );
    assert_eq!(overlay.paths.len(), 1);
    let p = &overlay.paths["p"];
    assert_eq!((p.rooms.clone(), p.color, p.width), (vec![3, 2, 1], [9, 8, 7, 6], 3.));
}

#[test]
fn bad_input() {
    let map = run(r#"
        assert(two(addMapMarker("a", 99)) == "nil|number 99 is not a valid roomID")
        assert(two(addMapMarker("a", {area=99, x=0, y=0, z=0})) == "nil|number 99 is not a valid area id")
        assert(two(addMapPath("p", {1, 99})) == "nil|number 99 is not a valid roomID")
        assert(addMapMarker("a", 1) == true)
        assert(two(moveMapMarker("a", 99)) == "nil|number 99 is not a valid roomID")
        assert(raised(addMapMarker, "a", true):find("bad argument #2", 1, true))
        assert(raised(addMapMarker, "a", {area=-1, x=0, y=0}):find("position field 'z'", 1, true))
        assert(raised(addMapMarker, "a", {area=-1, x=0.5, y=0, z=0}):find("position field 'x'", 1, true))
        assert(raised(addMapMarker, "a", {area=-1, x=0, y=0, z=0, w=1}):find("only area, x, y and z", 1, true))
        assert(raised(addMapMarker, "a", 1, 5):find("bad argument #3", 1, true))
        for _, options in ipairs{
          {width=2}, {shape="x"}, {[1]=2}, {size="1"}, {size=0}, {size=4}, {size=0/0},
          {color={1,2}}, {color={1,2,256}}, {color={1,2,3,4,5}}, {color={1,2,3,x=1}}, {color="red"},
          {label=5}, {label=string.rep("x", 65)},
        } do raised(addMapMarker, "a", 1, options) end
        for _, options in ipairs{{size=1}, {label="x"}, {width=0}, {width=21}} do
          raised(addMapPath, "p", {1}, options)
        end
        assert(raised(addMapPath, "p", 1):find("bad argument #2", 1, true))
        raised(addMapMarker, "a", 1.5)
        raised(moveMapMarker, "a", 2, {size=2})
        raised(addMapPath, "p", {1, [100]=2})
        raised(addMapPath, "p", {1, other=3})
        raised(addMapPath, "p", {})
        raised(addMapPath, "p", {1, "x"})
        assert(two(addMapMarker("", 1)) == "nil|name must be 1 to 128 bytes long")
        assert(two(addMapPath(string.rep("n", 129), {1})) == "nil|name must be 1 to 128 bytes long")
    "#);
    let map = map.borrow();
    assert_eq!(map.menu.overlay.markers.len(), 1);
    assert_eq!(map.menu.overlay.markers["a"].place, Place::Room(1));
    assert!(map.menu.overlay.paths.is_empty());
}

#[test]
fn marker_cap() {
    let map = run(r#"
        for i = 1, 1000 do assert(addMapMarker("m" .. i, 1)) end
        assert(two(addMapMarker("over", 1)) == "nil|there may be no more than 1000 markers")
        assert(addMapMarker("m1", 2) == true)
    "#);
    assert_eq!(map.borrow().menu.overlay.markers.len(), 1000);
}

#[test]
fn path_room_cap() {
    let map = run(&format!(
        r#"
        local long = {{}}
        for i = 1, {MAX_PATH_ROOMS} do long[i] = 1 end
        for i = 1, 10 do assert(addMapPath("p" .. i, long)) end
        assert(two(addMapPath("p11", {{1}})) == "nil|all paths together may have no more than 10000 rooms")
        assert(addMapPath("p1", long) == true)
        long[#long + 1] = 1
        assert(two(addMapPath("p1", long)) == "nil|a path may have no more than 1000 rooms")
        for i = 1, 10 do removeMapPath("p" .. i) end
        for i = 1, 100 do assert(addMapPath("p" .. i, {{1}})) end
        assert(two(addMapPath("over", {{1}})) == "nil|there may be no more than 100 paths")
        assert(addMapPath("p1", {{2}}) == true)
    "#
    ));
    let map = map.borrow();
    assert_eq!(map.menu.overlay.paths.len(), 100);
}

#[test]
fn deleted_rooms() {
    run(r#"
        assert(addMapMarker("a", 1))
        assert(addMapPath("p", {1, 2, 3}))
        assert(deleteRoom(1) == true)
        deleteMap()
        assert(removeMapMarker("a") == true and removeMapPath("p") == true)
        addRoom(1)
        assert(addMapMarker("a", 1) and addMapPath("p", {1}))
    "#);
}
