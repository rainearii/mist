//! Read-only tools passed privately to Mudlet's StringUtils and DebugTools.
//! Never load the unrestricted Lua debug module or expose the registry.
use mlua::{ffi, Lua, Table};
use std::ffi::{c_int, CStr};

/// Lua 5.1 stores nested calls in the active coroutine. An ordinary Rust
/// function wrapper would add frames and change the levels used by f().
unsafe extern "C-unwind" fn local(state: *mut ffi::lua_State) -> c_int {
    // SAFETY: called only by Lua with its active state. All stack indices
    // are relative to this call. We push at most two values, within the
    // LUA_MINSTACK guaranteed to C callbacks. No Rust resource needs to be
    // dropped if Lua raises an allocation error.
    unsafe {
        let level = ffi::lua_tointeger_(state, 1);
        let index = ffi::lua_tointeger_(state, 2);
        if !(1..=c_int::MAX as _).contains(&level) || !(1..=255).contains(&index) {
            return 0;
        }
        let mut frame = std::mem::zeroed::<ffi::lua_Debug>();
        if ffi::lua_getstack(state, level as c_int, &mut frame) == 0
            || ffi::lua_getinfo(state, c"S".as_ptr(), &mut frame) == 0
            || frame.what.is_null()
            || !matches!(CStr::from_ptr(frame.what).to_bytes(), b"Lua" | b"main")
        {
            return 0;
        }
        let name = ffi::lua_getlocal(state, &frame, index as c_int);
        if name.is_null() {
            return 0;
        }
        // Hidden for-loop controls precede the loop variables. Keep the
        // enumeration going without returning any internal slot value.
        if *name as u8 == b'(' {
            ffi::lua_pushstring_(state, c"(hidden)".as_ptr());
            return 1;
        }
        ffi::lua_pushstring_(state, name);
        ffi::lua_insert(state, -2);
        2
    }
}

pub(super) fn register(lua: &Lua) -> mlua::Result<()> {
    let tools = lua.create_table()?;
    // SAFETY: local has Lua's C-unwind ABI, handles missing arguments,
    // and returns the exact number of results on the active Lua stack.
    tools.set("getlocal", unsafe { lua.create_c_function(local)? })?;
    tools.set(
        "getinfo",
        lua.create_function(|lua, (level, opts): (usize, String)| {
            lua.inspect_stack(level, |frame| -> mlua::Result<Table> {
                let t = lua.create_table()?;
                if !opts.is_empty() {
                    let src = frame.source();
                    t.set("what", src.what)?;
                    // DebugTools identifies library frames by its own source directory.
                    let source = src.source.as_deref().unwrap_or("?");
                    if let Some(path) = source.strip_prefix("@geyser/") {
                        t.set("source", format!("@mudlet/geyser/{path}"))?;
                    } else {
                        t.set("source", source)?;
                    }
                    t.set("currentline", frame.current_line().unwrap_or_default())?;
                }
                Ok(t)
            })
            .transpose()
        })?,
    )?;
    tools.set("traceback", lua.create_function(|lua, ()| lua.traceback(None, 1))?)?;
    for (name, source) in [
        (
            "@mudlet/StringUtils.lua",
            include_str!("../../vendor/mudlet-lua/lua/StringUtils.lua"),
        ),
        (
            "@mudlet/DebugTools.lua",
            include_str!("../../vendor/mudlet-lua/lua/DebugTools.lua"),
        ),
    ] {
        lua.load(format!("local debug = ...; {source}"))
            .set_name(name)
            .call::<()>(tools.clone())?;
    }
    Ok(())
}
