//! Read-only subset of lua-zip used by LuaGlobal.lua.
use super::{archive, safe_name, Archive, MAX_FILE, MAX_TOTAL};
use mlua::{FromLua, Function, Lua, Table, UserData, UserDataMethods, Value};
use std::{
    io::{self, Read},
    path::Path,
};

struct Reader {
    zip: Option<Archive>,
    remaining: u64,
}

struct Entry(Vec<u8>, usize);

impl UserData for Entry {
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method_mut("read", |lua, file, count: usize| {
            if file.1 == file.0.len() {
                return Ok(None);
            }
            let end = file.1.saturating_add(count).min(file.0.len());
            let bytes = lua.create_string(&file.0[file.1..end])?;
            file.1 = end;
            Ok(Some(bytes))
        });
        m.add_method_mut("close", |_, file, ()| {
            *file = Entry(Vec::new(), 0);
            Ok(true)
        });
    }
}

impl Reader {
    fn metadata(&mut self, index: usize) -> io::Result<(String, u64)> {
        let invalid = || io::Error::new(io::ErrorKind::InvalidData, "invalid or oversized ZIP entry");
        let zip = self.zip.as_mut().ok_or_else(invalid)?;
        let entry = zip.by_index(index.checked_sub(1).ok_or_else(invalid)?)?;
        let name = entry.name()?.into_owned();
        // LuaGlobal resolves dot segments and rejects drive and absolute paths.
        // Reject device names and alternate data streams before creating folders.
        let parts = name.split(['/', '\\']);
        if entry.is_symlink()
            || entry.encrypted()
            || entry.size() > MAX_FILE
            || name.len() > 4096
            || parts.clone().count() > 64
            || parts.enumerate().any(|(i, p)| {
                !matches!(p, "" | "." | "..")
                    && !safe_name(p)
                    && !(i == 0
                        && p.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
                        && p.as_bytes().get(1) == Some(&b':'))
            })
        {
            return Err(invalid());
        }
        Ok((name, entry.size()))
    }

    fn read(&mut self, index: usize) -> io::Result<Entry> {
        let (_, size) = self.metadata(index)?;
        self.remaining = self.remaining.checked_sub(size).ok_or(io::ErrorKind::InvalidData)?;
        let mut bytes = Vec::new();
        // Read through EOF for CRC validation before exposing any bytes.
        self.zip
            .as_mut()
            .unwrap()
            .by_index(index - 1)?
            .take(size + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 != size {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Entry(bytes, 0))
    }
}

fn result<T>(value: io::Result<T>) -> (Option<T>, Option<String>) {
    match value {
        Ok(v) => (Some(v), None),
        Err(e) => (None, Some(e.to_string())),
    }
}

impl UserData for Reader {
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method("get_num_files", |_, r, ()| Ok(r.zip.as_ref().map(Archive::len)));
        m.add_method_mut("stat", |lua, r, index| {
            let (info, err) = result(r.metadata(index));
            let Some((name, size)) = info else {
                return Ok((None, err));
            };
            let row = lua.create_table()?;
            row.set("name", name)?;
            row.set("size", size)?;
            Ok((Some(row), None))
        });
        m.add_method_mut("open", |lua, r, key: Value| {
            let index = match key {
                Value::String(name) => {
                    let Ok(path) = name.to_str() else {
                        return Ok(result(Err(io::ErrorKind::InvalidInput.into())));
                    };
                    if !safe_name(&path) {
                        return Ok(result(Err(io::ErrorKind::InvalidInput.into())));
                    }
                    let Some(index) = r.zip.as_ref().and_then(|zip| zip.index_for_name_raw(&name.as_bytes())) else {
                        return Ok(result(Err(io::ErrorKind::NotFound.into())));
                    };
                    index + 1
                }
                value => usize::from_lua(value, lua)?,
            };
            Ok(result(r.read(index)))
        });
        m.add_method_mut("close", |_, r, ()| {
            r.zip = None;
            Ok(true)
        });
    }
}

pub(crate) const GLOBAL: &str = include_str!("../../../../mud-lua/vendor/mudlet-lua/lua/LuaGlobal.lua");

pub(crate) fn install(lua: &Lua, resolve: Function) -> mlua::Result<Table> {
    let open = lua.create_function(|_, path: String| {
        if path.starts_with(":/") {
            return Ok(result(Err(io::Error::from(io::ErrorKind::NotFound))));
        }
        Ok(result(archive(Path::new(&path)).map(|zip| Reader {
            zip: Some(zip),
            remaining: MAX_TOTAL,
        })))
    })?;
    let module = lua
        .load("local resolve, open = ...; return {open=function(path) return open(resolve(path)) end}")
        .call((resolve, open))?;
    // Use the bundled helper without re-running Mudlet's startup script.
    let start = GLOBAL.find("function unzip(").unwrap();
    let end = GLOBAL.find("function onConnect()").unwrap();
    lua.load(&GLOBAL[start..end])
        .set_name("@:/mudlet-lua/LuaGlobal.lua")
        .exec()?;
    Ok(module)
}
