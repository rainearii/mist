//! Triggers, aliases, timers and events as Lua scripts see them. Each test
//! runs a Lua chunk whose `assert`s hold the expectations. The chunk plays
//! the host too: `feed(text, isPrompt)` is a line from the game,
//! `typed(command)` a command from the player, `advance(ms)` time passing.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use mlua::Lua;
use mud_lua::automation::{self, Automation, SharedAutomation};

const PRELUDE: &str = r##"
function two(...)
  local a, b = ...
  return tostring(a) .. "|" .. tostring(b)
end
function raised(f, ...)
  local ok, message = pcall(f, ...)
  assert(not ok, "expected an error")
  return message
end
function eq(got, want)
  if got ~= want then error("got " .. tostring(got) .. ", want " .. tostring(want), 2) end
end
log = {}
function note(text) log[#log + 1] = text end
function seen() local all = table.concat(log, ",") log = {} return all end
"##;

fn setup() -> (Lua, SharedAutomation) {
    let lua = Lua::new();
    let clock = Rc::new(Cell::new(Duration::ZERO));
    let shared: SharedAutomation = {
        let clock = Rc::clone(&clock);
        Rc::new(RefCell::new(Automation::with_clock(move || clock.get())))
    };
    automation::register(&lua, &shared).expect("register");
    let globals = lua.globals();
    let state = Rc::clone(&shared);
    let feed = lua.create_function(move |lua, (text, prompt): (String, Option<bool>)| {
        automation::process_line(lua, &state, &text, prompt.unwrap_or(false))
    });
    globals.set("feed", feed.unwrap()).unwrap();
    let state = Rc::clone(&shared);
    let typed = lua.create_function(move |lua, command: String| automation::process_command(lua, &state, &command));
    globals.set("typed", typed.unwrap()).unwrap();
    let state = Rc::clone(&shared);
    let advance = lua.create_function(move |lua, milliseconds: u64| {
        clock.set(clock.get() + Duration::from_millis(milliseconds));
        automation::run_timers(lua, &state);
        Ok(())
    });
    globals.set("advance", advance.unwrap()).unwrap();
    lua.load(PRELUDE).exec().expect("prelude");
    (lua, shared)
}

fn run(chunk: &str) -> SharedAutomation {
    let (lua, shared) = setup();
    if let Err(error) = lua.load(chunk).set_name("=lua").exec() {
        panic!("{error}");
    }
    shared
}

#[test]
fn captures_defer_reads_and_preserve_explicit_nil_and_nested_aliases() {
    run(r##"
        local function present(name)
            for k in next, _G do if k == name then return true end end
            return false
        end
        tempAlias("^inner (.+)$", function()
            eq(matches[2], "inside")
            note("inner")
        end)
        tempRegexTrigger("^outer (.+)$", function()
            eq(present("matches"), false)
            expandAlias("inner inside")
            eq(matches[2], "outside")
            eq(line, "outer outside")
            note("outer")
        end)
        tempRegexTrigger("^erase (.+)$", function()
            matches = nil
            eq(matches, nil)
            eq(rawget(_G, "line"), "erase me")
            note("erased")
        end)
        feed("outer outside")
        feed("erase me")
        eq(seen(), "inner,outer,erased")
    "##);
}

#[test]
fn every_function_is_a_global() {
    let (lua, _) = setup();
    for name in automation::function_names() {
        let value: mlua::Value = lua.globals().get(name).unwrap();
        assert!(value.is_function(), "{name} is not defined");
    }
    assert_eq!(automation::function_names().count(), 75);
}

#[test]
fn temp_trigger_fires_on_its_text() {
    let shared = run(r##"
        local id = tempTrigger("hits you", function() note(matches[1]) end)
        eq(id, 1)
        eq(tempTrigger("you", [[note("code:" .. matches[1])]]), 2)
        feed("A rat hits you.")
        eq(seen(), "hits you,code:you")
        feed("A rat misses.")
        eq(seen(), "")
        eq(exists(id, "trigger"), 1)
        eq(exists("1", "TRIGGER"), 1)
    "##);
    assert!(shared.borrow().errors.is_empty());
}

#[test]
fn trigger_kinds_match_as_named() {
    run(r##"
        tempBeginOfLineTrigger("You", function() note("begin") end)
        tempExactMatchTrigger("You win.", function() note("exact") end)
        tempPromptTrigger(function() note("prompt:" .. #matches) end)
        feed("You win.")
        eq(seen(), "begin,exact")
        feed("Do You win.")
        eq(seen(), "")
        feed("hp 10>", true)
        eq(seen(), "prompt:0")
    "##);
}

#[test]
fn regex_trigger_gives_captures_by_number_and_name() {
    run(r##"
        tempRegexTrigger([[^(\w+) gives you (?<coins>\d+) coins?]], function()
            note(matches[1] .. "/" .. matches[2] .. "/" .. matches[3] .. "/" .. matches.coins)
        end)
        feed("Bob gives you 12 coins.")
        eq(seen(), "Bob gives you 12 coins/Bob/12/12")
        local id, message = tempRegexTrigger("(", function() end)
        eq(id, nil)
        assert(message:find('^regex pattern "%(" failed to compile'), message)
    "##);
}

#[test]
fn trigger_expires_after_its_count_unless_the_script_returns_true() {
    let shared = run(r##"
        tempTrigger("a", function() note("once") end, 1)
        local stay = true
        tempTrigger("a", function() note("kept") return stay end, 1)
        feed("a") feed("a")
        eq(seen(), "once,kept,kept")
        eq(exists(1, "trigger"), 0)
        stay = false
        feed("a") feed("a")
        eq(seen(), "kept")
        eq(exists(2, "trigger"), 0)
    "##);
    assert_eq!(shared.borrow().script_count(), 0);
}

#[test]
fn trigger_argument_errors_are_mudlets() {
    run(r##"
        eq(raised(tempTrigger, nil, "x"),
           "tempTrigger: bad argument #1 type (substring pattern as string expected, got nil!)")
        eq(raised(tempTrigger, "x", {}),
           "tempTrigger: bad argument #2 type (code to run as a string or a function expected, got table!)")
        eq(raised(tempRegexTrigger, "x", "", {}),
           "tempRegexTrigger: bad argument #3 value (trigger expiration count must be nil or a number, got table!)")
        eq(raised(tempPromptTrigger, true),
           "tempPromptTrigger: bad argument #1 type (code to run as a string or a function expected, got boolean!)")
        eq(raised(tempPromptTrigger, "", true),
           "tempPromptTrigger: bad argument #2 value (trigger expiration count must be nil or a number, got boolean!)")
        eq(two(tempTrigger("x", "", 0)), "nil|trigger expiration count must be nil or greater than zero, got 0")
        eq(exists(1, "trigger"), 0)
    "##);
}

#[test]
fn kill_enable_and_disable_by_name() {
    let shared = run(r##"
        local id = tempTrigger("a", function() note("a") end)
        eq(disableTrigger(id), true)
        eq(isActive(id, "trigger"), 0)
        feed("a")
        eq(seen(), "")
        eq(enableTrigger(tostring(id)), true)
        eq(isActive(id, "trigger"), 1)
        feed("a")
        eq(seen(), "a")
        eq(killTrigger(id), true)
        eq(killTrigger(id), false)
        eq(enableTrigger(id), false)
        eq(disableTrigger("nobody"), false)
        feed("a")
        eq(seen(), "")
    "##);
    assert_eq!(shared.borrow().script_count(), 0);
}

#[test]
fn scripts_may_change_triggers_while_a_line_runs() {
    let shared = run(r##"
        local second
        local first = tempTrigger("x", function()
            note("first")
            killTrigger(second)
            tempTrigger("x", function() note("late") end)
        end)
        second = tempTrigger("x", function() note("second") end)
        local own
        own = tempTrigger("x", function() note("own") killTrigger(own) end, 5)
        feed("x")
        -- The killed one is skipped. New roots follow the original roots.
        eq(seen(), "first,own,late")
        killTrigger(first)
        feed("x")
        eq(seen(), "late")
    "##);
    assert_eq!(shared.borrow().script_count(), 1);
}

#[test]
fn a_failing_walk_script_is_reported() {
    let lua = Lua::new();
    let profile = mud_lua::profile::Profile::new("test", ".");
    profile.register(&lua).unwrap();
    lua.load(
        r#"
        addAreaName("Town")
        for id = 1, 2 do addRoom(id) setRoomArea(id, 1) end
        setExit(1, 2, "east")
        centerview(1)
        function doSpeedWalk() error("tripped") end
        assert(gotoRoom(2) == true)
        function doSpeedWalk() end
        assert(gotoRoom(2) == true)
        "#,
    )
    .exec()
    .unwrap();
    let errors = &profile.automation.borrow().errors;
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].starts_with("doSpeedWalk: ") && errors[0].contains("tripped"),
        "{errors:?}"
    );
}

#[test]
fn a_failing_script_is_reported_and_the_rest_still_run() {
    let shared = run(r##"
        tempTrigger("x", function() error("boom") end)
        tempTrigger("x", function() note("after") end)
        tempTrigger("x", "this is not lua")
        feed("x")
        eq(seen(), "after")
    "##);
    let errors = &shared.borrow().errors;
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(errors[0].starts_with("trigger 3: "), "{errors:?}");
    assert!(
        errors[1].starts_with("trigger 1: ") && errors[1].contains("boom"),
        "{errors:?}"
    );
}

#[test]
fn exists_and_is_active_check_their_arguments() {
    run(r##"
        eq(raised(exists, {}, "trigger"),
           "exists: bad argument #1 type (itemID or item name as string or integer expected, got table!)")
        eq(raised(exists, 1, {}), "exists: bad argument #2 type (item type as string expected, got table!)")
        eq(two(exists(-1, "trigger")), "nil|item ID as -1 does not seem to be parseable as a positive integer")
        eq(two(exists(1, "Door")),
           'nil|item type must be "alias", "button", "script", "keybind", "timer" or "trigger", got "door"')
        eq(two(isActive("x", "Door")),
           'nil|item type must be "alias", "button", "script", "keybind", "timer" or "trigger", got "Door"')
        eq(raised(isActive, "x", "trigger", 1),
           "isActive: bad argument #3 type (also check ancestors as boolean is optional, got number!)")
        eq(exists("nobody", "alias"), 0)
        eq(exists(1, "button"), 0)
        eq(isActive("nobody", "timer", true), 0)
    "##);
}

#[test]
fn offline_profile_counts_purge_on_periodic_ticks_only_while_offline() {
    let (lua, state) = setup();
    lua.load(
        r#"
        function retire()
            assert(killTrigger(tempTrigger("gone", function() end)))
            assert(killAlias(tempAlias("^gone$", function() end)))
        end
        function pending(n)
            local stats = getProfileStats()
            for _, unit in ipairs({stats.triggers, stats.aliases}) do
                eq(unit.total, n)
                eq(unit.temp, n)
                eq(unit.active, 0)
            end
            eq(stats.triggers.patterns.total, n)
            eq(stats.triggers.patterns.active, 0)
        end
        advance(59000)
        retire()
        pending(1)
        "#,
    )
    .exec()
    .unwrap();
    assert_eq!(state.borrow().next_timer_in(), Some(Duration::from_secs(1)));
    lua.load("advance(1000); pending(0); retire()").exec().unwrap();
    assert_eq!(state.borrow().next_timer_in(), Some(Duration::from_secs(60)));
    state.borrow_mut().connected = true;
    assert_eq!(state.borrow().next_timer_in(), None);
    lua.load("advance(75000); pending(1)").exec().unwrap();
    lua.load("feed('flush'); pending(0)").exec().unwrap();
    assert!(state.borrow().errors.is_empty());
    assert_eq!(state.borrow().next_timer_in(), None);
}

#[test]
fn offline_purge_respects_the_unit_currently_dispatching() {
    let state = run(r##"
        local id
        id = tempAlias("^once$", function()
            assert(killAlias(id))
            advance(60000)
            note(getProfileStats().aliases.temp)
        end)
        typed("once")
        eq(seen(), "1")
        eq(getProfileStats().aliases.temp, 0)
        id = tempTrigger("once", function()
            assert(killTrigger(id))
            advance(60000)
            note(getProfileStats().triggers.temp)
        end)
        feed("once")
        eq(seen(), "1")
        eq(getProfileStats().triggers.temp, 0)
    "##);
    assert!(state.borrow().errors.is_empty());
}

#[test]
fn temp_timer_fires_once_after_its_time() {
    let shared = run(r##"
        local id = tempTimer(0.5, function() note("ding") end)
        eq(id, 1)
        eq(tempTimer(0.2, [[note("code")]]), 2)
        advance(199)
        eq(seen(), "")
        advance(1)
        eq(seen(), "code")
        eq(exists(2, "timer"), 0)
        advance(300)
        eq(seen(), "ding")
        advance(5000)
        eq(seen(), "")
    "##);
    assert_eq!(shared.borrow().script_count(), 0);
    assert_eq!(shared.borrow().next_timer_in(), None);
}

#[test]
fn repeating_timer_runs_until_killed_or_disabled() {
    run(r##"
        local id = tempTimer(1, function() note("tick") end, true)
        advance(1000) advance(1000)
        eq(seen(), "tick,tick")
        eq(disableTimer(id), true)
        eq(isActive(id, "timer"), 0)
        advance(3000)
        eq(seen(), "")
        -- Enabling starts a whole interval anew.
        eq(enableTimer(id), true)
        advance(999)
        eq(seen(), "")
        advance(1)
        eq(seen(), "tick")
        eq(killTimer(id), true)
        eq(killTimer(id), false)
        advance(5000)
        eq(seen(), "")
    "##);
}

#[test]
fn a_timer_may_kill_or_stop_another_that_is_due_with_it() {
    run(r##"
        local second
        tempTimer(1, function() note("first") killTimer(second) end)
        second = tempTimer(1, function() note("second") end)
        advance(1000)
        eq(seen(), "first")
        -- Stopping one is enough: it keeps its script but must not run.
        local later
        tempTimer(1, function() note("stopper") disableTimer(later) end)
        later = tempTimer(1, function() note("later") end)
        advance(1000)
        eq(seen(), "stopper")
    "##);
}

#[test]
fn temp_timer_checks_its_arguments() {
    run(r##"
        eq(raised(tempTimer, "soon", function() end),
           "tempTimer: bad argument #1 type (time in seconds {maybe decimal} as number expected, got string!)")
        eq(raised(tempTimer, 86400, function() end),
           "tempTimer: bad argument #1 value (time in seconds must be at least 0 and less than 86400, got 86400.000000)")
        eq(raised(tempTimer, -1, function() end),
           "tempTimer: bad argument #1 value (time in seconds must be at least 0 and less than 86400, got -1.000000)")
        eq(raised(tempTimer, 1, {}),
           "tempTimer: bad argument #2 type (script or function name as string expected, got table!)")
        eq(raised(tempTimer, 1, function() end, 1),
           "tempTimer: bad argument #3 type (repeating as boolean is optional, got number!)")
        local id, message = tempTimer(1, "not lua at all")
        eq(id, -1)
        assert(message:find('^unable to compile "not lua at all", reason: '), message)
        eq(exists(1, "timer"), 0)
    "##);
}

#[test]
fn alias_takes_the_command_and_gives_captures() {
    let shared = run(r##"
        local id = tempAlias([[^go (\w+)$]], function() note(command .. ">" .. matches[2]) end)
        eq(typed("go north"), true)
        eq(seen(), "go north>north")
        eq(typed("look"), false)
        eq(disableAlias(id), true)
        eq(typed("go north"), false)
        eq(enableAlias(id), true)
        eq(killAlias(id), true)
        eq(killAlias(id), false)
        eq(typed("go north"), false)
        local none, message = tempAlias("(", "")
        eq(none, nil)
        eq(message, 'regex pattern "(" failed to compile at offset 1: missing closing parenthesis')
        local bad, why = tempRegexTrigger("é(", "")
        eq(bad, nil)
        eq(why, 'regex pattern "é(" failed to compile at offset 3: missing closing parenthesis')
        eq(raised(tempAlias, "x", {}),
           "tempAlias: bad argument #2 type (lua script as string or function expected, got table!)")
    "##);
    assert_eq!(shared.borrow().script_count(), 0);
}

#[test]
fn perm_alias_lives_in_a_group_and_is_not_killed() {
    run(r##"
        local group = permAlias("Travel", "", "", "")
        local id = permAlias("go", "Travel", "^go$", [[note("going")]])
        eq(exists("go", "alias"), 1)
        eq(typed("go"), true)
        eq(seen(), "going")
        eq(killAlias("go"), false)
        eq(disableAlias("Travel"), true)
        eq(isActive("go", "alias"), 1)
        eq(isActive("go", "alias", true), 0)
        eq(typed("go"), false)
        eq(raised(permAlias, "x", "Nowhere", "^x$", ""), "permAlias: cannot create alias (parent 'Nowhere' not found)")
        eq(raised(permAlias, "x", "", "^x$", {}),
           "permAlias: bad argument #4 type (lua script as string expected, got table!)")
        assert(raised(permAlias, "x", "", "^x$", "not lua"):find("^permAlias: bad argument #4 %(invalid Lua code: "))
        eq(exists("x", "alias"), 0)
    "##);
}

#[test]
fn events_reach_their_handlers_with_the_values_given() {
    let shared = run(r##"
        local payload = {hp = 5}
        function onVitals(event, data, extra, f)
            note(event .. ":" .. tostring(data == payload) .. ":" .. tostring(extra) .. ":" .. type(f))
        end
        function onAny(event) note("any:" .. event) end
        function broken() error("bad handler") end
        eq(select("#", registerAnonymousEventHandler("vitals", "onVitals")), 0)
        registerAnonymousEventHandler("vitals", "onVitals")
        registerAnonymousEventHandler("vitals", "broken")
        registerAnonymousEventHandler("vitals", "missing")
        registerAnonymousEventHandler("*", "onAny")
        eq(raiseEvent("vitals", payload, nil, print), true)
        eq(seen(), "vitals:true:nil:function,any:vitals")
        raiseEvent("other")
        eq(seen(), "any:other")
        eq(raised(raiseEvent, "x", coroutine.create(function() end)),
           "raiseEvent: bad argument #2 type (string, number, boolean, table, function, or nil expected, got a thread!)")
        -- A handler may raise events and register handlers itself.
        function chain(event) note("chain") registerAnonymousEventHandler("b", "onAny") raiseEvent("b") end
        registerAnonymousEventHandler("a", "chain")
        raiseEvent("a")
        eq(seen(), "chain,any:b,any:b,any:a")
    "##);
    let errors = &shared.borrow().errors;
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("bad handler"), "{errors:?}");
}

#[test]
fn send_bypasses_aliases_and_echoes_before_splitting() {
    use automation::Outgoing::Command;
    let (lua, shared) = setup();
    lua.load(
        r#"
        tempAlias("^go$", function() note("caught") end)
        eq(send("go;;;;lo\nok;;", nil), true)
        eq(send(12, false), true)
        send(";;;;")
        send("")
        eq(seen(), "")
        eq(raised(send, {}), "send: bad argument #1 type (command as string expected, got table!)")
        eq(raised(send, "x", 1), "send: bad argument #2 type (showOnScreen as boolean is optional, got number!)")
    "#,
    )
    .exec()
    .unwrap();
    shared.borrow_mut().command_separator.clear();
    lua.load(r#"send("a;;b\000c")"#).exec().unwrap();
    let state = shared.borrow();
    assert_eq!(state.command_echoes, ["go;;;;lo\nok;;", ";;;;", "", "a;;b"]);
    assert_eq!(
        state.outbox,
        ["go", "look", "12", "\n", "\n", "a;;b"].map(|s| Command(s.into()))
    );
}

#[test]
fn expansion_restores_nested_captures_and_only_parks_command_in_aliases() {
    use automation::Outgoing::Command;
    let shared = run(r#"
        local multi = {}
        multimatches = multi
        tempAlias("^inner (.*)$", function()
            multimatches = {}
            send(matches[2], false)
        end)
        tempAlias("^outer (.*)$", function()
            local before, own_multi = matches, multimatches
            assert(own_multi ~= multi)
            eq(expandAlias("inner one;;two", false), true)
            eq(command, "outer three")
            eq(matches, before)
            eq(multimatches, own_multi)
            send(matches[2], false)
        end)
        tempRegexTrigger("^test (.*)$", function()
            local before = matches
            eq(expandAlias("outer three", nil), true)
            eq(command, "two")
            eq(matches, before)
            eq(matches[2], "four")
        end)
        feed("test four")
        eq(raised(expandAlias, "x", {}), "expandAlias: bad argument #2 type (echo as boolean is optional, got table!)")
    "#);
    let state = shared.borrow();
    assert!(state.errors.is_empty(), "{:?}", state.errors);
    assert_eq!(state.command_echoes, ["outer three"]);
    assert_eq!(state.outbox, ["one", "two", "three"].map(|s| Command(s.into())));
}

#[test]
fn gmcp_checks_arguments_then_connection_then_negotiation() {
    let (lua, shared) = setup();
    lua.load(
        r#"
        eq(raised(sendGMCP), "sendGMCP: bad argument #1 type (message as string expected, got no value!)")
        eq(raised(sendGMCP, "x", {}), "sendGMCP: bad argument #2 type (what as string is optional, got table!)")
        eq(two(sendGMCP("x")), "nil|not connected to game server - connect first before sending GMCP")
    "#,
    )
    .exec()
    .unwrap();
    shared.borrow_mut().connected = true;
    lua.load(r#"eq(two(sendGMCP("x")), "nil|GMCP is not currently enabled")"#)
        .exec()
        .unwrap();
    assert!(shared.borrow().outbox.is_empty());
}

#[test]
fn gmcp_frames_and_commands_keep_script_order() {
    use automation::Outgoing::{Command, Gmcp};
    let (lua, shared) = setup();
    shared.borrow_mut().connected = true;
    shared.borrow_mut().gmcp_enabled = true;
    lua.load(
        r#"
        eq(sendGMCP("Test", "é\255"), true)
        send("look", false)
        sendGMCP("A", "")
        sendGMCP(1, 2)
    "#,
    )
    .exec()
    .unwrap();
    shared.borrow_mut().ascii_profile = true;
    lua.load(r#"sendGMCP("a\255hello\000end", nil)"#).exec().unwrap();
    let state = shared.borrow();
    assert!(state.command_echoes.is_empty());
    assert_eq!(
        state.outbox,
        [
            Gmcp(b"\xff\xfa\xc9Test \xc3\xa9\xef\xbf\xbd\xff\xf0".to_vec()),
            Command("look".into()),
            Gmcp(b"\xff\xfa\xc9A\xff\xf0".to_vec()),
            Gmcp(b"\xff\xfa\xc91 2\xff\xf0".to_vec()),
            Gmcp(b"\xff\xfa\xc9a\xff\xffhello\xff\xf0".to_vec()),
        ]
    );
}

#[test]
fn key_precedence_self_deletion_and_stale_events() {
    let (lua, state) = setup();
    lua.load(
        r#"
        assert(holdingModifiers(0))
        assert(not tempKey(-1,""))
        assert(not pcall(permKey,"key","unknown",66,""))
        assert(not pcall(permKey,"key","",33554432,""))
        local id
        id=tempKey(67108864,65,function()
            assert(holdingModifiers(67108864))
            assert(killKey(id))
            assert(not getKeyCode(id))
            note("first")
        end)
        local code,mask=getKeyCode(id)
        assert(code==65 and mask==67108864)
        permKey("folder","",-1,"")
        permKey("attack","folder",67108864,65,"note('second')")
        assert(not killKey("attack"))
        assert(exists("attack","keybind")==1)
    "#,
    )
    .exec()
    .unwrap();
    let keys = || state.borrow().key_bindings();
    let [(id, code, mask)] = keys()[..] else { panic!() };
    assert!(!automation::dispatch_key(&lua, &state, id, code, 0).unwrap());
    assert!(automation::dispatch_key(&lua, &state, id, code, mask).unwrap());
    assert_eq!(state.borrow().script_count(), 1);
    assert!(!automation::dispatch_key(&lua, &state, id, code, mask).unwrap());
    let [(second, _, _)] = keys()[..] else { panic!() };
    lua.load("assert(holdingModifiers(0) and disableKey('folder') and isActive('attack','keybind',true)==0)")
        .exec()
        .unwrap();
    assert!(!automation::dispatch_key(&lua, &state, second, code, mask).unwrap());
    lua.load("assert(enableKey('folder'))").exec().unwrap();
    assert!(automation::dispatch_key(&lua, &state, second, code, mask).unwrap());
    lua.load("assert(seen()=='first,second')").exec().unwrap();
}

#[test]
fn named_keys_round_trip_only_and_error_recovery() {
    let (lua, state) = setup();
    lua.load(
        r#"
        tempKey(90,"error('not saved')")
        permKey("keys","",-1,"")
        permKey("one","keys",33554432,67,"error('callback')")
        disableKey("keys")
    "#,
    )
    .exec()
    .unwrap();
    let bytes = state.borrow().export_named().unwrap();
    let (lua, state) = setup();
    state.borrow_mut().import_named(&lua, &bytes).unwrap();
    assert!(state.borrow().key_bindings().is_empty());
    lua.load("assert(getKeyCode('one')==67 and enableKey('keys'))")
        .exec()
        .unwrap();
    let [(id, code, mask)] = state.borrow().key_bindings()[..] else {
        panic!()
    };
    assert!(automation::dispatch_key(&lua, &state, id, code, mask).unwrap());
    assert!(state.borrow().errors[0].contains("callback"));
    lua.load("assert(holdingModifiers(0))").exec().unwrap();
}

#[test]
fn scripts_execute_top_level_once_and_replace_by_position() {
    run(r#"
        local first=permScript("init","","note('one')")
        local second=permScript("init","","note('two')")
        assert(first~=second and exists("init","script")==2)
        local ids=findItems("init","script")
        assert(ids[1]==first and ids[2]==second)
        assert(isActive("init","script")==0 and enableScript("init"))
        assert(isActive("init","script")==2 and seen()=="one,two")
        assert(disableScript("init") and isActive(first,"script")==0)
        assert(setScript("init","note('new')",2)==second)
        local body,id=getScript("init",2)
        assert(body=="note('new')" and id==second and seen()=="new")
        assert(getScript("init")=="note('one')")
        assert(getScript("init",0)==-1 and getScript("init",3)==-1)
        raised(setScript,"init","not valid lua",2)
        raised(setScript,"init","error('bad')",2)
        assert(getScript("init",2)==body and seen()=="")
        raised(permScript,"init","missing","note('failed')")
        raised(permScript,"init","","error('bad')")
        assert(exists("init","script")==2 and seen()=="")
        assert(not enableScript("missing"))
    "#);
}

#[test]
fn script_restore_defers_inactive_groups_and_rechecks_each_body() {
    let (lua, state) = setup();
    lua.load(
        r#"
        permScript("group","","")
        permScript("early","group","note('early'); if restoring then disableScript('later') end")
        permScript("later","group","note('later')")
        enableScript("early")
        enableScript("later")
        assert(isActive("early","script",true)==0)
    "#,
    )
    .exec()
    .unwrap();
    let saved = state.borrow().export_named().unwrap();
    let (lua, state) = setup();
    state.borrow_mut().import_named(&lua, &saved).unwrap();
    automation::run_saved_scripts(&lua, &state);
    lua.load(
        r#"
        assert(seen()=="")
        restoring=true
        enableScript("group")
        assert(seen()=="early")
        enableScript("later")
        assert(seen()=="later")
        disableScript("group")
        enableScript("group")
        assert(seen()=="")
    "#,
    )
    .exec()
    .unwrap();
    assert!(state.borrow().errors.is_empty());
}

#[test]
fn script_group_and_append_helpers_work_on_a_profile() {
    let lua = Lua::new();
    let profile = mud_lua::profile::Profile::new("script-test", ".");
    profile.register(&lua).unwrap();
    lua.load(
        r#"
        assert(permGroup("root","script",""))
        local id=permScript("child","root","value=1")
        assert(appendScript("child","value=value+2")==id)
        assert(value==3)
        assert(getScript("child")=="value=1\nvalue=value+2")
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn addon_shortcuts_name_the_owner_and_count_literal_punctuation_as_steps() {
    let (lua, _) = setup();
    lua.load(
        r#"
        local function place(name, key)
            return addCommand{name=name, shortcut=key}
        end
        local id, why = place("Taken", "Ctrl+Alt+L")
        assert(id == nil and why:find("Toggle Logging",1,true))
        assert(not place("Tab", "Ctrl+1"))
        assert(place("Owner", "Ctrl++, Ctrl+,, F8, F9, "))
        id, why = place("Duplicate", "Ctrl++,Ctrl+,,F8,F9")
        assert(id == nil and why:find("Owner",1,true))
        id, why = place("Long", "Ctrl++,F8,F9,F10,F11")
        assert(id == nil and why:find("4",1,true))
        assert(not place("Bad", "F8,garbage"))
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn extension_actions_validate_placement_and_recheck_live_state() {
    let (lua, shared) = setup();
    lua.load(
        r##"
        assert(not addCommand("no table"))
        assert(not addCommand{name="", surfaces="menu"})
        assert(not addCommand{name="Test", surfaces={}})
        assert(not addCommand{name="Test", surfaces={toolbar=true}})
        assert(not addCommand{name="Test", menuPath={"Oops"}})
        assert(not addCommand{name="Test", surfaces="toolbar",shortcut="Ctrl+S"})
        cmd=assert(addCommand{name="Test",menuPath="Tools/Maps",shortcut="Ctrl+F3"})
        assert(not addCommand{name="Tools"})
        assert(not addCommand{name="Sub",menuPath="Tools/Maps/Test"})
        assert(not addCommand{name="Copy",shortcut="CTRL+f3"})
        assert(not setCommandPulse(cmd,true,"invalid",nil,100))
        assert(not setCommandPulse(cmd,true,nil,nil,0))
        assert(setCommandPulse(cmd,true,"red","#ace"))
        assert(setCommandIcon(cmd,"*") and setCommandTooltip(cmd,"hello"))
        assert(setCommandPinned(cmd,true))
        assert(setCommandChecked(cmd,false))
        assert(disableCommand(cmd))
        function clicked(_,id)
            assert(id==cmd)
            removed=removeCommand(id)
        end
        registerAnonymousEventHandler("sysCommandClicked","clicked")
    "##,
    )
    .exec()
    .unwrap();
    let id = lua.globals().get::<i32>("cmd").unwrap();
    let click = || automation::commands::activate(&lua, &shared, id);
    assert!(!click());
    lua.load("assert(enableCommand(cmd))").exec().unwrap();
    assert!(click());
    lua.load("assert(removed and not removeCommand(cmd))").exec().unwrap();
    assert!(!click());
}

#[test]
fn item_search_and_ancestor_views_follow_store_state() {
    run(r#"
        local a=permScript("World","","")
        local b=permScript("Zone","World","")
        local c=permScript("zone child","Zone","")
        assert(#findItems("zone","script")==0)
        local hits=findItems("zone","Script",false,false)
        assert(#hits==2 and hits[1]==b and hits[2]==c)
        local chain=ancestors(c,"script")
        assert(#chain==2 and chain[1].name=="Zone" and chain[2].id==a)
        assert(not chain[1].isActive and chain[1].node=="group")
        assert(not isAncestorsActive(c,"script"))
        enableScript("World"); enableScript("Zone")
        assert(isAncestorsActive(c,"script") and isActive(c,"script")==0)
        local group=permAlias("root","","","")
        local item=permAlias("nested","root","^test$","")
        assert(findItems("nested","alias")[1]==item)
        assert(ancestors(item,"alias")[1].id==group)
        assert(not ancestors(999,"alias"))
    "#);
}

#[test]
fn complex_trigger_replacement_preserves_patterns_but_not_dead_callbacks() {
    let shared = run(r#"
        local function add(pattern,body,count)
            return tempComplexRegexTrigger("combo",pattern,body,0,0,0,0,1,0,0,0,0,0,count)
        end
        local first=add("([a-z]+)",function() note("old") end)
        assert(not add("(",""))
        assert(not add("oops","",0))
        raised(add,"oops","","wrong")
        raised(add,"oops",{})
        feed("first")
        eq(seen(),"old")
        local second=add("([0-9]+)",[[note(table.concat(matches,"/"))]])
        assert(first~=second and not killTrigger(first))
        eq(exists("combo","trigger"),1)
        feed("abc ☃ def")
        feed("12 34")
        eq(seen(),"abc/abc/def/def,12/12/34/34")
        assert(killTrigger("combo"))
        local id=add("latest",function() note("new") end)
        feed("first")
        eq(seen(),"")
        assert(killTrigger(id))
    "#);
    assert_eq!(shared.borrow().script_count(), 0);
}

#[test]
fn complex_multiline_expiry_counts_completed_sequences_and_renews() {
    let shared = run(r#"
        local count=0
        local function add(pattern)
            return tempComplexRegexTrigger("pair",pattern,function()
                count=count+1
                note(multimatches[1][2]..multimatches[2][2])
                return count==1
            end,1,0,0,0,0,0,0,0,0,3,1)
        end
        add("^first (.+)$")
        local id=add("^second (.+)$")
        feed("first X")
        for i=1,5 do feed("miss") end
        feed("second Y")
        for i=1,3 do
            feed("first A")
            feed("second B")
        end
        eq(seen(),"AB,AB")
        assert(not killTrigger(id))
        local broken=tempComplexRegexTrigger("broken","^hit$",[[error("oops")]],1,0,0,0,0,0,0,0,0,0,1)
        feed("hit")
        assert(not killTrigger(broken))
    "#);
    assert_eq!(shared.borrow().errors.len(), 1);
    assert_eq!(shared.borrow().script_count(), 0);
}

#[test]
fn complex_filter_forwards_only_groups_and_releases_children() {
    let shared = run(r#"
        local id=tempComplexRegexTrigger("filter","^item:(.+)$","",0,0,0,1,0,0,0,0,0,0)
        permRegexTrigger("child","filter",{"^(.+)$"},[[note(matches[2])]])
        feed("item:gem")
        eq(seen(),"gem")
        assert(killTrigger(id))
        eq(exists("child","trigger"),0)
    "#);
    assert_eq!(shared.borrow().script_count(), 0);
    shared.borrow().export_named().unwrap();
}

#[test]
fn emergency_stop_gates_dispatch_without_changing_enabled_flags() {
    let (lua, state) = setup();
    state.borrow_mut().connected = true;
    lua.load(
        r#"
        tempTrigger("hit", function() note("trigger") end, 1)
        tempAlias("^look$", function() note("alias") end)
        tempTimer(1, function() note("timer") end, true)
        key = tempKey(90, function() note("key") end)
        function event() note("event") end
        registerAnonymousEventHandler("test","event")
        registerAnonymousEventHandler("sysDataSendRequest","event")
        cmd = addCommand{name="Test"}
        tempButtonToolbar("tools",0,0)
        button = tempButton("tools","Run",0)
    "#,
    )
    .exec()
    .unwrap();
    let key = lua.globals().get::<i32>("key").unwrap();
    let cmd = lua.globals().get::<i32>("cmd").unwrap();
    let button = lua.globals().get::<i32>("button").unwrap();
    state.borrow_mut().paused = true;
    let exercise = |active| {
        assert_eq!(automation::dispatch_key(&lua, &state, key, 90, 0).unwrap(), active);
        assert_eq!(automation::commands::activate(&lua, &state, cmd), active);
        assert_eq!(automation::buttons::activate(&lua, &state, button).unwrap(), active);
        automation::submit(&lua, &state, "look").unwrap();
        lua.load("feed('hit'); raiseEvent('test'); advance(5000)")
            .exec()
            .unwrap();
    };
    exercise(false);
    lua.load("eq(seen(),'')").exec().unwrap();
    assert_eq!(state.borrow().outbox, [automation::Outgoing::Command("look".into())]);
    assert_eq!(state.borrow().next_timer_in(), None);
    state.borrow_mut().paused = false;
    assert_eq!(state.borrow().next_timer_in(), Some(Duration::ZERO));
    exercise(true);
    lua.load("eq(seen(),'key,alias,trigger,event,timer')").exec().unwrap();
    assert_eq!(state.borrow().outbox.len(), 1);
    assert_eq!(state.borrow().next_timer_in(), Some(Duration::from_secs(1)));
}

#[test]
fn emergency_stop_defers_saved_scripts_until_resume() {
    let (lua, state) = setup();
    let file = br#"{"version":1,"aliases":[],"timers":[],"triggers":[],"scripts":[
        {"name":"pending","source":"note('ready')","enabled":true,"data":null}
    ]}"#;
    state.borrow_mut().paused = true;
    automation::replace_named(&lua, &state, file, || Ok(())).unwrap();
    lua.load("eq(seen(),'')").exec().unwrap();
    state.borrow_mut().paused = false;
    automation::run_saved_scripts(&lua, &state);
    automation::run_saved_scripts(&lua, &state);
    lua.load("eq(seen(),'ready')").exec().unwrap();
}

#[test]
fn key_edits_require_an_explicit_valid_result() {
    let (lua, state) = setup();
    lua.load(
        r#"
        tempKey(70, function() return "ordinary" end)
        tempKey(71, function() return mistInsertText("line\nbreak") end)
        tempKey(72, function() return mistInsertText(string.rep("a", 8193)) end)
        tempKey(73, function() mistInsertText("ignore"); error("cancel") end)
        tempKey(74, function() return mistInsertText("café 🌟") end)
    "#,
    )
    .exec()
    .unwrap();
    let keys = state.borrow().key_bindings();
    assert_eq!(keys.len(), 5);
    for (id, code, mask) in keys {
        let dispatch = |mods| automation::dispatch_key_with_edit(&lua, &state, id, code, mods).unwrap();
        assert_eq!(dispatch(0x02000000), (false, None));
        let (handled, edit) = dispatch(mask);
        assert!(handled);
        assert_eq!(edit.as_deref(), (code == 74).then_some("café 🌟"));
    }
    assert_eq!(state.borrow().errors.len(), 1);
}

#[test]
fn named_one_shots_disarm_before_callback_and_survive_restart() {
    let (lua, state) = setup();
    let file = serde_json::json!({
        "version":1, "triggers":[], "aliases":[],
        "timers":[
            {"name":"group","parent":null,"enabled":true,"source":"","data":null},
            {"name":"once","parent":0,"enabled":true,"data":{"once":30},
             "source":"assert(isActive('once','timer')==0); hits=(hits or 0)+1; if hits==1 then enableTimer('once') end"},
            {"name":"fail","parent":null,"enabled":true,"data":{"once":10},"source":"error('expected')"}
        ]
    });
    state
        .borrow_mut()
        .import_named(&lua, file.to_string().as_bytes())
        .unwrap();
    state.borrow_mut().take_named_change();
    lua.load("advance(10); assert(hits==nil)").exec().unwrap();
    assert!(state.borrow_mut().take_named_change());
    lua.load("advance(20); assert(hits==1); advance(29); assert(hits==1); advance(1); advance(100); assert(hits==2)")
        .exec()
        .unwrap();
    assert_eq!(state.borrow().errors.len(), 1);
    let bytes = state.borrow().export_named().unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(saved["timers"][1]["data"]["once"], 30);
    assert_eq!(saved["timers"][1]["enabled"], false);
    assert_eq!(saved["timers"][2]["enabled"], false);
    let (lua, state) = setup();
    state.borrow_mut().import_named(&lua, &bytes).unwrap();
    lua.load("advance(100); assert(hits==nil); assert(enableTimer('once')); advance(30); assert(hits==1)")
        .exec()
        .unwrap();
    assert!(state.borrow().errors.is_empty());
}

#[test]
fn invalid_one_shots_do_not_commit() {
    let (lua, state) = setup();
    for (data, parent) in [
        (r#"{"once":0}"#, "null"),
        (r#"{"once":86400000}"#, "null"),
        (r#"{"once":100}"#, "0"),
    ] {
        let input = format!(
            r#"{{"version":1,"triggers":[],"aliases":[],"timers":[
            {{"name":"invalid","enabled":true,"source":"","data":{data}}},
            {{"name":"child","enabled":true,"source":"","parent":{parent},"data":1}}
        ]}}"#
        );
        assert!(
            automation::replace_named(&lua, &state, input.as_bytes(), || panic!("committed invalid one-shot")).is_err()
        );
    }
}

#[test]
fn one_shot_offset_ignores_later_parent_ticks() {
    let (lua, state) = setup();
    let file = serde_json::json!({
        "version":1,"triggers":[],"aliases":[],
        "timers":[
            {"name":"pulse","enabled":true,"source":"","data":100},
            {"name":"after","enabled":true,"parent":0,"source":"hits=(hits or 0)+1","data":{"once":10}}
        ]
    });
    state
        .borrow_mut()
        .import_named(&lua, file.to_string().as_bytes())
        .unwrap();
    lua.load(
        r#"
        assert(not pcall(permTimer, "nested", "after", 1, ""))
        advance(99); assert(hits==nil)
        advance(1); assert(hits==nil)
        advance(10); assert(hits==1)
        advance(90); advance(10); assert(hits==1)
        assert(isActive("pulse","timer")==1 and isActive("after","timer")==0)
    "#,
    )
    .exec()
    .unwrap();
    assert!(state.borrow().errors.is_empty());
}

#[test]
fn staggered_timer_restarts_after_edits_and_holds_its_phase() {
    let (lua, state) = setup();
    let mut file = serde_json::json!({
        "version":1,"triggers":[],"aliases":[],"timers":[
            {"name":"folder","enabled":true,"source":"","data":null},
            {"name":"pulse","parent":0,"enabled":true,"source":"note('tick')","data":{"interval":100,"offset":30}}
        ]
    });
    automation::replace_named(&lua, &state, file.to_string().as_bytes(), || Ok(())).unwrap();
    lua.load(
        r#"
        advance(69); eq(seen(),"")
        advance(1); eq(seen(),"tick")
        advance(99); eq(seen(),"")
        advance(1); eq(seen(),"tick")
        advance(350); eq(seen(),"tick")
        advance(49); eq(seen(),"")
        advance(1); eq(seen(),"tick")
        assert(disableTimer("pulse")); advance(100); eq(seen(),"")
        assert(enableTimer("pulse")); advance(69); eq(seen(),"")
        advance(1); eq(seen(),"tick")
        assert(disableTimer("folder")); advance(100); eq(seen(),"")
        assert(enableTimer("folder")); advance(69); eq(seen(),"")
        advance(1); eq(seen(),"tick")
    "#,
    )
    .exec()
    .unwrap();
    file["timers"][1]["data"]["offset"] = 90.into();
    automation::replace_named(&lua, &state, file.to_string().as_bytes(), || Ok(())).unwrap();
    lua.load("advance(9); eq(seen(),''); advance(1); eq(seen(),'tick')")
        .exec()
        .unwrap();
    let bytes = state.borrow().export_named().unwrap();
    let (lua, state) = setup();
    state.borrow_mut().import_named(&lua, &bytes).unwrap();
    lua.load("advance(9); eq(seen(),''); advance(1); eq(seen(),'tick'); advance(99); eq(seen(),''); advance(1); eq(seen(),'tick')").exec().unwrap();
}

#[test]
fn invalid_staggered_timers_do_not_commit() {
    for (interval, offset, parent) in [
        (100, 0, "null"),
        (100, 100, "null"),
        (100, 101, "null"),
        (86400000, 1, "null"),
        (100, 1, "0"),
    ] {
        let (lua, state) = setup();
        let input = format!(
            r#"{{"version":1,"triggers":[],"aliases":[],"timers":[
            {{"name":"parent","enabled":true,"source":"","data":100}},
            {{"name":"pulse","enabled":true,"source":"","parent":{parent},"data":{{"interval":{interval},"offset":{offset}}}}}
        ]}}"#
        );
        assert!(
            automation::replace_named(&lua, &state, input.as_bytes(), || panic!("committed invalid offset")).is_err()
        );
    }
}

#[test]
fn failed_trigger_command_does_not_leave_captures_in_the_next_dispatch() {
    let (lua, state) = setup();
    let file = serde_json::json!({"version":1,"aliases":[],"timers":[],"triggers":[
        {"name":"large","enabled":true,"source":"","data":[{"substring":"secret"}],
         "options":{"command":"x".repeat(512 * 1024)}}
    ]});
    state
        .borrow_mut()
        .import_named(&lua, file.to_string().as_bytes())
        .unwrap();
    // Allow capture publication but make Lua string allocation for the command fail.
    lua.gc_collect().unwrap();
    lua.set_memory_limit(lua.used_memory() + 128 * 1024).unwrap();
    let error = automation::process_line(&lua, &state, "secret", false).unwrap_err();
    lua.set_memory_limit(0).unwrap();
    assert!(matches!(error, mlua::Error::MemoryError(_)), "{error}");
    automation::process_line(&lua, &state, "unrelated", false).unwrap();
    lua.load("assert(next(matches) == nil and next(multimatches) == nil)")
        .exec()
        .unwrap();
}

// The texts are those of Mudlet's TLuaInterpreter and TMainConsole.
#[test]
fn button_functions_answer_as_in_mudlet() {
    let (lua, state) = setup();
    state.borrow_mut().connected = true;
    let file = br#"{"version":1,"aliases":[],"timers":[],"triggers":[],"buttons":[
        {"name":"Tools","enabled":true,"source":"","data":{"group":true}},
        {"name":"Guard","parent":0,"enabled":true,"source":"","data":{"toggle":true}},
        {"name":"Look","parent":0,"enabled":true,"source":"","data":{}},
        {"name":"Float","enabled":true,"source":"","data":{"group":true,"location":3}}
    ]}"#;
    automation::replace_named(&lua, &state, file, || Ok(())).unwrap();
    lua.load(
        r#"
        local function fails(want, ...)
            local value, message = ...
            eq(value, nil)
            eq(message, want)
        end
        local guard = findItems("Guard","button")[1]
        local look = findItems("Look","button")[1]
        eq(getButtonState(), 1)
        eq(getButtonState("Guard"), false)
        eq(setButtonState("Guard", true), true)
        eq(setButtonState(guard, true), false)
        eq(getButtonState(guard), true)
        eq(getButtonState(), 1)
        fails("no button item with name 'x' found", getButtonState("x"))
        fails("item with name 'Look' is not a push-down button", getButtonState("Look"))
        fails("item name must not be an empty string", setButtonState("", true))
        fails("no button item with ID 9999 found", getButtonState(9999))
        fails("item ID (-1) invalid, it must be equal or greater than zero", getButtonState(-1))
        fails("item ID with "..look.." is not a push-down button", setButtonState(look, true))
        eq(pcall(getButtonState, {}), false)
        eq(pcall(setButtonState, "Guard"), false)
        eq(hideToolBar("Tools"), true)
        eq(isActive("Tools","button"), 0)
        eq(hideToolBar("Tools"), true)
        eq(showToolBar("Tools"), true)
        eq(showToolBar("none"), nil)
        eq(showToolBar("Guard"), nil)
        eq(hideToolBar("Float"), nil)
        eq(isActive("Float","button"), 1)
        eq(setButtonStyleSheet("Look","color: red"), true)
        eq(setButtonStyleSheet("none",""), nil)
        eq(permButton, nil)
    "#,
    )
    .exec()
    .unwrap();
    let saved = String::from_utf8(state.borrow().export_named().unwrap()).unwrap();
    assert!(saved.contains("color: red"));
}
