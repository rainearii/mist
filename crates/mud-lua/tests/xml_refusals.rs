use mlua::Lua;
use mud_lua::profile::Profile;

#[test]
fn xml_import_names_and_distinguishes_failures_without_replacing_the_map() {
    let dir = tempfile::tempdir().unwrap();
    let profile = Profile::new("test", dir.path());
    let lua = Lua::new();
    profile.register(&lua).unwrap();
    std::fs::write(dir.path().join("page.xml"), "<page/>").unwrap();
    std::fs::write(dir.path().join("plain.xml"), "text").unwrap();
    std::fs::write(dir.path().join("partial.xml"), "<map><rooms><room id='22'/>").unwrap();
    lua.load(
        r#"
        assert(addRoom(11))
        local function rejected(file, why)
            local ok, err = loadMap(file)
            assert(ok == nil and err:find(why, 1, true), err)
            assert(roomExists(11) and not roomExists(22))
            return err
        end
        local missing = rejected("absent.xml", "was not found")
        assert(missing:find("absent.xml", 1, true))
        rejected("page.xml", "does not contain a map")
        local damaged = rejected("plain.xml", "damaged or unreadable")
        assert(not damaged:find("does not contain a map", 1, true))
        rejected("partial.xml", "failure to import XML map file")
    "#,
    )
    .exec()
    .unwrap();
}
