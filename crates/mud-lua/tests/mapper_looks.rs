//! Scripted map looks cross the Lua boundary and the existing Mudlet map codecs.
use mlua::Lua;
use mud_core::map::{
    file, json,
    look::{Look, Resolver, Target, ENV_PREFIX, KEY},
    Map, DEFAULT_MAP_VERSION,
};
use mud_lua::mapper::{self, SharedMap};
use serde_json::json;

fn setup() -> (Lua, SharedMap) {
    let lua = Lua::new();
    let map = SharedMap::new(std::cell::RefCell::new(Map::new()));
    mapper::register(&lua, &map).unwrap();
    lua.load(
        r#"
        area=assert(addAreaName("Island"))
        assert(addRoom(10,area))
        assert(setRoomEnv(10,42))
    "#,
    )
    .exec()
    .unwrap();
    (lua, map)
}

#[test]
fn explicit_looks_merge_and_reset_independently() {
    let (lua, map) = setup();
    map.borrow_mut().rooms.unsaved = false;
    lua.load(
        r#"
        assert(next(getRoomLook(10))==nil)
        assert(setEnvLook(42,{color={0,128,255},opacity=0}))
        assert(setEnvLook(42,{shape="pyramid"}))
        assert(getEnvLook(42).color[2]==128 and getEnvLook(42).opacity==0)
        assert(next(getRoomLook(10))==nil)
        assert(setEnvLook(-3,{height=2}))
        assert(setRoomLook(10,{scale={0.1,1,4},height=-2,glow=1}))
        assert(setRoomLook(10,{scale={2,3,4},opacity=1,glow=0}))
        local r=getRoomLook(10)
        assert(r.shape==nil and r.color==nil and r.height==-2 and r.opacity==1 and r.glow==0)
        assert(r.scale[1]==2 and r.scale[2]==3 and r.scale[3]==4)
        r.scale[1]=99
        assert(getRoomLook(10).scale[1]==2)
        assert(setAreaLook(area,{light=0,fog=1}))
        assert(setAreaLook(area,{background={255,0,1},light=2}))
        local a=getAreaLook(area)
        assert(a.background[1]==255 and a.fog==1 and a.light==2)
        assert(resetRoomLook(10) and next(getRoomLook(10))==nil)
        assert(getEnvLook(42).shape=="pyramid")
        assert(resetAreaLook(area) and next(getAreaLook(area))==nil)
        assert(resetEnvLook(42) and next(getEnvLook(42))==nil)
        assert(getEnvLook(-3).height==2)
    "#,
    )
    .exec()
    .unwrap();
    let map = map.borrow();
    assert!(map.rooms.unsaved);
    assert!(!map.rooms.room(10).unwrap().user_data.contains_key(KEY));
    assert!(!map.user_data.contains_key(&format!("{ENV_PREFIX}42")));
}

#[test]
fn invalid_patches_fail_atomically_and_report_the_field() {
    let (lua, map) = setup();
    lua.load(
        r#"
        for _,s in ipairs({"box","sphere","cone","pyramid","cylinder"}) do
            assert(setRoomLook(10,{shape=s}))
        end
        assert(setAreaLook(area,{fog=0}))
    "#,
    )
    .exec()
    .unwrap();
    map.borrow_mut().rooms.unsaved = false;
    lua.load(
        r#"
        local function refused(f,id,patch,key)
            local ok,why=f(id,patch)
            assert(ok==nil and why:find(key,1,true),tostring(why))
        end
        local cycle={} cycle[1]=cycle
        for _,bad in ipairs({
            {"shape","cube"},{"shape",1},{"color",{0,0,-1}},{"color",{0,256,1}},
            {"color",{0,1,1.5}},{"color",{1,2}},{"color",{1,2,3,4}},
            {"color",{1,2,3,x=1}},{"color",cycle},{"color",{[1]=1,[3]=3}},
            {"scale",{0.099,1,1}},{"scale",{1,4.001,1}},{"scale",{1,2,"3"}},
            {"opacity",-0.01},{"opacity",1.01},{"opacity",0/0},{"height",-2.01},
            {"height",2.01},{"height",math.huge},{"glow",-1},{"glow",1.1},
            {"glow",false},{"background",{1,2,3}},{"texture","x"}
        }) do
            refused(setRoomLook,10,{[bad[1]]=bad[2]},bad[1])
            refused(setEnvLook,42,{[bad[1]]=bad[2]},bad[1])
        end
        refused(setRoomLook,10,{shape="sphere",bogus=true},"bogus")
        assert(getRoomLook(10).shape=="cylinder")
        for _,bad in ipairs({{"fog",-0.01},{"fog",1.01},{"light",-0.01},
                {"light",2.01},{"background",{1,2,300}},{"shape","box"}}) do
            refused(setAreaLook,area,{[bad[1]]=bad[2]},bad[1])
        end
        assert(getAreaLook(area).fog==0)
        refused(setRoomLook,10,{[1]=true},"strings")
        refused(setRoomLook,999,{},"roomID")
        refused(getRoomLook,999,nil,"roomID")
        refused(resetAreaLook,999,nil,"area id")
        assert(not pcall(setRoomLook,10,"box"))
        assert(not pcall(getEnvLook,{}))
    "#,
    )
    .exec()
    .unwrap();
    assert!(!map.borrow().rooms.unsaved);
}

#[test]
fn resolution_uses_room_then_environment_then_lazy_defaults() {
    let (lua, map) = setup();
    let resolve = || {
        let m = map.borrow();
        Resolver::new(&m)
            .resolve(m.rooms.room(10).unwrap(), || {
                let mut defaults = Look::new();
                defaults.insert("height".into(), json!(0));
                defaults.insert("opacity".into(), json!(1));
                defaults
            })
            .unwrap()
    };
    lua.load(
        r#"
        assert(setEnvLook(42,{shape="sphere",opacity=0.5}))
        assert(setRoomLook(10,{shape="cone",glow=0.25}))
    "#,
    )
    .exec()
    .unwrap();
    let look = resolve();
    assert_eq!(look["shape"], "cone");
    assert_eq!(look["opacity"], 0.5);
    assert_eq!(look["glow"], 0.25);
    assert_eq!(look["height"], 0);
    lua.load("assert(resetRoomLook(10))").exec().unwrap();
    assert_eq!(resolve()["shape"], "sphere");
    lua.load("assert(resetEnvLook(42))").exec().unwrap();
    let m = map.borrow();
    assert!(Resolver::new(&m)
        .resolve(m.rooms.room(10).unwrap(), || panic!("unstyled room"))
        .is_none());
}

fn round_trips(map: &Map) -> [Map; 2] {
    let mut binary = Map::new();
    file::load(&mut binary, &file::save(map, DEFAULT_MAP_VERSION).unwrap()).unwrap();
    let mut text = Map::new();
    json::load(&mut text, json::save(map).as_bytes(), "looks.json").unwrap();
    [binary, text]
}

#[test]
fn both_map_formats_preserve_looks_as_ordinary_strings() {
    let (lua, map) = setup();
    lua.load(
        r#"
        assert(setRoomUserData(10,"other","kept"))
        assert(setRoomLook(10,{shape="sphere",color={0,150,250}}))
        assert(setEnvLook(42,{scale={1,2,3},opacity=0.75}))
        assert(setAreaLook(area,{light=1.2,background={1,2,3}}))
        assert(type(getRoomUserData(10,"mist.look"))=="string")
        assert(type(getAreaUserData(area,"mist.look"))=="string")
        assert(type(getMapUserData("mist.envLook.42"))=="string")
    "#,
    )
    .exec()
    .unwrap();
    let area = lua.globals().get::<i32>("area").unwrap();
    let m = map.borrow();
    for copy in round_trips(&m) {
        for target in [Target::Room(10), Target::Env(42), Target::Area(area)] {
            assert!(!target.get(&m).unwrap().is_empty());
            assert_eq!(target.get(&copy), target.get(&m));
        }
        assert_eq!(copy.rooms.room(10).unwrap().user_data["other"], "kept");
    }
}

#[test]
fn malformed_data_survives_loading_but_cannot_change_the_scene() {
    let (lua, map) = setup();
    lua.load(
        r#"
        assert(setRoomUserData(10,"mist.look","{"))
        assert(setAreaUserData(area,"mist.look",'{"fog":9}'))
        assert(setMapUserData("mist.envLook.42",'{"shape":"cone","extra":1}'))
        assert(setEnvLook(43,{shape="box"}))
        assert(next(getRoomLook(10))==nil and next(getAreaLook(area))==nil)
        assert(next(getEnvLook(42))==nil)
    "#,
    )
    .exec()
    .unwrap();
    let area = lua.globals().get::<i32>("area").unwrap();
    for copy in round_trips(&map.borrow()) {
        let room = copy.rooms.room(10).unwrap();
        assert_eq!(room.user_data[KEY], "{");
        assert!(Resolver::new(&copy).resolve(room, Look::new).is_none());
        assert!(Target::Area(area).get(&copy).unwrap().is_empty());
        assert_eq!(Target::Env(43).get(&copy).unwrap()["shape"], "box");
    }
}
