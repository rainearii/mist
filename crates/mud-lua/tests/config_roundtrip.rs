//! The Lua configuration snapshot should agree with the live profile.
use mlua::Lua;
use mud_lua::profile::Profile;

fn run(script: &str) {
    let home = tempfile::tempdir().unwrap();
    let lua = Lua::new();
    let profile = Profile::new("config", home.path());
    profile.register(&lua).unwrap();
    lua.load(script).exec().unwrap();
}

#[test]
fn limits_colors_and_render_modes_are_part_of_the_snapshot() {
    run(r##"
        local old = getConfig()
        assert(old.commandLineHistorySaveSize == 500 and old.consoleBufferSize == 100000)
        assert(setConfig({commandLineHistorySaveSize = 42, consoleBufferSize = 250,
            caretShortcut = "f6", controlCharacterHandling = "picture",
            commandForegroundColor = "#abcdef", mapAnsiRed = "#123456"}))
        assert(not setConfig("consoleBufferSize", 99))
        assert(not setConfig("commandLineHistorySaveSize", 1000001))
        local current = getConfig()
        assert(current.consoleBufferSize == 250 and current.commandLineHistorySaveSize == 42)
        assert(current.caretShortcut == "f6" and current.controlCharacterHandling == "picture")
        assert(current.commandForegroundColor == "#abcdef" and current.mapAnsiRed == "#123456")
        assert(setConfig("experiment.rendering.originalish", true))
        assert(setConfig("experiment.rendering.more-transparent", true))
        assert(getConfig("experiment.rendering.originalish") == false)
        assert(setConfig(old))
        assert(getConfig("commandLineHistorySaveSize") == 500)
    "##);
}

#[test]
fn read_only_options_and_command_separator_round_trip() {
    run(r#"
        assert(getConfig("mobileLayout") == false)
        local ok, err = setConfig("mobileLayout", true)
        assert(not ok and err == "'mobileLayout' isn't a valid configuration option")
        assert(setConfig("commandSeparator", "|"))
        local saved = getConfig()
        assert(saved.mobileLayout == nil and saved.commandSeparator == getCommandSeparator())
        assert(saved.logDirectory:gsub("\\", "/") == getMudletHomeDir():gsub("\\", "/") .. "/logs")
        assert(setConfig("commandSeparator", ""))
        assert(getCommandSeparator() == "")
        assert(setConfig(saved))
        assert(getCommandSeparator() == "|")
        ok, err = setConfig({logDirectory = saved.logDirectory .. "/elsewhere"})
        assert(not ok and err:find("'logDirectory'", 1, true))
        assert(getConfig("logDirectory") == saved.logDirectory)
    "#);
}

#[test]
fn encoding_names_are_consistent_and_rejection_preserves_the_codec() {
    run(r#"
        local offered = {}
        for _, name in ipairs(getServerEncodingsList()) do offered[name] = true end
        assert(offered["ISO 8859-1"] and offered.BIG5)
        assert(setConfig("serverEncoding", "ISO 8859-1"))
        assert(getServerEncoding() == "ISO 8859-1" and getConfig().serverEncoding == getServerEncoding())
        local ok, err = setServerEncoding("bad-codec")
        assert(not ok and err:find("bad-codec", 1, true))
        for name in pairs(offered) do assert(err:find(name, 1, true)) end
        assert(getConfig("serverEncoding") == "ISO 8859-1")
        assert(setServerEncoding("latin1") and getConfig("serverEncoding") == "ISO-8859-1")
        assert(setServerEncoding("BIG5") and getServerEncoding() == "BIG5")
        assert(not setConfig("serverEncoding", "UTF-16"))
        assert(getServerEncoding() == "BIG5")
    "#);
}

#[test]
fn palette_edits_preserve_alpha_and_update_the_lua_color_names() {
    run(r##"
        assert(setBackgroundColor("main", 11, 12, 13, 128))
        local saved = getConfig()
        assert(saved.backgroundColor == "#0b0c0d")
        assert(setConfig({ansiLightCyan = "#F0aBcD", foregroundColor = "#020304", backgroundColor = "#010203"}))
        assert(getConfig("ansiLightCyan") == "#f0abcd")
        for _, key in ipairs({"ansiLightCyan", "ansi_light_cyan", "ansi_014"}) do
            assert(table.concat(color_table[key], ",") == "240,171,205")
        end
        assert(table.concat({getBackgroundColor("main")}, ",") == "1,2,3,128")
        assert(getConfig("foregroundColor") == "#020304")
        local ok, err = setConfig("ansiLightCyan", "red")
        assert(not ok and err:find("#rrggbb", 1, true))
        assert(getConfig("ansiLightCyan") == "#f0abcd")
        assert(setConfig(saved))
        assert(getConfig("ansiLightCyan") == saved.ansiLightCyan)
        assert(table.concat({getBackgroundColor("main")}, ",") == "11,12,13,128")
    "##);
}

#[test]
fn blank_line_mode_updates_the_parser_and_refuses_unknown_modes() {
    let home = tempfile::tempdir().unwrap();
    let lua = Lua::new();
    let profile = Profile::new("config", home.path());
    profile.register(&lua).unwrap();
    lua.load(
        r#"
        assert(setConfig("blankLinesBehaviour", "replacewithspace"))
        local ok, err = setConfig("blankLinesBehaviour", "bogus")
        assert(not ok and err == 'blankLinesBehaviour must be "show", "hide" or "replacewithspace", got "bogus"')
        assert(getConfig().blankLinesBehaviour == "replacewithspace")
        "#,
    )
    .exec()
    .unwrap();
    assert_eq!(
        profile.windows.borrow().main.buffer.blank_line_behaviour,
        mud_core::BlankLineBehaviour::ReplaceWithSpace
    );
}

#[test]
fn map_style_defaults_to_tiles_and_switches_between_all_presets() {
    run(r#"
        local styles = {"tiles", "blueprint", "terminal", "transit", "hologram", "inkwash", "diorama"}
        assert(getConfig("mapStyle") == "tiles" and getConfig().mapStyle == "tiles")
        for _, from in ipairs(styles) do
            assert(setConfig("mapStyle", from) == true)
            for _, to in ipairs(styles) do
                assert(setConfig("mapStyle", to) == true)
                assert(getConfig("mapStyle") == to and getConfig().mapStyle == to)
                assert(setConfig({mapStyle = from}) == true)
                assert(getConfig("mapStyle") == from)
            end
        end
    "#);
}

#[test]
fn map_style_refuses_unknown_names_without_changing_the_selection() {
    run(r#"
        assert(setConfig("mapStyle", "blueprint"))
        local choices = '"tiles", "blueprint", "terminal", "transit", "hologram", "inkwash" or "diorama"'
        for _, value in ipairs({"no such style", "Tiles", "TERMINAL", "ink wash", "diorama "}) do
            local ok, reason = setConfig("mapStyle", value)
            assert(ok == nil)
            assert(reason == 'mapStyle must be ' .. choices .. ', got "' .. value .. '"', reason)
            assert(getConfig("mapStyle") == "blueprint")
        end
    "#);
}

#[test]
fn map_style_survives_widget_reopening_and_enters_profile_settings() {
    let home = tempfile::tempdir().unwrap();
    let lua = Lua::new();
    let profile = Profile::new("config", home.path());
    profile.register(&lua).unwrap();
    lua.load(
        r#"
        assert(setConfig("mapStyle", "blueprint"))
        closeMapWidget()
        assert(openMapWidget())
        assert(getConfig("mapStyle") == "blueprint")
        closeMapWidget()
        assert(setConfig("mapStyle", "inkwash"))
        "#,
    )
    .exec()
    .unwrap();
    assert_eq!(profile.config.borrow().snapshot()["mapStyle"], "inkwash");
}

#[test]
fn config_uses_known_experiments_and_live_map_state() {
    let home = tempfile::tempdir().unwrap();
    let lua = Lua::new();
    let profile = Profile::new("config", home.path());
    profile.register(&lua).unwrap();
    lua.load(
        r#"
        local mapper = "experiment.3dmap.modernmapper"
        local names = getConfig("experiment.list")
        local found = false
        for i, name in ipairs(names) do
            assert(i == 1 or names[i-1] < name)
            if name == mapper then found = true end
        end
        assert(found and getConfig("experiment.unknown") == false)
        assert(not setConfig("experiment.unknown", true))
        assert(setConfig(mapper, true) and getConfig("experiment.3dmap.active") == "modernmapper")
        assert(setConfig(mapper, false) and getConfig("experiment.3dmap.active") == nil)
        assert(registerMapInfo("demo", function() return "sample" end))
        assert(setConfig("showMapInfo", "demo") and getMapInfo().demo)
        assert(setConfig("hideMapInfo", "demo") and getMapInfo().demo == false)
        assert(setConfig("mapSymbolFont", "SeRiF"))
        assert(not setConfig("mapSymbolFont", "unknown family for this test"))
        assert(getConfig("mapSymbolFont") == "serif")
    "#,
    )
    .exec()
    .unwrap();
    assert_eq!(profile.map.borrow().symbol_font.family, "serif");
}
