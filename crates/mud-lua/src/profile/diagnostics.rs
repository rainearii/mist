// Ported from Mudlet src/TLuaInterpreter.cpp (getMudletVersion) at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2013-2023, 2025-2026 by Stephen
// Lyons, 2014-2017 by Ahmed Charles, 2016 by Eric Wallace, 2016 by Chris
// Leacy, 2016-2018 by Ian Adkins, 2017 by Chris Reid, 2022-2025 by Lecker
// Kebap. GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

//! Mudlet TLuaInterpreter and TLuaInterpreterMudletObjects diagnostics.
use super::*;
use mud_core::automation::Store;

pub(super) fn register(r: &Registrar, profile: &Profile) -> mlua::Result<()> {
    let state = Rc::new(RefCell::new(profile.clone()));
    r.add("getMudletVersion", &state, version)?;
    r.add("getMudletInfo", &state, info)?;
    r.add("getProcessMemoryUsage", &state, |lua, _, _| ret(lua, resident_kib()))?;
    r.add("getSubsystemMemoryStats", &state, stats)?;
    r.add("getWindowsCodepage", &state, codepage)
}

// Version-gated packages ask about the Lua API. Keep this separate from
// the client version in diagnostics and network handshakes.
fn version(lua: &Lua, _: &mut Profile, a: &Args) -> Ret {
    let major = env!("CARGO_PKG_VERSION_MAJOR").parse::<u32>().unwrap();
    let minor = env!("CARGO_PKG_VERSION_MINOR").parse::<u32>().unwrap();
    let revision = env!("CARGO_PKG_VERSION_PATCH").parse::<u32>().unwrap();
    let build = if env!("CARGO_PKG_VERSION_PRE").is_empty() {
        "-mud-client"
    } else {
        concat!("-", env!("CARGO_PKG_VERSION_PRE"), "-mud-client")
    };
    let (major, minor, revision, build) = if std::env::var("MUD_CLIENT_LUA_COMPAT").as_deref() == Ok("native") {
        (major, minor, revision, build)
    } else {
        (5, 1, 0, "-compat-mud-client")
    };
    if a.is_empty() {
        let t = lua.create_table()?;
        t.set("major", major)?;
        t.set("minor", minor)?;
        t.set("revision", revision)?;
        t.set("build", build)?;
        return ret(lua, t);
    }
    const STYLES: &str =
        r#"takes one (optional) argument: "major", "minor", "revision", "build", "string" or "table"."#;
    if a.len() != 1 {
        return Err(a.raise(format!("only {STYLES}")));
    }
    let style = a.string(1, "style")?.to_ascii_lowercase();
    if style.contains("major") {
        ret(lua, major)
    } else if style.contains("minor") {
        ret(lua, minor)
    } else if style.contains("revision") {
        ret(lua, revision)
    } else if style.contains("build") {
        ret(lua, build)
    } else if style.contains("string") {
        ret(lua, format!("{major}.{minor}.{revision}{build}"))
    } else if style.contains("table") {
        ret(lua, (major, minor, revision, build))
    } else {
        Err(a.raise(STYLES))
    }
}

fn info(lua: &Lua, profile: &mut Profile, _: &Args) -> Ret {
    let encoding = profile.automation.borrow().wire.lua_encoding();
    let available = crate::automation::wire::lua_encodings().collect::<Vec<_>>().join(", ");
    let message =
        format!("[ INFO ]  - Current encoding: {encoding}\n[ INFO ]  - Available encodings:\n  {available}\n");
    profile.windows.borrow_mut().echo_main(&message);
    ret(lua, ())
}

#[cfg(windows)]
fn codepage(lua: &Lua, _: &mut Profile, _: &Args) -> Ret {
    // SAFETY: GetACP takes no arguments and has no caller preconditions.
    let value = unsafe { windows_sys::Win32::Globalization::GetACP() };
    ret(lua, value.to_string())
}
#[cfg(not(windows))]
fn codepage(lua: &Lua, _: &mut Profile, _: &Args) -> Ret {
    warn(lua, "this function is only needed on Windows, and does not work here")
}

fn resident_kib() -> Option<u64> {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        let data = std::fs::read("/proc/self/status").ok()?;
        let text = String::from_utf8_lossy(&data);
        let mut fields = text
            .lines()
            .find_map(|line| line.strip_prefix("VmRSS:"))?
            .split_whitespace();
        let kib = fields.next()?.parse().ok()?;
        (fields.next() == Some("kB")).then_some(kib)
    }
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    None
}

fn counts<T>(t: &mlua::Table, key: &str, store: &Store<T>) -> mlua::Result<()> {
    let temporary = store
        .ids()
        .filter(|&id| store.get(id).is_some_and(|item| item.temporary))
        .count();
    t.set(format!("{key}_total"), store.len())?;
    t.set(format!("{key}_temp"), temporary)
}

fn stats(lua: &Lua, p: &mut Profile, _: &Args) -> Ret {
    let t = lua.create_table()?;
    let heap = lua.used_memory() as f64 / 1024.;
    t.set("lua_heap_kb", heap)?;
    t.set("lua_heap_mb", heap / 1024.)?;
    let state = p.automation.borrow();
    counts(&t, "triggers", &state.triggers)?;
    counts(&t, "aliases", &state.aliases)?;
    counts(&t, "timers", &state.timers.store)?;
    t.set("event_handlers", state.handler_count())?;
    let (sounds, music) = state.media.player_counts();
    t.set("media_sound_players", sounds)?;
    t.set("media_music_players", music)?;
    // Stopped tracks are removed immediately, never pooled.
    t.set("media_stopped_players", 0)?;
    let map = p.map.borrow();
    t.set("map_rooms", map.rooms.room_count())?;
    t.set("map_areas", map.rooms.areas().len())?;
    t.set("console_buffer_lines", p.windows.borrow().main.buffer.lines.len())?;
    ret(lua, t)
}
