//! Exercise the real Lua bootstrap. Change the environment only in child
//! processes so these tests do not race other tests in the same executable.
use mlua::Lua;
use mud_lua::profile::Profile;
use std::{process::Command, time::Instant};

fn check(source: &str) {
    let lua = Lua::new();
    let profile = Profile::new("pump", ".");
    profile.register(&lua).unwrap();
    lua.load(source).set_name("=pump").exec().unwrap();
    let automation = profile.automation.borrow();
    assert!(automation.errors.is_empty(), "{:?}", automation.errors);
}

#[test]
fn blocking_wait_takes_one_argument_and_does_not_dispatch_timers() {
    let lua = Lua::new();
    let profile = Profile::new("blocking", ".");
    profile.register(&lua).unwrap();
    let script = lua
        .load(
            r##"
        local fired = false
        tempTimer(0, function() fired = true end)
        assert(select("#",wait(2)) == 0 and not fired)
        assert(not pcall(wait))
        assert(not pcall(wait, {}))
        local ok, why = pcall(wait, 0, 1)
        assert(not ok and why == "wait: wrong number of arguments")
        assert(errorc == nil)
    "##,
        )
        .into_function()
        .unwrap();
    let started = Instant::now();
    script.call::<()>(()).unwrap();
    assert!(started.elapsed().as_millis() >= 2);
}

#[test]
fn gated_event_helpers() {
    match std::env::var("MUD_LUA_PUMP_TEST").as_deref() {
        Ok("off") => check(
            r##"
            for _, name in ipairs({"waitForEvent", "pumpEvents", "rearmLazyGlobals"}) do
                local ok, reason = _G[name]({})
                assert(ok == nil and reason == name .. ": only available in test mode (set the MUDLET_TEST_MODE environment variable)")
            end
        "##,
        ),
        Ok("on") => test_events(),
        _ => {
            for mode in ["off", "on"] {
                let mut child = Command::new(std::env::current_exe().unwrap());
                child
                    .args(["--exact", "gated_event_helpers"])
                    .env("MUD_LUA_PUMP_TEST", mode);
                if mode == "on" {
                    child.env("MUDLET_TEST_MODE", "");
                } else {
                    child.env_remove("MUDLET_TEST_MODE");
                }
                let run = child.output().unwrap();
                assert!(
                    run.status.success(),
                    "{}{}",
                    String::from_utf8_lossy(&run.stdout),
                    String::from_utf8_lossy(&run.stderr)
                );
            }
        }
    }
}

fn test_events() {
    check(
        r#"
        local area = addAreaName("Bay")
        assert(addRoom(1, area))
        local paints = 0
        local co = coroutine.create(function()
            registerMapInfo("probe", function()
                assert(coroutine.running() == nil)
                paints = paints + 1
                local ok, reason = deleteRoom(1)
                assert(ok == nil and reason:find("map info callback",1,true))
                if paints == 1 then
                    registerMapInfo("extra", function() return "" end)
                    killMapInfo("extra")
                    pumpEvents(0)
                end
                return ""
            end)
            coroutine.yield()
        end)
        assert(coroutine.resume(co))
        assert(enableMapInfo("probe"))
        assert(centerview(1))
        updateMap()
        assert(paints == 0)
        assert(coroutine.resume(coroutine.create(function() pumpEvents(0) end)))
        assert(paints==0)
        pumpEvents(0)
        assert(paints == 1, "initial map callbacks: "..paints)
        setMapUserData("unrelated","value")
        pumpEvents(0)
        assert(paints == 1)
        setMapUserData("room.ui_nameFont","Serif")
        pumpEvents(0)
        assert(paints == 2)
        clearMapUserDataItem("room.ui_nameFont")
        pumpEvents(0)
        assert(paints == 3)
        setMapUserData("room.ui_nameFont","Serif")
        pumpEvents(0)
        assert(paints==4)
        clearMapUserData()
        pumpEvents(0)
        assert(paints == 5 and roomExists(1))
        assert(coroutine.resume(co))
    "#,
    );
    check(
        r##"
        local armed, barrier = rearmLazyGlobals(true)
        assert(errorc == nil and armed and barrier == "absent")
        assert(not pcall(waitForEvent, {}))
        assert(not pcall(waitForEvent, "test", {}))
        assert(not pcall(pumpEvents, false))
        assert(not waitForEvent("", 0))
        local object, fn = {}, function() return 3 end
        registerAnonymousEventHandler("ready", function(_, t) t.seen = true end)
        tempTimer(0, function()
            raiseEvent("Ready", "wrong case")
            raiseEvent("ready", object, nil, fn, false, 1.25, string.char(0, 255), nil)
            raiseEvent("ready", {})
        end)
        local function validate(...)
            assert(select("#",...) == 8)
            local event, t, gap, f, b, number, bytes, tail = ...
            assert(event == "ready" and t == object and t.seen and f == fn and f() == 3)
            assert(gap == nil and b == false and number == 1.25 and tail == nil)
            assert(bytes == string.char(0, 255))
        end
        validate(waitForEvent("ready", 0))
        local event, message = waitForEvent("ready", -1)
        assert(event == nil and message == "waitForEvent: timed out after 0ms waiting for event 'ready'")
        tempTimer(0.002, function() raiseEvent("unhandled", 42) end)
        local name, value = waitForEvent("unhandled", nil)
        assert(name == "unhandled" and value == 42)
        -- Capture follows dispatch. An inner event finishes first.
        registerAnonymousEventHandler("order", function(_, n)
            if n == 1 then raiseEvent("order", 2) end
        end)
        tempTimer(0, function() raiseEvent("order", 1) end)
        local _, which = waitForEvent("order", 0)
        assert(which == 2)
        -- More values than the Lua C API's minimum stack reservation.
        local many = {}
        for i=1,80 do many[i]=i end
        tempTimer(0, function() raiseEvent("many", unpack(many)) end)
        local batch = {waitForEvent("many",0)}
        assert(#batch==81 and batch[1]=="many" and batch[81]==80)
        local calls = 0
        tempTimer(0, function()
            calls = calls + 1
            if calls > 1 then return end
            tempTimer(0, function() raiseEvent("both", "payload") end)
            local name, msg = waitForEvent("both", 0)
            assert(name == "both" and msg == "payload")
        end)
        local name, msg = waitForEvent("both", 0)
        assert(calls == 1 and name == "both" and msg == "payload")
        local ran = false
        tempTimer(0.002, function() ran = true end)
        assert(pumpEvents(nil) and ran)
        local depth = 0
        local function nested()
            depth = depth + 1
            local id = tempTimer(0, nested)
            local ok, err = pumpEvents(0)
            if not ok then
                assert(err:find("recursive event pump limit"))
                killTimer(id)
            end
        end
        tempTimer(0, nested)
        assert(pumpEvents(0) and depth == 16)
        tempTimer(0, function() raiseEvent("fresh") end)
        assert(waitForEvent("fresh", 0) == "fresh")
    "##,
    );
}

#[test]
fn errorc_is_available_for_mudlet_self_tests_and_empty_calls_are_silent() {
    let lua = Lua::new();
    let profile = Profile::new("Mudlet self-test", ".");
    profile.register(&lua).unwrap();
    lua.load(
        r##"
        assert(type(errorc) == "function")
        assert(select("#", errorc()) == 0)
        errorc("specific message", "test source")
    "##,
    )
    .exec()
    .unwrap();
    assert_eq!(profile.automation.borrow().errors, ["specific message"]);
}

#[test]
fn null_audio_requires_opt_in_and_valid_pcm() {
    let Ok(mode) = std::env::var("MIST_AUDIO_CHILD") else {
        for mode in ["off", "on"] {
            let mut child = Command::new(std::env::current_exe().unwrap());
            child
                .args(["--exact", "null_audio_requires_opt_in_and_valid_pcm"])
                .env("MIST_AUDIO_CHILD", mode)
                .env("MUDLET_TEST_MODE", "1")
                .env_remove("MIST_TEST_NULL_AUDIO");
            if mode == "on" {
                child.env("MIST_TEST_NULL_AUDIO", "1");
            }
            assert!(child.status().unwrap().success());
        }
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let media = dir.path().join("media");
    std::fs::create_dir(&media).unwrap();
    // 800 mono unsigned PCM samples at 8 kHz, or 100 ms.
    let mut wav =
        b"RIFF\x44\x03\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x40\x1f\0\0\x01\0\x08\0data\x20\x03\0\0".to_vec();
    std::fs::write(media.join("short.wav"), &wav).unwrap();
    wav.extend([128; 800]);
    std::fs::write(media.join("tone.wav"), wav).unwrap();
    let lua = Lua::new();
    let profile = Profile::new("pump", dir.path());
    profile.register(&lua).unwrap();
    profile.automation.borrow_mut().media.home = Some(dir.path().into());
    lua.globals().set("enabled", mode == "on").unwrap();
    lua.load(
        r#"
        assert(playSoundFile({name="tone.wav", key="sample"}))
        local started, name, _, kind, key = waitForEvent("sysMediaStarted", 50)
        if not enabled then assert(not started) return end
        assert(started and name == "tone.wav" and kind == "sound" and key == "sample")
        assert(not waitForEvent("sysMediaFinished", 5))
        assert(waitForEvent("sysMediaFinished", 1000))
        assert(playSoundFile({name="short.wav"}))
        assert(waitForEvent("sysMediaError", 50))
        assert(not waitForEvent("sysMediaStarted", 5))
    "#,
    )
    .exec()
    .unwrap();
}
