// Ported from Mudlet src/TLuaInterpreterMudletObjects.cpp at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2013-2022, 2024, 2026 by Stephen
// Lyons, 2014-2017 by Ahmed Charles, 2016 by Eric Wallace, 2016 by Chris
// Leacy, 2016-2018 by Ian Adkins, 2017 by Chris Reid, 2022-2025 by Lecker
// Kebap. GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

//! TLuaInterpreter::permTimer and startPermTimer.
use super::*;

// Validate the same non-vararg body as Mudlet without executing the
// generated wrapper. Use a text chunk for dispatch with no arguments.
pub(super) fn compile_timer(lua: &Lua, name: &str, source: &str) -> Result<Function, String> {
    let chunk = format!("Timer: {name}");
    let compile = |text: &str| {
        lua.load(text)
            .set_mode(mlua::chunk::ChunkMode::Text)
            .set_name(&chunk)
            .into_function()
            .map_err(|e| e.to_string())
    };
    let function = compile(source)?;
    compile(&format!("return function()\n{source}\nend"))?;
    Ok(function)
}

pub(super) fn perm_timer(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    let name = a.string(1, "timer name")?;
    let parent = a.string(2, "timer parent name")?;
    let seconds = a.number(3, "time in seconds")?;
    let milliseconds = (seconds * 1000.0 + 0.5).floor();
    if !(0.0..86_400_000.0).contains(&milliseconds) {
        return Err(a.raise(format!(
            "bad argument #3 value (time in seconds must be at least 0 and less than 86400, got {seconds:.6})"
        )));
    }
    let source = a
        .to_string(4)
        .ok_or_else(|| a.type_error(4, "lua script", "string", false))?;
    let function = compile_timer(lua, &name, &source)
        .map_err(|error| a.raise(format!("bad argument #4 (invalid Lua code: {error})")))?;
    let parent_id = if parent.is_empty() {
        None
    } else {
        Some(
            s.timers
                .store
                .first_named(&parent)
                .ok_or_else(|| a.raise(format!("cannot create timer (parent '{parent}' not found)")))?,
        )
    };
    if parent_id
        .and_then(|id| s.timers.store.get(id))
        // A temporary parent owns its whole subtree until it fires or
        // is killed. The persistent timer file still rejects orphan entries.
        .is_some_and(|p| !p.temporary && !p.data.group && !p.data.repeating)
    {
        return Err(a.raise("a one-shot timer cannot have children"));
    }
    let timer = if seconds == 0.0 && source.is_empty() {
        Timer::group()
    } else {
        Timer::new(Duration::from_millis(milliseconds as u64), true)
    };
    // Mudlet leaves every new permanent timer inactive, including folders.
    let Some(id) = s.timers.store.add(Some(&name), parent_id, false, timer) else {
        return ret(lua, -1);
    };
    s.timers.stop(id);
    if !source.is_empty() {
        s.set_script(lua, Kind::Timer, id, &function)?;
    }
    s.sources[Kind::Timer as usize].insert(id, source);
    s.named_changed = true;
    ret(lua, id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn permanent_timers_are_inactive_repeat_and_can_disable_themselves() {
        let lua = Lua::new();
        let clock = Rc::new(Cell::new(Duration::ZERO));
        let now = clock.clone();
        let state = Rc::new(RefCell::new(Automation::with_clock(move || now.get())));
        register(&lua, &state).unwrap();
        lua.load(
            r#"
            local folder = permTimer("weather", "", 0, "")
            calls = 0
            local timer = permTimer("tick", "weather", 0.0106, [[
                calls = calls + 1
                if calls == 2 then disableTimer("tick") end
            ]])
            assert(timer ~= folder and exists(timer, "timer") == 1)
            assert(isActive(folder, "timer") == 0 and isActive(timer, "timer") == 0)
            assert(not killTimer("tick") and enableTimer("tick"))
            assert(isActive(timer, "timer", true) == 0)
        "#,
        )
        .exec()
        .unwrap();
        assert_eq!(state.borrow().timers.next_due(), None);
        clock.set(Duration::from_millis(50));
        lua.load("assert(enableTimer('weather'))").exec().unwrap();
        for (ms, expected) in [(60, 0), (61, 1), (72, 2), (83, 2)] {
            clock.set(Duration::from_millis(ms));
            run_timers(&lua, &state);
            assert_eq!(lua.globals().get::<i32>("calls").unwrap(), expected);
        }
        assert_eq!(state.borrow().timers.next_due(), None);
        assert!(state.borrow().errors.is_empty());
    }

    #[test]
    fn scripted_offset_starts_on_explicit_enable_but_waits_for_parent_after_import() {
        let lua = Lua::new();
        let clock = Rc::new(Cell::new(Duration::ZERO));
        let now = clock.clone();
        let state = Rc::new(RefCell::new(Automation::with_clock(move || now.get())));
        register(&lua, &state).unwrap();
        lua.load(
            r#"
            hits = ""
            permTimer("base", "", 1, "hits = hits .. 'a'")
            permTimer("child", "base", 0.25, "hits = hits .. 'b'")
            assert(enableTimer("base") and enableTimer("child"))
        "#,
        )
        .exec()
        .unwrap();
        assert_eq!(state.borrow().timers.next_due(), Some(Duration::from_millis(250)));
        clock.set(Duration::from_millis(250));
        run_timers(&lua, &state);
        assert_eq!(lua.globals().get::<String>("hits").unwrap(), "b");
        assert_eq!(state.borrow().timers.next_due(), Some(Duration::from_secs(1)));
        clock.set(Duration::from_secs(1));
        run_timers(&lua, &state);
        assert_eq!(state.borrow().timers.next_due(), Some(Duration::from_millis(1250)));

        // The armed deadline belongs to this session. Restore the relationship only.
        let saved = state.borrow().export_named().unwrap();
        let now = clock.clone();
        *state.borrow_mut() = Automation::with_clock(move || now.get());
        state.borrow_mut().import_named(&lua, &saved).unwrap();
        for (ms, expected) in [
            (1250, "ba"),
            (2000, "baa"),
            (2249, "baa"),
            (2250, "baab"),
            (2500, "baab"),
        ] {
            clock.set(Duration::from_millis(ms));
            run_timers(&lua, &state);
            assert_eq!(lua.globals().get::<String>("hits").unwrap(), expected);
        }
        assert!(state.borrow().errors.is_empty());
    }

    #[test]
    fn temporary_parent_removes_named_children_when_spent_or_killed() {
        let lua = Lua::new();
        let clock = Rc::new(Cell::new(Duration::ZERO));
        let now = clock.clone();
        let state = Rc::new(RefCell::new(Automation::with_clock(move || now.get())));
        register(&lua, &state).unwrap();
        lua.load(
            r#"
            local function make()
                local parent = tempTimer(1, "")
                local child = permTimer("under temporary", tostring(parent), 2, "")
                assert(exists(child, "timer")==1)
                return parent, child
            end
            local parent, child = make()
            assert(killTimer(parent) and exists(child, "timer")==0)
            make()
        "#,
        )
        .exec()
        .unwrap();
        clock.set(Duration::from_secs(1));
        run_timers(&lua, &state);
        lua.load("assert(exists('under temporary', 'timer')==0)")
            .exec()
            .unwrap();
        state.borrow().export_named().unwrap();
    }

    #[test]
    fn invalid_permanent_timers_do_not_register() {
        let lua = Lua::new();
        let state = Rc::new(RefCell::new(Automation::new()));
        register(&lua, &state).unwrap();
        lua.load(
            r#"
            local ok, err = pcall(permTimer,"oops","unknown",1,"")
            assert(not ok and err == "permTimer: cannot create timer (parent 'unknown' not found)")
            for _,delay in ipairs({-1,86400,86399.9996,math.huge,0/0}) do
                assert(not pcall(permTimer,"oops","",delay,""))
            end
            assert(not pcall(permTimer,"oops","",1,{}))
            assert(not pcall(permTimer,"oops","",1,"invalid lua"))
            assert(exists("oops","timer")==0)
        "#,
        )
        .exec()
        .unwrap();
    }
}
