use mlua::Lua;
use mud_lua::profile::Profile;

#[test]
fn map_requests_keep_raw_components_without_loading_socket_bindings() {
    let lua = Lua::new();
    let profile = Profile::new("Map", "/tmp");
    profile.register(&lua).unwrap();
    lua.load(
        r#"
        local url = require("socket.url")
        assert(require("socket.url") == url and package.loaded.socket == nil)
        local map = url.parse("http://www.achaea.com/irex/maps/clientmap.php?map=17&building=2&level=-1")
        assert(map.path .. "?" .. map.query == "/irex/maps/clientmap.php?map=17&building=2&level=-1")
        assert(map.scheme == "http" and map.host == "www.achaea.com" and map.port == nil)
        local defaults = {scheme="https",port=443,path="/",query="x"}
        local v = url.parse("//me:pw@[::1]:90/a%3Fb;extra?x=%23?y#p?q", defaults)
        assert(v.scheme=="https" and v.authority=="me:pw@[::1]:90")
        assert(v.userinfo=="me:pw" and v.user=="me" and v.password=="pw")
        assert(v.host=="::1" and v.port=="90" and v.path=="/a%3Fb")
        assert(v.params=="extra" and v.query=="x=%23?y" and v.fragment=="p?q")
        local relative = url.parse("?",defaults)
        assert(relative.path=="/" and relative.query=="" and relative.port==443)
        assert(defaults.query=="x" and defaults.authority==nil)
        local noPath = url.parse("https://example.org?q")
        assert(noPath.host=="example.org" and noPath.path==nil and noPath.query=="q")
        assert(url.parse("docs/file").path=="docs/file")
        local bad, reason = url.parse("")
        assert(bad==nil and reason=="invalid url" and url.parse(nil)==nil)
    "#,
    )
    .exec()
    .unwrap();
}
