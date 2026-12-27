//! Startup globals and the Lua helpers used by packages and Geyser.
use mlua::Lua;
use mud_lua::profile::Profile;

fn run(script: &str) {
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir(home.path().join("translated")).unwrap();
    let lua = Lua::new();
    let profile = Profile::new("globals", home.path());
    profile.register(&lua).unwrap();
    lua.load(script).exec().unwrap();
}

#[test]
fn default_connect_hook_returns_nothing_and_is_replaceable() {
    run(r#"
        assert(select('#', onConnect()) == 0)
        function onConnect() return "replacement" end
        assert(onConnect() == "replacement")
    "#);
}

#[test]
fn direction_tables_use_the_active_language_and_preserve_unmapped_words() {
    run(r#"
        local t = mudlet.translations
        assert(t[t.interfacelanguage].north == "north")
        t.fr = { north = "nord" }
        t.interfacelanguage = "fr"
        local words = translateTable({"north", "up"})
        assert(words[1] == "nord" and words[2] == "up")
        assert(translateTable({"north"}, "en_US")[1] == "north")
        local missing, reason = translateTable({}, "unknown")
        assert(not missing and reason:find("unknown"))
    "#);
}

#[test]
fn menu_translations_return_independent_tables_with_english_fallback() {
    run(r#"
        local menu = assert(loadTranslations("AdjustableContainer", nil, "ru_RU"))
        assert(menu.lock.message == "Заблокировать" and menu.bottom.message == "Снизу")
        menu.lock.message = "custom"
        assert(loadTranslations("AdjustableContainer", nil, "ru_RU").lock.message == "Заблокировать")
        assert(loadTranslations("AdjustableContainer", nil, "missing").lock.message == "Lock")
        assert(not loadTranslations("NoSuchPackage"))
        assert(not pcall(loadTranslations, 42))
    "#);
}

#[test]
fn package_translations_filter_literal_prefixes_and_merge_localized_overrides() {
    run(r#"
        local folder = getMudletHomeDir() .. "/"
        local function write(name, text)
            local f = assert(io.open(folder .. name, "wb"))
            f:write(text)
            f:close()
        end
        write("messages.json", [[{"A.B.one":{"message":"One"},"A.B.two":{"message":"Two"},"AxB.extra":{"message":"Wrong"}}]])
        write("translated/messages_es_ES.json", [[{"A.B.one":{"message":"Uno"}}]])
        local t = assert(loadTranslations("A.B", "messages", "es_ES", folder))
        assert(t.one.message == "Uno" and t.two.message == "Two" and not t.extra)
    "#);
}

#[test]
fn condensing_map_load_keeps_warnings_and_totals_only_the_load_block() {
    run(r#"
        echo("history\n[ INFO ]  - Reading map\n[ INFO ]  - 1.5s\n[ INFO ]  - 0.75s\n")
        assert(condenseMapLoad() == 2.25)
        local function output()
            return table.concat(getLines("main", 0, getLastLineNumber("main") + 1), "\n")
        end
        assert(output():find("history") and not output():find("Reading map"))
        echo("[ INFO ]  - Reading map\n[ WARN ] - keep me\n")
        local ok, reason = condenseMapLoad()
        assert(not ok and reason:find("warning") and output():find("keep me"))
    "#);
}
