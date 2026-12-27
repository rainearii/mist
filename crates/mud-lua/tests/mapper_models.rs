//! Room models cross the Lua boundary and the existing Mudlet map codecs.
use mlua::Lua;
use mud_core::map::{
    file, json,
    models::{self, Model, ENV_PREFIX, KEY},
    Map, DEFAULT_MAP_VERSION,
};
use mud_lua::mapper::{self, SharedMap};
use std::collections::BTreeMap;

fn setup() -> (Lua, SharedMap) {
    let lua = Lua::new();
    let mut map = Map::new();
    map.profile_dir = Some("/games/profile".into());
    let map = SharedMap::new(std::cell::RefCell::new(map));
    mapper::register(&lua, &map).unwrap();
    lua.load(
        r#"
        area=assert(addAreaName("Island"))
        for i=10,12 do assert(addRoom(i,area)) end
        assert(setRoomEnv(10,42) and setRoomEnv(11,42))
    "#,
    )
    .exec()
    .unwrap();
    (lua, map)
}

fn resolved(map: &Map) -> BTreeMap<i32, Model> {
    models::resolve(map, (10..=12).filter_map(|id| map.rooms.room(id)))
}

#[test]
fn models_are_checked_stored_and_removed() {
    let (lua, map) = setup();
    map.borrow_mut().rooms.unsaved = false;
    lua.load(
        r#"
        assert(setEnvModel(42,"Pack/hut.glb"))
        assert(setRoomModel(10,"/games/profile/Pack/models/ship.GLB",{scale=0.5,rotation=-90}))
        local function refused(reason,...)
            local ok,why=setRoomModel(...)
            assert(not ok and why:find(reason,1,true),tostring(why))
            ok,why=setEnvModel(...)
            if reason~="exist" then assert(not ok and why:find(reason,1,true),tostring(why)) end
        end
        for _,path in ipairs{"","ship.glb","Pack/ship.png","/etc/ship.glb","/games/profile2/Pack/ship.glb",
            "../Pack/ship.glb","Pack/../ship.glb","Pack//ship.glb","./Pack/ship.glb","http://example.com/ship.glb",
            "//example.com/ship.glb","Pack/ship.glb?.glb","Pack/a#.glb","Pack/a\nb.glb","Pack/"..("x"):rep(1024)..".glb"} do
            refused("package's folder",10,path)
        end
        for _,scale in ipairs{0,-1,101,0/0,1/0,"2"} do refused("scale",10,"Pack/a.glb",{scale=scale}) end
        for _,turn in ipairs{361,-361,0/0,true} do refused("rotation",10,"Pack/a.glb",{rotation=turn}) end
        refused("only options",10,"Pack/a.glb",{colour=1})
        refused("exist",99,"Pack/a.glb")
    "#,
    )
    .exec()
    .unwrap();
    assert!(map.borrow().rooms.unsaved);
    let found = resolved(&map.borrow());
    let own = Model {
        path: "Pack/models/ship.GLB".into(),
        scale: 0.5,
        rotation: -90.0,
    };
    let hut = Model {
        path: "Pack/hut.glb".into(),
        scale: 1.0,
        rotation: 0.0,
    };
    assert_eq!(found, BTreeMap::from([(10, own), (11, hut.clone())]));
    lua.load("assert(setRoomModel(10,nil))").exec().unwrap();
    assert_eq!(resolved(&map.borrow())[&10], hut);
    lua.load("assert(setEnvModel(42,nil))").exec().unwrap();
    let map = map.borrow();
    assert!(resolved(&map).is_empty());
    assert!(!map.rooms.room(10).unwrap().user_data.contains_key(KEY));
    assert!(!map.user_data.contains_key(&format!("{ENV_PREFIX}42")));
}

#[test]
fn models_survive_saving_and_bad_data_is_ignored() {
    let (lua, map) = setup();
    lua.load(
        r#"
        assert(setEnvModel(42,"Pack/hut.glb",{scale=3}))
        assert(setRoomModel(12,"Pack/ship.glb",{rotation=45}))
        setRoomUserData(10,"mist.model",'{"path":"../secret.glb","scale":1,"rotation":0}')
        setRoomUserData(11,"mist.model","nonsense")
    "#,
    )
    .exec()
    .unwrap();
    let map = map.borrow();
    let before = resolved(&map);
    // The rooms with bad data fall back to their environment's model.
    assert_eq!(before.keys().copied().collect::<Vec<_>>(), [10, 11, 12]);
    assert_eq!(before[&10], before[&11]);
    let (mut binary, mut text) = (Map::new(), Map::new());
    file::load(&mut binary, &file::save(&map, DEFAULT_MAP_VERSION).unwrap()).unwrap();
    json::load(&mut text, json::save(&map).as_bytes(), "models.json").unwrap();
    for loaded in [binary, text] {
        assert_eq!(resolved(&loaded), before);
        assert_eq!(loaded.rooms.room(11).unwrap().user_data[KEY], "nonsense");
    }
}
