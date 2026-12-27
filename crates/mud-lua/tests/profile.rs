//! End-to-end checks for a Lua state with every API registered.
use mlua::{Lua, Value};
use mud_lua::profile::{Package, Profile};
use std::collections::BTreeSet;
use std::time::SystemTime;

fn setup() -> (Lua, Profile) {
    let lua = Lua::new();
    let profile = Profile::new("Räine", "/tmp/profiles/Räine");
    profile.register(&lua).unwrap();
    for name in ["UI", "mapper", "other"] {
        profile.packages.borrow_mut().installed.push(Package {
            name: name.into(),
            ..Package::default()
        });
    }
    (lua, profile)
}

#[test]
fn tsunamiui_globals_are_registered() {
    let (lua, _) = setup();
    let names: BTreeSet<_> = include_str!("tsunamiui-mudlet-api.txt").lines().collect();
    assert_eq!(names.len(), 86);
    for name in names {
        assert!(
            lua.globals().get::<Value>(name).unwrap().is_function(),
            "missing {name}"
        );
    }
}

#[test]
fn profile_uses_map_paths_and_the_live_connection() {
    let (lua, profile) = setup();
    profile.automation.borrow_mut().server = ("test.example".into(), 4000);
    profile.automation.borrow_mut().peer = Some(("incomplete".into(), 0));
    lua.load(
        r#"
        assert(getProfileName() == "Räine" and getMudletHomeDir() == "/tmp/profiles/Räine")
        local host, port, connected = getConnectionInfo()
        assert(host == "test.example" and port == 4000 and connected == false)
        assert(select('#', getConnectionInfo()) == 3)
        assert(setConfig("commandSeparator", "|"))
        assert(getCommandSeparator() == "|")
        send("a|b", false)
    "#,
    )
    .exec()
    .unwrap();
    {
        let mut state = profile.automation.borrow_mut();
        assert_eq!(state.outbox.len(), 2);
        state.peer = Some(("live.example".into(), 443));
        state.connected = true;
    }
    lua.load(
        r#"
        local host, port, connected = getConnectionInfo()
        assert(host == "live.example" and port == 443 and connected)
        local ok, message = sendGMCP("Test")
        assert(ok == nil and message == "GMCP is not currently enabled")
    "#,
    )
    .exec()
    .unwrap();
    let now = || {
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_millis()
    };
    let before = now();
    let epoch: f64 = lua.load("return getEpoch()").eval().unwrap();
    assert!((before..=now()).contains(&((epoch * 1000.).round() as u128)));
}

#[test]
fn package_queries_are_snapshots_and_validate_arguments() {
    let (lua, profile) = setup();
    lua.load(
        r#"
        local names = getPackages()
        assert(table.concat(names, ",") == "UI,mapper,other")
        names[1] = "changed"
        assert(getPackages()[1] == "UI")
        assert(setPackageInfo("UI", "version", 3))
        local details = getPackageInfo("UI")
        assert(details.mpackage == "UI" and details.version == "3")
        details.version = "changed"
        assert(getPackageInfo("UI", "version") == "3")
        assert(getPackageInfo("missing", "x") == "" and next(getPackageInfo("missing")) == nil)
        local ok, err = setPackageInfo("UI", "mpackage", "rename")
        assert(ok == nil and err == "'mpackage' is the name package 'UI' is installed under and cannot be changed")
        ok, err = pcall(getPackageInfo, "UI", nil)
        assert(not ok and err == "getPackageInfo: bad argument #2 type (info as string is optional, got nil!)")
        ok, err = pcall(uninstallPackage, {})
        assert(not ok and err == "uninstallPackage: bad argument #1 type (package name as string expected, got table!)")
        ok, err = uninstallPackage("ui")
        assert(ok == nil and err == "package 'ui' is not installed")
    "#,
    )
    .exec()
    .unwrap();
    profile.packages.borrow_mut().saving = true;
    lua.load(
        r#"
        local ok, err = uninstallPackage("UI")
        assert(ok == nil and err == "a profile save is in progress, try again once it has finished")
        assert(#getPackages() == 3)
    "#,
    )
    .exec()
    .unwrap();
    assert!(profile.packages.borrow().removed.is_empty());
}

#[test]
fn uninstall_handlers_see_the_package_and_can_remove_another() {
    let (lua, profile) = setup();
    lua.load(r#"
        local log = {}
        registerAnonymousEventHandler("*", function(event, name)
            table.insert(log, event .. ":" .. name)
            if event == "sysUninstall" and name == "UI" then
                assert(uninstallPackage("UI"))
                assert(uninstallPackage("mapper"))
            end
            assert(getPackageInfo(name, "version") == "1")
        end)
        setPackageInfo("UI", "version", 1)
        setPackageInfo("mapper", "version", 1)
        assert(uninstallPackage("UI"))
        assert(table.concat(log, ",") == "sysUninstall:UI,sysUninstall:mapper,sysUninstallPackage:mapper,sysUninstallPackage:UI")
        assert(getPackageInfo("UI", "version") == "")
        assert(table.concat(getPackages()) == "other")
    "#).exec().unwrap();
    assert_eq!(profile.packages.borrow().removed, ["mapper", "UI"]);
    assert!(profile.automation.borrow().errors.is_empty());
}

#[test]
fn mudlet_event_layer_deduplicates_names_and_handles_nested_one_shots() {
    let (lua, profile) = setup();
    lua.load(
        r#"
        assert(debug == nil)
        local count = 0
        function named() count = count + 1 end
        local id = registerAnonymousEventHandler("tick", "named")
        assert(type(id) == "number")
        assert(registerAnonymousEventHandler("tick", "named") == id)
        raiseEvent("tick")
        assert(count == 1 and killAnonymousEventHandler(id))
        local ok, err = killAnonymousEventHandler(id)
        assert(ok == nil and err == "Handler with ID '" .. id .. "' not found.")
        local calls = {}
        registerAnonymousEventHandler("tick", function(event, n)
            table.insert(calls, n)
            if n == 1 then raiseEvent(event, 2) return true end
        end, true)
        raiseEvent("tick", 1)
        raiseEvent("tick", 3)
        assert(table.concat(calls) == "12" and count == 1)
        registerAnonymousEventHandler("fail", function() error({}) end, true)
        raiseEvent("fail")
        raiseEvent("fail")
    "#,
    )
    .exec()
    .unwrap();
    assert_eq!(
        profile.automation.borrow().errors,
        ["event handler (fail): error object is a table value"]
    );
}

#[test]
fn mute_changes_notify_the_settings_control_after_updating() {
    let (lua, profile) = setup();
    lua.load(
        r#"
        local events = {}
        registerAnonymousEventHandler("sysSettingChanged", function(_, key, value)
            assert(type(value) == "boolean" and getConfig(key) == value)
            table.insert(events, key .. "=" .. tostring(value))
            if key == "muteMediaAPI" then setConfig("muteMediaGame", value) end
        end)
        setConfig("muteMediaAPI", true)
        setConfig("muteMediaGame", true)
        setConfig("muteMediaAPI", false)
        assert(table.concat(events, ",") ==
            "muteMediaAPI=true,muteMediaGame=true,muteMediaAPI=false,muteMediaGame=false")
    "#,
    )
    .exec()
    .unwrap();
    assert!(profile.automation.borrow().errors.is_empty());
}

#[test]
fn map_info_tracks_selection_and_mutation_without_repeated_errors() {
    let (lua, profile) = setup();
    lua.load(
        r#"
        local a=addAreaName("West")
        addRoom(11,a); addRoom(12,a); centerview(11)
        assert(getMapInfo().Short and getMapInfo().Full==false)
        assert(disableMapInfo("Short"))
        assert(not killMapInfo("unknown"))
        assert(not pcall(registerMapInfo,"bad",true))
        assert(registerMapInfo("focus",function() error("replaced") end))
        assert(getMapInfo().focus==false)
        assert(enableMapInfo("focus"))
        assert(registerMapInfo("focus",function(id,n,area,display)
            assert(area==a and display==a and getRoomArea(id)==a)
            if getMapInfo().later then assert(killMapInfo("later")) end
            return id.." / "..n,true,false,12,34,56
        end))
        assert(getMapInfo().focus)
        registerMapInfo("later",function() error("removed") end)
        enableMapInfo("later")
        registerMapInfo("broken",function() error("intentional") end)
        enableMapInfo("broken")
        registerMapInfo("plain",function() return "tail",false,true,300,2,3 end)
        enableMapInfo("plain")
    "#,
    )
    .exec()
    .unwrap();
    let rows = profile.map_info_lines(&lua);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].text, "11 / 0");
    assert!(rows[0].bold && !rows[0].italic);
    assert_eq!(rows[0].color.as_deref(), Some("#0c2238"));
    assert!(rows[1].italic && rows[1].color.is_none());
    profile.windows.borrow_mut().map_selection.insert(12);
    assert_eq!(profile.map_info_lines(&lua)[0].text, "12 / 1");
    let state = profile.automation.borrow();
    assert_eq!(state.errors.len(), 1);
    assert!(state.errors[0].contains("intentional"));
}

#[test]
fn profile_statistics_follow_live_automation() {
    let (lua, profile) = setup();
    lua.load(
        r#"
        assert(getProcessID()>0 and type(getOS())=="string")
        local before=getProfileStats()
        local id=tempTrigger("status",function() end)
        local key=tempKey(mudlet.key.F3,function() end)
        permScript("stats","","")
        local current=getProfileStats()
        assert(current.keys.temp==before.keys.temp+1)
        assert(current.scripts.total==before.scripts.total+1)
        assert(current.scripts.active==before.scripts.active)
        assert(current.triggers.patterns.active==before.triggers.patterns.active+1)
        killTrigger(id)
        killKey(key)
        assert(exists(id, "trigger")==0 and not killTrigger(id))
        local pending=getProfileStats().triggers
        assert(pending.temp==current.triggers.temp and pending.total==current.triggers.total)
        assert(pending.patterns.total==current.triggers.patterns.total)
        assert(pending.patterns.active==before.triggers.patterns.active)
        baseline=before.triggers.temp
    "#,
    )
    .exec()
    .unwrap();
    mud_lua::automation::process_line(&lua, &profile.automation, "flush", false).unwrap();
    lua.load("assert(getProfileStats().triggers.temp==baseline)")
        .exec()
        .unwrap();
}

#[test]
fn profile_statistics_release_alias_callbacks_before_cleanup() {
    let (lua, profile) = setup();
    let scripts = profile.automation.borrow().script_count();
    lua.load(
        r#"
        baseline = getProfileStats().aliases.temp
        local id = tempAlias("^gone$", function() error("removed alias ran") end)
        assert(killAlias(id) and not killAlias(id))
        assert(exists(id,"alias")==0 and isActive(id,"alias")==0)
        assert(#findItems(tostring(id),"alias")==0)
        assert(getProfileStats().aliases.temp == baseline + 1)
    "#,
    )
    .exec()
    .unwrap();
    assert_eq!(profile.automation.borrow().script_count(), scripts);
    mud_lua::automation::process_line(&lua, &profile.automation, "flush", false).unwrap();
    lua.load(
        r#"
        assert(getProfileStats().aliases.temp == baseline)
        local id
        id = tempAlias("^once$", function()
            killAlias(id)
            expandAlias("nested", false)
            seen = getProfileStats().aliases.temp
        end)
        expandAlias("once", false)
        assert(seen == baseline + 1 and getProfileStats().aliases.temp == baseline)
    "#,
    )
    .exec()
    .unwrap();
    assert_eq!(profile.automation.borrow().script_count(), scripts);
}

#[test]
fn movie_errors_distinguish_missing_labels_and_invalid_files() {
    let (lua, _) = setup();
    let dir = tempfile::tempdir().unwrap();
    let bad = dir.path().join("invalid.gif");
    std::fs::write(&bad, b"not a GIF").unwrap();
    lua.globals().set("bad", bad).unwrap();
    lua.load(
        r#"
        local function refused(expected, ok, reason)
            assert(ok == nil and reason == expected, tostring(reason))
        end
        assert(createScrollBox("box", 0, 0, 8, 8))
        for _, name in ipairs({"unknown", "box"}) do
            refused("label '" .. name .. "' does not exist", setMovie(name, bad))
            for _, control in ipairs({startMovie, pauseMovie, scaleMovie, setMovieSpeed, setMovieFrame}) do
                refused('label "' .. name .. '" not found', control(name, {}))
            end
        end
        assert(not pcall(setMovie, "unknown", {}))
        assert(createLabel("badge", 0, 0, 8, 8, true))
        for _, path in ipairs({bad, bad .. ".missing"}) do
            refused("no valid movie found at '" .. path .. "'", setMovie("badge", path))
            assert(getProfileStats().gifs.total == 0)
            refused("no movie found at label 'badge'", startMovie("badge"))
        end
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn profile_statistics_follow_gif_playback() {
    let (lua, profile) = setup();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("badge.gif");
    {
        let file = std::fs::File::create(&path).unwrap();
        let mut encoder = gif::Encoder::new(file, 1, 1, &[0, 0, 0, 255, 255, 255]).unwrap();
        for pixel in [0u8, 1] {
            encoder
                .write_frame(&gif::Frame {
                    width: 1,
                    height: 1,
                    buffer: vec![pixel].into(),
                    ..Default::default()
                })
                .unwrap();
        }
    }
    lua.globals().set("path", path.to_str().unwrap()).unwrap();
    lua.load(
        r#"
        assert(getProfileStats().gifs.total == 0)
        assert(createLabel("badge", 0, 0, 8, 8, true))
        assert(setMovie("badge", path))
        assert(getProfileStats().gifs.total == 1 and getProfileStats().gifs.active == 1)
        assert(pauseMovie("badge"))
        assert(getProfileStats().gifs.total == 1 and getProfileStats().gifs.active == 0)
        assert(startMovie("badge"))
        assert(getProfileStats().gifs.active == 1)
        assert(not setMovie("badge", path .. ".missing"))
        assert(setMovieFrame("badge", 1))
        assert(echo("badge", ""))
        assert(getProfileStats().gifs.active == 0 and startMovie("badge"))
        assert(echo("badge", "replacement"))
        assert(echo("badge", "updated"))
        assert(getLabelText("badge") == "updated")
        assert(getProfileStats().gifs.total == 1 and getProfileStats().gifs.active == 0)
        for _, control in ipairs({startMovie, pauseMovie, scaleMovie, setMovieSpeed, setMovieFrame}) do
            local ok, reason = control("badge", {})
            assert(ok == nil and reason == "no movie found at label 'badge'")
        end
    "#,
    )
    .exec()
    .unwrap();
    assert!(profile.windows.borrow().labels["badge"].movie.is_none());
    lua.load(
        r#"
        assert(setMovie("badge", path))
        assert(getProfileStats().gifs.total == 1 and getProfileStats().gifs.active == 1)
        assert(getLabelText("badge") == "")
        assert(echo("badge", "done"))
        deleteLabel("badge")
        assert(getProfileStats().gifs.total == 0)
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn version_styles_and_vendored_comparison() {
    let (lua, _) = setup();
    lua.load(
        r#"
        local info=getMudletVersion()
        local major,minor,revision,build=getMudletVersion("TABLE")
        assert(major==info.major and minor==info.minor and revision==info.revision and build==info.build)
        assert(getMudletVersion("major")==major and getMudletVersion(" minor ")==minor)
        assert(getMudletVersion("revision")==revision and getMudletVersion("build")==build)
        assert(getMudletVersion("string")==string.format("%d.%d.%d%s",major,minor,revision,build))
        assert(build:match("mud%-client$"))
        assert(not mudletOlderThan(major,minor,revision) and mudletOlderThan(major,minor,revision+1))
        assert(not pcall(getMudletVersion,"invalid"))
        assert(not pcall(getMudletVersion,true))
        assert(not pcall(getMudletVersion,"major","minor"))
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn encoding_report_and_platform_queries() {
    let (lua, p) = setup();
    p.windows.borrow_mut().terminal_echo = Some(String::new());
    lua.load(
        r#"
        assert(setServerEncoding("latin1"))
        assert(select('#',getMudletInfo())==0)
        assert(getLines(0,1)[1]:find("Current encoding: ISO-8859-1",1,true))
    "#,
    )
    .exec()
    .unwrap();
    let windows = p.windows.borrow();
    let text = windows.terminal_echo.as_deref().unwrap();
    assert!(text.starts_with("[ INFO ]  - Current encoding: ISO-8859-1\n"));
    for encoding in mud_core::encoding::SERVER_ENCODINGS {
        assert!(text.contains(encoding));
    }
    for name in ["ISO 8859-1", "BIG5"] {
        assert!(text.contains(name), "missing {name}");
    }
    drop(windows);
    lua.load(
        r#"
        assert(setServerEncoding("ISO 8859-1"))
        local mark = getLastLineNumber("main")
        getMudletInfo()
        assert(getLines(mark,mark+1)[1]:find("Current encoding: ISO 8859-1", 1, true))
    "#,
    )
    .exec()
    .unwrap();
    #[cfg(target_os = "linux")]
    lua.load("assert(getProcessMemoryUsage()>0)").exec().unwrap();
    #[cfg(not(windows))]
    lua.load("local x,msg=getWindowsCodepage();assert(x==nil and msg:match('Windows'))")
        .exec()
        .unwrap();
    #[cfg(windows)]
    lua.load("assert(tonumber(getWindowsCodepage())>0)").exec().unwrap();
}

#[test]
fn live_subsystem_stats_include_temporary_items_and_map_edits() {
    let (lua, _) = setup();
    lua.load(
        r#"
        collectgarbage = function() error("unexpected Lua call") end
        local a=getSubsystemMemoryStats()
        assert(a.lua_heap_kb>0 and a.lua_heap_mb*1024==a.lua_heap_kb)
        local alias=tempAlias("^zzz$","")
        permAlias("Travel","","","")
        local timer=tempTimer(100,"")
        local trigger=tempTrigger("zzz","")
        assert(addRoom(20))
        echo("diagnostics\n")
        local b=getSubsystemMemoryStats()
        assert(b.triggers_total==a.triggers_total+1 and b.triggers_temp==a.triggers_temp+1)
        assert(b.timers_total==a.timers_total+1 and b.timers_temp==a.timers_temp+1)
        assert(b.aliases_total==a.aliases_total+2 and b.aliases_temp==a.aliases_temp+1)
        assert(b.map_rooms==a.map_rooms+1 and b.map_areas==a.map_areas)
        assert(b.console_buffer_lines==a.console_buffer_lines+1)
        assert(b.media_sound_players==0 and b.media_music_players==0 and b.media_stopped_players==0)
        assert(b.event_handlers>0)
        killAlias(alias)
        killTrigger(trigger)
        killTimer(timer)
        local c=getSubsystemMemoryStats()
        assert(c.aliases_temp==a.aliases_temp and c.triggers_temp==a.triggers_temp and c.timers_temp==a.timers_temp)
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn application_style_changes_are_tagged_reentrant_and_independent_of_profile_styles() {
    let (lua, profile) = setup();
    lua.load(
        r#"
        local changes={}
        registerAnonymousEventHandler("sysAppStyleSheetChange", function(event, tag, source)
            assert(event=="sysAppStyleSheetChange" and source==getProfileName())
            table.insert(changes, tag)
            if tag=="outer" then assert(setAppStyleSheet("QLabel { color: green }","inner")) end
        end)
        assert(setProfileStyleSheet("color:red"))
        assert(setAppStyleSheet("color:blue", "outer"))
        assert(table.concat(changes,",")=="outer,inner")
        assert(not pcall(setAppStyleSheet, {}))
        assert(not pcall(setAppStyleSheet, "", false))
        assert(not setAppStyleSheet(string.rep("x",65537)))
        assert(#changes==2)
    "#,
    )
    .exec()
    .unwrap();
    assert_eq!(profile.windows.borrow().app_style_sheet, "QLabel { color: green }");
    lua.load("assert(setAppStyleSheet(''))").exec().unwrap();
    let windows = profile.windows.borrow();
    assert!(windows.app_style_sheet.is_empty());
    assert_eq!(windows.profile_style_sheet, "color:red");
    assert!(profile.automation.borrow().errors.is_empty());
}

#[test]
fn full_map_info_uses_live_world_bounds_across_floors() {
    let (lua, profile) = setup();
    lua.load(
        r#"
        local a=addAreaName("North")
        addRoom(31,a); addRoom(32,a); addRoom(33,addAreaName("Outside"))
        setRoomCoordinates(31,-7,9,2); setRoomCoordinates(32,12,-3,-4)
        setRoomCoordinates(33,1234,-345,22)
        centerview(31)
        disableMapInfo("Short"); enableMapInfo("Full")
    "#,
    )
    .exec()
    .unwrap();
    let line = || profile.map_info_lines(&lua).remove(0).text;
    assert!(line().ends_with("31 [-7, 9, 2]\nX -7..12  Y -3..9  Z -4..2"));
    lua.load("setRoomCoordinates(32,2,18,0)").exec().unwrap();
    assert!(line().ends_with("X -7..2  Y 9..18  Z 0..2"));
    lua.load("deleteRoom(32)").exec().unwrap();
    assert!(line().ends_with("X -7..-7  Y 9..9  Z 2..2"));
}

#[test]
fn speech_without_an_engine_reports_one_error_even_if_the_handler_retries() {
    let (lua, _profile) = setup();
    lua.load(
        r#"
        local count = 0
        registerAnonymousEventHandler("sysSTTError", function(_, message)
            count = count + 1
            assert(not stt.init())
        end)
        assert(not stt.getInfo().available)
        local ok, err = stt.init()
        assert(ok == nil and err:find("library") and count == 1)
        assert(stt.close() and not stt.listening())
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn missing_command_lines_report_the_requested_name() {
    let (lua, _profile) = setup();
    lua.load(
        r#"
        local ok, err = addCmdLineSuggestion("missing", "look")
        assert(ok == nil and err == 'command line "missing" not found')
        local ok, err = getCmdLinePlaceholder("missing")
        assert(ok == nil and err == "command-line name 'missing' not found")
        local ok, err = pcall(removeCmdLineSuggestion, {}, "look")
        assert(not ok and err:find("got table)!", 1, true))
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn a_map_export_says_how_many_image_labels_it_left_out() {
    let (lua, profile) = setup();
    let dir = tempfile::tempdir().unwrap();
    lua.globals().set("dir", dir.path().to_str().unwrap()).unwrap();
    lua.load("area=addAreaName('Harbor'); addRoom(1,area); setRoomCoordinates(1,0,0,0)")
        .exec()
        .unwrap();
    let export = "assert(exportAreaImage(area, dir..'/harbor.png', 0))";
    let notices = || {
        let windows = profile.windows.borrow();
        let lines = &windows.main.buffer.lines;
        lines
            .iter()
            .map(|line| String::from_utf16_lossy(&line.text))
            .filter(|line| line.starts_with("Map export left out"))
            .collect::<Vec<_>>()
    };
    lua.load(export).exec().unwrap();
    assert!(notices().is_empty());
    // Only the declared size counts toward the limit, so no picture data is needed.
    let mut pix = vec![0; 16];
    pix.extend_from_slice(&2048_u32.to_be_bytes());
    pix.extend_from_slice(&2048_u32.to_be_bytes());
    let area: i32 = lua.globals().get("area").unwrap();
    for id in 0..14 {
        let label = mud_core::map::MapLabel {
            pos: (-5., 5., 0.),
            size: (10., 10.),
            pix: pix.clone(),
            ..Default::default()
        };
        profile
            .map
            .borrow_mut()
            .rooms
            .area_mut(area)
            .unwrap()
            .labels
            .insert(id, label);
    }
    lua.load(export).exec().unwrap();
    let shown = notices();
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert!(
        shown[0].ends_with("image labels: too many large pictures to draw."),
        "{shown:?}"
    );
}
