//! The native getConfig/setConfig API as seen from a Lua profile.

use std::cell::RefCell;
use std::rc::Rc;

use mlua::Lua;
use mud_lua::automation::{self, Automation, Outgoing, SharedAutomation};
use mud_lua::config::{self, Config, SharedConfig};

fn setup() -> (Lua, SharedConfig, SharedAutomation) {
    let lua = Lua::new();
    let automation = Rc::new(RefCell::new(Automation::new()));
    let settings = Rc::new(RefCell::new(Config::new(automation.clone())));
    automation::register(&lua, &automation).unwrap();
    config::register(&lua, &settings).unwrap();
    lua.load(
        r#"
        function eq(actual, expected)
            if actual ~= expected then
                error("got " .. tostring(actual) .. ", expected " .. tostring(expected), 2)
            end
        end
        function warning(expected, value, message)
            eq(value, nil)
            eq(message, expected)
        end
        function raises(expected, f, ...)
            local ok, message = pcall(f, ...)
            eq(ok, false)
            eq(message, expected)
        end
    "#,
    )
    .exec()
    .unwrap();
    (lua, settings, automation)
}

#[test]
fn media_mute_switches_are_independent_and_visible_to_host() {
    let (lua, config, _) = setup();
    lua.load(
        r#"
        local function muted() return getConfig("muteMediaAPI") and getConfig("muteMediaGame") end
        eq(muted(), false)
        eq(setConfig("muteMediaAPI", true), true)
        eq(muted(), false)
        eq(setConfig("muteMediaGame", true), true)
        eq(muted(), true)
        raises("setConfig: bad argument #2 type (value as boolean expected, got number!)",
               setConfig, "muteMediaGame", 0)
        eq(muted(), true)
        setConfig("muteMediaAPI", false)
    "#,
    )
    .exec()
    .unwrap();
    let settings = config.borrow();
    assert_eq!(settings.switch("muteMediaAPI"), Some(false));
    assert_eq!(settings.switch("muteMediaGame"), Some(true));
}

#[test]
fn command_options_apply_to_send_and_nested_aliases() {
    let (lua, _, automation) = setup();
    lua.load(
        r#"
        eq(getConfig("commandSeparator"), ";;")
        eq(getConfig("showSentText", true), "script")
        setConfig("commandSeparator", "|")
        setConfig("showSentText", "always")
        eq(getConfig("showSentText"), true)
        eq(getConfig("showSentText", true), "always")
        eq(getConfig("showSentText", "true"), true)
        tempAlias("^switch$", function()
            setConfig("showSentText", false)
            setConfig("commandSeparator", "")
            send("one|two")
        end)
        expandAlias("switch|three|four", false)
        eq(getConfig("showSentText", true), "never")
        eq(getConfig("showSentText"), false)
        setConfig("showSentText", true)
        eq(getConfig("showSentText", true), "script")
        send("five", false)
        send("six", true)
    "#,
    )
    .exec()
    .unwrap();
    let state = automation.borrow();
    assert!(state.errors.is_empty());
    assert_eq!(state.command_echoes, ["switch|three|four", "six"]);
    assert_eq!(
        state.outbox,
        ["one|two", "three", "four", "five", "six"].map(|s| Outgoing::Command(s.into()))
    );
}

#[test]
fn inverse_protocol_keys_share_the_same_preference() {
    let (lua, _, automation) = setup();
    lua.load(
        r#"
        for option, inverse in pairs({
            enableMXP = "specialForceMxpNegotiationOff",
            enableCHARSET = "specialForceCharsetNegotiationOff",
            enableNEWENVIRON = "forceNewEnvironNegotiationOff"
        }) do
            eq(getConfig(option), true)
            eq(setConfig(inverse, true), true)
            eq(getConfig(option), false)
            setConfig(option, true)
            eq(getConfig(inverse), false)
        end
        eq(getConfig("enableGMCP"), true)
        setConfig("enableGMCP", true)
    "#,
    )
    .exec()
    .unwrap();
    assert!(!automation.borrow().gmcp_enabled);
}

#[test]
fn invalid_keys_types_and_choices_follow_mudlet() {
    let (lua, _, _) = setup();
    lua.load(
        r#"
        raises("getConfig: bad argument #1 type (key as string expected, got no value!)", getConfig)
        warning("you must provide key", setConfig(""))
        warning("you must provide a key", getConfig(""))
        warning("'unknown' isn't a valid configuration option", setConfig("unknown", true))
        warning("'unknown' isn't a valid configuration option", getConfig("unknown"))
        warning('showSentText must be "never", "always" or "script", got "false"', setConfig("showSentText", "false"))
        warning("showSentText must be a boolean or a string, got table", setConfig("showSentText", {}))
        eq(getConfig("showSentText", true), "script")
        eq(setConfig("mapperButton", "scripted"), true)
        warning('mapperButton must be "default", "scripted" or "disabled", got "on"', setConfig("mapperButton", "on"))
        eq(getConfig("mapperButton"), "scripted")
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn ranges_are_checked_before_changing_settings() {
    let (lua, _, _) = setup();
    lua.load(
        r#"
        eq(getConfig("mapRoomSize"), 5)
        warning("mapRoomSize must be at least 1, got 0", setConfig("mapRoomSize", 0))
        for _, key in ipairs({"mapRoomBorderSize", "mapExitSize"}) do
            eq(setConfig(key, "12.5"), true)
            warning(key .. " must be a number of at least 1, got nan", setConfig(key, 0/0))
            eq(getConfig(key), 12.5)
        end
        eq(setConfig("undoServerWrapWidth", 20), true)
        eq(setConfig("undoServerWrapWidth", 500), true)
        warning("width 501 is outside of the supported range of 20 to 500", setConfig("undoServerWrapWidth", 501))
        eq(getConfig("undoServerWrapWidth"), 500)
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn ambiguous_character_width_tracks_encoding_and_manual_overrides() {
    let profile = mud_lua::profile::Profile::new("test", ".");
    let lua = Lua::new();
    profile.register(&lua).unwrap();
    lua.load(
        r#"
        local key = "ambiguousEAsianWidthCharacters"
        assert(getConfig(key) == "auto")
        local function check(name, wide)
            clearWindow(name)
            assert(setWindowWrap(name, 2))
            echo(name, "ΩΩ")
            local lines = getLines(name, 0, 2)
            assert(lines[1] == (wide and "Ω" or "ΩΩ"), name)
            if wide then assert(lines[2] == "Ω") end
        end

        assert(createBuffer("existing"))
        assert(createLabel("glyph", 0, 0, 15, 15, true))
        echo("glyph", "Ω")
        local normal = getLabelSizeHint("glyph")
        assert(createLabel("crew", 0, 0, 15, 15, true))
        echo("crew", "👩‍🚀")
        assert(getLabelSizeHint("crew") == normal * 2)
        assert(setWindowWrap("existing", 2))
        echo("existing", "👩‍🚀X")
        local lines = getLines("existing", 0, 2)
        assert(lines[1] == "👩‍🚀" and lines[2] == "X")
        check("main", false)
        for _,codec in ipairs({"gbk", "GB18030", "BIG5", "EUC-KR", "Shift_JIS", "EUC-JP"}) do
            assert(setServerEncoding(codec))
            check("existing", true)
            assert(setServerEncoding("utf8"))
            check("existing", false)
        end
        assert(setConfig(key, "wide"))
        assert(getLabelSizeHint("glyph") == normal * 2)
        assert(createBuffer("later"))
        assert(createMiniConsole("other", 0, 0, 60, 60))
        assert(openUserWindow("deck", true))
        check("other", true)
        check("deck", true)
        check("main", true)
        check("later", true)
        assert(setServerEncoding("ASCII"))
        check("existing", true)
        assert(setConfig(key, "narrow"))
        assert(setServerEncoding("GBK"))
        check("later", false)
        assert(not setConfig(key, "invalid"))
        assert(getConfig(key) == "narrow")
        assert(setConfig(key, "auto"))
        check("main", true)
        assert(setConfig(key, "wide"))
    "#,
    )
    .exec()
    .unwrap();
    assert_eq!(
        profile.config.borrow().snapshot()["ambiguousEAsianWidthCharacters"],
        "wide"
    );
}
