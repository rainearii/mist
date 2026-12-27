use mlua::Lua;
use mud_lua::{
    automation::{process_command, process_line},
    profile::Profile,
};

#[test]
fn trigger_patterns_lose_literal_newlines_before_validation() {
    let lua = Lua::new();
    let profile = Profile::new("test", ".");
    profile.register(&lua).unwrap();
    lua.load(
        r#"
        assert(tempRegexTrigger("[\n]", "") == nil)
        assert(permRegexTrigger("bad", "", {"[\n]"}, "") == nil)
        local function add(pattern)
            return tempComplexRegexTrigger("marker", pattern, function() complexHit = true end,
                                           0,0,0,0,0,0,0,0,0,0)
        end
        assert(add("^go$"))
        assert(add("[\n]") == nil)
        assert(tempRegexTrigger("^(?\n:go)$", function() tempHit = true end))
        assert(tempAlias("[\n]", ""))
    "#,
    )
    .exec()
    .unwrap();
    process_line(&lua, &profile.automation, "go", false).unwrap();
    lua.load("assert(complexHit and tempHit)").exec().unwrap();
}

#[test]
fn blank_permanent_patterns_do_not_shift_multimatches() {
    let lua = Lua::new();
    let profile = Profile::new("test", ".");
    profile.register(&lua).unwrap();
    lua.load(
        r#"
        assert(permRegexTrigger("gate", "", {"", "", "^go (.+)$"}, "place = multimatches[1][2]"))
    "#,
    )
    .exec()
    .unwrap();
    process_line(&lua, &profile.automation, "go west", false).unwrap();
    lua.load("assert(place == 'west')").exec().unwrap();
}

#[test]
fn blank_trigger_patterns_never_fire() {
    let lua = Lua::new();
    let profile = Profile::new("test", ".");
    profile.register(&lua).unwrap();
    lua.load(
        r#"
        fired = {}
        local function mark(name) return function() fired[#fired+1] = name end end
        assert(tempTrigger("", mark("temp")) > 0)
        assert(tempExactMatchTrigger("", mark("exact")) > 0)
        assert(tempBeginOfLineTrigger("", mark("begin")) > 0)
        assert(tempRegexTrigger("", mark("regex")) > 0)
        assert(tempTrigger("\n", mark("feed")) > 0)
        assert(permSubstringTrigger("sub", "", {""}, "fired[#fired+1]='perm'") > 0)
        assert(permSubstringTrigger("two", "", {"", "rain"}, "fired[#fired+1]='rain'") > 0)
        -- An empty parent passes the line to its children, as Mudlet's does.
        assert(permSubstringTrigger("child", "sub", {"rain"}, "fired[#fired+1]='child'") > 0)
        assert(getProfileStats().triggers.patterns.total == 2)
    "#,
    )
    .exec()
    .unwrap();
    for line in ["sun", "", "rain"] {
        process_line(&lua, &profile.automation, line, false).unwrap();
    }
    lua.load("table.sort(fired); assert(table.concat(fired, ',') == 'child,rain', table.concat(fired, ','))")
        .exec()
        .unwrap();
}

#[test]
fn an_empty_or_uncompilable_alias_cannot_consume_input() {
    let lua = Lua::new();
    let profile = Profile::new("test", ".");
    profile.register(&lua).unwrap();
    lua.load(
        r#"
        local empty = tempAlias("", function() fired = true end)
        assert(empty > 0)
        local bad = tempAlias("^go$", "do end end")
        assert(bad > 0 and isActive(tostring(bad), "alias") == 0)
        enableAlias(bad)
    "#,
    )
    .exec()
    .unwrap();
    assert!(!process_command(&lua, &profile.automation, "go").unwrap());
    lua.load("assert(not fired)").exec().unwrap();
}
