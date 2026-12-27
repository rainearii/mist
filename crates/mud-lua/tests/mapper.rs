//! The mapper API as Lua scripts see it. Each test runs a Lua chunk whose
//! `assert`s hold the expectations.

use std::cell::RefCell;
use std::rc::Rc;

use mlua::Lua;
use mud_core::map::{LineStyle, Map, MapLabel};
use mud_core::Color;
use mud_lua::mapper::{self, SharedMap};

const PRELUDE: &str = r#"
-- Both results of a call as one comparable string.
function two(...)
  local a, b = ...
  return tostring(a) .. "|" .. tostring(b)
end
-- The error message of a call that must raise.
function raised(f, ...)
  local ok, message = pcall(f, ...)
  assert(not ok, "expected an error")
  return message
end
function keys(t)
  local list = {}
  for k in pairs(t) do list[#list + 1] = tostring(k) end
  table.sort(list)
  return table.concat(list, ",")
end
"#;

fn setup() -> (Lua, SharedMap) {
    let lua = Lua::new();
    let map: SharedMap = Rc::new(RefCell::new(Map::new()));
    mapper::register(&lua, &map).expect("register");
    lua.load(PRELUDE).exec().expect("prelude");
    (lua, map)
}

fn run(chunk: &str) -> SharedMap {
    let (lua, map) = setup();
    if let Err(error) = lua.load(chunk).set_name("=lua").exec() {
        panic!("{error}");
    }
    map
}

#[test]
fn every_function_is_a_global() {
    let (lua, _) = setup();
    for name in mapper::function_names() {
        let value: mlua::Value = lua.globals().get(name).unwrap();
        assert!(value.is_function(), "{name} is not defined");
    }
    assert_eq!(mapper::function_names().count(), 157);
}

#[test]
fn errors_reach_pcall_as_plain_strings() {
    run(r#"
        local message = raised(addRoom, "x")
        assert(type(message) == "string", type(message))
        assert(message == 'addRoom: bad argument #1 type (roomID as number expected, got string!)', message)
        assert(raised(setExit, 1, 2, {}) ==
            'setExit: bad argument #3 type (direction as number or string expected, got table!)')
        assert(raised(setRoomArea, true, 1) ==
            'setRoomArea: bad argument #1 type (roomID as number or table of roomIDs expected, got boolean!)')
        assert(raised(setExitStub, 99, "n", true) == "setExitStub: roomId doesn't exist")
        assert(raised(deleteArea) ==
            'deleteArea: bad argument #1 type (area Id as number or area name as string expected, got no value!)')
    "#);
}

#[test]
fn rooms_and_areas() {
    let map = run(r#"
        local area = addAreaName("  Town ")
        assert(area == 1, area)
        assert(two(addAreaName("Town")) ==
            "nil|area names may not be duplicated and areaID 1 already has the name 'Town'")
        assert(two(addAreaName("  ")) ==
            "nil|area names may not be empty strings (and spaces are trimmed from the ends)")
        assert(getAreaTable().Town == 1 and getAreaTableSwap()[1] == "Town")

        assert(createRoomID() == 1)
        assert(addRoom(1) == true and addRoom(1) == false)
        assert(getRoomArea(1) == -1)
        assert(setRoomArea(1, "Town") == true and getRoomArea(1) == 1)
        assert(addRoom(2, 1) == true and createRoomID() == 3 and createRoomID(2) == 3)
        assert(two(createRoomID(0)) ==
            "nil|minimum roomID 0 is an optional value but if provided it must be greater than zero")
        assert(two(addRoom(7, 55)) == "nil|addRoom: created roomID 7 but failed to place it in areaID 55, " ..
            "does that area actually exist? (Room has been placed in areaID -1 instead.)")
        assert(getRoomArea(7) == -1)

        local rooms = getAreaRooms(1)
        assert(rooms[0] == 1 and rooms[1] == 2 and rooms[2] == nil)
        rooms = getAreaRooms1(1)
        assert(rooms[1] == 1 and rooms[2] == 2 and rooms[0] == nil)
        assert(getAreaRooms(9) == nil)

        assert(setRoomArea({1, 2}, 1) == true)
        assert(two(setRoomArea({1, 42}, 1)) == "nil|number 42 is not a valid roomID")
        assert(two(setRoomArea(1, 9)) == "nil|number 9 is not a valid area id")
        assert(two(setRoomArea(1, "Nowhere")) == "nil|area name 'Nowhere' does not exist")
        assert(resetRoomArea(2) == true and getRoomArea(2) == -1)

        assert(setRoomName(1, "Square") == true and getRoomName(1) == "Square")
        assert(getRooms()[1] == "Square")
        assert(setRoomCoordinates(1, 3, -4, 5) == true)
        local x, y, z = getRoomCoordinates(1)
        assert(x == 3 and y == -4 and z == 5)
        assert(select('#', getRoomCoordinates(42)) == 3)
        assert(getRoomsByPosition(1, 3, -4, 5)[0] == 1 and getRoomsByPosition1(1, 3, -4, 5)[1] == 1)
        assert(setRoomEnv(1, 12) == true and getRoomEnv(1) == 12)
        assert(two(getRoomEnv(42)) == "nil|number 42 is not a valid roomID")

        assert(getRoomAreaName(1) == "Town" and getRoomAreaName("Town") == 1)
        assert(two(getRoomAreaName(9)) == "-1|getRoomAreaName: number 9 is not a valid area id")
        assert(setAreaName(1, "City") == true and setAreaName("City", "City") == true)
        assert(two(setAreaName("Town", "x")) == "nil|string 'Town' is not a valid area name")

        assert(roomExists(2) and deleteRoom(2) == true and not roomExists(2))
        assert(two(deleteRoom(2)) == "nil|number 2 is not a valid roomID")
        assert(two(deleteArea("City")) == "true|nil" and next(getAreaRooms1(-1)) ~= nil)
        assert(two(deleteArea(9)) == "nil|number 9 is not a valid area id")
    "#);
    // Deleting an area deletes its rooms.
    assert!(map.borrow().rooms.room(1).is_none());
    assert!(map.borrow().rooms.room(7).is_some());
    assert_eq!(map.borrow().rooms.area_id_by_name("City"), None);
}

#[test]
fn exits_stubs_and_special_exits() {
    run(r#"
        for id = 1, 4 do addRoom(id) end
        assert(setExit(1, 2, "n") == true and setExit(1, 3, 4) == true and setExit(1, 9, "s") == false)
        local exits = getRoomExits(1)
        assert(exits.north == 2 and exits.east == 3 and keys(exits) == "east,north")
        local entrances = getAllRoomEntrances(2)
        assert(entrances[1] == 1 and #entrances == 1)

        assert(setExitStub(1, "w", true) == true and setExitStub(1, 6, true) == true)
        assert(two(setExitStub(1, "north", true)) ==
            "nil|roomID 1 already has an exit in direction 'north', so it cannot have a stub there too")
        local stubs = getExitStubs(1)
        assert(stubs[0] == 5 and stubs[1] == 6 and getExitStubs1(1)[1] == 5)
        assert(table.concat(getExitStubsNames(1), ",") == "west,south")
        assert(setExitStub(1, "w", false) == true and #getExitStubs1(1) == 1)

        assert(addSpecialExit(1, 4, "climb rope") == true and addSpecialExit(1, 4, "jump") == true)
        assert(two(addSpecialExit(1, 9, "x")) == "nil|number 9 is not a valid entrance roomID")
        assert(two(addSpecialExit(1, 4, "")) == "nil|the special exit name/command cannot be empty")
        assert(getSpecialExitsSwap(1)["climb rope"] == 4)
        assert(keys(getSpecialExits(1, true)[4]) == "climb rope,jump")
        -- Equal weights: the last command in sorted order wins.
        assert(keys(getSpecialExits(1)[4]) == "jump")
        assert(setExitWeight(1, "jump", 5) == true and keys(getSpecialExits(1)[4]) == "climb rope")
        assert(lockSpecialExit(1, 4, "climb rope", true) == true)
        assert(hasSpecialExitLock(1, 4, "climb rope") == true and getSpecialExits(1)[4].jump == "0")
        assert(getSpecialExits(1, true)[4]["climb rope"] == "1")
        assert(two(lockSpecialExit(1, 4, "swim", true)) ==
            "nil|the special exit name/command swim does not exist in roomID 1")
        assert(removeSpecialExit(1, "jump") == true and getSpecialExitsSwap(1).jump == nil)
        assert(clearSpecialExits(1) == true and next(getSpecialExitsSwap(1)) == nil)

        assert(lockExit(1, "n", true) == true and hasExitLock(1, 1) == true and hasExitLock(1, "e") == false)
        assert(setExitWeight(1, "n", 7) == true and setExitWeight(1, 4, 2) == true)
        local weights = getExitWeights(1)
        assert(weights.n == 7 and weights.e == 2)
        assert(two(setExitWeight(1, "up", 1)) ==
            "nil|roomID 1 does not have an exit that can be identified from 'up'")
        assert(next(getExitWeights(9)) == nil)
        assert(two(getExitWeights(9, true)) == "nil|number 9 is not a valid roomID")

        assert(setDoor(1, "n", 2) == true and getDoors(1).n == 2)
        assert(two(setDoor(1, "up", 1)) ==
            "nil|roomID 1 does not have a normal exit or a stub exit in direction 'up'")
        assert(two(setDoor(1, "n", 4)) ==
            "nil|door type 4 is not one of 0='none', 1='open', 2='closed' or 3='locked'")
        assert(lockRoom(2, true) == true and roomLocked(2) == true and lockRoom(9, true) == false)
    "#);
}

#[test]
fn user_data() {
    run(r#"
        addRoom(1); addAreaName("Town")
        assert(setRoomUserData(1, "k", "v") == true and getRoomUserData(1, "k") == "v")
        assert(getRoomUserData(1, "none") == "" and getRoomUserData(9, "k") == "")
        assert(two(getRoomUserData(1, "none", true)) == "nil|no user data with key 'none' in room with ID 1")
        assert(two(getRoomUserData(9, "k", true)) == "nil|number 9 is not a valid roomID")
        assert(getAllRoomUserData(1).k == "v" and getRoomUserDataKeys(1)[1] == "k")
        assert(clearRoomUserDataItem(1, "k") == true and clearRoomUserDataItem(1, "k") == false)
        assert(clearRoomUserData(1) == false)

        assert(setMapUserData("m", "1") == true and getMapUserData("m") == "1")
        assert(two(getMapUserData("x")) == "nil|no user data with key 'x' in map")
        assert(getAllMapUserData().m == "1" and clearMapUserDataItem("m") == true)
        assert(clearMapUserData() == false)

        assert(setAreaUserData(1, "a", "b") == true and getAreaUserData(1, "a") == "b")
        assert(two(getAreaUserData(1, "z")) == "nil|no user data with key 'z' in areaID 1")
        assert(two(getAreaUserData(1, "")) == "nil|key is not allowed to be an empty string")
        assert(getAllAreaUserData(1).a == "b" and clearAreaUserData(1) == true)
    "#);
}

#[test]
fn appearance() {
    let map = run(r#"
        addRoom(1)
        assert(setRoomChar(1, "e\204\129") == true and getRoomChar(1) == "\195\169")
        assert(setRoomCharColor(1, 1, 2, 3) == true)
        local r, g, b = getRoomCharColor(1)
        assert(r == 1 and g == 2 and b == 3)
        assert(raised(setRoomCharColor, 1, 1, 256, 3) ==
            "setRoomCharColor: bad argument #3 value (green component 256 is out of range 0 to 255)")
        assert(unsetRoomCharColor(1) == true)

        assert(getRoomBorderColor(1) == nil and setRoomBorderColor(1, 9, 8, 7, 6) == true)
        local br, bg, bb, ba = getRoomBorderColor(1)
        assert(br == 9 and bg == 8 and bb == 7 and ba == 6)
        assert(two(setRoomBorderColor(1, 9, 8, 7, 300)) == "nil|alpha component value 300 out of range (0 to 255)")
        assert(clearRoomBorderColor(1) == true and getRoomBorderColor(1) == nil)
        assert(getRoomBorderThickness(1) == nil and setRoomBorderThickness(1, 4) == true)
        assert(getRoomBorderThickness(1) == 4)
        assert(two(setRoomBorderThickness(1, 11)) == "nil|thickness 11 is out of range (must be 1 to 10)")
        assert(two(setRoomUserData(1, "room.ui_borderColor", "x")) == "nil|key 'room.ui_borderColor' is " ..
            "reserved for the room's border, use setRoomBorderColor() or setRoomBorderThickness()")

        assert(setRoomHidden(1, true) == true and getRoomHidden(1) == true and getHiddenRooms()[1] == 1)
        assert(setRoomWeight(1, 3) == true and getRoomWeight(1) == 3)
        assert(two(getRoomWeight()) == "nil|no roomID provided and the player does not have a valid roomID set")
        assert(two(getPlayerRoom()) == "nil|the player does not have a valid roomID set")
        assert(centerview(1) == true and getPlayerRoom() == 1 and getRoomWeight() == 3)
        addRoom(2)
        assert(centerview(2, false) == true and getPlayerRoom() == 1)

        assert(setCustomEnvColor(300, 1, 2, 3) == true)
        local color = getCustomEnvColorTable()[300]
        assert(color[1] == 1 and color[2] == 2 and color[3] == 3 and color[4] == 255)
        assert(two(setCustomEnvColor(300, 1, 2, -1)) == "nil|blue color component -1 out of range {0 to 255}")
        assert(next(getCustomLines(1)) == nil)
        assert(two(getCustomLines(9)) == "nil|room 9 doesn't exist")
        assert(updateMap() == nil)
    "#);
    assert_eq!(map.borrow().player_room, Some(1));
}

#[test]
fn nested_areas_and_grid_mode() {
    run(r#"
        local a, b = addAreaName("A"), addAreaName("B")
        assert(setAreaParent(b, a) == true and getAreaParent(b) == a and getAreaParent(a) == nil)
        assert(getAreaChildren(a)[1] == b and #getAreaChildren() >= 1)
        assert(two(setAreaParent(a, a)) == "nil|an area cannot be its own parent")
        assert(two(setAreaParent(a, b)) == "nil|area 2 is inside area 1, so it cannot be its parent")
        assert(two(getAreaParent(9)) == "nil|number 9 is not a valid area id")
        assert(setAreaParent(b, nil) == true and getAreaParent(b) == nil)

        assert(getGridMode(a) == false and setGridMode(a, true) == true and getGridMode(a) == true)
        assert(setGridMode(9, true) == false)

        addRoom(1, a); addRoom(2, b); setExit(1, 2, "n")
        assert(getAreaExits(a)[1] == 1 and getAreaExits(a, true)[1].north == 2)
        assert(deleteMap() == true and next(getRooms()) == nil)
    "#);
}

/// An empty profile directory for one test.
fn profile_dir(test: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("mud-lua-{}-{test}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run_in_profile(test: &str, chunk: &str) -> (SharedMap, std::path::PathBuf) {
    let (lua, map) = setup();
    let dir = profile_dir(test);
    map.borrow_mut().profile_dir = Some(dir.clone());
    lua.globals().set("profile", mud_core::script_path(&dir)).unwrap();
    if let Err(error) = lua.load(chunk).set_name("=lua").exec() {
        panic!("{error}");
    }
    (map, dir)
}

const SMALL_MAP: &str = r#"
    addAreaName("Town")
    addRoom(1) addRoom(2)
    setRoomArea(1, "Town") setRoomArea(2, "Town")
    setRoomName(1, "Gate") setExit(1, 2, "north")
    setRoomUserData(2, "note", "well")
"#;

#[test]
fn save_map_and_load_map_by_path() {
    let chunk = format!(
        r#"{SMALL_MAP}
        -- a relative path is inside the profile directory
        assert(saveMap("kept.dat") == true)
        assert(io.open(profile .. "/kept.dat", "rb"))
        assert(saveMap(profile .. "/old.dat", 17) == true)
        assert(saveMap("bad.dat", 16) == false)
        assert(io.open(profile .. "/bad.dat", "rb") == nil)
        assert(saveMap(profile .. "/no/such/dir/x.dat") == false)

        deleteRoom(1) setRoomName(2, "changed")
        assert(loadMap("kept.dat") == true)
        assert(getRoomName(1) == "Gate" and getRoomName(2) == "")
        assert(getRoomExits(1).north == 2)
        assert(getRoomUserData(2, "note") == "well")
        assert(getRoomAreaName(getRoomArea(1)) == "Town")

        deleteRoom(2)
        assert(loadMap(profile .. "/old.dat") == true)
        assert(getRoomName(1) == "Gate" and getRooms()[2])

        -- a file that is no map leaves the map as it is
        local f = io.open(profile .. "/junk.dat", "wb") f:write("not a map") f:close()
        assert(loadMap("junk.dat") == false)
        assert(loadMap("missing.dat") == false)
        assert(getRoomName(1) == "Gate")

        local value, message = loadMap("old.xml")
        assert(value == nil and message:find("old.xml", 1, true), message)

        assert(raised(loadMap, {{}}) == "loadMap: bad argument #1 type (Map pathFile {{loads last stored map if omitted}} as string is optional, got table!)")
        assert(raised(saveMap, {{}}) == "saveMap: bad argument #1 type (save location path and file name as string is optional, got table!)")
        assert(raised(saveMap, "a.dat", "x") == "saveMap: bad argument #2 type (map format version as number is optional, got string!)")
    "#
    );
    let (_, dir) = run_in_profile("by-path", &chunk);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn json_map() {
    let chunk = format!(
        r#"{SMALL_MAP}
        -- a relative path is inside the profile directory, ".json" is added
        assert(saveJsonMap("kept") == true)
        local text = io.open(profile .. "/kept.json", "rb"):read("*a")
        assert(text:find('"formatVersion": 1,', 1, true), text)
        assert(saveJsonMap(profile .. "/other.JSON") == true)
        assert(io.open(profile .. "/other.JSON", "rb"))
        -- without a name the file goes into the map directory
        assert(saveJsonMap() == true)
        local value, message = saveJsonMap(profile .. "/no/such/dir/x.json")
        assert(value == nil and message:find('^could not open save file ".*/no/such/dir/x.json", reason: '), message)

        deleteRoom(1) setRoomName(2, "changed")
        assert(loadJsonMap("kept.json") == true)
        assert(getRoomName(1) == "Gate" and getRoomName(2) == "")
        assert(getRoomExits(1).north == 2)
        assert(getRoomUserData(2, "note") == "well")
        assert(getRoomAreaName(getRoomArea(1)) == "Town")

        -- a file that is no map leaves the map as it is
        local f = io.open(profile .. "/junk.json", "wb") f:write("not a map") f:close()
        value, message = loadJsonMap("junk.json")
        assert(value == nil and message:find('^could not parse file ".*/junk.json", reason: ".+" at offset %d+$'), message)
        value, message = loadJsonMap(profile .. "/missing.json")
        assert(value == nil and message == 'could not open file "' .. profile .. '/missing.json"', message)
        f = io.open(profile .. "/v2.json", "wb") f:write('{{"formatVersion": 2.5}}') f:close()
        value, message = loadJsonMap("v2.json")
        assert(value == nil and message == 'invalid format version "2.500" detected', message)
        value, message = loadJsonMap("")
        assert(value == nil and message == "a non-empty path and file name to read to must be provided", message)
        assert(getRoomName(1) == "Gate")

        assert(raised(loadJsonMap) == "loadJsonMap: bad argument #1 type (import pathFileName as string expected, got no value!)")
        assert(raised(saveJsonMap, {{}}) == "saveJsonMap: bad argument #1 type (export pathFileName as string is optional, got table!)")
    "#
    );
    let (_, dir) = run_in_profile("json", &chunk);
    let stored: Vec<_> = std::fs::read_dir(dir.join("map")).unwrap().collect();
    assert_eq!(stored.len(), 1);
    let name = stored[0].as_ref().unwrap().file_name().into_string().unwrap();
    assert!(
        name.ends_with("map.json") && name.len() == "2026-01-01#00-00-00map.json".len(),
        "{name}"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn stored_maps_apply_profile_palette_without_overwriting_serialized_colors() {
    let (lua, map) = setup();
    let dir = profile_dir("stored-palette");
    map.borrow_mut().profile_dir = Some(dir.clone());
    std::fs::create_dir(dir.join("map")).unwrap();
    lua.load(SMALL_MAP).exec().unwrap();
    // The first load normalizes a fresh QFont's style strategy. Compare
    // subsequent saves byte for byte, including all 16 on-disk slots.
    lua.load(r#"assert(saveMap("baseline.dat") and loadMap("baseline.dat"))"#)
        .exec()
        .unwrap();
    for (file, save) in [("one.dat", "saveMap"), ("two.JSON", "saveJsonMap")] {
        lua.load(format!(
            r#"
            for id=257,272 do setCustomEnvColor(id, 1, 2, 3) end
            assert({save}("map/{file}"))
            for id=257,272 do setCustomEnvColor(id, id-256, 50, 60, 70) end
            assert(loadMap())
            local palette=getCustomEnvColorTable()
            for id=257,272 do
                local r,g,b,a,known=getMapEnvColor(id)
                assert(known and r==id-256 and g==50 and b==60 and a==70)
                assert(palette[id][1]==r and palette[id][4]==a)
            end
            assert({save}("copy-{file}"))
        "#
        ))
        .exec()
        .unwrap();
        let path = dir.join("map").join(file);
        assert_eq!(
            std::fs::read(&path).unwrap(),
            std::fs::read(dir.join(format!("copy-{file}"))).unwrap()
        );
        std::fs::remove_file(path).unwrap();
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn save_map_and_load_map_without_a_path() {
    let (lua, map) = setup();
    let dir = profile_dir("stored");
    map.borrow_mut().profile_dir = Some(dir.clone());
    let exec = |chunk: &str| {
        if let Err(error) = lua.load(chunk).set_name("=lua").exec() {
            panic!("{error}");
        }
    };
    let stored = || {
        let mut names: Vec<String> = std::fs::read_dir(dir.join("map"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    };
    let aged = |name: &str, seconds: u64| {
        let file = std::fs::File::options()
            .write(true)
            .open(dir.join("map").join(name))
            .unwrap();
        let time = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000 + seconds);
        file.set_modified(time).unwrap();
    };

    // nothing stored yet
    exec("assert(loadMap() == false)");

    exec(SMALL_MAP);
    exec("assert(saveMap() == true)");
    let names = stored();
    assert_eq!(names.len(), 1);
    let name = &names[0];
    let digits = |range: std::ops::Range<usize>| name[range].bytes().all(|b| b.is_ascii_digit());
    assert!(name.len() == 26 && name.ends_with("map.dat"), "{name}");
    assert!(digits(0..4) && digits(5..7) && digits(8..10) && digits(11..13) && digits(14..16) && digits(17..19));
    assert_eq!(
        name.bytes().filter(|b| !b.is_ascii_digit()).collect::<Vec<_>>(),
        b"--#--map.dat",
        "{name}"
    );
    assert!(!map.borrow().rooms.unsaved);

    // the newest file wins, whatever its name; an empty path means the same
    exec(r#"setRoomName(1, "Newer") assert(saveMap("map/zz.DAT") == true)"#);
    exec(r#"setRoomName(1, "Middle") assert(saveMap("map/aa.dat") == true)"#);
    exec(r#"setRoomName(1, "Json") assert(saveMap("map/later.json") == true)"#);
    aged(name, 10);
    aged("aa.dat", 20);
    aged("zz.DAT", 30);
    aged("later.json", 40);
    exec(r#"assert(loadMap() == true) assert(getRoomName(1) == "Newer", getRoomName(1))"#);

    // a newest file that does not load is passed over
    std::fs::write(dir.join("map").join("broken.dat"), b"not a map").unwrap();
    aged("broken.dat", 50);
    aged("aa.dat", 45);
    exec(r#"assert(loadMap("") == true) assert(getRoomName(1) == "Middle", getRoomName(1))"#);

    // Explicit paths still select binary unless they end in .xml.
    exec(r#"assert(loadMap("map/later.json") and getRoomName(1) == "Json")"#);
    exec(r#"setRoomName(1, "Actual JSON") assert(saveJsonMap("map/profile.JsOn"))"#);
    aged("profile.JsOn", 60);
    exec(
        r#"
        assert(loadMap("map/aa.dat") and getRoomName(1) == "Middle")
        assert(not loadMap("map/profile.JsOn") and getRoomName(1) == "Middle")
        assert(loadMap() and getRoomName(1) == "Actual JSON")
        assert(getRoomExits(1).north == 2 and getRoomUserData(2,"note") == "well")
    "#,
    );
    assert!(!map.borrow().rooms.unsaved);
    std::fs::write(dir.join("map/profile.JsOn"), b"{").unwrap();
    aged("profile.JsOn", 60);
    exec(r#"assert(loadMap("") and getRoomName(1) == "Middle")"#);

    // without a profile directory there is nowhere to look or to save
    map.borrow_mut().profile_dir = None;
    exec("assert(loadMap() == false) assert(saveMap() == false)");
    std::fs::remove_dir_all(dir).unwrap();
}

/// Rooms 1 to 4 in a row going east and a special exit "jump" from 1 to 4.
const ROW: &str = r#"
for id = 1, 4 do
  assert(addRoom(id))
  assert(setRoomCoordinates(id, id, 0, 0))
end
for id = 1, 3 do
  assert(setExit(id, id + 1, "east"))
  assert(setExit(id + 1, id, "west"))
end
function path(from, to)
  local ok, weight, message = getPath(from, to)
  if not ok then return message end
  return table.concat(speedWalkPath, ",") .. " " .. table.concat(speedWalkDir, ",") .. " "
    .. table.concat(speedWalkWeight, ",") .. " " .. weight
end
"#;

fn run_row(chunk: &str) -> SharedMap {
    run(&format!("{ROW}{chunk}"))
}

#[test]
fn get_path() {
    run_row(
        r#"
        assert(path(1, 4) == "2,3,4 e,e,e 1,1,1 3")
        assert(type(speedWalkPath[1]) == "string" and type(speedWalkWeight[1]) == "string")
        assert(path(4, 3) == "3 w 1 1")
        local ok, weight = getPath(2, 2)
        assert(ok == true and weight == 0 and #speedWalkPath == 0 and #speedWalkDir == 0)

        local a, b = getPath(9, 1)
        assert(a == nil and b == "number 9 is not a valid source roomID", b)
        a, b = getPath(1, 9)
        assert(a == nil and b == "number 9 is not a valid target roomID", b)
        local good, message = pcall(getPath, 1)
        assert(not good and message == "getPath: bad argument #2 type (target roomID as number expected, got no value!)", message)

        -- No way: the tables of an earlier path are emptied.
        assert(addRoom(5))
        assert(path(1, 4))
        local c
        a, b, c = getPath(1, 5)
        assert(a == false and b == -1 and c == "getPath: no path found from the roomID 1 to roomID 5!", c)
        assert(#speedWalkPath == 0 and #speedWalkDir == 0 and #speedWalkWeight == 0)
        "#,
    );
}

/// Every change that makes another way the best one is seen by the next
/// search without anything else being done.
#[test]
fn a_changed_map_gives_a_new_path() {
    run_row(
        r#"
        assert(path(1, 4) == "2,3,4 e,e,e 1,1,1 3")

        assert(addSpecialExit(1, 4, "jump"))
        assert(path(1, 4) == "4 jump 1 1", path(1, 4))
        assert(lockSpecialExit(1, 4, "jump", true))
        assert(path(1, 4) == "2,3,4 e,e,e 1,1,1 3", path(1, 4))
        assert(lockSpecialExit(1, 4, "jump", false))
        assert(setExitWeight(1, "jump", 4))
        assert(path(1, 4) == "2,3,4 e,e,e 1,1,1 3", path(1, 4))
        assert(setRoomWeight(3, 5))
        assert(path(1, 4) == "4 jump 4 4", path(1, 4))
        assert(setRoomWeight(3, 1))
        assert(setExitWeight(1, "jump", 0))
        assert(path(1, 4) == "4 jump 1 1", path(1, 4))
        assert(removeSpecialExit(1, "jump"))
        assert(path(1, 4) == "2,3,4 e,e,e 1,1,1 3", path(1, 4))

        lockRoom(3, true)
        assert(path(1, 4) == "getPath: no path found from the roomID 1 to roomID 4!")
        lockRoom(3, false)
        assert(path(1, 4) == "2,3,4 e,e,e 1,1,1 3")

        assert(lockExit(2, "east", true))
        assert(path(1, 4) == "getPath: no path found from the roomID 1 to roomID 4!")
        assert(lockExit(2, "east", false))
        assert(path(1, 4) == "2,3,4 e,e,e 1,1,1 3")

        assert(setExit(2, 4, "up"))
        assert(path(1, 4) == "2,4 e,up 1,1 2", path(1, 4))
        assert(setExit(2, -1, "up"))
        assert(path(1, 4) == "2,3,4 e,e,e 1,1,1 3")

        assert(setExitWeight(2, "e", 7))
        assert(path(1, 4) == "2,3,4 e,e,e 1,7,1 9", path(1, 4))
        assert(setExitWeight(2, "e", 0))

        assert(deleteRoom(3))
        assert(path(1, 4) == "getPath: no path found from the roomID 1 to roomID 4!")
        assert(addRoom(3))
        assert(setExit(2, 3, "east"))
        assert(setExit(3, 4, "east"))
        assert(path(1, 4) == "2,3,4 e,e,e 1,1,1 3")
        "#,
    );
}

#[test]
fn a_loaded_map_gives_paths() {
    let (map, dir) = run_in_profile(
        "path-after-load",
        &format!(
            r#"{ROW}
            assert(path(1, 4) == "2,3,4 e,e,e 1,1,1 3")
            assert(saveMap("row.dat"))
            assert(deleteRoom(2))
            assert(path(1, 4) == "getPath: no path found from the roomID 1 to roomID 4!")
            assert(loadMap("row.dat"))
            assert(path(1, 4) == "2,3,4 e,e,e 1,1,1 3", path(1, 4))
            "#
        ),
    );
    assert_eq!(map.borrow().path.path_list, [2, 3, 4]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn mapper_callbacks_prevent_deletion_and_replacement() {
    let lua = Lua::new();
    let profile = mud_lua::profile::Profile::new("Mapper", "/tmp/profiles/Mapper");
    profile.register(&lua).unwrap();
    lua.load(PRELUDE).exec().unwrap();
    lua.load(ROW).exec().unwrap();
    lua.load(
        r#"
        area = addAreaName("Keep")
        assert(setRoomArea(2, area))
        centerview(1)
        function checkGuard()
          local warning = "nil|rooms and areas cannot be deleted, nor the map replaced, from inside an exit weight filter or map info callback"
          assert(two(deleteRoom(2)) == warning)
          assert(two(deleteRoom(999)) == warning)
          assert(two(deleteRoom(0)) == "nil|number 0 is not a valid roomID")
          assert(two(deleteArea(area)) == warning)
          assert(two(deleteArea("Keep")) == warning)
          assert(two(deleteMap()) == warning)
          assert(two(loadMap("missing.dat")) == warning)
          assert(two(loadJsonMap("missing.json")) == warning)
          assert(roomExists(2))
          return true
        end
        local checked
        setExitWeightFilter(function()
          checked = checkGuard()
        end)
        assert(path(1,4) == "2,3,4 e,e,e 1,1,1 3")
        assert(checked)
        setExitWeightFilter(nil)
        registerMapInfo("guard", function()
          assert(path(1,4) == "2,3,4 e,e,e 1,1,1 3")
          checkedInfo = checkGuard()
          error("exercise cleanup")
        end)
        enableMapInfo("guard")
        "#,
    ).exec().unwrap();
    profile.map_info_lines(&lua);
    lua.load("assert(checkedInfo) assert(deleteRoom(2)) assert(deleteArea(area)) assert(deleteMap())")
        .exec()
        .unwrap();
}

#[test]
fn exit_weight_filter_reapplying_existing_routes_does_not_restart_the_build() {
    run_row(
        r#"
        local function apply()
          assert(setExit(1, 2, "east"))
          assert(setExitWeight(1, "east", 5))
          assert(setRoomWeight(2, 3))
          assert(addSpecialExit(1, 4, "jump"))
        end
        apply()
        local calls = 0
        setExitWeightFilter(function()
          calls = calls + 1
          apply()
        end)
        assert(path(1, 4) == "4 jump 1 1")
        assert(calls == 7, calls)
        assert(path(1, 4) == "4 jump 1 1")
        assert(calls == 7, calls)
        "#,
    );
}

#[test]
fn exit_weight_filter() {
    run_row(
        r#"
        assert(addSpecialExit(1, 4, "jump"))
        assert(path(1, 4) == "4 jump 1 1")

        local asked = {}
        assert(setExitWeightFilter(function(room, exit)
          asked[#asked + 1] = room .. ":" .. exit
          if exit == "jump" then return false end
          if room == 2 and exit == "e" then return 6 end
        end) == true)
        assert(path(1, 4) == "2,3,4 e,e,e 1,6,1 8", path(1, 4))
        table.sort(asked)
        assert(table.concat(asked, " ") == "1:e 1:jump 2:e 2:w 3:e 3:w 4:w", table.concat(asked, " "))
        -- The graph is kept: the filter is not asked again.
        assert(path(4, 1) == "3,2,1 w,w,w 1,1,1 3")
        assert(#asked == 7)

        -- What the answers mean.
        local answers = {
          {"BLOCK", "2,3,4 e,e,e 1,1,1 3"}, {"Block", "2,3,4 e,e,e 1,1,1 3"}, {true, "4 jump 1 1"},
          {"other", "4 jump 1 1"}, {{}, "4 jump 1 1"}, {0, "4 jump 1 1"}, {-5, "4 jump 1 1"},
          {2.5, "4 jump 3 3"}, {2.4, "4 jump 2 2"}, {"2", "4 jump 2 2"}, {1e12, "2,3,4 e,e,e 1,1,1 3"},
        }
        for _, answer in ipairs(answers) do
          setExitWeightFilter(function(room, exit) if exit == "jump" then return answer[1] end end)
          assert(path(1, 4) == answer[2], tostring(answer[1]) .. " gives " .. path(1, 4))
        end

        -- A filter that fails changes nothing.
        setExitWeightFilter(function() error("no") end)
        assert(path(1, 4) == "4 jump 1 1")

        -- No path can be asked for from inside a filter; other functions work.
        local inside = {}
        setExitWeightFilter(function(room, exit)
          inside.path = {getPath(1, 4)}
          inside.go = {gotoRoom(4)}
          inside.name = getRoomName(room)
        end)
        assert(path(1, 4) == "4 jump 1 1")
        assert(inside.path[1] == nil and inside.path[2] == "a path cannot be found from inside an exit weight filter")
        assert(inside.go[1] == nil and inside.go[2] == inside.path[2])
        assert(inside.name == "")

        -- Reapplying a room's existing weight does not change the graph.
        local calls = 0
        setExitWeightFilter(function()
          calls = calls + 1
          setRoomWeight(3, 1)
        end)
        assert(path(1, 4) == "4 jump 1 1")
        assert(calls == 7, calls)
        assert(path(1, 4) == "4 jump 1 1")
        assert(calls == 7, calls)

        -- A real weight edit still causes one more build, then reuse.
        calls = 0
        setExitWeightFilter(function()
          calls = calls + 1
          setRoomWeight(3, 2)
        end)
        assert(path(1, 4) == "4 jump 1 1")
        assert(calls == 14, calls)
        assert(path(1, 4) == "4 jump 1 1")
        assert(calls == 14, calls)

        -- A filter that locks a room: the path avoids it.
        setExitWeightFilter(function(room, exit) if not roomLocked(4) then lockRoom(4, true) end end)
        assert(path(1, 4) == "getPath: no path found from the roomID 1 to roomID 4!")
        lockRoom(4, false)

        assert(setExitWeightFilter(nil) == true)
        assert(path(1, 4) == "4 jump 1 1")
        assert(setExitWeightFilter() == true)
        local good, message = pcall(setExitWeightFilter, 5)
        assert(not good and message == "setExitWeightFilter: bad argument #1 type (callback as function expected, got number!)", message)
        "#,
    );
}

#[test]
fn goto_room() {
    let map = run_row(
        r#"
        local walked
        function doSpeedWalk() walked = table.concat(speedWalkDir, ",") end

        local a, b = gotoRoom(4)
        assert(a == false and b == "the player does not have a valid roomID set, so there is no current room to walk from", b)
        assert(walked == nil)
        a, b = gotoRoom(9)
        assert(a == nil and b == "number 9 is not a valid target roomID", b)

        assert(centerview(1))
        assert(gotoRoom(4) == true)
        assert(walked == "e,e,e", walked)
        assert(speedWalkPath[3] == "4" and speedWalkWeight[3] == "1")

        assert(addRoom(5))
        a, b = gotoRoom(5)
        assert(a == false and b == "no path found from current room to room with id 5", b)
        assert(#speedWalkDir == 0 and walked == "e,e,e")

        -- A walking function may use the mapper, and what it raises is its own business.
        function doSpeedWalk() walked = getRoomName(1) .. #getPath(1, 4) error("tripped") end
        walked = nil
        assert(gotoRoom(3) == true)

        doSpeedWalk = nil
        assert(gotoRoom(2) == true)
        "#,
    );
    assert_eq!(map.borrow().path.target_id, 2);
}

#[test]
fn search_rooms_and_user_data() {
    run(r#"
        addAreaName("Town")
        for id = 1, 3 do addRoom(id) end
        setRoomName(1, "Town Square") setRoomName(2, "town hall") setRoomName(3, "Ärger")
        assert(keys(searchRoom("town")) == "1,2")
        assert(keys(searchRoom("town", true)) == "2" and searchRoom("town", true)[2] == "town hall")
        assert(keys(searchRoom("TOWN HALL", false, true)) == "2" and keys(searchRoom("TOWN", false, true)) == "")
        assert(keys(searchRoom("ärger")) == "3" and keys(searchRoom("ärger", true)) == "")
        assert(searchRoom(1) == "Town Square" and searchRoom("2") == "town hall")
        assert(two(searchRoom(99)) == "nil|number 99 is not a valid roomID")
        assert(raised(searchRoom, {}) == 'searchRoom: bad argument #1 ("room name" as string expected, got table!)')
        assert(raised(searchRoom, "a", 1) ==
            'searchRoom: bad argument #2 type ("case sensitive" as boolean is optional, got number!)')
        assert(raised(searchRoom, "a", true, "x") ==
            'searchRoom: bad argument #3 type ("exact match" as boolean is optional, got string!)')

        setRoomUserData(1, "type", "shop") setRoomUserData(2, "type", "inn")
        setRoomUserData(3, "type", "shop") setRoomUserData(3, "owner", "bob")
        assert(table.concat(searchRoomUserData(), ",") == "owner,type")
        assert(table.concat(searchRoomUserData("type"), ",") == "inn,shop")
        assert(table.concat(searchRoomUserData("type", "shop"), ",") == "1,3")
        assert(#searchRoomUserData("type", "Shop") == 0 and #searchRoomUserData("none") == 0)
        assert(raised(searchRoomUserData, {}) ==
            'searchRoomUserData: bad argument #1 type (key as string is optional, got table!)')
        assert(raised(searchRoomUserData, "a", {}) ==
            'searchRoomUserData: bad argument #2 type (value as string is optional, got table!)')

        local town = getAreaTable().Town
        setAreaUserData(town, "climate", "wet")
        assert(table.concat(searchAreaUserData(), ",") == "climate")
        assert(table.concat(searchAreaUserData("climate"), ",") == "wet")
        assert(table.concat(searchAreaUserData("climate", "wet"), ",") == tostring(town))
    "#);
}

#[test]
fn area_surveys() {
    run(r#"
        setAreaName(addAreaName("A"), "A") local a = getAreaTable().A
        local b = addAreaName("B")
        for _, id in ipairs({1, 2, 3}) do addRoom(id) setRoomArea(id, a) end
        addRoom(20) setRoomArea(20, b)
        setRoomCoordinates(1, 0, 0, 0) setRoomCoordinates(2, 0, 1, 0) setRoomCoordinates(3, 0, 1, 0)

        setExitStub(1, "w", true) setExitStub(1, "s", true) setExitStub(3, "up", true)
        local seen = getAreaExploration(a)
        assert(seen.rooms == 3 and seen.openExits == 3, seen.openExits)
        assert(table.concat(seen.roomsWithOpenExits, ",") == "1,3")
        assert(two(getAreaExploration(99)) == "nil|number 99 is not a valid area id")

        local at = getCollisionLocationsInArea(a)
        assert(#at == 1 and table.concat(at[1], ",") == "0,1,0", #at)
        assert(#getCollisionLocationsInArea(b) == 0)
        assert(two(getCollisionLocationsInArea(99)) == "nil|areaID 99 not found")

        setExit(1, 20, "n") setExit(20, 2, "s") addSpecialExit(20, 1, "climb") setExit(1, 2, "e")
        local links = getAreaConnections(a)
        assert(keys(links) == tostring(b), keys(links))
        local function show(list)
            local out = {}
            for i, way in ipairs(list) do out[i] = way.from .. ">" .. way.exit .. ">" .. way.to end
            return table.concat(out, " ")
        end
        assert(show(links[b].exits) == "1>north>20", show(links[b].exits))
        assert(show(links[b].entrances) == "20>climb>1 20>south>2", show(links[b].entrances))
        assert(show(getAreaConnections(b)[a].exits) == "20>climb>1 20>south>2")
        assert(two(getAreaConnections(99)) == "nil|number 99 is not a valid area id")
    "#);
}

#[test]
fn connect_exit_stub() {
    run(r#"
        local a, b = addAreaName("A"), addAreaName("B")
        local function room(id, x, y, z, area, ...)
            addRoom(id) setRoomArea(id, area) setRoomCoordinates(id, x, y, z)
            for _, dir in ipairs({...}) do assert(setExitStub(id, dir, true)) end
        end
        -- By direction: the nearest room that way, same column and floor, with a stub back.
        room(21, 0, 0, 0, a, "n", "e", "up")
        room(22, 0, 5, 0, a, "s")
        room(23, 0, 2, 0, a, "s")
        room(24, 0, -1, 0, a, "s")
        room(25, 1, 1, 0, a, "s")
        room(26, 0, 1, 1, a, "s")
        room(27, 0, 1, 0, b, "s")
        room(28, 0, 1, 0, a, "w")
        assert(connectExitStub(21, "n") == true)
        assert(getRoomExits(21).north == 23 and getRoomExits(23).south == 21)
        assert(#getExitStubs1(23) == 0 and table.concat(getExitStubs1(21), ",") == "4,9")
        assert(two(connectExitStub(21, "n")) ==
            "nil|fromID (21) does not have an exit stub in the given direction 'north' (1)")
        assert(two(connectExitStub(21, "east")) == "nil|fromID (21) does not have another room in the " ..
            "indicated direction 'east' (4) with an exit stub in the reverse direction to connect to in its area")
        assert(two(connectExitStub(99, "n")) == "nil|fromID (99) does not exist")
        assert(two(connectExitStub(21, "nowhere")) ==
            "nil|argument 2 as 'nowhere' cannot be parsed as a valid direction")

        -- By room: the one pair of stubs that face each other, across areas too.
        room(30, 0, 0, 5, a, "e", "n")
        room(31, 9, 9, 5, b, "w")
        room(32, 0, 0, 6, a, "w", "s")
        room(33, 0, 0, 7, a)
        assert(two(connectExitStub(30, 30)) == "nil|fromID and toID are the same (30)")
        assert(two(connectExitStub(30, 99)) == "nil|toID (99) room does not exist")
        assert(two(connectExitStub(33, 30)) == "nil|fromID (33) does not have any stub exits")
        assert(two(connectExitStub(30, 33)) == "nil|toID (33) does not have any stub exits")
        assert(two(connectExitStub(31, 32)) == "nil|no pairs of reverse stubs found between rooms 31 and 32")
        assert(two(connectExitStub(30, 32)) == "nil|multiple pairs of reverse stubs found between rooms 30 " ..
            "and 32, please try again with the three argument function and one of the follow directions: " ..
            "'north' (1), 'east' (4)")
        assert(connectExitStub(30, 31) == true and getRoomExits(30).east == 31 and getRoomExits(31).west == 30)

        -- By both.
        assert(two(connectExitStub(30, 32, "w")) ==
            "nil|fromID (30) does not have an exit stub in the given direction 'west' (5)")
        assert(two(connectExitStub(30, 31, "n")) ==
            "nil|toID (31) does not have an exit stub in the reverse direction 'south' (6) of that given 'north' (1)")
        assert(connectExitStub(30, 32, "n") == true and getRoomExits(32).south == 30)

        -- A number from 1 to 12 may be either.
        room(2, 50, 50, 50, a, "sw")
        room(40, 60, 60, 60, a, "ne", "w")
        assert(two(connectExitStub(40, 2)) == "nil|2 is too ambiguous a number to parse into a toID or a " ..
            "direction code as both are valid in this case. If this is a direction, try providing it as a string")
        assert(two(connectExitStub(40, 7)) == "nil|7 is not valid as a toID nor a direction code")
        assert(two(connectExitStub(40, 5)) == "nil|fromID (40) does not have another room in the indicated " ..
            "direction 'west' (5) with an exit stub in the reverse direction to connect to in its area")
        assert(connectExitStub(40, 2, "ne") == true and getRoomExits(2).southwest == 40)
        assert(raised(connectExitStub, 40) ==
            "connectExitStub: missing argument #2 (toID as number or direction as number or string expected)")
        assert(raised(connectExitStub, 40, {}) ==
            "connectExitStub: bad argument #2 type (toID or direction as number or string expected, got table!)")
    "#);
}

#[test]
fn highlights_and_environment_colours() {
    let map = run(r#"
        addRoom(1) addRoom(2)
        assert(highlightRoom(1, 255, 0, 10, 0, 20, 255, 1.5, 200, 100) == true)
        assert(highlightRoom(2, 300, 0, 0, 0, 0, 0, 2, 255, 255) == true)
        assert(highlightRoom(99, 1, 1, 1, 1, 1, 1, 1, 1, 1) == false)
        assert(raised(highlightRoom, 1, 1, 1, 1, 1, 1, 1, "x", 1, 1) ==
            "highlightRoom: bad argument #8 type (highlightRadius as number expected, got string!)")
        assert(raised(highlightRoom, 1, 1, 1, 1, 1, 1, 1, 1, 1) ==
            "highlightRoom: bad argument #10 type (color2Alpha as number expected, got no value!)")

        setCustomEnvColor(300, 1, 2, 3, 255) setCustomEnvColor(301, 1, 2, 3, 255)
        setRoomEnv(2, 300) setRoomEnv(1, 300)
        assert(two(unsetCustomEnvColor(300)) == "nil|environment ID 300 is still used by room ID 1")
        setRoomEnv(1, 5) setRoomEnv(2, 5)
        assert(unsetCustomEnvColor(300) == true and getCustomEnvColorTable()[300] == nil)
        assert(getCustomEnvColorTable()[301] ~= nil)
        assert(two(unsetCustomEnvColor(300)) == "nil|environment ID 300 does not have a custom color")
        assert(two(unsetCustomEnvColor(260)) ==
            "nil|environment ID 260 is one of the 16 default colors {257 to 272}, which cannot be removed")
    "#);
    let map = map.borrow();
    let room = map.rooms.room(1).unwrap();
    assert!(room.highlight);
    assert_eq!(
        room.highlight_color,
        Color {
            r: 255,
            g: 0,
            b: 10,
            a: 200
        }
    );
    assert_eq!(
        room.highlight_color2,
        Color {
            r: 0,
            g: 20,
            b: 255,
            a: 100
        }
    );
    assert_eq!(room.highlight_radius, 1.5);
    assert_eq!(map.rooms.room(2).unwrap().highlight_color, Color::BLACK);
}

#[test]
fn add_custom_line() {
    let map = run(r##"
        local a, b = addAreaName("A"), addAreaName("B")
        for id = 1, 3 do addRoom(id) setRoomArea(id, id == 3 and b or a) end
        setRoomCoordinates(2, 4, 7, 0)
        setExit(1, 2, "n") addSpecialExit(1, 2, "climb")
        local red = {255, 0, 0}
        assert(addCustomLine(1, 2, "north", "dot line", {10, 20, 30}, true) == true)
        assert(addCustomLine(1, {{1, 1.5, 0}, {2, 2, 0}}, "climb", "dash dot dot line", red, false) == true)

        assert(two(addCustomLine(9, 2, "n", "solid line", red, false)) == "nil|number 9 is not a valid roomID")
        assert(two(addCustomLine(1, 9, "n", "solid line", red, false)) == "nil|number 9 is not a valid target roomID")
        assert(two(addCustomLine(1, 3, "n", "solid line", red, false)) == "nil|target room is in area 'B' (ID: " ..
            b .. ") which is not the one 'A' (ID: " .. a .. ") in which this custom line is to be drawn")
        assert(raised(addCustomLine, 1, "x", "n", "solid line", red, false) == "addCustomLine: bad argument #2 " ..
            "type (target roomID as number or coordinate list as table expected, got string!)")
        assert(raised(addCustomLine, 1, {5}, "n", "solid line", red, false) == "addCustomLine: bad argument #2 " ..
            "table item index #1 type (coordinate list must be a table containing tables of three coordinates, " ..
            "got number as indicated item!)")
        assert(raised(addCustomLine, 1, {{1, 2, 0}, {1, "a", 0}}, "n", "solid line", red, false) ==
            "addCustomLine: bad argument #2 table item index #2 inner table item #2 type (coordinates list as " ..
            "table containing tables of three numbers (x, y and z coordinates} expected, but got a string as " ..
            "the y-coordinate at that index!)")
        assert(two(addCustomLine(1, {{1, 2, 0}, {3e9, 2, 0}}, "n", "solid line", red, false)) ==
            "nil|the x-coordinate of point #2 is outside the range of room coordinates")
        assert(two(addCustomLine(1, {}, "n", "solid line", red, false)) ==
            "nil|missing coordinates to create the line to")
        assert(two(addCustomLine(1, {{1, 2, 0}, {1, 2}}, "n", "solid line", red, false)):find("^nil|mismatch in numbers"))
        assert(two(addCustomLine(1, {{1, 2, 0}, {1, 2, 0}, {1, 2, 1}}, "n", "solid line", red, false)) ==
            "nil|the z values are not all on the same level (first wrong value is 1 at index 3)")
        assert(raised(addCustomLine, 1, 2, {}, "solid line", red, false) == "addCustomLine: bad argument #3 " ..
            "type (direction as string or number (between 1 and 12 inclusive) expected, got table!)")
        assert(two(addCustomLine(1, 2, "s", "solid line", red, false)) ==
            "nil|roomID 1 does not have an exit in a direction that can be identified from 's'")
        assert(two(addCustomLine(1, 2, "n", "wavy", red, false)) == 'nil|line style must be "solid line", ' ..
            '"dot line", "dash line", "dash dot line" or "dash dot dot line", got "wavy"')
        assert(raised(addCustomLine, 1, 2, "n", "solid line", 5, false) ==
            "addCustomLine: bad argument #5 type (RGB color components as a table expected, got number!)")
        assert(two(addCustomLine(1, 2, "n", "solid line", {1, 2}, false)) == "nil|the color table in the fifth " ..
            "argument has no blue color component (item #3) but red, green and blue are all needed")
        assert(raised(addCustomLine, 1, 2, "n", "solid line", {1, "2", 3}, false) == "addCustomLine: bad argument " ..
            "#5 table item #2 type (green color component as a number between 0 and 255 expected, got string!)")
        assert(two(addCustomLine(1, 2, "n", "solid line", {256, 2, 3}, false)) == "nil|red color component in " ..
            "the table of the fifth argument is 256 which is out of the valid range (0 to 255)")
        assert(raised(addCustomLine, 1, 2, "n", "solid line", red, 1) ==
            "addCustomLine: bad argument #6 type (end with arrow as boolean expected, got number!)")
    "##);
    let map = map.borrow();
    let lines = map.rooms.room(1).unwrap().custom_lines();
    assert_eq!(lines.len(), 2, "{:?}", lines.keys());
    let north = &lines["n"];
    assert_eq!(north.points, vec![(4.0, 7.0)]);
    assert_eq!(
        (north.color, north.style, north.arrow),
        (Color::rgb(10, 20, 30), LineStyle::Dot, true)
    );
    let climb = &lines["climb"];
    assert_eq!(climb.points, vec![(1.0, 1.5), (2.0, 2.0)]);
    assert_eq!((climb.style, climb.arrow), (LineStyle::DashDotDot, false));
}

#[test]
fn map_labels() {
    let (lua, map) = setup();
    {
        let mut m = map.borrow_mut();
        m.rooms.add_area_id(5);
        m.rooms.add_area_id(6);
        let labels = &mut m.rooms.area_mut(5).unwrap().labels;
        let label = |text: &str, pix: &[u8], temporary: bool| MapLabel {
            pos: (1.5, -2.0, 3.0),
            size: (4.0, 2.5),
            text: text.to_owned(),
            fg_color: Color::rgb(1, 2, 3),
            bg_color: Color::rgb(4, 5, 6),
            pix: pix.to_vec(),
            show_on_top: true,
            no_scaling: true,
            temporary,
            ..MapLabel::default()
        };
        labels.insert(0, label("Inn", b"Ma", false));
        labels.insert(2, label("Inn", b"M", true));
        labels.insert(3, label("", b"Man", false));
        m.rooms.unsaved = false;
    }
    let chunk = r#"
        assert(keys(getMapLabels(5)) == "0,2,3" and getMapLabels(5)[2] == "Inn" and getMapLabels(5)[3] == "")
        assert(keys(getMapLabels(6)) == "" and keys(getMapLabels(9)) == "" and keys(getMapLabels(9, false)) == "")
        assert(two(getMapLabels(9, true)) == "nil|areaID 9 does not exist")

        local label = getMapLabel(5, 0)
        assert(keys(label) == "BgColor,FgColor,Height,OnTop,Pixmap,Scaling,Temporary,Text,Width,X,Y,Z", keys(label))
        assert(label.X == 1.5 and label.Y == -2 and label.Z == 3 and label.Width == 4 and label.Height == 2.5)
        assert(label.Text == "Inn" and label.OnTop == true and label.Scaling == false and label.Temporary == false)
        assert(label.FgColor.r == 1 and label.FgColor.g == 2 and label.FgColor.b == 3 and label.BgColor.b == 6)
        assert(label.Pixmap == "TWE=" and getMapLabel(5, 2).Pixmap == "TQ==" and getMapLabel(5, 3).Pixmap == "TWFu")
        assert(keys(getMapLabel(5, "Inn")) == "0,2" and getMapLabel(5, "Inn")[2].Temporary == true)
        assert(keys(getMapLabel(5, "")) == "3" and keys(getMapLabel(5, "inn")) == "")
        assert(keys(getMapLabel(6, 4)) == "")
        assert(two(getMapLabel(5, 1)) == "nil|labelID 1 does not exist in area with areaID 5")
        assert(two(getMapLabel(5, -1)) == "nil|labelID -1 is invalid, it must be zero or greater")
        assert(two(getMapLabel(9, 1)) == "nil|areaID 9 does not exist")
        assert(raised(getMapLabel, 5, {}) ==
            "getMapLabel: bad argument #2 type (labelID as number or labelText as string expected, got table!)")

        assert(two(deleteMapLabel(5, -1)) == "nil|labelID -1 is invalid, it must be zero or greater")
        assert(two(deleteMapLabel(9, 1)) == "nil|areaID 9 does not exist")
        assert(two(deleteMapLabel(5, 1)) == "nil|labelID 1 does not exist in area with areaID 5")
        assert(deleteMapLabel(5, 2) == true and keys(getMapLabels(5)) == "0,3")
    "#;
    lua.load(chunk).set_name("=lua").exec().unwrap();
    assert!(!map.borrow().rooms.unsaved, "a temporary label is not saved");
    lua.load("assert(deleteMapLabel(5, 0) == true)").exec().unwrap();
    assert!(map.borrow().rooms.unsaved);
    assert_eq!(map.borrow().rooms.area(5).unwrap().labels.len(), 1);
}

#[test]
fn environments_distinguish_profile_colors_remaps_and_fallbacks() {
    let (lua, map) = setup();
    map.borrow_mut()
        .env_colors
        .extend([(40, 1), (41, 16), (42, 196), (43, 232), (44, 999), (45, 300)]);
    lua.load(
        r#"
        function checkEnv(id, r,g,b,a,defined)
            local cr,cg,cb,ca,ok=getMapEnvColor(id)
            assert(cr==r and cg==g and cb==b and ca==a and ok==defined, id)
        end
        checkEnv(1,128,0,0,255,false)
        checkEnv(40,128,0,0,255,true)
        checkEnv(41,128,128,128,255,true)
        checkEnv(42,255,0,0,255,true)
        checkEnv(43,8,8,8,255,true)
        checkEnv(44,128,0,0,255,false)
        assert(setCustomEnvColor(196,12,13,14))
        checkEnv(42,12,13,14,255,true)
        assert(setCustomEnvColor(300,1,2,3,4))
        checkEnv(45,1,2,3,4,true)
        assert(setCustomEnvColor(257,5,6,7,8))
        checkEnv(40,5,6,7,8,true)
        checkEnv(44,5,6,7,8,false)
        checkEnv(257,5,6,7,8,true)
    "#,
    )
    .exec()
    .unwrap();
    map.borrow_mut().clear();
    lua.load("checkEnv(257,5,6,7,8,true); assert(getCustomEnvColorTable()[257][4]==8)")
        .exec()
        .unwrap();
}

#[test]
fn import_ire_xml_and_save_as_binary() {
    let (_, dir) = run_in_profile(
        "ire-xml",
        r#"
        local f = assert(io.open(profile .. "/world.XML", "wb"))
        f:write([[<?xml version="1.0" encoding="UTF-8"?>
        <map>
          <areas><area id="7" name="Coast"/><area id="8" name="Coast"/></areas>
          <rooms>
            <room id="10" title="Bay &amp; docks" area="7" environment="200">
              <coord x="20" y="-3" z="2"/>
              <exit direction="northeast" target="11" door="2"/>
              <exit special="1" command="board ferry" target="12" hidden="1" door="1"/>
              <features><feature type="shop"/><feature type="bank"/></features>
            </room>
            <room id="11" title="Hill" area="7"><exit direction="southwest" target="10"/></room>
            <room id="12" title="Ferry" area="8"/>
          </rooms>
          <environments><environment id="200" color="196"/></environments>
        </map>]])
        f:close()
        assert(loadMap("world.XML"))
        assert(getRoomAreaName(8)=="Coast_001")
        assert(getRoomName(10)=="Bay & docks" and getRoomEnv(10)==200)
        local r,g,b,a,ok = getMapEnvColor(200)
        assert(ok and r==255 and g==0 and b==0 and a==255)
        local x,y,z = getRoomCoordinates(10)
        assert(x==20 and y==-3 and z==2)
        assert(getRoomUserData(10,"feature-shop")=="true" and getRoomUserData(10,"feature-bank")=="true")
        assert(getRoomExits(10).northeast==11 and getDoors(10).ne==2)
        assert(getSpecialExitsSwap(10)["board ferry"]==12 and getDoors(10)["board ferry"]==3)
        assert(getPath(11,10))
        assert(saveMap("converted.dat"))
        deleteRoom(10)
        assert(loadMap("converted.dat") and getRoomName(10)=="Bay & docks")
        assert(getDoors(10)["board ferry"]==3)
    "#,
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn create_map_labels_respect_defaults_id_gaps_and_temporary_state() {
    let (lua, map) = setup();
    map.borrow_mut().rooms.add_area_id(5);
    map.borrow_mut().rooms.unsaved = false;
    lua.load(
        r#"
        function label(area, text, ...)
            return createMapLabel(area,text,1.5,-2,1.6,1,2,3,4,5,6,...)
        end
        assert(label(88,"missing") == -1 and label(5,"")==-1)
        assert(label(5,"invalid",0,12)==-1 and label(5,"invalid",0/0,12)==-1)
        assert(not pcall(label,5,"incomplete",12))
        assert(not pcall(label,5,"incomplete",30,12,true,false,"Sans",255,100,true,0))
        assert(label(5,"temporary",30,12,true,false,"Sans",255,100,true)==0)
        assert(getMapLabel(5,0).Temporary)
    "#,
    )
    .exec()
    .unwrap();
    assert!(!map.borrow().rooms.unsaved);
    lua.load(
        r#"
        assert(label(5,"Inn")==1)
        local p = getMapLabel(5,1)
        assert(p.Text=="Inn" and p.X==1.5 and p.Y==-2 and p.Z==2)
        assert(p.OnTop and not p.Scaling and not p.Temporary and p.Pixmap=="")
        assert(deleteMapLabel(5,0))
        assert(label(5,"館館\nB")==0)
        local q = getMapLabel(5,0)
        assert(q.Width>p.Width and q.Height==2*p.Height)
    "#,
    )
    .exec()
    .unwrap();
    let m = map.borrow();
    assert!(m.rooms.unsaved);
    let label = &m.rooms.area(5).unwrap().labels[&1];
    assert_eq!(label.fg_color, label.outline_color);
    assert_eq!(label.bg_color.a, 50);
    assert_eq!(label.click_size, label.size);
}

#[test]
fn permanent_text_labels_survive_binary_and_json_maps() {
    let (map, dir) = run_in_profile(
        "text-labels",
        r#"
        local a = addAreaName("Gate")
        addRoom(1,a)
        assert(createMapLabel(a,"Gate",1,2,3,100,101,102,4,5,6,30,14,false,false,"Serif",100,42,false,7,8,9)==0)
        assert(createMapLabel(a,"Here",1,2,3,1,2,3,4,5,6,30,14,false,true,"Serif",100,42,true)==1)
        local function check()
            local item = getMapLabel(a,0)
            assert(item.Text=="Gate" and not item.OnTop and item.Scaling)
            assert(item.Width>0 and item.Height>0 and item.FgColor.r==100 and item.BgColor.g==5)
            assert(getMapLabels(a)[1]==nil)
        end
        assert(saveMap("labels.dat"))
        assert(loadMap("labels.dat"))
        check()
        assert(saveJsonMap("labels.json"))
        assert(loadJsonMap("labels.json"))
        check()
    "#,
    );
    let m = map.borrow();
    let area = m.rooms.area_id_by_name("Gate").unwrap();
    let label = &m.rooms.area(area).unwrap().labels[&0];
    assert_eq!(label.font, "Serif|14|50|0");
    assert_eq!(label.fg_color.a, 100);
    assert_eq!(label.bg_color.a, 42);
    assert_eq!(
        label.outline_color,
        Color {
            r: 7,
            g: 8,
            b: 9,
            a: 100
        }
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn image_labels_validate_before_mutation_and_embed_pixels_across_map_formats() {
    let (lua, map) = setup();
    let home = profile_dir("image-labels");
    // Static 1x1 RGBA image, including a real IDAT stream and valid checksums.
    let png: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 31, 21,
        196, 137, 0, 0, 0, 13, 73, 68, 65, 84, 120, 156, 99, 96, 56, 241, 255, 63, 0, 5, 90, 2, 199, 115, 245, 61, 84,
        0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];
    let mut corrupt = png.to_vec();
    corrupt[42] ^= 1;
    std::fs::write(home.join("bad.png"), corrupt).unwrap();
    std::fs::write(home.join("trailing.png"), [png, png].concat()).unwrap();
    std::fs::write(home.join("pin.png"), png).unwrap();
    {
        let mut m = map.borrow_mut();
        m.profile_dir = Some(home.clone());
        m.rooms.add_area_id(5);
        m.rooms.add_room(1);
        m.rooms.set_room_area(1, 5);
        m.rooms.unsaved = false;
    }
    lua.load(
        r#"
        function image(name, temporary)
            return createMapImageLabel(5, name, -1.5, 2, 3, 1.25, 2.5, 30, true, temporary)
        end
        for _, name in ipairs({"missing.png","bad.png","trailing.png"}) do
            local id, msg = image(name, false)
            assert(id == nil and msg == "image file '" .. name .. "' could not be read", name)
        end
        assert(createMapImageLabel(6,"missing.png",0,0,0,1,1,30,true)==-1)
        assert(createMapImageLabel(5,"pin.png",0,0,0,1,1,0/0,true)==-1)
        assert(not pcall(createMapImageLabel,5,"pin.png",0,0,0,1,1,30))
        assert(image("pin.png",true)==0 and getMapLabel(5,0).Temporary)
    "#,
    )
    .exec()
    .unwrap();
    assert!(!map.borrow().rooms.unsaved);
    lua.load("assert(createMapImageLabel(5,'pin.png',-1.5,2,3,1.25,2.5,30,true)==1)")
        .exec()
        .unwrap();
    assert!(map.borrow().rooms.unsaved);
    let scaled = map.borrow().rooms.area(5).unwrap().labels[&1].pix.clone();
    assert!(mud_core::map::valid_label_png(&scaled));
    assert_eq!(&scaled[16..24], &[0, 0, 0, 38, 0, 0, 0, 75]);
    std::fs::remove_file(home.join("pin.png")).unwrap();
    lua.load(
        r#"
        local expected = getMapLabel(5,1).Pixmap
        local function check()
            assert(getMapLabels(5)[0] == nil and getMapLabels(5)[1] == "")
            local l = getMapLabel(5,1)
            assert(l.OnTop and l.Scaling and not l.Temporary)
            assert(l.X == -1.5 and l.Y == 2 and l.Z == 3 and l.Width == 1.25 and l.Height == 2.5)
            assert(l.Pixmap == expected)
        end
        assert(saveMap("pins.dat") and loadMap("pins.dat"))
        check()
        assert(saveJsonMap("pins.json") and loadJsonMap("pins.json"))
        check()
    "#,
    )
    .exec()
    .unwrap();
    assert_eq!(map.borrow().rooms.area(5).unwrap().labels[&1].pix, scaled);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn menu_arguments_hierarchy_visibility_and_removal() {
    let (lua, map) = setup();
    lua.load(
        r#"
        assert(addMapMenu("inspect",nil,"Look"))
        assert(addMapMenu("coast","inspect"))
        assert(addMapEvent("fish","onFish","coast","Fish here","rod",3))
        local e=getMapEvents().fish
        assert(e["event name"]=="onFish" and e["display name"]=="Fish here" and e.parent=="coast")
        assert(table.concat(e.arguments,",")=="rod,3")
        assert(getMapMenus().Look=="top-level" and getMapMenus(true).coast.parent=="inspect")
        assert(getMapMenuPriority("fish")==0 and setMapMenuPriority("fish",-3) and getMapMenuPriority("fish")==-3)
        assert(hideMapMenuItem("moveRoom") and hideMapMenuItem("configureRoom"))
        assert(table.concat(getHiddenMapMenuItems(),",")=="configureRoom,moveRoom")
        assert(showMapMenuItem("moveRoom") and not hideMapMenuItem("banana"))
        assert(removeMapMenu("inspect") and not next(getMapMenus()) and not next(getMapEvents()))
        assert(not removeMapMenu("inspect") and not removeMapEvent("fish") and not getMapMenuPriority("fish"))
        assert(addMapEvent("orphan","go","missing") and removeMapMenu("missing"))
        assert(addMapMenu("a","b") and addMapMenu("b","a") and removeMapMenu("b"))
        assert(addMapEvent("event","go") and removeMapEvent("event"))
    "#,
    )
    .exec()
    .unwrap();
    assert!(!map.borrow().rooms.unsaved);
}

#[test]
fn area_graph_counts_exits_and_restores_layout() {
    let (lua, map) = setup();
    lua.load(
        r#"
        local a,b,c=addAreaName("Harbour"),addAreaName("Market"),addAreaName("Sea")
        addRoom(1,a); addRoom(2,b); addRoom(3,b)
        setExit(1,2,"n"); setExit(2,1,"s"); setExit(2,3,"e")
        addSpecialExit(1,3,"catch ferry")
        local g=getAreaGraph()
        assert(g.areas[-1]==nil and g.areas[c].rooms==0)
        assert(g.areas[b].name=="Market" and g.areas[b].rooms==2 and g.areas[b].radius>=2)
        assert(#g.links==1 and g.links[1].from==a and g.links[1].to==b and g.links[1].exits==3)
        assert(not setAreaGraphPosition(-1,1,2))
        assert(not setAreaGraphPosition(404,1,2))
        assert(not setAreaGraphPosition(a,math.huge,1))
        assert(not setAreaGraphPosition(a,1,0/0))
        assert(setAreaGraphPosition(a,-12.5,10))
        assert(resetAreaGraphLayout(true))
        local node=getAreaGraph().areas[a]
        assert(node.pinned and node.x==-12.5 and node.y==10)
    "#,
    )
    .exec()
    .unwrap();
    let layout = map.borrow().user_data["system.areaGraphLayout"].clone();
    assert!(layout.contains("-12.5"));
    map.borrow_mut().rooms.unsaved = false;
    lua.load("assert(getAreaGraph().areas[1].pinned)").exec().unwrap();
    assert!(!map.borrow().rooms.unsaved);
    lua.load("assert(resetAreaGraphLayout()); assert(not getAreaGraph().areas[1].pinned)")
        .exec()
        .unwrap();
    assert!(map.borrow().rooms.unsaved);
}

#[test]
fn environment_kit_names_guesses_and_user_data() {
    let map = run(r#"
        local key="system.mapStyle.environmentKits"
        for _,sample in ipairs({{"forest",25,195,40},{"road",120,120,120},{"water",0,100,220},
            {"building",255,255,255},{"road",100,60,30},{"building",255,85,0},{"road",5,5,20}}) do
            assert(setCustomEnvColor(301,sample[2],sample[3],sample[4]))
            assert(two(getMapEnvironmentKit(301))==sample[1].."|false")
        end
        assert(setMapEnvironmentKit(301," Water "))
        assert(not setMapEnvironmentKit(301,"sky"))
        assert(two(getMapEnvironmentKit(301))=="water|true")
        assert(getMapEnvironmentKits()[301]=="water")
        assert(setMapEnvironmentKit(301,nil) and not getMapUserData(key))
        assert(two(getMapEnvironmentKit(301))=="road|false")
        assert(setMapUserData(key,"[]"))
        assert(not setMapEnvironmentKit(1,"forest") and getMapUserData(key)=="[]")
        assert(setMapUserData(key,'{"1":"plain","42":"future","bad":1}'))
        assert(keys(getMapEnvironmentKits())=="1")
        assert(setMapEnvironmentKit(301,"building"))
        assert(getMapUserData(key):find("future"))
        assert(setMapEnvironmentKit(1) and setMapEnvironmentKit(301,""))
        assert(next(getMapEnvironmentKits())==nil)
    "#);
    assert!(map.borrow().rooms.unsaved);
}

#[test]
fn environment_kits_round_trip_in_mudlet_maps() {
    use mud_core::map::file;
    let (_, map) = setup();
    let (lua, source) = setup();
    lua.load(r#"assert(setMapEnvironmentKit(302,"forest"))"#)
        .exec()
        .unwrap();
    let bytes = file::save(&source.borrow(), 20).unwrap();
    file::load(&mut map.borrow_mut(), &bytes).unwrap();
    assert_eq!(mud_core::map::environment::stored(&map.borrow())[&302], "forest");
}

#[test]
fn audit_repairs_live_room_references_and_stale_membership() {
    let (lua, map) = setup();
    let area = {
        let mut m = map.borrow_mut();
        let area = m.rooms.add_area_named("Extra");
        m.rooms.restore_single_room(-3, mud_core::map::Room::new(-3));
        m.rooms.set_area_rooms(area, &std::collections::BTreeSet::from([-3]));
        m.player_room = Some(-3);
        m.rooms.unsaved = false;
        area
    };
    lua.load("assert(select('#', auditAreas()) == 0); assert(getPlayerRoom() > 0)")
        .exec()
        .unwrap();
    let m = map.borrow();
    let id = m.player_room.unwrap();
    assert!(m.rooms.area(area).unwrap().rooms().is_empty());
    assert!(m.rooms.area(-1).unwrap().rooms().contains(&id));
    assert!(m.rooms.unsaved);
}

#[test]
fn export_area_image_defaults_to_player_and_reports_errors() {
    let (lua, _) = setup();
    let path = std::env::temp_dir().join(format!("mud-lua-area-{}.png", std::process::id()));
    lua.globals().set("path", path.to_str().unwrap()).unwrap();
    lua.load(
        r#"
        assert(exportAreaImage(nil, path) == nil)
        local area = addAreaName("Harbor")
        addRoom(1, area)
        setRoomCoordinates(1, 2, 3, -4)
        assert(centerview(1))
        assert(exportAreaImage(nil, path, false) == nil)
        assert(exportAreaImage(999, path) == nil)
        local ok, err = exportAreaImage(area, path, 0)
        assert(ok == false and type(err) == "string")
        assert(exportAreaImage(area, path .. ".jpg", -4) == false)
        assert(exportAreaImage(nil, path))
    "#,
    )
    .exec()
    .unwrap();
    let image = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert!(image.starts_with(b"\x89PNG\r\n\x1a\n"));
}

#[test]
fn deleting_route_rooms_invalidates_only_affected_walks() {
    let map = run_row(
        r#"
        assert(centerview(1))
        assert(gotoRoom(3))
        assert(deleteRoom(4))
        assert(table.concat(speedWalkPath, ",") == "2,3")
        assert(deleteRoom(2))
        assert(#speedWalkPath == 0 and #speedWalkDir == 0 and #speedWalkWeight == 0)
        assert(getPlayerRoom() == 1)
        assert(setExit(1, 3, "east"))
        assert(gotoRoom(3))
        assert(deleteRoom(1))
        assert(#speedWalkPath == 0)
        assert(addRoom(1))
        assert(getPlayerRoom() == 0)
        assert(deleteRoom(3))
    "#,
    );
    assert_eq!(map.borrow().path.target_id, 0);
}

#[test]
fn area_and_map_deletion_clear_locations_and_walks() {
    for argument in ["area", "'Port'"] {
        let map = run_row(&format!(
            r#"
            local area = assert(addAreaName("Port"))
            assert(setRoomArea(1, area))
            assert(setRoomArea(2, area))
            assert(centerview(1))
            assert(gotoRoom(2))
            assert(deleteArea({argument}))
            assert(#speedWalkPath == 0 and #speedWalkDir == 0 and #speedWalkWeight == 0)
            assert(getPlayerRoom() == 0)
            assert(centerview(3))
            assert(gotoRoom(4))
            assert(deleteMap())
            assert(#speedWalkPath == 0 and getPlayerRoom() == nil)
        "#
        ));
        assert_eq!(map.borrow().path.target_id, 0);
    }
}

#[test]
fn mounted_map_imports_follow_live_package_overlay() {
    let (lua, map) = setup();
    let dir = profile_dir("mounted_maps");
    map.borrow_mut().profile_dir = Some(dir.clone());
    std::fs::create_dir(dir.join("Charts")).unwrap();
    lua.globals().set("profile", mud_core::script_path(&dir)).unwrap();
    lua.load(SMALL_MAP).exec().unwrap();
    lua.load(
        r#"
        assert(saveMap("original.dat"))
        assert(saveJsonMap("original"))
        setRoomName(1,"Disk")
        assert(saveMap("Charts/world.dat"))
    "#,
    )
    .exec()
    .unwrap();
    let files = lua.create_table().unwrap();
    let key = |name: &str| format!("{}/Charts/{name}", mud_core::script_path(&dir));
    for ext in ["dat", "json"] {
        let data = std::fs::read(dir.join(format!("original.{ext}"))).unwrap();
        files
            .raw_set(key(&format!("world.{ext}")), lua.create_string(data).unwrap())
            .unwrap();
    }
    files.raw_set(key("world.XML"), r#"<map><areas><area id="1" name="Coast"/></areas><rooms><room id="8" area="1" title="Bay"/></rooms></map>"#).unwrap();
    files.raw_set(key("bad.dat"), "garbage").unwrap();
    lua.set_named_registry_value(mud_lua::profile::PACKAGE_RESOURCES, &files)
        .unwrap();
    lua.load(
        r#"
        assert(loadMap(profile.."/Charts/world.dat") and getRoomName(1)=="Gate")
        assert(loadMap("Charts/world.XML") and getRoomName(8)=="Bay")
        assert(loadJsonMap("Charts/world.json") and getRoomName(1)=="Gate")
        assert(not loadMap("Charts/bad.dat") and getRoomName(1)=="Gate")
        assert(not saveMap("Charts/world.dat"))
        local ok,why = saveJsonMap("Charts/world")
        assert(not ok and why=="package resources are read-only")
    "#,
    )
    .exec()
    .unwrap();
    assert!(!dir.join("Charts/world.json").exists());
    mud_lua::profile::unmount(&lua, &files, vec![key("world.dat")]).unwrap();
    lua.load(r#"assert(loadMap("Charts/world.dat") and getRoomName(1)=="Disk")"#)
        .exec()
        .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_map_press_raises_the_old_name_then_the_new_one_without_arguments() {
    let lua = Lua::new();
    let home = tempfile::tempdir().unwrap();
    let profile = mud_lua::profile::Profile::new("test", home.path());
    profile.register(&lua).unwrap();
    lua.load(
        r#"
        seen = {}
        for _, name in ipairs{"sysMapWindowMousePressed", "sysMapWindowMousePressEvent"} do
            registerAnonymousEventHandler(name, function(...)
                seen[#seen+1] = select('#', ...) .. ":" .. (...)
            end)
        end
    "#,
    )
    .exec()
    .unwrap();
    mud_lua::mapper::pressed(&lua, &profile.automation);
    let seen: String = lua.load(r#"return table.concat(seen, ",")"#).eval().unwrap();
    assert_eq!(seen, "1:sysMapWindowMousePressEvent,1:sysMapWindowMousePressed");
}

#[test]
fn a_room_click_follows_the_press_events_and_unknown_rooms_stay_silent() {
    use mud_lua::mapper::{MapButton, MapClick, MapSurface};
    let lua = Lua::new();
    let home = tempfile::tempdir().unwrap();
    let profile = mud_lua::profile::Profile::new("test", home.path());
    profile.register(&lua).unwrap();
    lua.load(
        r#"
        addRoom(7, addAreaName("Coast"))
        seen = {}
        for _, name in ipairs{"sysMapWindowMousePressed", "sysMapWindowMousePressEvent",
                              "mistMapRoomClick", "mistMapRoomHover"} do
            registerAnonymousEventHandler(name, function(...)
                local parts = {}
                for i = 1, select('#', ...) do parts[i] = tostring((select(i, ...))) end
                seen[#seen+1] = table.concat(parts, " ")
            end)
        end
    "#,
    )
    .exec()
    .unwrap();
    let click = |room, button| {
        mud_lua::mapper::pressed(&lua, &profile.automation);
        let click = MapClick {
            room,
            button,
            view: MapSurface::Map,
        };
        mud_lua::mapper::clicked(&lua, &profile.automation, &profile.map, click);
    };
    let hover = |room, view| mud_lua::mapper::hovered(&lua, &profile.automation, &profile.map, room, view);
    click(7, MapButton::Right);
    click(8, MapButton::Left);
    hover(Some(7), MapSurface::Atlas);
    hover(Some(8), MapSurface::Atlas);
    hover(None, MapSurface::Map);
    let seen: String = lua.load(r#"return table.concat(seen, ",")"#).eval().unwrap();
    assert_eq!(
        seen,
        "sysMapWindowMousePressEvent,sysMapWindowMousePressed,mistMapRoomClick 7 right map,\
         sysMapWindowMousePressEvent,sysMapWindowMousePressed,\
         mistMapRoomHover 7 atlas,mistMapRoomHover nil map"
    );
}

#[test]
fn map_lifecycle_events_observe_the_committed_edit() {
    let lua = Lua::new();
    let home = tempfile::tempdir().unwrap();
    let profile = mud_lua::profile::Profile::new("test", home.path());
    profile.register(&lua).unwrap();
    lua.load(
        r#"
        local parent, child = addAreaName("Parent"), addAreaName("Child")
        local changes, deleted, loaded = {}, 0, 0
        registerAnonymousEventHandler("sysAreaParentChanged", function(event, area, old, new)
            changes[#changes+1] = {area, old, new, getAreaParent(area)}
        end)
        registerAnonymousEventHandler("sysMapDeleted", function()
            if not next(getRooms()) then deleted = deleted + 1 end
        end)
        registerAnonymousEventHandler("sysMapLoaded", function()
            if getPath(1, 2) and speedWalkPath[1] == "2" then loaded = loaded + 1 end
        end)
        assert(setAreaParent(child, parent))
        assert(setAreaParent(child, parent))
        assert(#changes == 1, "one event per actual change")
        local c = changes[1]
        assert(c[1] == child and c[2] == nil and c[3] == parent and c[4] == parent)
        assert(addRoom(1, parent) and addRoom(2, child) and setExit(1, 2, "n"))
        assert(setRoomCoordinates(2, 3, 4, 5) and setRoomArea(1, child))
        assert(deleteArea(parent))
        c = changes[2]
        assert(#changes == 2 and c[1] == child and c[2] == parent and c[3] == nil and c[4] == nil)
        assert(saveMap("cycle.dat") and saveJsonMap("cycle.json"))
        assert(deleteMap() and deleted == 1)
        assert(not loadMap("missing.dat") and loaded == 0)
        assert(loadMap("cycle.dat") and loaded == 1)
        assert(deleteRoom(2) and not getPath(1, 2))
        assert(loadJsonMap("cycle.json") and loaded == 2)
        local x, y, z = getRoomCoordinates(2)
        assert(x == 3 and y == 4 and z == 5 and getRoomArea(1) == child)
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn map_lifecycle_skips_stale_child_notifications_after_reentrant_edits() {
    for edit in ["move", "remove", "replace"] {
        let lua = Lua::new();
        let home = tempfile::tempdir().unwrap();
        let profile = mud_lua::profile::Profile::new("test", home.path());
        profile.register(&lua).unwrap();
        lua.globals().set("edit", edit).unwrap();
        lua.load(
            r#"
            local parent, a, b = addAreaName("Parent"), addAreaName("A"), addAreaName("B")
            local other = addAreaName("Other")
            assert(a < b and setAreaParent(a, parent) and setAreaParent(b, parent))
            local events, changed = {}, false
            registerAnonymousEventHandler("sysAreaParentChanged", function(_, area, old, new)
                events[#events+1] = {area, old, new}
                if area ~= a then return end
                if edit == "move" then
                    changed = setAreaParent(b, other)
                elseif edit == "remove" then
                    changed = deleteArea(b)
                else
                    -- Reuse B's ID with the expected parent in a different map.
                    changed = deleteMap() and addAreaName("X") == parent
                        and addAreaName("Y") == a and addAreaName("Z") == b
                end
            end)
            assert(deleteArea(parent) and changed, edit)
            assert(events[1][1] == a and events[1][2] == parent and events[1][3] == nil)
            if edit == "move" then
                assert(events[2][1] == b and events[2][2] == nil and events[2][3] == other)
            end
            assert(#events == (edit == "move" and 2 or 1), "stale child event after " .. edit)
        "#,
        )
        .exec()
        .unwrap();
    }
}

#[test]
fn restored_layout_separates_growing_areas_without_moving_pins() {
    let (lua, _map) = setup();
    lua.load(
        r#"
        local a,b=addAreaName("Harbour"),addAreaName("Market")
        addRoom(1,a); addRoom(2,b)
        assert(setAreaGraphPosition(b,0,0))
        local first=getAreaGraph().areas
        for i=1,400 do
            assert(addRoom(i+2,a))
            assert(setRoomCoordinates(i+2,i%40,math.floor(i/10),0))
        end
        local nodes=getAreaGraph().areas
        assert(nodes[b].pinned and nodes[b].x==0 and nodes[b].y==0)
        assert(nodes[a].radius > first[a].radius)
        assert(math.sqrt(nodes[a].x^2+nodes[a].y^2) >= nodes[a].radius+nodes[b].radius)
        local again=getAreaGraph().areas[a]
        assert(again.x==nodes[a].x and again.y==nodes[a].y)
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn deleting_area_retires_its_pin_before_id_reuse() {
    let (lua, _map) = setup();
    lua.load(
        r#"
        local a,b=addAreaName("Harbour"),addAreaName("Market")
        addRoom(1,a); addRoom(2,b)
        assert(setAreaGraphPosition(a,500,500) and setAreaGraphPosition(b,25,30))
        assert(deleteArea(a) and setAreaName(a,"Reused"))
        assert(addRoom(3,a))
        local nodes=getAreaGraph().areas
        assert(not nodes[a].pinned and nodes[a].name=="Reused")
        assert(nodes[b].pinned and nodes[b].x==25 and nodes[b].y==30)
    "#,
    )
    .exec()
    .unwrap();
}
