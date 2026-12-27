use mlua::Lua;
use mud_lua::{automation::process_line, profile::Profile};

#[test]
fn mid_pass_roots_follow_surviving_siblings_and_respect_removal_and_expiry() {
    let lua = Lua::new();
    let profile = Profile::new("test", ".");
    profile.register(&lua).unwrap();
    lua.load(
        r#"
        log = {}
        local function note(s) table.insert(log, s) end
        tempTrigger("start", function()
            note("first")
            tempTrigger("start", function()
                note("new")
                tempTrigger("start", function() note("last") end, 1)
            end, 1)
            disableTrigger(tempTrigger("start", function() note("disabled") end))
            killTrigger(tempTrigger("start", function() note("dead") end))
        end, 1)
        tempTrigger("start", function() note("second") end)
    "#,
    )
    .exec()
    .unwrap();
    for _ in 0..2 {
        process_line(&lua, &profile.automation, "start", false).unwrap();
    }
    lua.load("assert(table.concat(log, ',') == 'first,second,new,last,second')")
        .exec()
        .unwrap();
    assert!(profile.automation.borrow().errors.is_empty());
}

#[test]
fn a_self_rearming_trigger_stops_without_disabling_another_chain() {
    let lua = Lua::new();
    let profile = Profile::new("test", ".");
    profile.register(&lua).unwrap();
    lua.load(
        r#"
        count, safe = 0, 0
        local function fire()
            count = count + 1
            -- Bounded even on a client missing its generation guard.
            if count < 1005 then last = tempTrigger("again", fire, 1) end
        end
        tempTrigger("again", fire, 1)
        tempTrigger("again", function()
            tempTrigger("ok", function() safe = safe + 1 end)
        end, 1)
    "#,
    )
    .exec()
    .unwrap();
    process_line(&lua, &profile.automation, "again", false).unwrap();
    process_line(&lua, &profile.automation, "ok", false).unwrap();
    lua.load("assert(count == 1001 and safe == 1 and isActive(last, 'trigger') == 0)")
        .exec()
        .unwrap();
    assert!(profile.automation.borrow().errors[0].contains("1000 generations"));
}

#[test]
fn a_wide_batch_defers_only_the_excess_until_the_next_line() {
    let lua = Lua::new();
    let profile = Profile::new("test", ".");
    profile.register(&lua).unwrap();
    lua.load(
        r#"
        count = 0
        local function fire() count = count + 1 end
        tempTrigger("arm", function()
            for i = 1, 20001 do tempTrigger("x", fire) end
        end, 1)
    "#,
    )
    .exec()
    .unwrap();
    process_line(&lua, &profile.automation, "arm x", false).unwrap();
    lua.load("assert(count == 20000)").exec().unwrap();
    process_line(&lua, &profile.automation, "x", false).unwrap();
    lua.load("assert(count == 40001)").exec().unwrap();
    assert!(profile.automation.borrow().errors[0].contains("20000"));
}
