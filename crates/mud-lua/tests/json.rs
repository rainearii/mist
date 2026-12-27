use mlua::Lua;
use mud_lua::{
    json::{forget, receive_atcp, receive_gmcp, receive_msdp, receive_mssp},
    profile::Profile,
};

#[test]
fn decoded_gmcp_updates_are_atomic_and_merge_status() {
    let lua = Lua::new();
    let p = Profile::new("test", ".");
    p.register(&lua).unwrap();
    lua.load(
        r#"
        count = 0
        registerAnonymousEventHandler("gmcp.Char.Status",function() count = count + 1 end)
    "#,
    )
    .exec()
    .unwrap();
    let receive = |data: &[u8]| receive_gmcp(&lua, &p.automation, data);
    receive(br#"Char.Status {"hp":20,"name":"A"}"#).unwrap();
    lua.load("held = gmcp.Char.Status").exec().unwrap();
    receive(b"Char.Status\r\n{\"hp\":12}").unwrap();
    assert!(receive(b"Char.Status {").is_err());
    receive(b"Core.Ping").unwrap();
    receive(b"\xef\xbb\xbfChar.Login.Token {\"secret\":true}").unwrap();
    receive(b"Room.Name \"cafe\xff\"").unwrap();
    lua.load("assert(next(gmcp.Char.Login.Token) == nil and gmcp.Room.Name == 'cafe�')")
        .exec()
        .unwrap();
    receive(br#"Char.Login.Token {"token":"hidden"}"#).unwrap();
    lua.load(
        r#"
        assert(count == 2 and held == gmcp.Char.Status and held.hp == 12 and held.name == "A")
        assert(next(gmcp.Core.Ping) == nil and next(gmcp.Char.Login.Token) == nil)
        local obj = yajl.to_value('{"a":[null,"b"],"c":[]}')
        assert(obj.a[1] == yajl.null and obj.a[2] == "b")
        assert(yajl.to_string(obj.c) == "[]")
        local t = {} t.t = t
        assert(not pcall(yajl.to_string,t))
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn merge_table_names_are_validated_before_the_list_changes() {
    let lua = Lua::new();
    let profile = Profile::new("test", ".");
    profile.register(&lua).unwrap();
    lua.load(
        r##"
        local ok, message = pcall(setMergeTables, "Room.Info", {})
        assert(not ok and message == "setMergeTables: bad argument #2 type (module as string expected, got table!)")
        assert(select("#", setMergeTables("Custom.A", "Custom.B")) == 0)
    "##,
    )
    .exec()
    .unwrap();
    for name in ["Room.Info", "Custom.A", "Custom.B"] {
        for data in [r#"{"a":1}"#, r#"{"b":2}"#] {
            receive_gmcp(&lua, &profile.automation, format!("{name} {data}").as_bytes()).unwrap();
        }
    }
    lua.load("assert(gmcp.Room.Info.a == nil and gmcp.Custom.A.a == 1 and gmcp.Custom.B.b == 2)")
        .exec()
        .unwrap();
}

/// Bytes of data a script can still reach in one protocol's table.
const REACHABLE: &str = r#"
    local function size(v)
        if type(v) == "string" then return #v end
        if type(v) ~= "table" then return 0 end
        local n = 0
        for k, x in pairs(v) do n = n + size(k) + size(x) end
        return n
    end
    return size(...)
"#;

#[test]
fn a_game_cannot_fill_the_memory_with_protocol_data() {
    type Receive = fn(&Lua, &Profile, &str, &str);
    let gmcp: Receive = |lua, p, name, data| {
        receive_gmcp(lua, &p.automation, format!("{name} \"{data}\"").as_bytes()).unwrap();
    };
    // Char.Status is merged, so new keys pile up in one table.
    let merged: Receive = |lua, p, name, data| {
        receive_gmcp(
            lua,
            &p.automation,
            format!("Char.Status {{\"{name}\":\"{data}\"}}").as_bytes(),
        )
        .unwrap();
    };
    // A zero byte in a key must not look like the way to another key.
    let split: Receive = |lua, p, name, data| {
        for data in [format!("{{\"a\\u0000{name}\":\"{data}\"}}"), "{\"a\":1}".to_owned()] {
            receive_gmcp(lua, &p.automation, format!("Char.Status {data}").as_bytes()).unwrap();
        }
    };
    let msdp: Receive = |lua, p, name, data| {
        receive_msdp(lua, &p.automation, format!("\u{1}{name}\u{2}{data}").as_bytes()).unwrap();
    };
    let atcp: Receive = |lua, p, name, data| {
        receive_atcp(lua, &p.automation, format!("{name} {data}").as_bytes()).unwrap();
    };
    let mssp: Receive = |lua, p, name, data| {
        receive_mssp(lua, &p.automation, format!("\u{1}{name}\u{2}{data}").as_bytes()).unwrap();
    };
    for (label, table, receive) in [
        ("gmcp", "gmcp", gmcp),
        ("merged", "gmcp", merged),
        ("split", "gmcp", split),
        ("msdp", "msdp", msdp),
        ("atcp", "atcp", atcp),
        ("mssp", "mssp", mssp),
    ] {
        let lua = Lua::new();
        let p = Profile::new("test", ".");
        p.register(&lua).unwrap();
        let held = || -> usize {
            let globals = lua.globals();
            let value = |name: &str| globals.raw_get::<mlua::Value>(name).unwrap();
            let size = |name: &str| lua.load(REACHABLE).call::<usize>(value(name)).unwrap();
            size(table) + if table == "mssp" { size("msspValues") } else { 0 }
        };
        receive(&lua, &p, "First", "one");
        let data = "b".repeat(60_000);
        for n in 0..600 {
            receive(&lua, &p, &format!("P{n}x"), &data);
        }
        assert!((1 << 20..=16 << 20).contains(&held()), "{label}: {}", held());
        // Told once, and what is there can still change.
        let errors = p.automation.borrow().errors.clone();
        assert_eq!(errors.len(), 1, "{label}: {errors:?}");
        assert!(errors[0].contains(&table.to_uppercase()), "{errors:?}");
        if label != "split" {
            receive(&lua, &p, "First", "two");
            let path = if label == "merged" { "gmcp.Char.Status" } else { table };
            let first: String = lua.load(format!("return {path}.First")).eval().unwrap();
            assert_eq!(first, "two", "{label}");
        }
        // The next connection starts empty.
        lua.load(format!("{table} = {{}} msspValues = {{}}")).exec().unwrap();
        forget(&p.automation, table);
        receive(&lua, &p, "Again", &data);
        assert!(held() >= data.len(), "{label}");
    }
}

#[test]
fn small_messages_count_for_the_memory_they_take() {
    let lua = Lua::new();
    let p = Profile::new("test", ".");
    p.register(&lua).unwrap();
    // Each `[]` is three bytes to send and a whole table to keep.
    let tables = format!("[{}[]]", "[],".repeat(50_000));
    for n in 0..100 {
        receive_gmcp(&lua, &p.automation, format!("P{n} {tables}").as_bytes()).unwrap();
    }
    // As are long names without any data.
    let deep = "a.".repeat(60);
    for n in 0..5_000 {
        receive_gmcp(&lua, &p.automation, format!("N{n}.{deep}a").as_bytes()).unwrap();
    }
    lua.gc_collect().unwrap();
    lua.gc_collect().unwrap();
    assert!(lua.used_memory() < 40 << 20, "{} bytes", lua.used_memory());
}

#[test]
fn updates_that_replace_data_never_reach_the_limit() {
    let lua = Lua::new();
    let p = Profile::new("test", ".");
    p.register(&lua).unwrap();
    let data = "b".repeat(200_000);
    let send = |text: String| receive_gmcp(&lua, &p.automation, text.as_bytes()).unwrap();
    for n in 0..300 {
        send(format!("Room.Info {{\"n\":{n},\"d\":\"{data}\"}}"));
        send(format!("Char.Status {{\"n\":{n},\"d\":\"{data}\"}}"));
        send(format!("Char.Items.List{n} \"{data}\""));
        // Replaces every list below it.
        if n % 20 == 0 {
            send("Char.Items {}".into());
        }
    }
    assert!(p.automation.borrow().errors.is_empty());
    lua.load("assert(gmcp.Room.Info.n == 299 and gmcp.Char.Status.n == 299)")
        .exec()
        .unwrap();
    // A script's own decoder may return anything.
    lua.load("json_to_value = function() local t = {} t.t = t return t end")
        .exec()
        .unwrap();
    send("Room.Loop 1".into());
    lua.load("assert(gmcp.Room.Loop.t == gmcp.Room.Loop)").exec().unwrap();
}

#[test]
fn atcp_cannot_raise_the_events_of_the_client() {
    let lua = Lua::new();
    let p = Profile::new("test", ".");
    p.register(&lua).unwrap();
    lua.load("seen = {}; registerAnonymousEventHandler('*', function(name) table.insert(seen, name) end)")
        .exec()
        .unwrap();
    for name in [
        "sysLoadEvent",
        "mistMapRoomClick",
        "mist.MapRoomClick",
        "ttsSpeechReady",
        "map.OpenEvent",
        "channel102Message",
        "AdjustableContainerReposition",
        "onConnect",
        "*",
    ] {
        let error = receive_atcp(&lua, &p.automation, format!("{name} 1").as_bytes()).unwrap_err();
        assert!(error.to_string().contains("reserved"), "{name}: {error}");
    }
    // Handlers match the case, so these are names of the game.
    let games = [
        "Room.Num",
        "Room.Brief",
        "Room.Exits",
        "Char.Vitals",
        "Char.Name",
        "Client.Compose",
        "Mist.Level",
        "System",
        "mapOpen",
    ];
    for name in games {
        receive_atcp(&lua, &p.automation, format!("{name} 1").as_bytes()).unwrap();
    }
    let seen: Vec<String> = lua.load("return seen").eval().unwrap();
    assert_eq!(seen, games.map(|name| name.replace('.', "")));
}

/// Reads the names out of every call that raises an event in our own code and
/// the Lua library. Calls that take the name from a variable are not checked.
#[test]
fn every_event_of_the_client_is_kept_from_atcp() {
    fn files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                files(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs" || e == "lua") && !path.ends_with("tests.rs") {
                out.push(path);
            }
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut sources = vec![];
    for dir in ["src", "vendor/mudlet-lua/lua", "../mud-client/src"] {
        files(&root.join(dir), &mut sources);
    }
    let mut names = std::collections::BTreeSet::new();
    for file in sources {
        let text = std::fs::read_to_string(&file).unwrap();
        // Tests raise names of their own. Their modules end at the margin.
        let mut parts = text.split("\n#[cfg(test)]\nmod ");
        let mut text = parts.next().unwrap().to_owned();
        for part in parts {
            let module = part.lines().next().unwrap().ends_with('{');
            text += if module {
                part.split_once("\n}\n").map_or("", |(_, rest)| rest)
            } else {
                part
            };
        }
        let lines: Vec<_> = text
            .lines()
            .filter(|line| !["//", "--"].iter().any(|c| line.trim_start().starts_with(c)))
            .collect();
        let text = lines.join("\n");
        for call in [
            "raise_event(",
            "raiseEvent(",
            "notify(",
            "notify.call::<()>(",
            "self.event(",
            " event(lua,",
        ] {
            for (at, _) in text.match_indices(call) {
                // The first text in the call, which ends with the statement.
                let call = &text[at + call.len()..];
                let call = &call[..call.find([';', '{']).unwrap_or(call.len()).min(300)];
                let Some(name) = call.split('"').nth(1) else { continue };
                if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric()) {
                    names.insert(name.to_owned());
                }
            }
        }
    }
    for known in [
        "mapOpenEvent",
        "channel102Message",
        "mistMapRoomClick",
        "ttsSpeechQueued",
        "AdjustableContainerRepositionFinish",
        "sysDisconnectionEvent",
    ] {
        assert!(names.contains(known), "the search no longer finds {known}: {names:?}");
    }
    let missing: Vec<_> = names
        .iter()
        .filter(|name| !mud_lua::automation::own_event(name))
        .collect();
    assert!(missing.is_empty(), "add these to own_event(): {missing:?}");
}

#[test]
fn lists_from_the_game_can_be_copied_and_keep_their_kind() {
    let lua = Lua::new();
    let profile = Profile::new("test", ".");
    profile.register(&lua).unwrap();
    receive_gmcp(
        &lua,
        &profile.automation,
        br#"Char.Items {"list":[{"id":1},{"id":2}],"none":[]}"#,
    )
    .unwrap();
    lua.load(
        r#"
        local items = gmcp.Char.Items
        local copy = table.deepcopy(items)
        assert(copy.list ~= items.list and copy.list[1] ~= items.list[1])
        assert(#copy.list == 2 and copy.list[2].id == 2)
        assert(yajl.to_string(copy.none) == "[]")
        assert(#table.deepcopy(items.list) == 2 and #table.deepcopy(items.none) == 0)
        -- a script may give a list its own metatable without changing other lists
        setmetatable(copy.list, {__index = {extra = 1}})
        assert(copy.list.extra == 1 and items.list.extra == nil)
    "#,
    )
    .exec()
    .unwrap();
}
