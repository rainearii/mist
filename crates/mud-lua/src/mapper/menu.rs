// Ported from Mudlet src/TLuaInterpreterMapper.cpp (getMapMenus, addMapMenu,
// addMapEvent) at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2013-2022, 2025 by Stephen Lyons,
// 2014-2017 by Ahmed Charles, 2016 by Eric Wallace, 2016 by Chris Leacy,
// 2016-2018 by Ian Adkins, 2017 by Chris Reid, 2022-2025 by Lecker Kebap.
// GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

//! Mudlet TLuaInterpreterMapper menu and event calls.
use super::{ret, warn, Args, Lua, Map, Ret};
use mud_core::map::MapAction;
use std::collections::{BTreeMap, BTreeSet};

const BUILT_INS: &[&str] = &[
    "downloadMap",
    "loadMap",
    "createMap",
    "createRoom",
    "moveRoom",
    "configureRoom",
    "setExits",
    "createExitLine",
    "spreadRooms",
    "shrinkRooms",
    "deleteRoom",
    "moveToPosition",
    "moveToArea",
    "configureAreas",
    "createLabel",
    "exportAreaImage",
    "setPlayerLocation",
    "switchMapMode",
];

pub(super) fn call(lua: &Lua, map: &mut Map, a: &Args) -> Ret {
    let m = &mut map.menu;
    match a.func() {
        "getMapMenus" => {
            let keyed = !a.is_none_or_nil(1) && a.boolean_optional(1, "key by unique name")?;
            let out = lua.create_table()?;
            for (name, (parent, display)) in &m.groups {
                let parent = if parent.is_empty() {
                    "top-level"
                } else {
                    parent.as_str()
                };
                if keyed {
                    let item = lua.create_table()?;
                    item.set("display name", display.as_str())?;
                    item.set("parent", parent)?;
                    out.set(name.as_str(), item)?;
                } else {
                    out.set(display.as_str(), parent)?;
                }
            }
            return ret(lua, out);
        }
        "getMapEvents" => {
            let out = lua.create_table()?;
            for (name, event) in &m.actions {
                let item = lua.create_table()?;
                item.set("event name", event.event.as_str())?;
                item.set("parent", event.parent.as_str())?;
                item.set("display name", event.display.as_str())?;
                item.set(
                    "arguments",
                    lua.create_sequence_from(event.arguments.iter().map(String::as_str))?,
                )?;
                out.set(name.as_str(), item)?;
            }
            return ret(lua, out);
        }
        "getHiddenMapMenuItems" => return ret(lua, lua.create_sequence_from(m.hidden.iter().map(String::as_str))?),
        "addMapMenu" => {
            let name = a.string(1, "uniquename")?;
            let display = a.to_string(3).unwrap_or_else(|| name.clone());
            m.groups.insert(name, (a.to_string(2).unwrap_or_default(), display));
        }
        "addMapEvent" => {
            let name = a.string(1, "uniquename")?;
            let action = MapAction {
                event: a.string(2, "event name")?,
                parent: a.to_string(3).unwrap_or_default(),
                display: a.to_string(4).unwrap_or_else(|| name.clone()),
                arguments: (5..=a.len()).map(|i| a.to_string(i).unwrap_or_default()).collect(),
            };
            m.actions.insert(name, action);
        }
        "removeMapEvent" => {
            let name = a.string(1, "event name")?;
            if m.actions.remove(&name).is_none() {
                return warn(lua, format!("map event '{name}' does not exist"));
            }
        }
        "removeMapMenu" => {
            let name = a.string(1, "Menu name")?;
            if name.is_empty() {
                return warn(lua, "the menu name cannot be empty");
            }
            // Mudlet also allows removing a missing parent to sweep orphan entries.
            let mut children: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
            for (key, (parent, _)) in &m.groups {
                children.entry(parent).or_default().push(key);
            }
            let mut pending = vec![name.as_str()];
            let mut doomed = BTreeSet::new();
            while let Some(key) = pending.pop() {
                if !key.is_empty() && doomed.insert(key.to_owned()) {
                    pending.extend(children.remove(key).unwrap_or_default());
                }
            }
            let total = m.groups.len() + m.actions.len();
            m.groups
                .retain(|key, (parent, _)| !doomed.contains(key) && !doomed.contains(parent));
            m.actions.retain(|_, e| !doomed.contains(&e.parent));
            if m.groups.len() + m.actions.len() == total {
                return warn(lua, format!("map menu '{name}' does not exist"));
            }
        }
        "getMapMenuPriority" | "setMapMenuPriority" => {
            let name = a.string(1, "unique name")?;
            let priority = (a.func() == "setMapMenuPriority")
                .then(|| a.int(2, "priority"))
                .transpose()?;
            if !m.groups.contains_key(&name) && !m.actions.contains_key(&name) {
                return warn(lua, "map menu entry doesn't exist");
            }
            if let Some(value) = priority {
                m.priorities.insert(name, value);
            } else {
                return ret(lua, m.priorities.get(&name).copied().unwrap_or_default());
            }
        }
        "hideMapMenuItem" | "showMapMenuItem" => {
            let name = a.string(1, "item name")?;
            if !BUILT_INS.contains(&name.as_str()) {
                return warn(lua, format!("item name must be one of {BUILT_INS:?}, got \"{name}\""));
            }
            if a.func() == "hideMapMenuItem" {
                m.hidden.insert(name);
            } else {
                m.hidden.remove(&name);
            }
        }
        _ => unreachable!(),
    }
    m.revision = m.revision.wrapping_add(1);
    ret(lua, true)
}
