use super::*;
use serde_json::{json, Value as Json};

fn open(home: &Path) -> Session {
    let mut session = Session::new("Test", home).unwrap();
    register(&session, home, None);
    session.connect("localhost", 1);
    session
}

fn ask(session: &Session, action: Json) -> std::result::Result<Json, String> {
    let request: Request = serde_json::from_value(json!({"generation": 1, "action": action})).unwrap();
    request
        .run(session, 1)
        .map(|reply| serde_json::to_value(reply).unwrap())
        .map_err(str::to_owned)
}

fn lua(session: &Session, code: &str) {
    session.lua.load(code).exec().unwrap();
}

/// A path of text keys, or of numbers written as `#1`.
fn path(text: &str) -> Json {
    text.split('.')
        .filter(|part| !part.is_empty())
        .map(|part| match part.strip_prefix('#') {
            Some(n) => json!({"n": n}),
            None => json!({"s": part}),
        })
        .collect()
}

fn list(session: &Session, at: &str) -> Vec<Json> {
    let reply = ask(
        session,
        json!({"list": {"path": path(at), "offset": 0, "builtin": false, "hidden": false}}),
    );
    reply.unwrap()["rows"].as_array().unwrap().clone()
}

fn names(rows: &[Json]) -> Vec<&str> {
    rows.iter().map(|row| row["name"].as_str().unwrap()).collect()
}

fn read(session: &Session, at: &str) -> Json {
    ask(session, json!({"read": {"path": path(at)}})).unwrap()
}

fn seen(session: &Session, at: &str) -> Json {
    read(session, at)["row"]["seen"].clone()
}

fn set(session: &Session, at: &str, kind: &str, value: &str) -> std::result::Result<Json, String> {
    let seen = seen(session, at);
    ask(
        session,
        json!({"set": {"path": path(at), "seen": seen, "kind": kind, "value": value}}),
    )
}

fn tick(session: &Session, name: &str, saved: bool) -> std::result::Result<Json, String> {
    ask(session, json!({"mark": {"name": name, "saved": saved}}))
}

fn file(home: &Path) -> String {
    std::fs::read_to_string(home.join(VALUES)).unwrap()
}

#[test]
fn a_tree_of_the_players_own_variables() {
    let home = tempfile::tempdir().unwrap();
    let s = open(home.path());
    assert!(list(&s, "").is_empty(), "a new profile has no variables of its own");
    lua(
        &s,
        "hp = 12.5 name = 'Rin' on = true act = function() end
         bag = {'rope', 'lamp', ['1'] = 'text one', deep = {x = 1}, [{}] = 'odd'}",
    );
    let rows = list(&s, "");
    assert_eq!(names(&rows), ["act", "bag", "hp", "name", "on"]);
    let shown: Vec<_> = rows
        .iter()
        .map(|r| {
            (
                r["type"].as_str().unwrap(),
                r["value"].as_str().unwrap(),
                r["locked"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        shown,
        [
            ("function", "", true),
            ("table", "5", false),
            ("number", "12.5", false),
            ("string", "Rin", false),
            ("boolean", "true", false),
        ]
    );
    let rows = list(&s, "bag");
    assert_eq!(names(&rows), ["1", "2", "1", "deep", "(table key)"]);
    assert_eq!(rows[0]["path"][1], json!({"n": "1"}));
    assert_eq!(rows[2]["path"][1], json!({"s": "1"}));
    assert_eq!((&rows[4]["path"], &rows[4]["locked"]), (&Json::Null, &json!(true)));
    assert_eq!(names(&list(&s, "bag.deep")), ["x"]);
    assert_eq!(
        ask(
            &s,
            json!({"list": {"path": path("gone"), "offset": 0, "builtin": false, "hidden": false}})
        )
        .unwrap_err(),
        GONE
    );

    let find = |text: &str, builtin: bool| {
        let reply = ask(
            &s,
            json!({"search": {"text": text, "builtin": builtin, "hidden": false}}),
        )
        .unwrap();
        reply["rows"].as_array().unwrap().clone()
    };
    let hits = find("DEE", false);
    assert_eq!((hits.len(), &hits[0]["path"]), (1, &path("bag.deep")));
    assert!(find("gsub", false).is_empty());
    let hits = find("gsub", true);
    assert!(hits.iter().any(|row| row["path"] == path("string.gsub")));
    assert!(hits.iter().all(|row| row["locked"] == true));
}

#[test]
fn edits_keep_types_and_key_kinds_apart() {
    let home = tempfile::tempdir().unwrap();
    let s = open(home.path());
    lua(&s, "v = 'x' bag = {'rope', ['1'] = 'text'}");
    set(&s, "v", "number", " -2.5e3 ").unwrap();
    lua(&s, "assert(v == -2500)");
    set(&s, "v", "boolean", "false").unwrap();
    lua(&s, "assert(v == false)");
    set(&s, "v", "table", "").unwrap();
    lua(&s, "assert(type(v) == 'table' and next(v) == nil)");
    // Text stays text, whatever it looks like.
    set(&s, "v", "string", "os.exit()").unwrap();
    lua(&s, "assert(v == 'os.exit()')");
    for (kind, value) in [
        ("number", "1 + 1"),
        ("number", "inf"),
        ("number", "nan"),
        ("boolean", "yes"),
    ] {
        set(&s, "v", kind, value).unwrap_err();
    }
    set(&s, "bag.#1", "string", "chain").unwrap();
    lua(&s, "assert(bag[1] == 'chain' and bag['1'] == 'text')");

    let rename = |at: &str, key: Json| {
        ask(
            &s,
            json!({"rename": {"path": path(at), "seen": seen(&s, at), "key": key}}),
        )
    };
    assert_eq!(rename("bag.#1", json!({"s": "1"})).unwrap_err(), TAKEN);
    rename("bag.#1", json!({"n": "2"})).unwrap();
    rename("v", json!({"s": "w"})).unwrap();
    assert_eq!(rename("w", json!({"n": "3"})).unwrap_err(), BAD_NAME);
    lua(
        &s,
        "assert(bag[1] == nil and bag[2] == 'chain' and bag['1'] == 'text' and v == nil and w == 'os.exit()')",
    );

    let add = |at: &str, key: Json, kind: &str| {
        ask(
            &s,
            json!({"add": {"path": path(at), "key": key, "kind": kind, "value": "7"}}),
        )
    };
    add("", json!({"s": "new"}), "table").unwrap();
    add("new", json!({"n": "1"}), "number").unwrap();
    add("new", json!({"s": "1"}), "string").unwrap();
    assert_eq!(add("new", json!({"n": "1.0"}), "string").unwrap_err(), TAKEN);
    lua(&s, "assert(new[1] == 7 and new['1'] == '7')");
    ask(
        &s,
        json!({"delete": {"path": path("new.#1"), "seen": seen(&s, "new.#1")}}),
    )
    .unwrap();
    lua(&s, "assert(new[1] == nil and new['1'] == '7')");
    // A text box would change these.
    lua(&s, "raw = 'a\\rb' bytes = '\\255' long = ('x'):rep(300000)");
    for name in ["raw", "bytes", "long"] {
        assert_eq!(read(&s, name)["text"], Json::Null, "{name}");
    }
}

#[test]
fn a_newer_value_is_not_overwritten() {
    let home = tempfile::tempdir().unwrap();
    let s = open(home.path());
    lua(&s, "t = {1} long = ('x'):rep(300000)");
    for (name, start, change) in [
        ("a", "a = 1", "a = 2"),
        ("b", "b = '1'", "b = 1"),
        ("c", "c = {1}", "c = {1}"),
        ("d", "d = {1}", "d[2] = 2"),
        ("e", "e = 'x'", "e = nil"),
        ("flag", "flag = true", "flag = false"),
        ("long", "", "long = long .. 'y'"),
    ] {
        lua(&s, start);
        let seen = seen(&s, name);
        lua(&s, change);
        for action in [
            json!({"set": {"path": path(name), "seen": seen, "kind": "string", "value": "mine"}}),
            json!({"rename": {"path": path(name), "seen": seen, "key": {"s": "other"}}}),
            json!({"delete": {"path": path(name), "seen": seen}}),
        ] {
            assert_eq!(ask(&s, action).unwrap_err(), CHANGED, "{name}");
        }
        lua(&s, &format!("assert({name} ~= 'mine' and other == nil)"));
    }
}

#[test]
fn names_the_client_needs_are_protected() {
    let home = tempfile::tempdir().unwrap();
    let s = open(home.path());
    // Reaching a library through another name changes nothing.
    lua(
        &s,
        "mine = 1 all = _G text = string nest = {lib = string} act = print gmcp = {Char = {}}",
    );
    let hello =
        |at: &str, key: &str| json!({"add": {"path": path(at), "key": {"s": key}, "kind": "string", "value": "x"}});
    for action in [
        hello("", "matches"),
        hello("", "_G"),
        hello("string", "x"),
        hello("text", "x"),
        hello("nest.lib", "x"),
        hello("all", "x"),
        hello("all.nest", "x"),
        hello("gmcp.Char", "x"),
        json!({"rename": {"path": path("mine"), "seen": seen(&s, "mine"), "key": {"s": "matches"}}}),
        json!({"mark": {"name": "string", "saved": true}}),
        json!({"mark": {"name": "send", "hidden": true}}),
    ] {
        assert_eq!(ask(&s, action.clone()).unwrap_err(), LOCKED, "{action}");
    }
    for at in [
        "send",
        "_G",
        "string",
        "string.gsub",
        "text.gsub",
        "nest.lib.gsub",
        "all.mine",
        "gmcp",
        "gmcp.Char",
    ] {
        assert_eq!(read(&s, at)["row"]["locked"], true, "{at}");
        assert_eq!(set(&s, at, "string", "x").unwrap_err(), LOCKED, "{at}");
        let delete = json!({"delete": {"path": path(at), "seen": seen(&s, at)}});
        assert_eq!(ask(&s, delete).unwrap_err(), LOCKED, "{at}");
    }
    assert!(set(&s, "act", "string", "x").unwrap_err().contains("only be looked at"));
    lua(
        &s,
        "assert(type(send) == 'function' and string.gsub and mine == 1 and text == string)",
    );
    // The player's own name for a library can be pointed elsewhere.
    set(&s, "text", "string", "x").unwrap();
    lua(&s, "assert(text == 'x' and string.gsub)");
}

#[test]
fn no_metamethod_runs() {
    let home = tempfile::tempdir().unwrap();
    let s = open(home.path());
    lua(
        &s,
        "calls = 0
         local function trap() calls = calls + 1 return 'trap' end
         local meta = {}
         for _, name in ipairs{'__index', '__newindex', '__pairs', '__ipairs', '__len', '__tostring', '__eq',
             '__lt', '__le', '__concat', '__call', '__metatable'} do meta[name] = trap end
         box = setmetatable({real = 1, inner = setmetatable({1}, meta)}, meta)
         setmetatable(_G, meta)",
    );
    assert_eq!(names(&list(&s, "box")), ["inner", "real"]);
    ask(
        &s,
        json!({"search": {"text": "real", "builtin": false, "hidden": false}}),
    )
    .unwrap();
    ask(&s, json!({"read": {"path": path("box.absent")}})).unwrap_err();
    ask(&s, json!({"read": {"path": path("absent")}})).unwrap_err();
    for at in ["box.absent.x", "absent.x"] {
        assert_eq!(ask(&s, json!({"read": {"path": path(at)}})).unwrap_err(), GONE);
    }
    set(&s, "box.real", "number", "2").unwrap();
    ask(
        &s,
        json!({"add": {"path": path("box"), "key": {"s": "extra"}, "kind": "number", "value": "3"}}),
    )
    .unwrap();
    ask(
        &s,
        json!({"add": {"path": [], "key": {"s": "fresh"}, "kind": "number", "value": "3"}}),
    )
    .unwrap();
    ask(
        &s,
        json!({"rename": {"path": path("box.extra"), "seen": seen(&s, "box.extra"), "key": {"s": "more"}}}),
    )
    .unwrap();
    ask(
        &s,
        json!({"delete": {"path": path("box.more"), "seen": seen(&s, "box.more")}}),
    )
    .unwrap();
    tick(&s, "box", true).unwrap();
    save(&s);
    tick(&s, "box", false).unwrap();
    lua(
        &s,
        "assert(rawget(_G, 'calls') == 0 and rawget(box, 'real') == 2 and rawget(_G, 'fresh') == 3)",
    );
}

#[test]
fn cycles_and_large_tables_are_bounded() {
    let home = tempfile::tempdir().unwrap();
    let s = open(home.path());
    lua(
        &s,
        "loop = {} loop.self = loop loop.next = {back = loop}
         big = {} for i = 1, 10050 do big[i] = i end
         deep = {} local t = deep for i = 1, 60 do t.d = {} t = t.d end
         wide = {} for i = 1, 300 do wide[i] = {} for j = 1, 100 do wide[i][j] = j end end",
    );
    let rows = list(&s, "loop");
    assert_eq!((&rows[0]["name"], &rows[0]["cycle"]), (&json!("next"), &json!(false)));
    assert_eq!((&rows[1]["name"], &rows[1]["cycle"]), (&json!("self"), &json!(true)));
    assert_eq!(list(&s, "loop.next")[0]["cycle"], true);
    let find = |text: &str| ask(&s, json!({"search": {"text": text, "builtin": false, "hidden": false}})).unwrap();
    assert_eq!(find("no such name")["capped"], true);
    let row = &list(&s, "")[0];
    assert_eq!(
        (&row["name"], &row["value"], &row["more"]),
        (&json!("big"), &json!("1000"), &json!(true))
    );
    let page = |offset: usize| {
        ask(
            &s,
            json!({"list": {"path": path("big"), "offset": offset, "builtin": false, "hidden": false}}),
        )
        .unwrap()
    };
    let first = page(0);
    assert_eq!(
        (
            first["rows"].as_array().unwrap().len(),
            &first["total"],
            &first["capped"]
        ),
        (PAGE, &json!(LISTED), &json!(true))
    );
    assert_eq!(page(200)["rows"][0]["name"], "201");
    assert!(page(usize::MAX)["rows"].as_array().unwrap().is_empty());
    let far = vec!["d"; 32].join(".");
    assert!(ask(
        &s,
        json!({"list": {"path": path(&format!("deep.{far}")), "offset": 0, "builtin": false, "hidden": false}})
    )
    .unwrap_err()
    .contains("too deep"));
    assert!(ask(
        &s,
        json!({"add": {"path": [], "key": {"s": "x"}, "kind": "string", "value": "y".repeat(TEXT + 1)}})
    )
    .is_err());
    assert!(ask(
        &s,
        json!({"add": {"path": [], "key": {"s": "x".repeat(NAME + 1)}, "kind": "string", "value": ""}})
    )
    .is_err());
}

#[test]
fn a_search_is_bounded() {
    let home = tempfile::tempdir().unwrap();
    let s = open(home.path());
    let find = |text: &str| ask(&s, json!({"search": {"text": text, "builtin": false, "hidden": false}})).unwrap();
    // Each table once, however many ways lead to it.
    lua(&s, "loop = {} loop.self = loop loop.next = {back = loop}");
    let found = find("back");
    assert_eq!(
        (found["rows"].as_array().unwrap().len(), &found["capped"]),
        (1, &json!(false))
    );
    lua(&s, "loop = {} for i = 1, 20001 do loop[i] = i end");
    let found = find("no such name");
    assert_eq!((&found["total"], &found["capped"]), (&json!(0), &json!(true)));
}

#[test]
fn only_so_many_names_are_kept() {
    let home = tempfile::tempdir().unwrap();
    let names: Vec<_> = (0..MARKED).map(|i| format!("v{i}")).collect();
    let marks = json!({"saved": [], "hidden": names}).to_string();
    std::fs::write(home.path().join(MARKS), &marks).unwrap();
    let s = open(home.path());
    lua(&s, "extra = 1");
    let hide = json!({"mark": {"name": "extra", "hidden": true}});
    assert!(ask(&s, hide).unwrap_err().contains("At most 1,000"));
    assert_eq!(std::fs::read_to_string(home.path().join(MARKS)).unwrap(), marks);
}

#[test]
fn only_the_current_session_outside_a_password_prompt() {
    let home = tempfile::tempdir().unwrap();
    let mut s = open(home.path());
    lua(&s, "v = 1");
    let actions = || {
        [
            json!({"list": {"path": [], "offset": 0, "builtin": false, "hidden": false}}),
            json!({"search": {"text": "v", "builtin": false, "hidden": false}}),
            json!({"read": {"path": path("v")}}),
            json!({"add": {"path": [], "key": {"s": "w"}, "kind": "number", "value": "1"}}),
            json!({"mark": {"name": "v", "saved": true}}),
        ]
        .map(|action| serde_json::from_value::<Request>(json!({"generation": 1, "action": action})).unwrap())
    };
    for request in actions() {
        assert_eq!(request.run(&s, 2).unwrap_err(), CLOSED);
    }
    s.remote_echo = true;
    for request in actions() {
        assert_eq!(request.run(&s, 1).unwrap_err(), CLOSED);
    }
    s.remote_echo = false;
    s.disconnect();
    for request in actions() {
        assert_eq!(request.run(&s, 1).unwrap_err(), CLOSED);
    }
    lua(&s, "assert(w == nil)");
    assert!(!home.path().join(MARKS).exists());
}

#[test]
fn ticked_and_hidden_variables_survive_a_restart() {
    let home = tempfile::tempdir().unwrap();
    let s = open(home.path());
    lua(
        &s,
        "bag = {'rope', gold = 3} bag.self = bag mute = 'x' loose = 1 scripted = 'kept' remember('scripted')",
    );
    tick(&s, "bag", true).unwrap();
    ask(&s, json!({"mark": {"name": "mute", "saved": true, "hidden": true}})).unwrap();
    assert_eq!(names(&list(&s, "")), ["bag", "loose", "scripted"]);
    assert_eq!(list(&s, "")[2]["script"], true);
    // An edit is written at once, a script's own change with the next save.
    set(&s, "bag.gold", "number", "4").unwrap();
    assert!(file(home.path()).contains("[\"gold\"] = 4"));
    lua(&s, "bag.gold = 5 assert(saveVars())");
    lua(&s, "bag.gold = 6");
    save(&s);
    drop(s);

    let s = open(home.path());
    lua(&s, "assert(bag[1] == 'rope' and bag.gold == 6 and bag.self == bag and mute == 'x' and loose == nil and scripted == nil)");
    assert_eq!(names(&list(&s, "")), ["bag"]);
    assert_eq!(list(&s, "")[0]["saved"], true);
    // What a script saved is still there for loadVars(), next to the player's.
    lua(
        &s,
        "bag = nil loadVars() assert(scripted == 'kept' and bag.gold == 6 and mute == 'x')",
    );
    // A reset keeps changes made since the last save.
    lua(&s, "bag.gold = 7");
    let mut next = Session::new("Test", home.path()).unwrap();
    register(&next, home.path(), Some(&s));
    next.connect("localhost", 1);
    lua(&next, "assert(bag.gold == 7)");

    // An emptied variable can still be unticked.
    lua(&next, "bag = nil");
    save(&next);
    assert!(!file(home.path()).contains("bag"));
    let rows = list(&next, "");
    assert_eq!((&rows[0]["name"], &rows[0]["type"]), (&json!("bag"), &json!("nil")));
    tick(&next, "bag", false).unwrap();
    assert!(list(&next, "").is_empty());
    lua(&next, "act = print");
    assert_eq!(tick(&next, "act", true).unwrap_err(), PLAIN);
}

#[test]
fn renaming_and_deleting_take_the_tick_along() {
    let home = tempfile::tempdir().unwrap();
    let s = open(home.path());
    lua(&s, "a = 'one' b = 'two'");
    tick(&s, "a", true).unwrap();
    tick(&s, "b", true).unwrap();
    ask(
        &s,
        json!({"rename": {"path": path("a"), "seen": seen(&s, "a"), "key": {"s": "c"}}}),
    )
    .unwrap();
    ask(&s, json!({"delete": {"path": path("b"), "seen": seen(&s, "b")}})).unwrap();
    assert_eq!(file(home.path()), "return {{[\"c\"] = \"one\",},\n}");
    lua(
        &s,
        "assert(_saveTable.c == 'one' and _saveTable.a == nil and _saveTable.b == nil)",
    );
    tick(&s, "c", false).unwrap();
    drop(s);
    lua(&open(home.path()), "assert(a == nil and b == nil and c == nil)");
}

#[test]
fn a_file_with_code_is_neither_run_nor_replaced() {
    let home = tempfile::tempdir().unwrap();
    let code = "ran = true return {{[\"a\"] = 1,},\n}";
    std::fs::write(home.path().join(VALUES), code).unwrap();
    std::fs::write(home.path().join(MARKS), r#"{"saved":["a","string"],"hidden":[]}"#).unwrap();
    let s = open(home.path());
    lua(&s, "assert(ran == nil and a == nil)");
    let errors = || s.profile.automation.borrow().errors.len();
    assert_eq!(errors(), 1);
    lua(&s, "b = 1");
    assert_eq!(tick(&s, "b", true).unwrap_err(), FOREIGN);
    save(&s);
    save(&s);
    assert_eq!(errors(), 2, "reported once at the start and once while playing");
    assert_eq!(file(home.path()), code);
    // A saved name that is the client's now is left alone.
    std::fs::write(home.path().join(VALUES), "return {{[\"a\"] = 1,[\"string\"] = 2,},\n}").unwrap();
    let s = open(home.path());
    lua(&s, "assert(a == 1 and type(string) == 'table')");
}

#[test]
fn too_much_to_save_keeps_the_last_save() {
    let home = tempfile::tempdir().unwrap();
    let s = open(home.path());
    lua(&s, "a = {1}");
    tick(&s, "a", true).unwrap();
    let before = file(home.path());
    lua(&s, "for i = 1, 100001 do a[i] = i end");
    save(&s);
    assert_eq!(file(home.path()), before);
    assert_eq!(set(&s, "a.#1", "number", "5").unwrap()["note"], LARGE);
}

#[test]
fn values_that_could_not_be_read_at_the_start_are_kept() {
    let home = tempfile::tempdir().unwrap();
    let (file, away) = (home.path().join(VALUES), home.path().join("away"));
    let session = open(home.path());
    lua(&session, "hunter = {kills = 3}");
    ask(
        &session,
        json!({"mark": {"name": "hunter", "saved": true, "hidden": null}}),
    )
    .unwrap();
    save(&session);
    let first = std::fs::read(&file).unwrap();
    drop(session);
    // For a moment another program is in the way.
    std::fs::rename(&file, &away).unwrap();
    std::fs::create_dir(&file).unwrap();
    let session = open(home.path());
    assert_eq!(session.profile.automation.borrow().errors.len(), 1);
    std::fs::remove_dir(&file).unwrap();
    std::fs::rename(&away, &file).unwrap();
    lua(&session, "assert(hunter == nil) hunter = {kills = 1}");
    save(&session);
    lua(&session, "hunter.kills = 2");
    save(&session);
    let copy = format!("SavedVariables.unread-{}.lua", crate::backups::today());
    assert_eq!(std::fs::read(home.path().join(copy)).unwrap(), first);
    assert_eq!(
        std::fs::read_dir(home.path())
            .unwrap()
            .filter(|e| { e.as_ref().unwrap().file_name().to_string_lossy().contains("unread") })
            .count(),
        1
    );
    drop(session);
    lua(&open(home.path()), "assert(hunter.kills == 2)");
}

#[test]
fn a_slow_disk_does_not_hold_up_the_session() {
    let home = tempfile::tempdir().unwrap();
    let s = open(home.path());
    lua(&s, "a = 1");
    tick(&s, "a", true).unwrap();
    let before = file(home.path());
    let due = || s.lua.app_data_ref::<RefCell<State>>().unwrap().borrow_mut().due = Instant::now();
    let slow = |ms, broken| {
        let slow = Duration::from_millis(ms);
        crate::storage::DISK.set(crate::storage::Disk {
            slow,
            broken,
            ..Default::default()
        })
    };
    let finish = || {
        while super::tick(&s) == Some(crate::rules_save::SAVING) {
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    lua(&s, "a = 2");
    slow(1500, false);
    due();
    let begin = Instant::now();
    assert_eq!(super::tick(&s), Some(crate::rules_save::SAVING));
    assert_eq!(super::tick(&s), Some(crate::rules_save::SAVING));
    assert!(begin.elapsed() < Duration::from_millis(1200), "{:?}", begin.elapsed());
    assert_eq!(file(home.path()), before);
    finish();
    assert_ne!(file(home.path()), before);
    assert!(super::tick(&s).unwrap() > DELAY / 2);
    // The end of the session waits for the newest value.
    lua(&s, "a = 3");
    due();
    super::tick(&s);
    lua(&s, "a = 4");
    save(&s);
    lua(&open(home.path()), "assert(a == 4)");
    // A save that fails is tried again soon, and told once if that fails too.
    let errors = || s.profile.automation.borrow().errors.len();
    lua(&s, "a = 5");
    slow(0, true);
    due();
    finish();
    assert!(super::tick(&s).unwrap() <= AGAIN);
    assert_eq!(errors(), 0);
    for _ in 0..3 {
        due();
        finish();
    }
    assert_eq!(errors(), 1);
    slow(0, false);
    due();
    finish();
    lua(&open(home.path()), "assert(a == 5)");
}
