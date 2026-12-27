//! Environment shaders cross the Lua boundary and the Mudlet map codecs.
use mlua::Lua;
use mud_core::map::{
    file, json,
    shaders::{self, Shader, ENV_PREFIX},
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
        for i=10,20 do assert(addRoom(i,area) and setRoomEnv(i,i+100)) end
    "#,
    )
    .exec()
    .unwrap();
    (lua, map)
}

fn resolved(map: &Map) -> BTreeMap<i32, Shader> {
    shaders::resolve(map, (10..=20).filter_map(|id| map.rooms.room(id)))
}

#[test]
fn shaders_are_checked_stored_and_removed() {
    let (lua, map) = setup();
    map.borrow_mut().rooms.unsaved = false;
    lua.load(
        r#"
        assert(setEnvShader(110,"Pack/sea.frag"))
        assert(setEnvShader(111,"/games/profile/Pack/fx/lava.FRAG",{speed=2.5}))
        local function refused(reason,...)
            local ok,why=setEnvShader(112,...)
            assert(not ok and why:find(reason,1,true),tostring(why))
        end
        for _,path in ipairs{"","sea.frag","Pack/sea.glb","/etc/sea.frag","/games/profile2/Pack/sea.frag",
            "../Pack/sea.frag","Pack//sea.frag","http://example.com/sea.frag","Pack/sea.frag?.frag",
            "Pack/"..("x"):rep(1024)..".frag"} do
            refused("package's folder",path)
        end
        for _,speed in ipairs{-1,11,0/0,1/0,"2",true} do refused("speed","Pack/a.frag",{speed=speed}) end
        refused("only option","Pack/a.frag",{scale=1})
    "#,
    )
    .exec()
    .unwrap();
    assert!(map.borrow().rooms.unsaved);
    let shader = |path: &str, speed| Shader {
        path: path.into(),
        speed,
    };
    let expected = BTreeMap::from([
        (10, shader("Pack/sea.frag", 0.0)),
        (11, shader("Pack/fx/lava.FRAG", 2.5)),
    ]);
    assert_eq!(resolved(&map.borrow()), expected);
    lua.load("assert(clearEnvShader(110) and setEnvShader(111,nil))")
        .exec()
        .unwrap();
    assert!(!map.borrow().user_data.keys().any(|key| key.starts_with(ENV_PREFIX)));
}

#[test]
fn shaders_survive_saving_are_limited_and_bad_data_is_ignored() {
    let (lua, map) = setup();
    lua.load(
        r#"
        for env=110,119 do assert(setEnvShader(env,"Pack/"..env..".frag")) end
        assert(setEnvShader(120,"Pack/111.frag",{speed=1}))
        setMapUserData("mist.envShader.110",'{"path":"../secret.frag","speed":0}')
    "#,
    )
    .exec()
    .unwrap();
    let map = map.borrow();
    let before = resolved(&map);
    // Eight files, by room number. Room 20 shares room 11's file.
    assert_eq!(
        before.keys().copied().collect::<Vec<_>>(),
        [11, 12, 13, 14, 15, 16, 17, 18, 20]
    );
    let (mut binary, mut text) = (Map::new(), Map::new());
    file::load(&mut binary, &file::save(&map, DEFAULT_MAP_VERSION).unwrap()).unwrap();
    json::load(&mut text, json::save(&map).as_bytes(), "shaders.json").unwrap();
    for loaded in [binary, text] {
        assert_eq!(resolved(&loaded), before);
    }
}
