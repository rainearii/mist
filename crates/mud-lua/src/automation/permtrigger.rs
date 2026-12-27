// Ported from Mudlet src/TLuaInterpreterMudletObjects.cpp at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2013-2022, 2024, 2026 by Stephen
// Lyons, 2014-2017 by Ahmed Charles, 2016 by Eric Wallace, 2016 by Chris
// Leacy, 2016-2018 by Ian Adkins, 2017 by Chris Reid, 2022-2025 by Lecker
// Kebap. GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

//! Named trigger constructors from TLuaInterpreterMudletObjects.cpp.
use super::*;

pub(super) fn perm_regex_trigger(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    create(
        lua,
        s,
        a,
        Some(("sub-strings list", |text| trigger_regex(&text).map(Pattern::Regex))),
    )
}

pub(super) fn perm_substring_trigger(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    create(
        lua,
        s,
        a,
        Some(("sub-strings list", |text| Ok(Pattern::Substring(text)))),
    )
}

pub(super) fn perm_begin_of_line_string_trigger(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    create(
        lua,
        s,
        a,
        Some(("sub-strings list", |text| Ok(Pattern::BeginOfLine(text)))),
    )
}

pub(super) fn perm_exact_match_trigger(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    create(
        lua,
        s,
        a,
        Some(("exact match patterns list", |text| Ok(Pattern::Exact(text)))),
    )
}

pub(super) fn perm_prompt_trigger(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    create(lua, s, a, None)
}

fn create(lua: &Lua, s: &mut Automation, a: &Args, pattern: Option<(&str, PatternOf)>) -> Ret {
    let name = a.string(1, "trigger name")?;
    let parent = a.string(
        2,
        if pattern.is_some() {
            "trigger parent"
        } else {
            "parent trigger name"
        },
    )?;
    let mut texts = Vec::new();
    if let Some((what, _)) = pattern {
        let table = a.raw_table(3).ok_or_else(|| a.type_error(3, what, "table", false))?;
        // Mudlet traverses the whole table with lua_next and ignores non-strings.
        for pair in table.pairs::<Value, Value>() {
            if let Value::String(text) = pair?.1 {
                texts.push(text.to_string_lossy());
            }
        }
    }
    let pos = if pattern.is_some() { 4 } else { 3 };
    let source = a.string(pos, "lua script")?;
    let function = compile(lua, a.func(), &source)
        .map_err(|error| a.raise(format!("bad argument #{pos} (invalid Lua code: {error})")))?;
    // The root's multiline mode depends on the supplied pattern count,
    // before TTrigger discards blank entries from its compiled list.
    let multiple = texts.len() > 1;
    let mut patterns = Vec::new();
    if let Some((_, make)) = pattern {
        for text in texts {
            match make(text) {
                Ok(pattern) if pattern.is_blank() => continue,
                Ok(pattern) => patterns.push(pattern),
                Err(message) => return warn(lua, message),
            }
        }
    } else {
        patterns.push(Pattern::Prompt);
    }
    let parent_id = if parent.is_empty() {
        None
    } else {
        Some(
            s.triggers
                .named(&parent)
                .into_iter()
                .next()
                .ok_or_else(|| a.raise(format!("cannot create trigger (parent '{parent}' not found)")))?,
        )
    };
    // Mudlet sets the multiline flag only for a root with several patterns.
    let multiline = parent_id.is_none() && multiple;
    let trigger = Trigger {
        patterns,
        ..Trigger::default()
    };
    let Some(id) = s.add_trigger(Some(&name), parent_id, false, trigger) else {
        return ret(lua, -1);
    };
    if multiline {
        s.multiline.insert(id);
    }
    if !source.is_empty() {
        s.set_script(lua, Kind::Trigger, id, &function)?;
    }
    s.sources[Kind::Trigger as usize].insert(id, source);
    s.named_changed = true;
    ret(lua, id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (Lua, SharedAutomation) {
        let lua = Lua::new();
        let state = Rc::new(RefCell::new(Automation::new()));
        register(&lua, &state).unwrap();
        (lua, state)
    }

    #[test]
    fn named_triggers_group_and_gate_their_children() {
        let (lua, state) = setup();
        lua.load(
            r#"
            hits = {}
            function record(s) table.insert(hits, s) end
            local folder = permSubstringTrigger("folder", "", {}, "")
            local id = permRegexTrigger("loot", "folder", {"^take (.+)$", "^grab (.+)$"}, "record(matches[2])")
            assert(id > folder and not killTrigger(id) and not killTrigger("folder"))
            permExactMatchTrigger("only", "loot", {"take gold"}, "record('gold only')")
            permBeginOfLineStringTrigger("begin", "", {"take "}, "record('start')")
            permSubstringTrigger("contains", "", {key="gold", false, 1}, "record('found')")
            permPromptTrigger("hp", "folder", "record('prompt')")
        "#,
        )
        .exec()
        .unwrap();
        for line in ["take gold", "grab gems", "retake gold", "1", ">"] {
            process_line(&lua, &state, line, false).unwrap();
        }
        lua.load(r#"assert(disableTrigger("folder"))"#).exec().unwrap();
        process_line(&lua, &state, "grab ignored", true).unwrap();
        lua.load(r#"assert(enableTrigger("folder"))"#).exec().unwrap();
        process_line(&lua, &state, ">", true).unwrap();
        lua.load(r#"assert(table.concat(hits,",") == "gold,gold only,start,found,gems,found,prompt")"#)
            .exec()
            .unwrap();
        assert!(state.borrow().errors.is_empty());
    }

    #[test]
    fn root_patterns_require_all_conditions_and_expose_each_capture() {
        let (lua, state) = setup();
        lua.load(
            r#"
            hits = {}
            permRegexTrigger("both", "", {"^take (.+)", "(gold)$"}, [[
                table.insert(hits, multimatches[1][2] .. ":" .. multimatches[2][2])
            ]])
        "#,
        )
        .exec()
        .unwrap();
        for line in ["take gems", "drop gold", "take bright gold"] {
            process_line(&lua, &state, line, false).unwrap();
        }
        assert!(state.borrow().errors.is_empty());
        lua.load(r#"assert(#hits == 1 and hits[1] == "bright gold:gold")"#)
            .exec()
            .unwrap();
    }

    #[test]
    fn failed_construction_never_registers_a_partial_trigger() {
        let (lua, state) = setup();
        lua.load(
            r#"
            local ok, err = pcall(permRegexTrigger, "child", "missing", {"all"}, "")
            assert(not ok and err == "permRegexTrigger: cannot create trigger (parent 'missing' not found)")
            assert(not pcall(permPromptTrigger, "prompt", "", "bad lua"))
            assert(not pcall(permSubstringTrigger, "child", "", "line", ""))
            local id, reason = permRegexTrigger("bad", "", {"ok","("}, "")
            assert(id == nil and reason:find("failed to compile"))
        "#,
        )
        .exec()
        .unwrap();
        assert!(state.borrow().triggers.is_empty());
    }
}
