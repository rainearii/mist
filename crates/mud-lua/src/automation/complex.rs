// Ported from Mudlet src/TLuaInterpreterMudletObjects.cpp
// (tempComplexRegexTrigger) at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2013-2022, 2024, 2026 by Stephen
// Lyons, 2014-2017 by Ahmed Charles, 2016 by Eric Wallace, 2016 by Chris
// Leacy, 2016-2018 by Ian Adkins, 2017 by Chris Reid, 2022-2025 by Lecker
// Kebap. GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

//! Mudlet's tempComplexRegexTrigger extends a named temporary trigger by
//! replacing it with a fresh ID, retaining only the ordered patterns.
use super::*;

pub(super) fn expiry(a: &Args, pos: usize) -> Result<Result<Option<u32>, String>, ApiError> {
    if let Some(count) = a.to_number(pos) {
        let count = count as i32;
        if count < 1 && a.func() == "tempColorTrigger" {
            return Ok(Err(format!(
                "trigger expiration count must be greater than zero, got {count}"
            )));
        }
        if count < 1 {
            return Ok(Err(format!(
                "trigger expiration count must be nil or greater than zero, got {count}"
            )));
        }
        return Ok(Ok(Some(count as u32)));
    }
    if !a.is_none_or_nil(pos) {
        return Err(a.raise(format!(
            "bad argument #{pos} value (trigger expiration count must be nil or a number, got {}!)",
            a.type_name(pos)
        )));
    }
    Ok(Ok(None))
}

fn ansi(pattern: &str) -> Option<Pattern> {
    fn channel(value: &str) -> Option<i32> {
        match value {
            "IGNORE" => Some(-1),
            "DEFAULT" => Some(-2),
            _ => value.parse::<u8>().ok().map(i32::from),
        }
    }
    let (fg, bg) = pattern
        .strip_prefix("ANSI_COLORS_F{")?
        .strip_suffix('}')?
        .split_once("}_B{")?;
    let pair = (channel(fg)?, channel(bg)?);
    (pair != (-1, -1)).then_some(Pattern::Color(pair.0, pair.1))
}

pub(super) fn create(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    let name = a.string(1, "trigger name create or add to")?;
    let text = a.string(2, "regex pattern to match")?;
    let Some(code) = code_arg(lua, a, 3) else {
        return Err(a.raise(format!(
            "bad argument #3 type (code to run as a string or a function expected, got {}!)",
            a.type_name(3)
        )));
    };
    let multiline = a.number(4, "multiline flag")? != 0.0;
    let filter = a.number(7, "filter flag")? != 0.0;
    let match_all = a.number(8, "match all flag")? != 0.0;
    let stay = a.int(12, "fire length")?.max(0) as u32;
    let delta = a.int(13, "line delta")?.max(0) as u32;
    let expiry = match expiry(a, 14)? {
        Ok(value) => value,
        Err(message) => return warn(lua, message),
    };
    let pattern = if a.to_number(5).is_some() || a.to_number(6).is_some() {
        match trigger_regex(&text) {
            Ok(regex) => Pattern::Regex(regex),
            Err(message) => return warn(lua, message),
        }
    } else {
        // Mudlet keeps an unusable color pattern in the list and disables
        // the whole trigger, including any previously valid alternatives.
        ansi(&text).unwrap_or(Pattern::Color(-1, -1))
    };
    let highlights = [9, 10].map(|pos| {
        if a.to_number(pos).is_some() {
            return None;
        }
        let name = a.raw_string(pos)?;
        if name.eq_ignore_ascii_case("transparent") {
            return None;
        }
        crate::console::appearance::color(lua, &name)
    });

    // Never evict permanent groups (or their descendants) by name.
    let previous = s
        .triggers
        .named(&name)
        .into_iter()
        .find(|&id| s.triggers.get(id).is_some_and(|item| item.temporary));
    let mut patterns = previous
        .and_then(|id| s.triggers.get(id))
        .map(|item| item.data.patterns.clone())
        .unwrap_or_default();
    patterns.push(pattern);
    let color = patterns.iter().any(|p| matches!(p, Pattern::Color(..)));
    let invalid = patterns.iter().any(|p| matches!(p, Pattern::Color(-1, -1)));
    let trigger = Trigger {
        patterns,
        match_all,
        expiry,
        ..Trigger::default()
    };
    let Some(id) = s.add_trigger(Some(&name), None, true, trigger) else {
        return ret(lua, -1);
    };
    if let Some(old) = previous {
        let removed = s.triggers.remove(old);
        s.free(lua, Kind::Trigger, &removed);
    }
    if invalid {
        if let Some(item) = s.triggers.get_mut(id) {
            item.enabled = false;
        }
    }
    if color {
        s.color_triggers.insert(id);
    }
    if highlights.iter().any(Option::is_some) {
        s.set_colorizer(id, highlights);
    }
    if multiline {
        s.set_line_delta(id, delta);
    }
    if filter {
        s.set_filter(id);
    }
    s.set_stay_open(id, stay);
    if let Some(name) = a.raw_string(11).filter(|v| !v.is_empty() && v != "0") {
        s.media.set_trigger_sound(id, name);
    }
    match code {
        Ok(_) if matches!(a.get(3), Some(Value::String(text)) if text.as_bytes().is_empty()) => {
            s.remember_temporary_owner(lua, Kind::Trigger, id);
        }
        Ok(function) => s.set_script(lua, Kind::Trigger, id, &function)?,
        Err(error) => s.errors.push(format!("trigger {id}: {error}")),
    }
    ret(lua, id)
}
