use mlua::Lua;
use mud_lua::{automation::process_line, profile::Profile};

fn setup(script: &str) -> (Lua, Profile) {
    let lua = Lua::new();
    let profile = Profile::new("open", ".");
    profile.register(&lua).unwrap();
    lua.load(script).exec().unwrap();
    (lua, profile)
}

fn feed(lua: &Lua, profile: &Profile, lines: &[&str]) {
    for line in lines {
        process_line(lua, &profile.automation, line, false).unwrap();
    }
    assert_eq!(profile.automation.borrow().errors, Vec::<String>::new());
}

#[test]
fn leaf_refreshes_on_match_and_forgets_its_countdown_when_stopped() {
    let (lua, profile) = setup(
        r#"
        hits = 0
        root = permRegexTrigger("watch", "", {"^start$"}, "hits = hits + 1")
    "#,
    );
    profile
        .automation
        .borrow_mut()
        .set_stay_open(lua.globals().get("root").unwrap(), 2);
    feed(&lua, &profile, &["start", "one", "start", "", "one", "two", "three"]);
    lua.load("assert(hits == 5)").exec().unwrap();
    feed(&lua, &profile, &["start"]);
    lua.load("disableTrigger('watch'); enableTrigger('watch')")
        .exec()
        .unwrap();
    feed(&lua, &profile, &["miss", "start"]);
    profile.automation.borrow_mut().clear_partial_matches();
    feed(&lua, &profile, &["miss"]);
    lua.load("assert(hits == 7)").exec().unwrap();
}

#[test]
fn open_filter_passes_raw_lines_and_callback_overrides_default() {
    let (lua, profile) = setup(
        r#"
        hits, log = 0, {}
        root = permRegexTrigger("gate", "", {"^say (.+)$"}, [[
            hits = hits + 1
            setTriggerStayOpen("gate", 2)
        ]])
        permRegexTrigger("child", "gate", {"^.+$"}, "table.insert(log,matches[1])")
    "#,
    );
    let id = lua.globals().get("root").unwrap();
    {
        let mut state = profile.automation.borrow_mut();
        state.set_filter(id);
        state.set_stay_open(id, 4);
    }
    feed(&lua, &profile, &["say hi", "x", "y", "z"]);
    lua.load("assert(hits == 1 and table.concat(log, ',') == 'hi,x,y')")
        .exec()
        .unwrap();
}

#[test]
fn lua_can_open_duplicate_names_in_the_current_pass_and_cancel_them() {
    let (lua, profile) = setup(
        r#"
        hits = 0
        permRegexTrigger("first", "", {"^open$"}, "setTriggerStayOpen('later', 2)")
        for i = 1, 2 do
            permRegexTrigger("later", "", {"^other$"}, "hits = hits + 1")
        end
    "#,
    );
    feed(&lua, &profile, &["open"]);
    lua.load("assert(hits == 2); setTriggerStayOpen('later', 0)")
        .exec()
        .unwrap();
    feed(&lua, &profile, &["miss"]);
    lua.load("assert(hits == 2)").exec().unwrap();
}

#[test]
fn multiline_filter_forwards_each_condition_then_opens_for_one_raw_line() {
    let (lua, profile) = setup(
        r#"
        log = {}
        root = permRegexTrigger("pair", "", {"^A:(.+)$", "^B$"}, "")
        permRegexTrigger("child", "pair", {"^.+$"}, "table.insert(log,matches[1])")
    "#,
    );
    let id = lua.globals().get("root").unwrap();
    {
        let mut state = profile.automation.borrow_mut();
        state.set_filter(id);
        state.set_line_delta(id, 1);
        state.set_stay_open(id, 1);
    }
    feed(&lua, &profile, &["A:one", "B", "raw", "ignored"]);
    lua.load("assert(table.concat(log, ',') == 'one,B,raw', table.concat(log, ','))")
        .exec()
        .unwrap();
}
