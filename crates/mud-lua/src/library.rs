//! Bootstrap the standalone portions of Mudlet's LuaGlobal.lua. The event
//! layer in Other.lua has to be in place before IDManager and GMCP run.

mod rex;
pub use rex::compiled_size;
mod socket;
pub use socket::MmcpEndpoint;
mod sqlite;
mod stack;
mod unicode;
use mlua::Lua;

use crate::automation::{Automation, SharedAutomation};
use crate::{ret, warn, Args, Registrar, Ret};

/// Load a verbatim vendored Lua file and keep its name in error messages.
macro_rules! load {
    ($lua:expr, $file:literal) => {
        $lua.load(include_str!(concat!("../vendor/mudlet-lua/lua/", $file)))
            .set_name(concat!("@", $file))
            .exec()?
    };
}

/// Load independent blocks without process-wide locale changes,
/// or loading the unrelated package and settings wrappers from Other.lua.
fn other(lua: &Lua, start: &str, end: &str) -> mlua::Result<()> {
    let source = include_str!("../vendor/mudlet-lua/lua/Other.lua");
    let offset = source
        .find(start)
        .ok_or_else(|| mlua::Error::runtime(format!("Other.lua: missing {start}")))?;
    let (body, _) = source[offset..]
        .split_once(end)
        .ok_or_else(|| mlua::Error::runtime(format!("Other.lua: missing {end}")))?;
    // Other.lua uses debug as a key in its table serialization exclusion list.
    // Supply a local stand-in when the debug library is disabled.
    // The stock separator heuristic assumes an absolute path. The CLI also
    // accepts relative homes, and package.config exposes Lua's platform separator.
    let body = body.replace(
        r#"string.char(getMudletHomeDir():byte()) == "/""#,
        r#"package.config:sub(1,1) == "/""#,
    );
    let padding = "\n".repeat(source[..offset].lines().count());
    lua.load(format!("{padding}local debug = debug or {{}}; {body}"))
        .set_name("@Other.lua")
        .exec()
}

/// Mudlet's DB.lua, with the places that put a value into SQL text unescaped
/// closed. Chat text or a table from the game could otherwise carry SQL.
/// Every edit stays on its line, so error messages keep Mudlet's line numbers.
fn database(lua: &Lua) -> mlua::Result<()> {
    const EDITS: [(&str, &str); 7] = [
        // Only db:exp() makes raw SQL. A table from the game can copy its keys, not its metatable.
        (
            r#"if type(value) == "table" and value._isExp then"#,
            r#"if type(value) == "table" and value._isExp and getmetatable(value) == db.__Expression then"#,
        ),
        (
            r#"return tonumber(value) or ("'" .. value .. "'")"#,
            r#"return tonumber(value) or ("'" .. string.gsub(value, "'", "''") .. "'")"#,
        ),
        (
            r#""datetime('" .. value._timestamp .. "', 'unixepoch')""#,
            r#""datetime('" .. string.gsub(value._timestamp, "'", "''") .. "', 'unixepoch')""#,
        ),
        (
            r#""datetime('" .. v._timestamp .. "', 'unixepoch')""#,
            r#""datetime('" .. string.gsub(v._timestamp, "'", "''") .. "', 'unixepoch')""#,
        ),
        (
            r#"sql_fields[#sql_fields + 1] = '"' .. k .. '"'"#,
            r#"sql_fields[#sql_fields + 1] = '"' .. string.gsub(k, '"', '""') .. '"'"#,
        ),
        (
            r#""WHERE _row_id = " .. tbl._row_id"#,
            r#""WHERE _row_id = " .. assert(tonumber(tbl._row_id), "_row_id must be a number")"#,
        ),
        (
            r#"query = "_row_id = " .. tostring(query._row_id)"#,
            r#"query = "_row_id = " .. assert(tonumber(query._row_id), "_row_id must be a number")"#,
        ),
    ];
    let mut source = include_str!("../vendor/mudlet-lua/lua/DB.lua").to_string();
    for (from, to) in EDITS {
        if source.matches(from).count() != 1 {
            return Err(mlua::Error::runtime(format!("DB.lua: expected once: {from}")));
        }
        source = source.replace(from, to);
    }
    lua.load(source).set_name("@DB.lua").exec()
}

/// The C library's `tmpfile` writes to the root of the current drive, where
/// an ordinary Windows user may not create files. Use the user's own
/// temporary folder; `D` deletes the file when it is closed.
#[cfg(windows)]
fn temporary_files(lua: &Lua) -> mlua::Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let name = lua.create_function(|_, ()| {
        let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let name = format!(
            "mist-{}-{}-{}.tmp",
            std::process::id(),
            since.unwrap_or_default().as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        Ok(mud_core::script_path(&std::env::temp_dir().join(name)))
    })?;
    lua.load(
        r#"
        local name, open, tmpfile = ..., io.open, io.tmpfile
        function io.tmpfile()
            return open(name(), "w+bTD") or tmpfile()
        end
        "#,
    )
    .set_name("=io.tmpfile")
    .call(name)
}

pub fn register(lua: &Lua, automation: &SharedAutomation) -> mlua::Result<()> {
    let registrar = Registrar::new(lua)?;
    registrar.add("remainingTime", automation, remaining_time)?;
    registrar.add("errorc", automation, |_, state, args| {
        if !args.is_empty() {
            state.errors.push(args.string(1, "message")?);
        }
        Ok(mlua::MultiValue::new())
    })?;

    load!(lua, "3rdparty/Inspect.lua");
    socket::register(lua)?;
    let start = std::time::Instant::now();
    let weak = std::rc::Rc::downgrade(automation);
    let poll: mlua::Function = lua.load(include_str!("library/mmcp.lua")).set_name("=mmcp").call((
        lua.create_function(move |_, active: bool| {
            if let Some(state) = weak.upgrade() {
                state.borrow_mut().mmcp_active = active;
            }
            Ok(())
        })?,
        lua.create_function(move |_, ()| Ok(start.elapsed().as_secs_f64()))?,
        lua.create_function(|lua, text: String| {
            // Latin-1 byte 255 terminates a frame and cannot occur in payloads.
            if text.chars().any(|c| c as u32 >= 255) {
                return Ok(None);
            }
            lua.create_string(text.chars().map(|c| c as u8).collect::<Vec<_>>())
                .map(Some)
        })?,
        lua.create_function(|_, bytes: mlua::LuaString| {
            Ok(bytes.as_bytes().iter().copied().map(char::from).collect::<String>())
        })?,
        lua.create_function(socket::listen)?,
        lua.create_function(|_, addr: String| Ok(addr.parse::<std::net::IpAddr>().is_ok()))?,
    ))?;
    lua.set_named_registry_value("mist.mmcp.poll", poll)?;
    rex::register(lua)?;
    unicode::register(lua)?;
    lua.load(include_str!("library/socket_url.lua"))
        .set_name("=socket.url")
        .exec()?;
    lua.load(include_str!("library/table_gc.lua"))
        .set_name("=__gc")
        .exec()?;
    stack::register(lua)?;
    load!(lua, "TableUtils.lua");
    load!(lua, "DateTime.lua");
    sqlite::register(lua)?;
    database(lua)?;

    other(
        lua,
        "function xor(a, b)",
        "--- local functions used for pausing/resuming",
    )?;
    lua.globals().get::<mlua::Table>("io")?.set(
        "exists",
        lua.create_function(|_, path: String| Ok(std::path::Path::new(&path).exists()))?,
    )?;
    #[cfg(windows)]
    temporary_files(lua)?;
    other(lua, "local function deletePromptLine()", "do\n  -- management things")?;
    other(lua, "function sendAll(...)", "function io.exists(")?;
    other(lua, "local speedwalkTimerID", "if not _TEST then")?;
    other(lua, "local oldgetConfig = getConfig", "function openMudletHomeDir()")?;
    other(
        lua,
        "local timeframetable = {}",
        "-- internal function to get the right keys from the translation json file",
    )?;
    // Mudlet's GMCP merge helper is a script-visible global.
    let global = include_str!("../vendor/mudlet-lua/lua/LuaGlobal.lua");
    let merge = global
        .find("function __gmcp_merge_gmcp_sub_tables")
        .and_then(|at| global[at..].split_once("function unzip("))
        .ok_or_else(|| mlua::Error::runtime("LuaGlobal.lua: missing GMCP merge helper"))?
        .0;
    lua.load(merge).set_name("@LuaGlobal.lua").exec()?;
    // LuaGlobal supplies a no-op hook until a profile overrides it.
    lua.load("function onConnect() end").set_name("=onConnect").exec()?;
    load!(lua, "GMCP.lua");
    load!(lua, "KeyCodes.lua");
    load!(lua, "CursorShapes.lua");
    load!(lua, "TTSValues.lua");
    Automation::load_id_manager(lua, automation)?;
    lua.load(include_str!("library/translations.lua"))
        .set_name("=translations")
        .exec()?;
    // Other.lua advertises every feature in the upstream client. Report
    // only features this host supplies, including on restricted Lua states.
    lua.load(
        r#"
        mudlet.supports = {
            coroutines = type(coroutine) == "table" and type(coroutine.resume) == "function",
            osVersion = type(getOS) == "function",
            mmcp = type(mmcp) == "table" and type(mmcp.call) == "function",
            namedPatterns = type(tempRegexTrigger) == "function"
        }
        "#,
    )
    .set_name("=mudlet.supports")
    .exec()?;
    Ok(())
}

/// TLuaInterpreterMudletObjects::remainingTime and TimerUnit::remainingTime.
/// A numeric string is a timer name even if it looks like an ID.
fn remaining_time(lua: &Lua, state: &mut Automation, args: &Args) -> Ret {
    let timers = &state.timers.store;
    let timer = if let Some(number) = args.raw_number(1) {
        let id = number as i64;
        let Some(item) = timers.get(id as i32) else {
            if i32::try_from(id).is_ok_and(|id| state.killed_timers.contains(&id)) {
                return warn(lua, "timer is inactive or expired");
            }
            return warn(lua, format!("number {id} is not a valid timerID"));
        };
        item
    } else if let Some(name) = args.raw_string(1) {
        let Some(item) = timers.first_named(&name).and_then(|id| timers.get(id)) else {
            if name
                .parse::<i32>()
                .is_ok_and(|id| name == id.to_string() && state.killed_timers.contains(&id))
            {
                return warn(lua, "timer is inactive or expired");
            }
            return warn(lua, format!("timer named '{name}' not found"));
        };
        item
    } else {
        return Err(args.raise(format!(
            "bad argument #1 (timerID as number or timer name as string expected, got {}!",
            args.type_name(1)
        )));
    };
    let Some(remaining) = state.timers.remaining(timer.id, state.now()) else {
        return warn(lua, "timer is inactive or expired");
    };
    ret(lua, remaining.as_millis() as f64 / 1000.0)
}
