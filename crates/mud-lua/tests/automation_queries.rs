use mlua::Lua;
use mud_lua::profile::Profile;

#[test]
fn item_queries_validate_in_argument_order_and_distinguish_negative_ids() {
    let lua = Lua::new();
    let profile = Profile::new("test", ".");
    profile.register(&lua).unwrap();
    lua.load(
        r#"
        for _, name in ipairs({"findItems", "isAncestorsActive", "ancestors"}) do
            local ok, message = pcall(_G[name])
            assert(not ok and message:find(name .. ": bad argument #1 type", 1, true))
        end
        for _, query in ipairs({isAncestorsActive, ancestors}) do
            local ok, message = query(-9, "trigger")
            assert(ok == nil and message == "item ID as -9 does not seem to be parseable as a positive integer")
            ok, message = query(0, "trigger")
            assert(ok == nil and message:find("does not exist", 1, true))
        end
    "#,
    )
    .exec()
    .unwrap();
}
