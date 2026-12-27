use mlua::Lua;
use mud_lua::profile::Profile;

#[test]
fn setting_and_clearing_a_hash_are_idempotent() {
    let lua = Lua::new();
    let profile = Profile::new("test", ".");
    profile.register(&lua).unwrap();
    lua.load(
        r#"
        assert(addRoom(11) and addRoom(12))
        assert(setRoomIDbyHash(11, "alpha"))
        assert(setRoomIDbyHash(11, "alpha") == true)
        local ok, err = setRoomIDbyHash(99, "alpha")
        assert(ok == nil and err == "number 99 is not a valid roomID")
        assert(getRoomIDbyHash("alpha") == 11)
        assert(setRoomIDbyHash(12, "alpha"))
        assert(getRoomHashByID(11) == nil)
        assert(setRoomIDbyHash(12, ""))
        assert(setRoomIDbyHash(12, "") == true)
        assert(getRoomIDbyHash("alpha") == -1)
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn exit_locks_reject_unknown_direction_names_without_raising() {
    let lua = Lua::new();
    let profile = Profile::new("test", ".");
    profile.register(&lua).unwrap();
    lua.load(
        r#"
        assert(addRoom(11) and addRoom(12))
        assert(setExit(11, 12, "n"))
        assert(lockExit(11, "North", true))
        for _, fn in ipairs({lockExit, hasExitLock}) do
            local ok, err = fn(11, "around", false)
            assert(ok == nil and err == '"around" is not a valid direction')
            assert(not pcall(fn, 11, {}, false))
        end
        assert(hasExitLock(11, 1))
    "#,
    )
    .exec()
    .unwrap();
}
