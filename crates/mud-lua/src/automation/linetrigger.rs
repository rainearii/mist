// Ported from Mudlet src/TTrigger.cpp (match),
// src/TLuaInterpreterMudletObjects.cpp (tempLineTrigger) at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2014-2017 by Ahmed Charles, 2016 by
// Chris Leacy, 2013-2022, 2024, 2026 by Stephen Lyons, 2016 by Eric Wallace,
// 2016-2018 by Ian Adkins, 2017 by Chris Reid, 2022-2025 by Lecker Kebap.
// GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

//! Mudlet tempLineTrigger and the line-count branch of TTrigger::match.
use super::*;

pub(super) fn temp_line_trigger(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    let from = a.int(1, "line to start matching from")?;
    let count = a.int(2, "how many lines to match for")?;
    let Some(code) = code_arg(lua, a, 3) else {
        return Err(a.raise(format!(
            "bad argument #3 type (code to run as a string or a function expected, got {}!)",
            a.type_name(3)
        )));
    };
    // Mudlet checks count after executing, so a nonpositive count fires once.
    let trigger = Trigger {
        expiry: Some(count.max(1) as u32),
        ..Trigger::default()
    };
    let Some(id) = s.add_trigger(None, None, true, trigger) else {
        return ret(lua, -1);
    };
    s.line_skips.insert(id, from.max(0) as u32);
    match code {
        Ok(function) => s.set_script(lua, Kind::Trigger, id, &function)?,
        Err(error) => s.errors.push(format!("trigger {id}: {error}")),
    }
    ret(lua, id)
}

/// A line trigger consumes even empty lines, before ordinary pattern matching.
/// Return true when this ID belongs to a line trigger, including skipped lines.
pub(super) fn process(lua: &Lua, shared: &SharedAutomation, id: ItemId) -> bool {
    {
        let mut s = shared.borrow_mut();
        if s.line_skips.is_empty() || !s.line_skips.contains_key(&id) {
            return false;
        }
        if !s.triggers.is_live(id) {
            return true;
        }
        if let Some(skip) = s.line_skips.get_mut(&id).filter(|skip| **skip > 0) {
            *skip -= 1;
            return true;
        }
    }
    // Unlike regular temporary triggers, returning true cannot extend a line trigger.
    run_script(lua, shared, Kind::Trigger, id);
    let mut s = shared.borrow_mut();
    let removed = trigger_fired(&mut s.triggers, id, false);
    s.retire_triggers(lua, &removed);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_enabled_lines_then_counts_empty_lines_and_prompts() {
        let lua = Lua::new();
        let state = Rc::new(RefCell::new(Automation::new()));
        register(&lua, &state).unwrap();
        lua.load(
            r#"
            hits = 0
            id = tempLineTrigger(1, 2, function() hits = hits + 1; return true end)
            assert(disableTrigger(id))
        "#,
        )
        .exec()
        .unwrap();
        process_line(&lua, &state, "disabled", false).unwrap();
        lua.load("assert(enableTrigger(id))").exec().unwrap();
        process_line(&lua, &state, "skip", false).unwrap();
        lua.load("assert(hits == 0)").exec().unwrap();
        process_line(&lua, &state, "", false).unwrap();
        lua.load("assert(hits == 1)").exec().unwrap();
        process_line(&lua, &state, ">", true).unwrap();
        process_line(&lua, &state, "expired", false).unwrap();
        lua.load("assert(hits == 2 and not killTrigger(id))").exec().unwrap();
        let s = state.borrow();
        assert!(s.line_skips.is_empty() && s.triggers.is_empty() && s.errors.is_empty());
        assert_eq!(s.script_count(), 0);
    }

    #[test]
    fn string_code_invalid_arguments_and_self_removal() {
        let lua = Lua::new();
        let state = Rc::new(RefCell::new(Automation::new()));
        register(&lua, &state).unwrap();
        lua.load(
            r#"
            assert(not pcall(tempLineTrigger, 0, 1, {}))
            hits = 0
            tempLineTrigger(-1, 0, "hits = hits + 1")
            id = tempLineTrigger(0, 5, function() assert(killTrigger(id)); hits = hits + 1 end)
        "#,
        )
        .exec()
        .unwrap();
        for _ in 0..2 {
            process_line(&lua, &state, "line", false).unwrap();
        }
        lua.load("assert(hits == 2)").exec().unwrap();
        let s = state.borrow();
        assert!(s.line_skips.is_empty() && s.triggers.is_empty() && s.errors.is_empty());
        assert_eq!(s.script_count(), 0);
    }
}
