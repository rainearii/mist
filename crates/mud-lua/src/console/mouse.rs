// Ported from Mudlet src/TLuaInterpreterUI.cpp at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2013-2022 by Stephen Lyons,
// 2014-2017 by Ahmed Charles, 2016 by Eric Wallace, 2016 by Chris Leacy,
// 2016-2018 by Ian Adkins, 2017 by Chris Reid, 2022-2023 by Lecker Kebap.
// GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

//! TLuaInterpreterUI console context actions. Display strings are separate
//! from the opaque IDs a renderer may return to the host.
use super::*;

pub struct MouseAction {
    pub id: u64,
    pub event: String,
    pub display: String,
    pub tooltip: String,
}

pub(super) fn actions(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let actions = &mut w.mouse_actions;
    match a.func() {
        "getMouseEvents" => {
            let entries = lua.create_table()?;
            for (key, item) in actions.iter() {
                let t = lua.create_table()?;
                t.set("event name", item.event.as_str())?;
                t.set("display name", item.display.as_str())?;
                t.set("tooltip text", item.tooltip.as_str())?;
                entries.set(key.as_str(), t)?;
            }
            ret(lua, entries)
        }
        "removeMouseEvent" => {
            let key = a.string(1, "event name")?;
            if actions.remove(&key).is_none() {
                return warn(lua, format!("mouse event '{key}' does not exist"));
            }
            ret(lua, true)
        }
        _ => {
            let key = a.string(1, "uniquename")?;
            if actions.contains_key(&key) {
                return warn(lua, format!("mouse event '{key}' already exists"));
            }
            let event = a.string(2, "event name")?;
            let display = a.to_string(3).unwrap_or_else(|| key.clone());
            let tooltip = a.to_string(4).unwrap_or_default();
            if actions.len() >= 64
                || key.is_empty()
                || key.len() > 256
                || event.is_empty()
                || event.len() > 512
                || display.len() > 256
                || tooltip.len() > 1024
            {
                return warn(lua, "console menu full or invalid mouse event");
            }
            w.mouse_serial += 1;
            actions.insert(
                key,
                MouseAction {
                    id: w.mouse_serial,
                    event,
                    display,
                    tooltip,
                },
            );
            ret(lua, true)
        }
    }
}
