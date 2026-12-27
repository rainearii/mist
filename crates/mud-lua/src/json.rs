// Ported from Mudlet src/ctelnet.cpp (setGMCPVariables, setMSSPVariables),
// src/TLuaInterpreter.cpp (parseJSON) at e78d575.
// Copyright (C) 2002-2005 by Tomas Mecir, 2008-2013 by Heiko Koehn,
// 2013-2023, 2025-2026 by Stephen Lyons, 2014-2017 by Ahmed Charles, 2015 by
// Florian Scheel, 2016-2018 by Ian Adkins, 2017 by Michael Hupp, 2017 by
// Colton Rasbury, 2022-2025 by Lecker Kebap, 2016 by Eric Wallace, 2016 by
// Chris Leacy, 2017 by Chris Reid. GPL-2.0-or-later upstream; this port
// GPL-3.0-or-later.

//! JSON and incoming GMCP (Mudlet cTelnet::setGMCPVariables and
//! TLuaInterpreter::parseJSON). No UI or authentication side effects.
use mlua::{Function, Lua, LuaSerdeExt, MultiValue, Table, Value};

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ffi::c_void,
};

use crate::automation::{own_event, raise_event, SharedAutomation};

/// How much one protocol's table may hold, as estimated by `measure`. Games
/// send far less. Without a limit, a few compressed kilobytes fill the memory.
const HELD: usize = 16 << 20;
/// The tables, the event name and the bookkeeping behind one path segment.
const SEGMENT: usize = 256;

/// What the game's data occupies in each protocol table.
#[derive(Default)]
pub(crate) struct Held(HashMap<String, Usage>);

#[derive(Default)]
struct Usage {
    /// By `slot`, so everything below a path follows it directly.
    slots: BTreeMap<Vec<u8>, usize>,
    total: usize,
    reported: bool,
}

impl Usage {
    fn below(&self, slot: &[u8]) -> Vec<Vec<u8>> {
        self.slots
            .range(slot.to_vec()..)
            .map(|(key, _)| key)
            .take_while(|key| key.strip_prefix(slot).is_some_and(|rest| matches!(rest, [] | [0, ..])))
            .cloned()
            .collect()
    }

    /// Replaces what is held at and below each slot. False, and nothing
    /// changes, when it does not fit.
    fn replace(&mut self, new: Vec<(Vec<u8>, usize)>) -> bool {
        let old: Vec<_> = new.iter().flat_map(|(slot, _)| self.below(slot)).collect();
        let freed: usize = old.iter().map(|slot| self.slots[slot]).sum();
        let added = new.iter().fold(0usize, |sum, (_, size)| sum.saturating_add(*size));
        let total = (self.total - freed).saturating_add(added);
        if total > HELD {
            return false;
        }
        for slot in old {
            self.slots.remove(&slot);
        }
        self.slots.extend(new);
        self.total = total;
        true
    }
}

/// Joins segments with a zero byte, which `escape` keeps out of them.
fn escape(slot: &mut Vec<u8>, segment: &[u8]) {
    if !slot.is_empty() {
        slot.push(0);
    }
    for &b in segment {
        match b {
            0 | 1 => slot.extend([1, b + 1]),
            b => slot.push(b),
        }
    }
}

fn slot(name: &str) -> Vec<u8> {
    let mut slot = vec![];
    name.split('.')
        .for_each(|segment| escape(&mut slot, segment.as_bytes()));
    slot
}

fn measure(value: &Value, depth: usize, seen: &mut HashSet<*const c_void>, total: &mut usize) -> mlua::Result<()> {
    match value {
        Value::String(s) => *total += 48 + s.as_bytes().len(),
        // A script's own decoder may return a table that contains itself.
        Value::Table(table) if depth < 200 && seen.insert(table.to_pointer()) => {
            *total += 64;
            for pair in table.pairs::<Value, Value>() {
                let (key, value) = pair?;
                *total += 40;
                measure(&key, depth + 1, seen, total)?;
                measure(&value, depth + 1, seen, total)?;
                if *total > HELD {
                    break;
                }
            }
        }
        _ => {}
    }
    Ok(())
}

fn size(slot: &[u8], value: &Value) -> mlua::Result<usize> {
    let segments = 1 + slot.iter().filter(|&&b| b == 0).count();
    let mut total = segments * SEGMENT + 4 * slot.len();
    measure(value, 0, &mut HashSet::new(), &mut total)?;
    Ok(total)
}

/// Asks for room in a protocol's table. A refusal is reported once.
fn hold(automation: &SharedAutomation, protocol: &str, new: Vec<(Vec<u8>, usize)>) -> bool {
    let mut state = automation.borrow_mut();
    let usage = state.held.0.entry(protocol.into()).or_default();
    if usage.replace(new) {
        return true;
    }
    if !std::mem::replace(&mut usage.reported, true) {
        let name = protocol.to_uppercase();
        state.errors.push(format!(
            "The game sent more {name} data than M*st keeps ({} MB). M*st ignores {name} data that does not fit until you reconnect.",
            HELD >> 20
        ));
    }
    false
}

/// The protocol's table was emptied.
pub fn forget(automation: &SharedAutomation, protocol: &str) {
    automation.borrow_mut().held.0.remove(protocol);
}

pub fn register(lua: &Lua) -> mlua::Result<()> {
    // mlua marks decoded lists with a protected metatable, so an empty one stays a list.
    // Unprotected, scripts can copy such a list or give it another metatable, as in Mudlet.
    lua.array_metatable().raw_set("__metatable", Value::Nil)?;
    let yajl = lua.create_table()?;
    let decode = lua.create_function(|lua, input: mlua::LuaString| {
        let parsed = serde_json::from_slice::<serde_json::Value>(&input.as_bytes()).map_err(mlua::Error::external)?;
        lua.to_value(&parsed)
    })?;
    yajl.raw_set("to_value", decode.clone())?;
    yajl.raw_set("null", lua.null())?;
    yajl.raw_set(
        "to_string",
        lua.create_function(|lua, input: Value| {
            let parsed = lua.from_value::<serde_json::Value>(input)?;
            serde_json::to_string(&parsed).map_err(mlua::Error::external)
        })?,
    )?;
    let globals = lua.globals();
    globals.raw_set("yajl", yajl)?;
    globals.raw_set("json_to_value", decode)?;
    globals.raw_set("atcp", lua.create_table()?)?;
    globals.raw_set("mssp", lua.create_table()?)?;
    globals.raw_set("msspValues", lua.create_table()?)?;
    globals.raw_set("msdp", lua.create_table()?)?;
    globals.raw_set("gmcp", lua.create_table()?)
}

fn child(lua: &Lua, parent: &Table, name: &str) -> mlua::Result<Table> {
    if let Value::Table(table) = parent.raw_get(name)? {
        return Ok(table);
    }
    let table = lua.create_table()?;
    parent.raw_set(name, table.clone())?;
    Ok(table)
}

/// Reserved for the connection handshake. Never call the script-overridable
/// JSON decoder for these frames, even for a replay or a synthetic packet.
pub(crate) fn private_gmcp(bytes: &[u8]) -> bool {
    let bytes = bytes.trim_ascii_start();
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes).trim_ascii_start();
    let name = bytes
        .split(|b| b.is_ascii_whitespace() || *b == 0)
        .next()
        .unwrap_or_default();
    let mut parts = name.split(|&b| b == b'.');
    parts.next().is_some_and(|p| p.eq_ignore_ascii_case(b"Mist"))
        && parts.next().is_some_and(|p| p.eq_ignore_ascii_case(b"OIDC"))
}

/// Commit a complete frame before notifying subscribers, from general to
/// specific. Malformed JSON never raises an event for a stale value.
pub fn receive_gmcp(lua: &Lua, automation: &SharedAutomation, bytes: &[u8]) -> mlua::Result<()> {
    receive_gmcp_with_gui_preference(lua, automation, bytes, true)
}

// Qt 6 qjsonparser.cpp:786–844 accepts literal control characters in
// quoted strings. Keep line breaks for the initial Client.GUI decision,
// before ctelnet.cpp:5564–5571 strips them for publication to Lua.
pub(crate) fn gui_json(data: &str, for_lua: bool) -> std::borrow::Cow<'_, str> {
    if !data.bytes().any(|b| b < 0x20) {
        return data.into();
    }
    let mut result = String::with_capacity(data.len());
    let mut quoted = false;
    let mut escaped = false;
    for c in data.chars() {
        if for_lua && matches!(c, '\n' | '\r') {
            continue;
        }
        if escaped {
            escaped = false;
        } else if quoted && c == '\\' {
            escaped = true;
        } else if c == '"' {
            quoted = !quoted;
        } else if quoted {
            match c {
                '\n' => {
                    result.push_str(r"\n");
                    continue;
                }
                '\r' => {
                    result.push_str(r"\r");
                    continue;
                }
                '\t' => {
                    result.push_str(r"\t");
                    continue;
                }
                c if c < ' ' => {
                    use std::fmt::Write;
                    write!(&mut result, r"\u{:04x}", c as u32).unwrap();
                    continue;
                }
                _ => {}
            }
        }
        result.push(c);
    }
    result.into()
}

/// A Client.GUI message may decline the starter interface. A package it offers
/// is only read by `package_offer`: the player decides, never this message.
pub fn receive_gmcp_with_gui_preference(
    lua: &Lua,
    automation: &SharedAutomation,
    bytes: &[u8],
    accept_gui: bool,
) -> mlua::Result<()> {
    if private_gmcp(bytes) {
        return Ok(());
    }
    let bytes = bytes.split(|&b| b == 0).next().unwrap_or_default();
    let message = String::from_utf8_lossy(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes));
    let mut parts = message.splitn(2, |c: char| c.is_ascii_whitespace());
    let name = parts.next().unwrap_or_default();
    if name.len() > 1024 || name.split('.').count() > 64 || name.split('.').any(str::is_empty) {
        return Err(mlua::Error::runtime("invalid GMCP package name"));
    }
    let body = parts.next().unwrap_or_default();
    let escaped;
    let data = if name.eq_ignore_ascii_case("Char.Login.Token") || body.trim().is_empty() {
        "{}"
    } else if body.contains('\x1b') {
        escaped = body.replace('\x1b', r"\u001B");
        &escaped
    } else {
        body
    };
    let mut declined = false;
    let published;
    let mut data = data;
    if name
        .get(.."Client.GUI".len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("Client.GUI"))
        && !body.trim().is_empty()
    {
        if !accept_gui {
            return Ok(());
        }
        // cTelnet keeps raw version/URL offers out of the GMCP table.
        let parsed = gui_json(data, false);
        let Ok(serde_json::Value::Object(gui)) = serde_json::from_str(&parsed) else {
            return Ok(());
        };
        published = gui_json(data, true);
        data = &published;
        declined = match gui.get("baseui") {
            Some(serde_json::Value::Bool(false)) => true,
            Some(serde_json::Value::String(s)) => s.trim().eq_ignore_ascii_case("false"),
            _ => false,
        };
    }
    let decode = lua.globals().get::<Function>("json_to_value")?;
    let value = decode.call::<Value>(lua.create_string(data)?)?;
    if name.eq_ignore_ascii_case("Client.Media.Listener") {
        if let Value::Table(table) = &value {
            automation
                .borrow_mut()
                .media
                .game_listener(&table.raw_get::<Value>("facing")?);
        }
    }
    publish(lua, automation, "gmcp", name, value)?;
    if declined {
        raise_event(lua, automation, "sysServerGuiInstalled", &MultiValue::new());
    }
    Ok(())
}

// Decode independently so status packets cannot consume a pending game character.
pub(crate) fn decode_text(encoding: &str, bytes: &[u8]) -> String {
    use mud_core::TextDecoder;
    match TextDecoder::for_label(encoding).unwrap_or_default() {
        TextDecoder::Ascii | TextDecoder::Utf8 => String::from_utf8_lossy(bytes).into_owned(),
        TextDecoder::Latin1 => bytes.iter().copied().map(char::from).collect(),
        TextDecoder::SingleByte(table) => bytes
            .iter()
            .map(|&b| {
                if b < 128 {
                    char::from(b)
                } else {
                    char::from_u32(table[usize::from(b - 128)].into()).unwrap_or(char::REPLACEMENT_CHARACTER)
                }
            })
            .collect(),
        TextDecoder::Other(d) => d.encoding().decode_without_bom_handling(bytes).0.into_owned(),
    }
}

/// Mudlet uses a flat key and the last (default) value, even for PORT.
/// Keep every offered value in a companion table for scripts that need them.
pub fn receive_mssp(lua: &Lua, automation: &SharedAutomation, bytes: &[u8]) -> mlua::Result<()> {
    let text = decode_text(automation.borrow().wire.encoding, bytes);
    let text = text.replace('\r', "");
    for (name, values) in mud_net::mssp::decode(&text).map_err(mlua::Error::runtime)? {
        let default = values.last().expect("MSSP has at least one value");
        let mut place = vec![];
        escape(&mut place, name.as_bytes());
        // Every value once, and the default again.
        let bytes = values.iter().map(|v| 88 + v.len()).sum::<usize>() + default.len();
        let new = vec![(place.clone(), size(&place, &Value::Nil)? + bytes)];
        if !hold(automation, "mssp", new) {
            continue;
        }
        child(lua, &lua.globals(), "mssp")?.raw_set(name, *default)?;
        child(lua, &lua.globals(), "msspValues")?.raw_set(name, lua.create_sequence_from(values)?)?;
        let event = format!("mssp.{name}");
        let args = MultiValue::from_vec(vec![Value::String(lua.create_string(&event)?)]);
        raise_event(lua, automation, &event, &args);
    }
    Ok(())
}

fn msdp_value(lua: &Lua, input: mud_net::msdp::Value) -> mlua::Result<Value> {
    use mud_net::msdp::Value as Field;
    match input {
        Field::String(s) => Ok(Value::String(lua.create_string(s)?)),
        Field::Array(items) => {
            let table = lua.create_table_with_capacity(items.len(), 0)?;
            for (i, item) in items.into_iter().enumerate() {
                table.raw_set(i + 1, msdp_value(lua, item)?)?;
            }
            Ok(Value::Table(table))
        }
        Field::Table(items) => {
            let table = lua.create_table_with_capacity(0, items.len())?;
            for (key, item) in items {
                table.raw_set(key, msdp_value(lua, item)?)?;
            }
            Ok(Value::Table(table))
        }
    }
}

/// Validate the entire packet before exposing any assignments to callbacks.
/// MSDP scalars are strings even when their contents look numeric.
pub fn receive_msdp(lua: &Lua, automation: &SharedAutomation, bytes: &[u8]) -> mlua::Result<()> {
    let fields = mud_net::msdp::decode(bytes).map_err(mlua::Error::runtime)?;
    for (name, _) in &fields {
        if name.len() > 1024 || name.split('.').count() > 64 || name.split('.').any(str::is_empty) {
            return Err(mlua::Error::runtime("invalid MSDP variable name"));
        }
    }
    for (name, value) in fields {
        publish(lua, automation, "msdp", &name, msdp_value(lua, value)?)?;
    }
    Ok(())
}

fn publish(lua: &Lua, automation: &SharedAutomation, protocol: &str, name: &str, value: Value) -> mlua::Result<()> {
    let merge = protocol == "gmcp" && automation.borrow().gmcp_merge.contains(name);
    let place = slot(name);
    let mut path = name.split('.');
    let key = path.next_back().unwrap();
    // The table this message is merged into, if there is one already.
    let mut old = lua.globals().raw_get::<Value>(protocol)?;
    for segment in name.split('.').take_while(|_| merge) {
        let Value::Table(table) = &old else { break };
        let next = table.raw_get(segment)?;
        old = next;
    }
    let new = match (&old, &value) {
        (Value::Table(_), Value::Table(new)) if merge => {
            let mut parts = vec![];
            for pair in new.pairs::<Value, Value>() {
                let (key, value) = pair?;
                let mut place = place.clone();
                match &key {
                    Value::String(s) => escape(&mut place, &s.as_bytes()),
                    key => place.extend(format!("\0\u{1}\u{3}{key:?}").bytes()),
                }
                let size = size(&place, &value)?;
                parts.push((place, size));
            }
            parts
        }
        _ => vec![(place.clone(), size(&place, &value)?)],
    };
    if !hold(automation, protocol, new) {
        return Ok(());
    }
    let mut parent = child(lua, &lua.globals(), protocol)?;
    for segment in path {
        parent = child(lua, &parent, segment)?;
    }
    match (parent.raw_get::<Value>(key)?, value) {
        (Value::Table(old), Value::Table(new)) if merge => {
            for pair in new.pairs::<Value, Value>() {
                let (key, value) = pair?;
                old.raw_set(key, value)?;
            }
        }
        (_, value) => parent.raw_set(key, value)?,
    }
    if protocol == "gmcp" && name.eq_ignore_ascii_case("Char.Vitals") {
        automation.borrow_mut().vitals_package = Some(name.to_owned());
    }
    let args = MultiValue::from_vec(vec![Value::String(lua.create_string(format!("{protocol}.{name}"))?)]);
    let mut event = protocol.to_owned();
    for segment in name.split('.') {
        event.push('.');
        event.push_str(segment);
        raise_event(lua, automation, &event, &args);
    }
    Ok(())
}

/// ATCP uses a flat key and raises that key directly as the event name.
/// Return a valid Room.Num for the host to apply *after* subscribers run.
pub fn receive_atcp(lua: &Lua, automation: &SharedAutomation, bytes: &[u8]) -> mlua::Result<Option<i32>> {
    let text = std::str::from_utf8(bytes).map_err(mlua::Error::external)?;
    let (header, body) = text.split_once('\n').unwrap_or((text, ""));
    let (key, first) = header.split_once(' ').unwrap_or((header, ""));
    let name = key.replace('.', "");
    // Unlike GMCP, ATCP has no prefix separating network events from
    // local ones. Never let a packet impersonate an event of the client.
    if name.is_empty()
        || name.len() > 1024
        || own_event(&name)
        || name.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(mlua::Error::runtime("invalid or reserved ATCP event name"));
    }
    let mut value = first.to_owned();
    if !body.is_empty() {
        if !first.is_empty() {
            value.push(' ');
        }
        value.extend(body.chars().filter(|c| *c != '\n'));
    }
    let room = if name == "RoomNum" {
        value.trim().parse::<i32>().ok().filter(|id| *id > 0)
    } else {
        None
    };
    let data = lua.create_string(value)?;
    let mut place = vec![];
    escape(&mut place, name.as_bytes());
    let size = size(&place, &Value::String(data.clone()))?;
    if !hold(automation, "atcp", vec![(place, size)]) {
        return Ok(None);
    }
    child(lua, &lua.globals(), "atcp")?.raw_set(name.as_str(), data.clone())?;
    raise_event(lua, automation, &name, &MultiValue::from_vec(vec![Value::String(data)]));
    Ok(room)
}
