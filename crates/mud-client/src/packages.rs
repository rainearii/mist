//! Explicitly trusted startup packages. No extraction or persistent installation.
mod automation;
pub(crate) mod folders;
pub mod modules;
mod runtime;
mod saved;
use super::{Path, PathBuf, Result, Session};
use mlua::{chunk::ChunkMode, Function, Lua, Table};
use mud_lua::profile::Packages;
use mud_package::Package;
pub(crate) use runtime::archive;
pub use runtime::Allowed;
use std::cell::RefCell;

/// Prints what a package holds without running it.
pub fn inspect(path: &Path, module: bool) -> Result<()> {
    let (kind, package) = if module {
        ("Module", modules::read(path)?)
    } else {
        ("Package", crate::package_list::inspect_local(path)?)
    };
    println!("{kind}: {}", package.name);
    if let Some(version) = package.info.get("version") {
        println!("Version: {}", version.escape_debug());
    }
    println!(
        "Files: {}\nActive scripts: {}\nActive aliases: {}\nActive keys: {}\nActive triggers: {}\nActive timers: {}",
        package.files.len() + package.lazy.as_ref().map_or(0, |images| images.names().count()),
        package.scripts.len(),
        package.aliases.len(),
        package.keys.len(),
        package.triggers.len(),
        package.timers.len()
    );
    for reason in package.skipped {
        println!("Skipped: {}", reason.escape_debug());
    }
    Ok(())
}

// LuaFileSystem subset used by package lifecycle and asset scripts.
// These calls address the real filesystem, like normal Lua io and os calls.
fn filesystem(lua: &Lua) -> mlua::Result<()> {
    let lfs = lua.create_table()?;
    lfs.set(
        "currentdir",
        lua.create_function(|_, ()| {
            Ok(match std::env::current_dir() {
                Ok(dir) => (Some(dir.to_string_lossy().into_owned()), None),
                Err(err) => (None, Some(err.to_string())),
            })
        })?,
    )?;
    lfs.set(
        "mkdir",
        lua.create_function(|_, path: String| {
            Ok(match std::fs::create_dir(path) {
                Ok(()) => (Some(true), None),
                Err(error) => (None, Some(error.to_string())),
            })
        })?,
    )?;
    lfs.set(
        "touch",
        lua.create_function(|_, (path, atime, mtime): (String, Option<f64>, Option<f64>)| {
            let at = |secs: f64| {
                std::time::Duration::try_from_secs_f64(secs)
                    .ok()
                    .and_then(|since| std::time::UNIX_EPOCH.checked_add(since))
            };
            let accessed = atime.map_or_else(|| Some(std::time::SystemTime::now()), at);
            let modified = mtime.map_or(accessed, at);
            let (Some(accessed), Some(modified)) = (accessed, modified) else {
                return Ok((None, Some("time out of range".to_string())));
            };
            let times = std::fs::FileTimes::new().set_accessed(accessed).set_modified(modified);
            let touched = std::fs::File::options()
                .write(true)
                .open(path)
                .and_then(|file| file.set_times(times));
            Ok(match touched {
                Ok(()) => (Some(true), None),
                Err(error) => (None, Some(error.to_string())),
            })
        })?,
    )?;
    lfs.set(
        "rmdir",
        lua.create_function(|_, path: String| {
            Ok(match std::fs::remove_dir(path) {
                Ok(()) => (Some(true), None),
                Err(e) => (None, Some(e.to_string())),
            })
        })?,
    )?;
    for (key, follow) in [("attributes", true), ("symlinkattributes", false)] {
        lfs.set(
            key,
            lua.create_function(move |lua, (path, field): (String, Option<String>)| {
                let result = if follow {
                    std::fs::metadata(&path)
                } else {
                    std::fs::symlink_metadata(&path)
                };
                let metadata = match result {
                    Ok(metadata) => metadata,
                    Err(error) => return Ok((mlua::Value::Nil, Some(error.to_string()))),
                };
                let info = lua.create_table()?;
                if metadata.is_symlink() {
                    if let Ok(target) = std::fs::read_link(&path) {
                        info.set("target", target.to_string_lossy().as_ref())?;
                    }
                }
                info.set(
                    "mode",
                    if metadata.is_symlink() {
                        "link"
                    } else if metadata.is_dir() {
                        "directory"
                    } else if metadata.is_file() {
                        "file"
                    } else {
                        "other"
                    },
                )?;
                info.set("size", metadata.len())?;
                // LuaFileSystem reports whole Unix seconds, suitable for os.time().
                for (key, stamp) in [("modification", metadata.modified()), ("access", metadata.accessed())] {
                    if let Ok(stamp) = stamp {
                        let seconds = match stamp.duration_since(std::time::UNIX_EPOCH) {
                            Ok(elapsed) => elapsed.as_secs() as i64,
                            Err(before) => -(before.duration().as_secs_f64().ceil() as i64),
                        };
                        info.set(key, seconds)?;
                    }
                }
                Ok((
                    match field {
                        Some(key) => info.get(key)?,
                        None => mlua::Value::Table(info),
                    },
                    None,
                ))
            })?,
        )?;
    }
    lfs.set(
        "dir",
        lua.create_function(|lua, path: String| {
            let mut entries = [Ok(".".to_owned()), Ok("..".to_owned())].into_iter().chain(
                std::fs::read_dir(path)?.map(|entry| entry.map(|e| e.file_name().to_string_lossy().into_owned())),
            );
            lua.create_function_mut(move |_, _: mlua::MultiValue| Ok(entries.next().transpose()?))
        })?,
    )?;
    expose_module(lua, "lfs", lfs)
}

// Standard library imports and global access must see the same restricted API.
fn expose_module(lua: &Lua, name: &str, module: Table) -> mlua::Result<()> {
    lua.globals()
        .get::<Table>("package")?
        .get::<Table>("loaded")?
        .set(name, module.clone())?;
    lua.globals().set(name, module)
}

// Timing subset of LuaSystem for libraries bundled with packages.
fn system_clock(lua: &Lua) -> mlua::Result<()> {
    use std::time::{Duration, Instant, SystemTime};
    let system = lua.create_table()?;
    let start = Instant::now();
    system.set(
        "monotime",
        lua.create_function(move |_, ()| Ok(start.elapsed().as_secs_f64()))?,
    )?;
    system.set(
        "gettime",
        lua.create_function(|_, ()| {
            Ok(SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_err(mlua::Error::external)?
                .as_secs_f64())
        })?,
    )?;
    system.set(
        "sleep",
        lua.create_function(|_, seconds: f64| {
            let duration = Duration::try_from_secs_f64(seconds).map_err(mlua::Error::external)?;
            std::thread::sleep(duration);
            Ok(true)
        })?,
    )?;
    lua.globals()
        .get::<Table>("package")?
        .get::<Table>("loaded")?
        .set("system.core", system)
}

// Keep Lua 5.1's normal disk loader for paths outside the archive.
fn mount(lua: &Lua) -> mlua::Result<Table> {
    use mud_lua::profile::PACKAGE_RESOURCES as MOUNT;
    if let Some(files) = lua.named_registry_value::<Option<Table>>(MOUNT)? {
        return Ok(files);
    }
    filesystem(lua)?;
    system_clock(lua)?;
    // Package bootstraps use xpcall(..., debug.traceback). Keep registry
    // access and the rest of the debug library disabled.
    let debug = lua.create_table()?;
    debug.set(
        "traceback",
        lua.create_function(|lua, (msg, level): (mlua::Value, Option<usize>)| {
            if !msg.is_nil() && !msg.is_string() && !msg.is_number() {
                return Ok(msg);
            }
            let message = lua.coerce_string(msg)?;
            Ok(mlua::Value::String(lua.traceback(
                message.as_ref().map(|s| s.to_string_lossy()).as_deref(),
                level.unwrap_or(1),
            )?))
        })?,
    )?;
    // Packages use source and line metadata to locate bundled files and
    // format errors. Never return the functions of a call level, locals or upvalues.
    debug.set(
        "getinfo",
        lua.create_function(|lua, (subject, options): (mlua::Value, Option<String>)| {
            // A function describes itself. Its caller has it already, so "f" may return it.
            if let mlua::Value::Function(function) = subject {
                let (info, about) = (lua.create_table()?, function.info());
                let flags = options.as_deref().unwrap_or("flnSu");
                if flags.contains('S') {
                    info.set("what", about.what)?;
                    info.set("source", about.source.as_deref().unwrap_or("?"))?;
                    info.set("short_src", about.short_src.as_deref().unwrap_or("?"))?;
                    info.set("linedefined", about.line_defined.map_or(-1, |v| v as i64))?;
                    info.set("lastlinedefined", about.last_line_defined.map_or(-1, |v| v as i64))?;
                }
                if flags.contains('l') {
                    info.set("currentline", -1)?;
                }
                if flags.contains('n') {
                    info.set("namewhat", "")?;
                }
                if flags.contains('u') {
                    info.set("nups", about.num_upvalues)?;
                }
                if flags.contains('f') {
                    info.set("func", function)?;
                }
                return Ok(Some(info));
            }
            let level = lua
                .coerce_integer(subject)?
                .ok_or_else(|| mlua::Error::runtime("bad argument #1 to 'getinfo' (function or level expected)"))?;
            if level < 0 {
                return Ok(None);
            }
            lua.inspect_stack(level as usize, |frame| -> mlua::Result<Table> {
                let info = lua.create_table()?;
                let flags = options.as_deref().unwrap_or("nSl");
                if flags.contains('S') {
                    let source = frame.source();
                    info.set("what", source.what)?;
                    info.set("source", source.source.as_deref().unwrap_or("?"))?;
                    info.set("short_src", source.short_src.as_deref().unwrap_or("?"))?;
                    info.set("linedefined", source.line_defined.map_or(-1, |v| v as i64))?;
                    info.set("lastlinedefined", source.last_line_defined.map_or(-1, |v| v as i64))?;
                }
                if flags.contains('l') {
                    info.set("currentline", frame.current_line().map_or(-1, |v| v as i64))?;
                }
                if flags.contains('n') {
                    let names = frame.names();
                    info.set("name", names.name.as_deref())?;
                    info.set("namewhat", names.name_what.unwrap_or(""))?;
                }
                Ok(info)
            })
            .transpose()
        })?,
    )?;
    // Respect __metatable protections even when called via debug.
    debug.set("getmetatable", lua.globals().get::<Function>("getmetatable")?)?;
    expose_module(lua, "debug", debug)?;
    let files = lua.create_table()?;
    // Mudlet's application icon resource maps to the local desktop icon.
    files.set(
        ":/icons/mudlet.png",
        lua.create_string(include_bytes!("../../../desktop/icons/icon.png"))?,
    )?;
    files.set(":/mudlet-lua/LuaGlobal.lua", crate::script_io::unzip::GLOBAL)?;
    lua.globals().set("luaGlobalPath", ":/mudlet-lua")?;
    lua.globals().set("nativeLuaGlobalPath", ":/mudlet-lua")?;
    let (own, saved) = saved::install(lua, &files)?;
    // Resolve logical paths without changing the process working directory.
    let join = lua.create_function(|_, (base, path): (Option<String>, String)| {
        let Some(base) = base else {
            return Ok(mud_core::script_path(path.as_ref()));
        };
        let joined = Path::new(&base).join(path);
        let mut result = PathBuf::new();
        for part in joined.components() {
            if part == std::path::Component::ParentDir {
                result.pop();
            } else {
                result.push(part);
            }
        }
        Ok(mud_core::script_path(&result))
    })?;
    let resolve: Function = lua
        .load(include_str!("packages/filesystem.lua"))
        .set_name("=package filesystem")
        .call((files.clone(), join, own.clone()))?;
    expose_module(lua, "zip", crate::script_io::unzip::install(lua, resolve.clone())?)?;
    let reader: Function = lua
        .load(include_str!("packages/reader.lua"))
        .set_name("=package reader")
        .call(())?;
    let imports = lua.create_table()?;
    let compile = lua.create_function(|lua, (source, path): (mlua::LuaString, String)| {
        match lua
            .load(&*source.as_bytes())
            .set_name(format!("@{path}"))
            .set_mode(ChunkMode::Text)
            .into_function()
        {
            Ok(chunk) => Ok((Some(chunk), None)),
            Err(error) => Ok((None, Some(error.to_string()))),
        }
    })?;
    lua.load(
        r#"
        local files, compile, imports, resolve, own, saved, reader = ...
        local home = getMudletHomeDir() .. "/"
        if not home:find("[;?]") then package.path = package.path .. ";" .. home .. "?.lua" end
        local info = debug.getinfo
        local function owner()
            -- The first non-C caller after this helper and the searcher is
            -- the requesting Lua chunk. Do not search unrelated packages.
            for level = 3, 12 do
                local frame = info(level, "S")
                if not frame then break end
                if frame.what == "Lua" or frame.what == "main" then
                    local path = frame.source:match("^@(.+)")
                    if not path then return end
                    if path:sub(1, #home) == home then path = path:sub(#home + 1) end
                    return path:match("^([^/]+)/")
                end
            end
        end
        local function mounted(path, name)
            local data = files[path]
            if saved[path] then
                local file = io.open(path, "rb")
                if file then data = file:read("*a"); file:close() end
            end
            if not data then return end
            local chunk, err = compile(data, path)
            if not chunk then error(err, 2) end
            imports[path] = imports[path] or {}
            imports[path][name] = true
            return chunk
        end
        local function search(base, name)
            return mounted(base .. ".lua", name) or mounted(base .. "/init.lua", name)
        end
        -- Preloads retain priority. Try explicit Lua paths pointing into
        -- the mount, then profile-qualified and package-relative imports.
        table.insert(package.loaders, 2, function(name)
            local relative = name:gsub("%.", "/")
            for template in package.path:gmatch("[^;]+") do
                if template:sub(1, #home) == home then
                    local path = template:gsub("%?", function() return relative end)
                    local chunk = mounted(path, name)
                    if chunk then return chunk end
                end
            end
            local chunk = search(home .. relative, name)
            if chunk then return chunk end
            local folder = owner()
            if folder then return search(home .. folder .. "/" .. relative, name) end
        end)
        local diskLoad, diskDo, diskOpen = loadfile, dofile, io.open
        -- Packaged files have normal Lua read/seek semantics.
        function io.open(path, mode)
            path = resolve(path)
            if not files[path] then return diskOpen(path, mode or "r") end
            if mode and mode ~= "r" and mode ~= "rb" then
                if not mode:find("^[wa]") and not mode:find("+", 1, true) then return nil, "invalid mode" end
                local ok, err = own(path)
                if not ok then return nil, err end
                return diskOpen(path, mode)
            end
            local data = files[path]
            if type(data) ~= "function" then return reader(#data, function() return data end) end
            return reader(data(path, false), function() return data(path, true) end)
        end
        local diskLines = io.lines
        function io.lines(path)
            if not path then return diskLines() end
            path = resolve(path)
            if not files[path] and path:sub(1,2) ~= ":/" then return diskLines(path) end
            local handle = assert(io.open(path))
            return function()
                if not handle then return end
                local line, err = handle:read("*l")
                if line then return line end
                handle:close()
                handle = nil
                if err then error(err, 2) end
            end
        end
        function loadfile(path)
            path = resolve(path)
            if files[path] then
                if type(files[path]) == "function" then return nil, "cannot load an image as Lua" end
                local chunk, err = compile(files[path], path)
                if chunk then return chunk end
                return nil, err
            end
            if path and path:sub(1,2) == ":/" then return nil, "resource not found" end
            return diskLoad(path)
        end
        function dofile(path)
            path = resolve(path)
            if not files[path] and (not path or path:sub(1,2) ~= ":/") then return diskDo(path) end
            local chunk, err = loadfile(path)
            if not chunk then error(err, 2) end
            return chunk()
        end
    "#,
    )
    .call::<()>((files.clone(), compile, imports.clone(), resolve, own, saved, reader))?;
    lua.set_named_registry_value(mud_lua::profile::PACKAGE_IMPORTS, imports)?;
    lua.set_named_registry_value(MOUNT, &files)?;
    Ok(files)
}

// Only explicitly trusted startup archives populate this private table.
// Keep the tables in Lua upvalues so the Rust callback owns no Lua handles.
fn bundled_loader(
    session: &Session,
    files: &Table,
    allowed: &Allowed,
    downloads: &crate::downloads::Downloads,
    art: &crate::art::Art,
) -> mlua::Result<Table> {
    let lua = &session.lua;
    let bundles = lua.create_table()?;
    lua.set_named_registry_value(mud_lua::profile::PACKAGE_BUNDLES, bundles.clone())?;
    let records = session.profile.packages.clone();
    let state = session.profile.automation.clone();
    let staged = downloads.staged();
    let pins = allowed.clone();
    let approved = lua.create_function(move |_, path: String| Ok(pins.contains(&path) && !staged(&path)))?;
    let allowed = allowed.clone();
    let art = art.clone();
    let windows = std::rc::Rc::downgrade(&session.profile.windows);
    let install_bundle = lua.create_function(
        move |lua, (files, path, bytes): (Table, String, Option<mlua::LuaString>)| {
            if records.borrow().saving {
                return Ok((false, Some("profile save is in progress".to_owned())));
            }
            let package = match bytes {
                Some(bytes) => Package::from_bytes(&bytes.as_bytes()).map_err(mlua::Error::external)?,
                None => allowed.open(&path)?,
            };
            let name = package.name.clone();
            let installed = || records.borrow().installed.iter().any(|p| p.name == name);
            if installed() || records.borrow().modules.contains_key(&name) {
                return Ok((false, Some(format!("duplicate package {name}"))));
            }
            // Before its scripts run, as they may draw at once.
            art.mount(&package);
            if let Some(windows) = windows.upgrade() {
                windows.borrow_mut().add_fonts(art.fonts(|fonts| fonts.families(&name)));
            }
            if let Err(error) = install(lua, &records, &state, &files, package, Path::new(&path)) {
                art.unmount(&name);
                records.borrow_mut().detach(lua, &name)?;
                state.borrow_mut().remove_package_scripts(lua, &name);
                return Ok((false, Some(error.to_string())));
            }
            if installed() {
                Ok((true, None))
            } else {
                art.unmount(&name);
                Ok((false, Some(format!("package {name} was removed during startup"))))
            }
        },
    )?;
    lua.load(
        r#"
        local files, bundles, loadBundle, approved = ...
        local asset, busy = installPackage, false
        local pcall, tostring = pcall, tostring
        function installPackage(path)
            local bytes = bundles[path]
            if not bytes and not approved(path) then
                if asset then return asset(path) end
                return false, "expected a bundled package or a file approved with --allow-package-install"
            end
            if busy then return false, "recursive package install" end
            busy = true
            local ok, result, reason = pcall(loadBundle, files, path, bytes)
            busy = false
            if not ok then return false, tostring(result) end
            return result, reason
        end
    "#,
    )
    .call::<()>((files.clone(), bundles.clone(), install_bundle, approved))?;
    Ok(bundles)
}

/// Installs the startup packages, from the pinned list if there is one.
pub fn load(
    session: &Session,
    paths: &[PathBuf],
    list: Option<&Path>,
    allowed: &Allowed,
    downloads: &mut super::downloads::Downloads,
    art: &crate::art::Art,
) -> Result<()> {
    if let Some(list) = list {
        let pinned = crate::package_list::resolve(list, paths)?;
        return load_packages(session, pinned.into_iter().map(Ok), allowed, downloads, art);
    }
    let archives = paths.iter().map(|path| {
        let package = crate::package_list::read_local(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok((path.clone(), package))
    });
    load_packages(session, archives, allowed, downloads, art)
}

pub(crate) fn load_packages(
    session: &Session,
    archives: impl ExactSizeIterator<Item = Result<(PathBuf, Package)>>,
    allowed: &Allowed,
    downloads: &mut super::downloads::Downloads,
    art: &crate::art::Art,
) -> Result<()> {
    let windows = std::rc::Rc::downgrade(&session.profile.windows);
    session.lua.set_app_data(saved::Output(windows));
    let files = mount(&session.lua)?;
    let standalone = archives.len() == 0 && allowed.is_empty();
    let bundles = if standalone {
        let lua = &session.lua;
        if lua.globals().raw_get::<mlua::Value>("installPackage")?.is_nil() {
            lua.globals().set(
                "installPackage",
                lua.create_function(|_, _: String| {
                    Ok((false, "use --allow-package-install PATH to authorize a local package"))
                })?,
            )?;
        }
        None
    } else {
        Some(bundled_loader(session, &files, allowed, downloads, art)?)
    };
    // Host::installPackage rejects empty paths before reading or authorizing a file.
    session
        .lua
        .load(
            r#"
        local install = installPackage
        function installPackage(path)
            if path == "" then return nil, "no package file was actually given" end
            return install(path)
        end
    "#,
        )
        .exec()?;
    let Some(bundles) = bundles else { return Ok(()) };
    for archive in archives {
        let (path, package) = archive?;
        if let Some(index) = package.files.get("asset-manifest.json") {
            downloads.register(session, index)?;
            art.register(index)?;
        }
        art.mount(&package);
        let families = art.fonts(|fonts| fonts.families(&package.name));
        session.profile.windows.borrow_mut().add_fonts(families);
        let home: String = session.lua.globals().get::<Function>("getMudletHomeDir")?.call(())?;
        for (file, data) in &package.files {
            if file.ends_with(".mpackage") {
                bundles.raw_set(
                    format!("{home}/{}/{file}", package.name),
                    session.lua.create_string(data)?,
                )?;
            }
        }
        install(
            &session.lua,
            &session.profile.packages,
            &session.profile.automation,
            &files,
            package,
            &path,
        )?;
    }
    Ok(())
}

fn install(
    lua: &Lua,
    records: &RefCell<Packages>,
    state: &mud_lua::automation::SharedAutomation,
    files: &Table,
    package: Package,
    path: &Path,
) -> Result<()> {
    let prepared = Prepared::new(lua, package)?;
    activate(lua, records, state, files, prepared, path, None)
}

/// Compile in a throwaway VM. No package or profile code runs during review.
pub(crate) fn check(package: Package) -> Result<()> {
    if let Some(index) = package.files.get("asset-manifest.json") {
        crate::assets::Manifest::parse(index)?;
    }
    Prepared::new(&mud_lua::script_lua(false)?, package)?;
    Ok(())
}

struct Prepared {
    package: Package,
    actions: automation::Actions,
    scripts: Vec<Function>,
    buttons: Vec<Option<Function>>,
}
impl Prepared {
    fn new(lua: &Lua, mut package: Package) -> Result<Self> {
        let actions = automation::Actions::compile(lua, &mut package)?;
        let compile = |name: &str, code: &str| {
            lua.load(code)
                .set_name(format!("@{}/{}", package.name, name))
                .set_mode(ChunkMode::Text)
                .into_function()
        };
        let scripts = package
            .scripts
            .iter()
            .map(|s| compile(&s.name, &s.code))
            .collect::<mlua::Result<_>>()?;
        let buttons = package
            .buttons
            .iter()
            .map(|b| {
                // A bar's own script never runs.
                (b.parent.is_some() && !b.code.is_empty())
                    .then(|| compile(&b.name, &b.code))
                    .transpose()
            })
            .collect::<mlua::Result<_>>()?;
        Ok(Self {
            package,
            actions,
            scripts,
            buttons,
        })
    }
}

fn activate(
    lua: &Lua,
    records: &RefCell<Packages>,
    state: &mud_lua::automation::SharedAutomation,
    files: &Table,
    prepared: Prepared,
    path: &Path,
    module_priority: Option<i32>,
) -> Result<()> {
    let globals = lua.globals();
    let Prepared {
        package,
        actions,
        scripts,
        buttons,
    } = prepared;
    let name = package.name;
    for reason in package.skipped {
        eprintln!("{}: skipped {}", name.escape_debug(), reason.escape_debug());
    }
    let installed = || {
        let records = records.borrow();
        if module_priority.is_some() {
            records.modules.contains_key(&name)
        } else {
            records.installed.iter().any(|p| p.name == name)
        }
    };
    if records.borrow().installed.iter().any(|p| p.name == name) || records.borrow().modules.contains_key(&name) {
        return Err(format!("duplicate package {name}").into());
    }
    let home: String = globals.get::<Function>("getMudletHomeDir")?.call(())?;
    // Trusted scripts also generate files (e.g. SVGs) beside package resources.
    let directory = Path::new(&home).join(&name);
    if directory.is_symlink() {
        return Err(format!("package directory is a symlink: {}", directory.display()).into());
    }
    // A folder that cannot be read may hold the player's files.
    let new = match std::fs::read_dir(&directory) {
        Ok(mut entries) => entries.next().is_none(),
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    };
    std::fs::create_dir_all(directory)?;
    if let Some(folders) = records.borrow().folders.clone() {
        folders.installed(&name, path, new);
    }
    let mut resources = Vec::new();
    // One reader per archive. Keeping keys in the ordinary mount table
    // preserves directory enumeration and uninstall semantics without
    // creating thousands of Lua strings containing image data.
    if let Some(images) = package.lazy {
        let prefix = format!("{home}/{name}/");
        let source = images.clone();
        let read = lua.create_function(move |lua, (key, content): (String, bool)| {
            let file = key
                .strip_prefix(&prefix)
                .ok_or_else(|| mlua::Error::runtime("invalid package path"))?;
            if !content {
                return Ok((mlua::IntoLua::into_lua(source.file_size(file), lua)?, None));
            }
            match source.read(file) {
                Ok(data) => Ok((mlua::Value::String(lua.create_string(data)?), None)),
                Err(error) => Ok((mlua::Value::Nil, Some(error.to_string()))),
            }
        })?;
        for file in images.names() {
            let key = format!("{home}/{name}/{file}");
            files.raw_set(key.as_str(), &read)?;
            resources.push(key);
        }
    }
    let copies = saved::Saved::open(Path::new(&home));
    let saved: Table = lua.named_registry_value(mud_lua::profile::PACKAGE_SAVED)?;
    let mut info = package.info;
    // setPackageInfo writes config.lua, also for an XML file that has none.
    let config = format!("{name}/config.lua");
    let shipped = package.files.get("config.lua").map_or(&[][..], Vec::as_slice);
    if copies.replaces(Path::new(&home), &config, shipped) {
        let key = format!("{home}/{config}");
        saved.raw_set(key.as_str(), true)?;
        // The package manager keeps the details of its own packages, for one
        // exact archive.
        if !records.borrow().keeps_info(&name) {
            info.extend(folders::details(Path::new(&home), &name));
        }
    }
    if !package.files.contains_key("config.lua") {
        resources.push(format!("{home}/{config}"));
    }
    for (file, data) in package.files {
        let key = format!("{home}/{name}/{file}");
        if copies.replaces(Path::new(&home), &format!("{name}/{file}"), &data) {
            saved.raw_set(key.as_str(), true)?;
        } else {
            files.raw_set(key.as_str(), lua.create_string(data)?)?;
        }
        state.borrow_mut().package_source(&name, format!("@{key}"));
        resources.push(key);
    }
    if let Some(priority) = module_priority {
        records.borrow_mut().modules.insert(
            name.clone(),
            mud_lua::profile::Module {
                path: path.to_owned(),
                priority,
                info,
                resources,
            },
        );
    } else {
        records.borrow_mut().installed.push(mud_lua::profile::Package {
            name: name.clone(),
            info,
            resources,
        });
    }
    let startup = |callback: &dyn Fn() -> mlua::Result<()>| {
        if module_priority.is_some() {
            callback()
        } else {
            Packages::startup_callback(lua, records, state, &name, callback)
        }
    };
    let mut ids = Vec::new();
    for (button, action) in package.buttons.into_iter().zip(buttons) {
        let parent = button.parent.map(|index| ids[index]);
        let data = mud_lua::automation::buttons::Button {
            settings: mud_lua::automation::buttons::Settings {
                group: button.group,
                location: button.location,
                vertical: button.vertical,
                columns: button.columns,
                offset: button.offset,
                rotation: button.rotation,
                toggle: button.toggle,
                css: button.css,
                up: button.up,
                down: button.down,
                // Mudlet's is a file, which Mist does not load.
                icon: String::new(),
            },
            checked: button.checked,
            package: name.clone(),
        };
        let id = state
            .borrow_mut()
            .install_button(lua, parent, &button.name, data, action.as_ref())?;
        ids.push(id);
    }
    for (script, action) in package.scripts.into_iter().zip(scripts) {
        state
            .borrow_mut()
            .package_source(&name, format!("@{name}/{}", script.name));
        startup(&|| action.call::<()>(()))?;
        if !installed() {
            return Ok(());
        }
        state
            .borrow_mut()
            .install_package_script(&name, &script.name, script.code, script.events);
    }
    actions.install(lua, state, &name)?;
    let raise = globals.get::<Function>("raiseEvent")?;
    startup(&|| raise.call::<()>(("sysInstall", name.as_str())))?;
    if installed() {
        let event = if module_priority.is_some() {
            "sysLuaInstallModule"
        } else {
            "sysInstallPackage"
        };
        startup(&|| raise.call::<()>((event, name.as_str(), mud_core::script_path(path))))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    use zip::{write::SimpleFileOptions, ZipWriter};

    fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in entries {
            archive.start_file(*name, SimpleFileOptions::default()).unwrap();
            archive.write_all(bytes).unwrap();
        }
        archive.finish().unwrap().into_inner()
    }

    #[tokio::test]
    async fn empty_package_warning_precedes_authorization() {
        for (bundled, assets) in [(false, false), (true, false), (false, true)] {
            let home = tempfile::tempdir().unwrap();
            let session = Session::new("demo", home.path()).unwrap();
            let source = assets.then(|| crate::downloads::Source::Local(home.path().to_owned()));
            let mut downloads = crate::downloads::Downloads::new(&session, home.path(), source).unwrap();
            let mut paths = Vec::new();
            if bundled {
                let path = home.path().join("Check.xml");
                std::fs::write(&path, r#"<MudletPackage><ScriptPackage><Script isActive="yes"><name>init</name><script>loaded=true</script></Script></ScriptPackage></MudletPackage>"#).unwrap();
                paths.push(path);
            }
            load(
                &session,
                &paths,
                None,
                &Allowed::default(),
                &mut downloads,
                &crate::art::Art::new(home.path()),
            )
            .unwrap();
            session.lua.load(r#"
                local before = #getPackages()
                local ok, message = installPackage("")
                assert(ok == nil and message == "no package file was actually given", tostring(message))
                for _, path in ipairs({" ", "file:///unapproved", getMudletHomeDir().."/Other.xml"}) do
                    local allowed, why = installPackage(path)
                    assert(allowed == false and (why:find("--allow-package-install",1,true) or why:find("verified asset",1,true)))
                end
                assert(#getPackages() == before)
            "#).exec().unwrap();
        }
    }

    #[test]
    fn standalone_scripts_have_filesystem_handles_without_any_package() {
        let home = tempfile::tempdir().unwrap();
        let session = Session::new("demo", home.path()).unwrap();
        let mut downloads = crate::downloads::Downloads::new(&session, home.path(), None).unwrap();
        load(
            &session,
            &[],
            None,
            &Allowed::default(),
            &mut downloads,
            &crate::art::Art::new(home.path()),
        )
        .unwrap();
        session
            .lua
            .load(
                r#"
            assert(require("lfs")==lfs and lfs.chdir(getMudletHomeDir()))
            assert(require("zip")==zip)
            assert(lfs.attributes(luaGlobalPath .. "/LuaGlobal.lua", "mode")=="file")
            assert(lfs.mkdir("sub"))
            local f=assert(io.open("sub/data","w"))
            f:write("abc")
            f:close()
            local attrs={custom=true}
            assert(lfs.attributes("sub/data",attrs)==attrs and attrs.size==3 and attrs.custom)
            assert(lfs.symlinkattributes("sub/data","mode")=="file")
            local iter, handle=lfs.dir("sub")
            assert(iter()=="." and handle:next()==".." and iter()=="data")
            assert(not pcall(handle.close) and not pcall(handle.close, io.stdout))
            handle:close()
            assert(not iter() and not pcall(handle.next, handle))
            assert(lfs.touch("sub/data", 1000000, 2000000))
            assert(lfs.attributes("sub/data","modification")==2000000)
            assert(lfs.attributes("sub/data","access")==1000000)
            assert(lfs.touch("sub/data", 3000000))
            assert(lfs.attributes("sub/data","modification")==3000000)
            assert(not lfs.touch("sub/missing") and not lfs.touch("sub/data", -1))
            assert(not lfs.rmdir("sub") and not lfs.rmdir("sub/data"))
            assert(os.remove("sub/data") and lfs.rmdir("sub"))
        "#,
            )
            .exec()
            .unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("missing", home.path().join("pointer")).unwrap();
            session
                .lua
                .load(
                    r#"
                assert(not lfs.attributes("pointer"))
                local link=lfs.symlinkattributes("pointer")
                assert(link.mode=="link" and link.target=="missing")
            "#,
                )
                .exec()
                .unwrap();
        }
    }

    #[test]
    fn lazy_images_are_readable_without_extraction() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("Charts.mpackage");
        let png = b"\x89PNG\r\n\x1a\n\0test";
        std::fs::write(
            &path,
            zip(&[
                ("config.lua", b"mpackage = 'Charts'"),
                ("Charts.xml", b"<MudletPackage/>"),
                ("icons/ship.png", png),
                ("icons/bad.png", b"other"),
                ("icons/ship.glb", &crate::glb::tests::sample()),
                ("icons/bad.glb", b"not a model"),
            ]),
        )
        .unwrap();
        let package = Package::from_large(std::fs::File::open(&path).unwrap()).unwrap();
        let session = Session::new("demo", home.path()).unwrap();
        let mut downloads = crate::downloads::Downloads::new(&session, home.path(), None).unwrap();
        let art = crate::art::Art::new(home.path());
        load_packages(
            &session,
            [Ok((path, package))].into_iter(),
            &Allowed::default(),
            &mut downloads,
            &art,
        )
        .unwrap();
        let root = format!("{}/Charts/icons", home.path().display());
        assert_eq!(art.read(&format!("{root}/ship.png")).unwrap().1, png);
        assert!(art.read(&format!("{root}/bad.png")).is_err());
        assert_eq!(
            art.read(&format!("{root}/ship.glb")).unwrap(),
            (crate::glb::MIME, crate::glb::tests::sample())
        );
        assert!(art.read(&format!("{root}/bad.glb")).is_err());
        assert!(art.read(&format!("{root}/../icons/ship.png")).is_err());
        session
            .lua
            .load(
                r#"
            local dir = getMudletHomeDir() .. "/Charts/icons"
            local path = dir .. "/ship.png"
            createLabel("ship",0,0,20,20,1)
            assert(setBackgroundImage("ship",path))
            assert(setBackgroundImage("ship",(path:gsub("/",string.char(92)))))
            assert(not setBackgroundImage("ship",dir.."/absent.png"))
            assert(io.exists(path) and not io.open(path, "wb"))
            assert(lfs.attributes(path, "size") == 13 and lfs.attributes(path).size == 13)
            local found = false
            for entry in lfs.dir(dir) do if entry == "ship.png" then found = true end end
            assert(found)
            local f = assert(io.open(path, "rb"))
            assert(f:seek("set", 8) and f:read("*a") == "\000test")
            f:close()
            local out = assert(io.open(dir .. "/generated.svg", "wb"))
            out:write("<svg/>")
            out:close()
            assert(uninstallPackage("Charts") and not io.exists(path))
        "#,
            )
            .exec()
            .unwrap();
        assert!(!home.path().join("Charts/icons/ship.png").exists());
        assert_eq!(
            std::fs::read(home.path().join("Charts/icons/generated.svg")).unwrap(),
            b"<svg/>"
        );
    }

    fn mounted(home: &Path, entries: &[(&str, &[u8])]) -> Session {
        let path = home.join("Look.mpackage");
        std::fs::write(&path, zip(entries)).unwrap();
        let session = Session::new("demo", home).unwrap();
        let mut downloads = crate::downloads::Downloads::new(&session, home, None).unwrap();
        let art = crate::art::Art::new(home);
        load(&session, &[path], None, &Allowed::default(), &mut downloads, &art).unwrap();
        session
    }

    const LOOK_XML: &[u8] = br#"<MudletPackage><ScriptPackage><Script isActive="yes"><name>start</name>
        <script>base = getMudletHomeDir() .. "/Look/"
            function read(name)
                local file = assert(io.open(base .. name, "rb"))
                local text = file:read("*a"); file:close(); return text
            end
            function write(name, mode, text)
                local file = assert(io.open(base .. name, mode))
                assert(file:write(text)); file:close()
            end</script></Script></ScriptPackage></MudletPackage>"#;

    // Opening thousands of images for their size must not unpack each one. An
    // image that cannot be unpacked shows when that happens.
    #[test]
    fn packaged_files_unpack_only_when_read() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("Look.mpackage");
        let mut data = zip(&[
            ("Look.xml", b"<MudletPackage/>"),
            ("notes.txt", b"one\ntwo\n"),
            ("good.png", b"good image"),
            ("bad.png", b"bad image"),
        ]);
        let central = data.windows(4).rposition(|w| w == b"PK\x01\x02").unwrap();
        data[central + 16] ^= 1;
        std::fs::write(&path, data).unwrap();
        let package = Package::from_reviewed(std::fs::File::open(&path).unwrap()).unwrap();
        let session = Session::new("demo", home.path()).unwrap();
        let mut downloads = crate::downloads::Downloads::new(&session, home.path(), None).unwrap();
        let art = crate::art::Art::new(home.path());
        load_packages(
            &session,
            [Ok((path, package))].into_iter(),
            &Allowed::default(),
            &mut downloads,
            &art,
        )
        .unwrap();
        session
            .lua
            .load(
                r#"
            local base = getMudletHomeDir() .. "/Look/"
            local bad = assert(io.open(base .. "bad.png", "rb"))
            assert(io.type(bad) == "file" and bad:seek("end") == 9 and bad:seek() == 9)
            assert(bad:seek("set", 0) == 0)
            local data, err = bad:read("*a")
            assert(data == nil and type(err) == "string")
            assert(bad:close() and io.type(bad) == "closed file")
            assert(not pcall(bad.read, bad) and not pcall(bad.seek, bad))

            local good = assert(io.open(base .. "good.png", "rb"))
            assert(good:seek("end", -5) == 5 and good:read("*a") == "image")
            assert(good:seek("set", 0) == 0 and good:read(4) == "good" and good:seek() == 4)
            assert(io.close(good) and io.type(good) == "closed file")

            local notes = assert(io.open(base .. "notes.txt"))
            assert(select(2, notes:seek("set", -1)) and notes:seek() == 0)
            local lines = {}
            for line in notes:lines() do lines[#lines + 1] = line end
            assert(table.concat(lines, ",") == "one,two")
            notes:close()
            assert(io.type("text") == nil)
        "#,
            )
            .exec()
            .unwrap();
    }

    #[test]
    fn packages_can_save_over_files_they_ship() {
        let home = tempfile::tempdir().unwrap();
        let entries: &[(&str, &[u8])] = &[
            ("Look.xml", LOOK_XML),
            ("custom/theme.json", b"dark"),
            ("custom/log.txt", b"one"),
            ("custom/edit.txt", b"abc"),
            ("custom/swap.txt", b"old"),
            ("custom/gone.txt", b"shipped"),
            ("custom/other.txt", b"untouched"),
            ("prefs.lua", b"return 1"),
            ("icon.svg", b"<svg></svg>"),
        ];
        // Not written through Mist, so it must not replace the shipped file.
        std::fs::create_dir_all(home.path().join("Look/custom")).unwrap();
        std::fs::write(home.path().join("Look/custom/other.txt"), "stray").unwrap();
        let session = mounted(home.path(), entries);
        let run = |session: &Session, code: &str| session.lua.load(code).exec().unwrap();
        run(
            &session,
            r#"
            write("custom/theme.json", "w", "light"); assert(read("custom/theme.json") == "light")
            assert(lfs.attributes(base .. "custom/theme.json", "size") == 5)
            write("custom/log.txt", "a", " two"); assert(read("custom/log.txt") == "one two")
            write("custom/edit.txt", "r+", "X"); assert(read("custom/edit.txt") == "Xbc")
            write("custom/swap.tmp", "wb", "new")
            -- Windows does not rename over a file.
            if package.config:sub(1, 1) == "\\" then assert(os.remove(base .. "custom/swap.txt")) end
            assert(os.rename(base .. "custom/swap.tmp", base .. "custom/swap.txt"))
            assert(read("custom/swap.txt") == "new")
            assert(os.remove(base .. "custom/gone.txt"))
            assert(not io.open(base .. "custom/gone.txt") and not io.exists(base .. "custom/gone.txt"))
            write("prefs.lua", "w", "return 2")
            assert(dofile(base .. "prefs.lua") == 2 and require("Look.prefs") == 2)
            local seen = {}
            for name in lfs.dir(base .. "custom") do assert(not seen[name], name); seen[name] = true end
            assert(seen["theme.json"] and seen["other.txt"] and not seen["gone.txt"])
            assert(read("custom/other.txt") == "untouched")
            for _, name in ipairs({"icon.svg"}) do
                local file, err = io.open(base .. name, "w")
                assert(not file and err:find("read%-only"))
                assert(not os.remove(base .. name) and read(name):find("svg"))
            end
            local file, err = io.open(":/mudlet-lua/LuaGlobal.lua", "w")
            assert(not file and err:find("read%-only"))
        "#,
        );
        drop(session);

        let session = mounted(home.path(), entries);
        run(
            &session,
            r#"
            assert(read("custom/theme.json") == "light" and read("custom/log.txt") == "one two")
            assert(read("custom/swap.txt") == "new" and require("Look.prefs") == 2)
            assert(read("custom/gone.txt") == "shipped" and read("custom/other.txt") == "untouched")
            assert(uninstallPackage("Look") and not package.loaded["Look.prefs"])
        "#,
        );
        drop(session);

        // A new version of a shipped file wins over a copy of the old one.
        let mut updated = entries.to_vec();
        updated[1].1 = b"blue";
        let session = mounted(home.path(), &updated);
        run(
            &session,
            r#"assert(read("custom/theme.json") == "blue" and read("custom/log.txt") == "one two")
            local file = assert(io.open(base .. "custom/theme.json", "a")); file:write("!"); file:close()
            assert(read("custom/theme.json") == "blue!")
            local text = table.concat(getLines(0, getLineCount() + 1), " ")
            assert(text:find("was renamed to", 1, true), text)"#,
        );
        // The player's settings from the older version are still there.
        let kept = format!("Look/custom/theme.before-{}.json", crate::backups::today());
        assert_eq!(std::fs::read(home.path().join(kept)).unwrap(), b"light");
    }

    #[test]
    fn a_failed_copy_leaves_the_shipped_file_in_place() {
        let home = tempfile::tempdir().unwrap();
        std::fs::write(home.path().join(".mist-package-files.json"), "not json").unwrap();
        let session = mounted(home.path(), &[("Look.xml", LOOK_XML), ("theme.json", b"dark")]);
        session
            .lua
            .load(
                r#"
            local file, err = io.open(base .. "theme.json", "w")
            assert(not file and type(err) == "string")
            assert(read("theme.json") == "dark")
        "#,
            )
            .exec()
            .unwrap();
        assert!(!home.path().join("Look/theme.json").exists());
    }

    #[test]
    fn require_mounted_lua_and_evict_only_its_imports_on_removal() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("Charts.mpackage");
        let xml = br#"<MudletPackage><ScriptPackage>
          <Script isActive="yes"><name>start</name>
            <script>
                chart = require("Charts.lib"); assert(chart == require("Charts.lib"))
                local old = package.path
                package.path = getMudletHomeDir() .. "/Charts/vendor/?.lua;" .. old
                assert(require("formatting") == "custom")
                package.path = old
                assert(require("cargo") == "Tea")
            </script>
          </Script></ScriptPackage></MudletPackage>"#;
        std::fs::write(
            &path,
            zip(&[
                ("Charts.xml", xml),
                ("lib.lua", b"assert(debug.getinfo(1).source:match('/Charts/lib.lua$')); return {name=..., detail=require('Charts.deck')}"),
                ("deck/init.lua", b"return 'north'"),
                ("vendor/formatting.lua", b"return 'custom'"),
                ("cargo/init.lua", b"return require('cargo.items')"),
                ("cargo/items.lua", b"return 'Tea'"),
                ("private.lua", b"error('should not reach this file')"),
            ]),
        )
        .unwrap();
        let session = Session::new("demo", home.path()).unwrap();
        let mut downloads = crate::downloads::Downloads::new(&session, home.path(), None).unwrap();
        let art = crate::art::Art::new(home.path());
        load(&session, &[path], None, &Allowed::default(), &mut downloads, &art).unwrap();
        session
            .lua
            .load(
                r#"
            assert(chart.name == 'Charts.lib' and chart.detail == 'north')
            assert(require("lfs") == lfs and require("debug") == debug)
            local clock = require("system.core")
            local started = clock.monotime()
            assert(clock.sleep(0.001) and clock.monotime() > started)
            assert(math.abs(clock.gettime() - os.time()) < 5)
            assert(not pcall(clock.sleep, -1))
            assert(type(lfs.currentdir()) == "string")
            assert(debug.getmetatable(setmetatable({}, {__metatable="locked"})) == "locked")
            assert(not debug.getregistry and not debug.getlocal and not debug.getupvalue)
            assert(debug.getinfo(1, "Sf").func == nil and not debug.getinfo(9999))
            assert(debug.getinfo(1, "l").currentline > 0 and debug.getinfo(1, "l").source == nil)
            local two = 2
            local function given()
                return two
            end
            local about = debug.getinfo(given)
            assert(about.func == given and about.nups == 1 and about.currentline == -1)
            assert(about.what == "Lua" and about.lastlinedefined == about.linedefined + 2)
            assert(about.source == debug.getinfo(1, "S").source and about.short_src == debug.getinfo(1, "S").short_src)
            assert(about.name == nil and about.namewhat == "")
            assert(debug.getinfo(given, "S").func == nil and debug.getinfo(given, "l").source == nil)
            local native = debug.getinfo(print, "S")
            assert(native.what == "C" and native.linedefined == -1)
            assert(debug.getinfo("1", "l").currentline > 0)
            for _, wrong in ipairs({{}, "x", true}) do
                local fine, why = pcall(debug.getinfo, wrong)
                assert(not fine and tostring(why):find("function or level expected"))
            end
            assert(not pcall(debug.getinfo))
            local ok, err = pcall(require, 'private')
            assert(not ok and err:find("not found"))
            package.loaded["Charts.other"] = 123
            assert(uninstallPackage("Charts"))
            assert(not package.loaded["Charts.lib"] and not package.loaded["Charts.deck"])
            assert(package.loaded["Charts.other"] == 123)
            assert(not package.loaded.cargo and not package.loaded["cargo.items"] and not package.loaded.formatting)
            assert(not pcall(require, "Charts.lib"))
        "#,
            )
            .exec()
            .unwrap();
    }

    #[test]
    fn package_working_directory_is_session_local_and_tracks_mount_changes() {
        let original = std::env::current_dir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let session = Session::new("demo", home.path()).unwrap();
        let files = mount(&session.lua).unwrap();
        let base = home.path().to_string_lossy().replace('\\', "/");
        files.set(format!("{base}/charts/sub/room.lua"), "return 42").unwrap();
        files.set(format!("{base}/charts/notes"), "archive").unwrap();
        std::fs::create_dir(home.path().join("charts")).unwrap();
        std::fs::write(home.path().join("charts/notes"), "disk").unwrap();
        std::fs::File::create(home.path().join("charts/backup.json"))
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000))
            .unwrap();
        session
            .lua
            .load(
                r#"
            local home = ...
            assert(lfs.chdir(home .. "/charts/"))
            assert(lfs.attributes("notes", "size") == 7)
            assert(lfs.symlinkattributes("notes",{}).size == 7)
            assert(not lfs.rmdir("sub") and not os.rename("sub","gone"))
            local iter, handle=lfs.dir("sub")
            assert(iter())
            assert(not pcall(handle.close) and not pcall(handle.close, io.stdout))
            handle:close()
            assert(not iter())
            assert(not lfs.chdir("notes") and not lfs.chdir("missing"))
            assert(lfs.currentdir() == home .. "/charts")
            local lines = io.lines("notes")
            assert(lines() == "archive" and lines() == nil)
            local children = {}
            for entry in lfs.dir(".") do
                assert(not children[entry])
                children[entry] = true
            end
            assert(children.sub and children.notes and children["."] and children[".."])
            assert(lfs.chdir("sub") and io.exists("./room.lua"))
            assert(dofile("room.lua") == 42 and assert(loadfile("../sub/room.lua"))() == 42)
            assert(lfs.chdir("..") and lfs.mkdir("saved"))
            local f = assert(io.open("saved/log", "w")); f:write("ok"); f:close()
            assert(os.rename("saved/log", "saved/new"))
            local updated = lfs.attributes("backup.json", "modification")
            assert(updated == 1700000000 and updated == lfs.attributes("backup.json").modification)
            assert(io.exists("saved/new") and os.remove("saved/new"))
        "#,
            )
            .call::<()>(base.clone())
            .unwrap();
        files.raw_remove(format!("{base}/charts/notes")).unwrap();
        session
            .lua
            .load("assert(lfs.attributes('notes','size') == 4)")
            .exec()
            .unwrap();
        assert_eq!(original, std::env::current_dir().unwrap());
        assert!(home.path().join("charts/saved").is_dir());
    }

    #[test]
    fn xml_buttons_toggle_then_uninstall() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("Controls.mpackage");
        let xml = br#"<MudletPackage><ActionPackage><ActionGroup isActive="yes"><name>Travel</name>
          <ActionGroup isActive="no"><name>Disabled</name><Action><name>Ignored</name><script>bad lua!</script></Action></ActionGroup>
          <ActionGroup><name>Party</name><commandButtonDown>wrong</commandButtonDown>
          <ActionGroup><name>Orders</name>
          <Action isActive="yes" isPushButton="yes"><name>Follow</name>
            <commandButtonDown>follow</commandButtonDown><commandButtonUp>stop</commandButtonUp>
            <script>pressed=getButtonState()</script>
          </Action></ActionGroup></ActionGroup></ActionGroup></ActionPackage></MudletPackage>"#;
        std::fs::write(&path, zip(&[("Controls.xml", xml)])).unwrap();
        let mut s = Session::new("demo", home.path()).unwrap();
        let mut downloads = crate::downloads::Downloads::new(&s, home.path(), None).unwrap();
        let art = crate::art::Art::new(home.path());
        load(&s, &[path], None, &Allowed::default(), &mut downloads, &art).unwrap();
        s.connect("example.invalid", 4000);
        let id: i32 = s
            .lua
            .load(
                r#"
            assert(exists("Ignored","button")==0)
            local leaf=findItems("Follow","button")[1]
            local parents=ancestors(leaf,"button")
            assert(#parents==3 and parents[1].node=="group" and parents[1].name=="Orders")
            assert(parents[2].name=="Party" and parents[3].name=="Travel")
            return leaf
        "#,
            )
            .eval()
            .unwrap();
        let group: i32 = s.lua.load("return findItems('Party','button')[1]").eval().unwrap();
        assert!(!mud_lua::automation::buttons::activate(&s.lua, &s.profile.automation, group).unwrap());
        assert_eq!(s.profile.automation.borrow().button_views().len(), 4);
        s.lua.load("hideToolBar('Travel')").exec().unwrap();
        assert!(s.profile.automation.borrow().button_views().is_empty());
        assert!(!mud_lua::automation::buttons::activate(&s.lua, &s.profile.automation, id).unwrap());
        s.lua.load("showToolBar('Travel')").exec().unwrap();
        assert!(mud_lua::automation::buttons::activate(&s.lua, &s.profile.automation, id).unwrap());
        s.lua
            .load("assert(pressed==2 and getButtonState('Follow') and not setButtonState('Follow',true))")
            .exec()
            .unwrap();
        assert!(mud_lua::automation::buttons::activate(&s.lua, &s.profile.automation, id).unwrap());
        assert_eq!(s.take_output(), b"follow\r\nstop\r\n");
        s.lua
            .load("assert(pressed==1 and uninstallPackage('Controls'))")
            .exec()
            .unwrap();
        assert!(!mud_lua::automation::buttons::activate(&s.lua, &s.profile.automation, id).unwrap());
    }

    #[test]
    fn named_package_scripts_gate_xml_handlers_and_leave_on_uninstall() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("Scripts.mpackage");
        let xml = br#"<MudletPackage><ScriptPackage>
          <Script isActive="yes"><name>observe</name>
            <script>hits=0; function observe(event,n) hits=hits+n end</script>
            <eventHandlerList><string>tick</string></eventHandlerList>
          </Script>
        </ScriptPackage></MudletPackage>"#;
        std::fs::write(&path, zip(&[("Scripts.xml", xml)])).unwrap();
        let session = Session::new("demo", home.path()).unwrap();
        let mut downloads = crate::downloads::Downloads::new(&session, home.path(), None).unwrap();
        let art = crate::art::Art::new(home.path());
        load(&session, &[path], None, &Allowed::default(), &mut downloads, &art).unwrap();
        session
            .lua
            .load(
                r#"
            assert(exists("observe","script")==1 and getScript("observe"):find("hits"))
            raiseEvent("tick",3)
            assert(hits==3 and disableScript("observe"))
            raiseEvent("tick",1)
            assert(hits==3 and enableScript("observe"))
            setScript("observe","function observe(event,n) hits=hits+2*n end")
            raiseEvent("tick",2)
            assert(hits==7)
            assert(uninstallPackage("Scripts"))
            raiseEvent("tick",1)
            assert(hits==7 and exists("observe","script")==0)
        "#,
            )
            .exec()
            .unwrap();
        let bytes = session.profile.automation.borrow().export_named().unwrap();
        assert!(!String::from_utf8(bytes).unwrap().contains("observe"));
    }

    #[test]
    fn script_and_trigger_folders_initialize_in_order_and_gate_descendants() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("Guild.mpackage");
        let xml = br#"<MudletPackage><ScriptPackage>
          <ScriptGroup isActive="yes"><name>Guild</name><script>
            guild = {}
            function Guild(_, value) guild.event = value end
          </script><eventHandlerList><string>guildEvent</string></eventHandlerList>
            <Script isActive="yes"><name>Child</name><script>guild.count = 0</script></Script>
            <ScriptGroup isActive="no"><script>error('inactive group')</script></ScriptGroup>
          </ScriptGroup>
        </ScriptPackage><TriggerPackage>
          <TriggerGroup isActive="yes" isFilterTrigger="yes"><name>Channel</name>
            <regexCodeList><string>^Guild: (.+)$</string></regexCodeList>
            <regexCodePropertyList><integer>1</integer></regexCodePropertyList>
            <Trigger isActive="yes" isColorTrigger="yes"><name>Greeting</name>
              <regexCodeList><string>hello</string></regexCodeList>
              <regexCodePropertyList><integer>3</integer></regexCodePropertyList>
              <script>guild.count = guild.count + 1</script>
            </Trigger>
          </TriggerGroup>
          <TriggerGroup isActive="yes"><name>Bad</name>
            <regexCodeList><string>never</string></regexCodeList>
            <Trigger isActive="yes"><name>Blocked</name>
              <regexCodeList><string>hello</string></regexCodeList>
              <regexCodePropertyList><integer>3</integer></regexCodePropertyList>
              <script>guild.count = 999</script>
            </Trigger>
          </TriggerGroup>
        </TriggerPackage></MudletPackage>"#;
        std::fs::write(&path, zip(&[("Guild.xml", xml)])).unwrap();
        let mut session = Session::new("demo", home.path()).unwrap();
        let mut downloads = crate::downloads::Downloads::new(&session, home.path(), None).unwrap();
        let art = crate::art::Art::new(home.path());
        load(&session, &[path], None, &Allowed::default(), &mut downloads, &art).unwrap();
        session.connect("local", 23);
        session.receive(b"hello\nGuild: hello\n").unwrap();
        session
            .lua
            .load(
                r#"
            raiseEvent("guildEvent", 42)
            assert(guild.event == 42 and guild.count == 1)
            assert(exists("Blocked", "trigger") == 0)
            local parent = ancestors(findItems("Greeting","trigger")[1],"trigger")[1]
            assert(parent.name == "Channel" and parent.node == "group", parent.node)
            assert(disableTrigger("Channel"))
        "#,
            )
            .exec()
            .unwrap();
        session.receive(b"Guild: hello\n").unwrap();
        session.lua.load("assert(guild.count == 1)").exec().unwrap();
    }

    #[test]
    fn xml_sound_triggers_use_profile_media_and_keep_actions_when_a_clip_is_missing() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("Bells.mpackage");
        let media = home.path().join("media/alerts");
        std::fs::create_dir_all(&media).unwrap();
        std::fs::write(media.join("bell.wav"), b"RIFF....WAVE").unwrap();
        let xml = br#"<MudletPackage><TriggerPackage>
          <Trigger isActive="yes" isSoundTrigger="yes"><name>Ready</name>
            <regexCodeList><string>ready</string></regexCodeList>
            <regexCodePropertyList><integer>3</integer></regexCodePropertyList>
            <mSoundFile>alerts\bell.wav</mSoundFile><script>heard = #getPlayingSounds()</script>
          </Trigger>
          <Trigger isActive="yes" isSoundTrigger="yes"><name>Missing</name>
            <regexCodeList><string>missing</string></regexCodeList>
            <regexCodePropertyList><integer>3</integer></regexCodePropertyList>
            <mSoundFile>/missing/bell.wav</mSoundFile><script>missing = true</script>
          </Trigger>
        </TriggerPackage></MudletPackage>"#;
        std::fs::write(&path, zip(&[("Bells.xml", xml)])).unwrap();
        let mut session = Session::new("demo", home.path()).unwrap();
        session.profile.automation.borrow_mut().media.home = Some(home.path().to_owned());
        let mut downloads = crate::downloads::Downloads::new(&session, home.path(), None).unwrap();
        let art = crate::art::Art::new(home.path());
        load(&session, &[path], None, &Allowed::default(), &mut downloads, &art).unwrap();
        session.connect("local", 23);
        session.receive(b"ready\nmissing\n").unwrap();
        session
            .lua
            .load(
                r#"
            assert(heard == 1 and missing and #getPlayingSounds() == 1)
            assert(getPlayingSounds()[1].volume == 100)
            assert(uninstallPackage("Bells") and stopSounds())
        "#,
            )
            .exec()
            .unwrap();
        session.receive(b"ready\n").unwrap();
        session.lua.load("assert(#getPlayingSounds() == 0)").exec().unwrap();
    }

    #[test]
    fn colourizers_paint_nested_subgroups_and_each_multiline_row() {
        use mud_core::Color;
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("paint.mpackage");
        let xml = br#"<MudletPackage><TriggerPackage>
          <Trigger isActive="yes" isFilterTrigger="yes"><name>Channel</name>
            <regexCodeList><string>^Chat: (.+)$</string></regexCodeList>
            <regexCodePropertyList><integer>1</integer></regexCodePropertyList>
            <Trigger isActive="yes" isColorizerTrigger="yes" isPerlSlashGOption="yes"><name>Mark</name>
              <mFgColor>#12ab56</mFgColor><mBgColor>transparent</mBgColor>
              <regexCodeList><string>:(x+)</string></regexCodeList>
              <regexCodePropertyList><integer>1</integer></regexCodePropertyList>
            </Trigger>
          </Trigger>
          <Trigger isActive="yes" isMultiline="yes" isColorizerTrigger="yes"><name>Multi</name>
            <conditonLineDelta>1</conditonLineDelta>
            <mFgColor>transparent</mFgColor><mBgColor>#abcdef</mBgColor>
            <regexCodeList><string>two three</string><string>done</string></regexCodeList>
            <regexCodePropertyList><integer>0</integer><integer>3</integer></regexCodePropertyList>
          </Trigger></TriggerPackage></MudletPackage>"#;
        std::fs::write(&path, zip(&[("Paint.xml", xml)])).unwrap();
        let mut session = Session::new("demo", home.path()).unwrap();
        let mut downloads = crate::downloads::Downloads::new(&session, home.path(), None).unwrap();
        let art = crate::art::Art::new(home.path());
        load(&session, &[path], None, &Allowed::default(), &mut downloads, &art).unwrap();
        session.connect("local", 23);
        session.receive("\x1b[44mChat: 😀:xx :x\x1b[0m\n".as_bytes()).unwrap();
        {
            let mut windows = session.profile.windows.borrow_mut();
            let cells = &windows.main.buffer.lines[0].format;
            let fg = Color::rgb(0x12, 0xab, 0x56);
            for (i, cell) in cells.iter().enumerate() {
                assert_eq!(cell.fg == fg, matches!(i, 9 | 10 | 13), "column {i}");
                assert_eq!(cell.bg, windows.main.buffer.palette.ansi[4]);
            }
            windows.main.buffer.wrap_at = 5;
        }
        session.receive(b"one two three\n").unwrap();
        let bg = Color::rgb(0xab, 0xcd, 0xef);
        {
            let windows = session.profile.windows.borrow();
            let rows = &windows.main.buffer.lines;
            assert_ne!(rows[1].format[0].bg, bg);
            assert!(rows[2].format.iter().chain(&rows[3].format).all(|c| c.bg == bg));
        }
        session.receive(b"done\n").unwrap();
        assert_eq!(session.profile.windows.borrow().main.buffer.lines[4].format[0].bg, bg);
        let saved = session.profile.automation.borrow().export_named().unwrap();
        assert!(!String::from_utf8(saved).unwrap().contains("Mark"));
    }

    #[test]
    fn colour_filters_feed_each_run_and_multiline_retains_the_first_line() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("colors.mpackage");
        let xml = br#"<MudletPackage><TriggerPackage>
        <Trigger isActive="yes" isColorTrigger="yes" isFilterTrigger="yes"><name>Red</name>
          <regexCodeList><string>FG4BG-2</string></regexCodeList>
          <regexCodePropertyList><integer>6</integer></regexCodePropertyList>
          <Trigger isActive="yes"><name>Words</name>
            <regexCodeList><string>^.+$</string></regexCodeList>
            <regexCodePropertyList><integer>1</integer></regexCodePropertyList>
            <script>send(matches[1],false)</script>
          </Trigger>
        </Trigger>
        <Trigger isActive="yes" isMultiline="yes"><name>Sequence</name><conditonLineDelta>1</conditonLineDelta>
          <regexCodeList><string>ANSI_COLORS_F{1}_B{DEFAULT}</string><string>done</string></regexCodeList>
          <regexCodePropertyList><integer>6</integer><integer>3</integer></regexCodePropertyList>
          <script>send(table.concat(multimatches[1],"-"),false)</script>
        </Trigger></TriggerPackage></MudletPackage>"#;
        std::fs::write(&path, zip(&[("Colors.xml", xml)])).unwrap();
        let mut session = Session::new("demo", home.path()).unwrap();
        let mut downloads = crate::downloads::Downloads::new(&session, home.path(), None).unwrap();
        let art = crate::art::Art::new(home.path());
        load(&session, &[path], None, &Allowed::default(), &mut downloads, &art).unwrap();
        session.connect("local", 23);
        session
            .receive(b"\x1b[31mone\x1b[0m and \x1b[31mtwo\x1b[0m\ndone\n")
            .unwrap();
        assert_eq!(session.take_output(), b"one\r\ntwo\r\none-two\r\n");
        assert!(session.profile.automation.borrow().errors.is_empty());
    }

    #[test]
    fn lua_conditions_short_circuit_and_add_empty_multiline_rows() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("watch.mpackage");
        let xml = br#"<MudletPackage><TriggerPackage>
        <Trigger isActive="yes"><name>Watch</name>
          <regexCodeList>
            <string>start</string>
            <string><![CDATA[
              calls = (calls or 0) + 1
              if getCurrentLine() == "error" then error("broken predicate") end
              if getCurrentLine() == "stop" then disableTrigger("Watch") return true end
              if getCurrentLine() == "ready" then send("check",false) return 0 end
              return false
            ]]></string>
            <string>error</string>
          </regexCodeList>
          <regexCodePropertyList><integer>3</integer><integer>4</integer><integer>3</integer></regexCodePropertyList>
          <mCommand>hit</mCommand>
        </Trigger>
        <Trigger isActive="yes" isMultiline="yes"><name>Chain</name><conditonLineDelta>2</conditonLineDelta>
          <regexCodeList><string>^start$</string><string>return getCurrentLine() == 'ready'</string></regexCodeList>
          <regexCodePropertyList><integer>1</integer><integer>4</integer></regexCodePropertyList>
          <script>assert(#multimatches[2]==0); send(multimatches[1][1],false)</script>
        </Trigger></TriggerPackage></MudletPackage>"#;
        std::fs::write(&path, zip(&[("Watch.xml", xml)])).unwrap();
        let mut session = Session::new("demo", home.path()).unwrap();
        let mut downloads = crate::downloads::Downloads::new(&session, home.path(), None).unwrap();
        let art = crate::art::Art::new(home.path());
        load(&session, &[path], None, &Allowed::default(), &mut downloads, &art).unwrap();
        session.connect("local", 23);
        session.receive(b"start\nmiss\nready\n").unwrap();
        assert_eq!(session.take_output(), b"hit\r\ncheck\r\nhit\r\nstart\r\n");
        session.lua.load("assert(calls==2)").exec().unwrap();
        assert!(session.profile.automation.borrow().errors.is_empty());
        session.receive(b"error\nstop\nready\n").unwrap();
        assert_eq!(session.take_output(), b"hit\r\n");
        let state = session.profile.automation.borrow();
        assert_eq!(state.errors.len(), 1);
        assert!(state.errors[0].contains("broken predicate"));
    }

    #[test]
    fn invalid_lua_condition_prevents_package_startup() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("bad.mpackage");
        let xml = br#"<MudletPackage><ScriptPackage>
          <Script isActive="yes"><name>Init</name><script>started=true</script></Script>
        </ScriptPackage><TriggerPackage>
          <Trigger isActive="yes"><name>Watch</name>
          <regexCodeList><string>return (</string></regexCodeList>
          <regexCodePropertyList><integer>4</integer></regexCodePropertyList>
          </Trigger></TriggerPackage></MudletPackage>"#;
        std::fs::write(&path, zip(&[("Bad.xml", xml)])).unwrap();
        let session = Session::new("demo", home.path()).unwrap();
        let mut downloads = crate::downloads::Downloads::new(&session, home.path(), None).unwrap();
        let art = crate::art::Art::new(home.path());
        let err = load(&session, &[path], None, &Allowed::default(), &mut downloads, &art).unwrap_err();
        assert!(err.to_string().contains("Watch condition 1"), "{err}");
        session.lua.load("assert(not started)").exec().unwrap();
    }

    #[test]
    fn delayed_colour_filter_tracks_utf16_positions_and_rejects_deleted_rows() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("track.mpackage");
        let xml = br#"<MudletPackage><TriggerPackage>
          <Trigger isActive="yes" isMultiline="yes" isFilterTrigger="yes"><name>Track</name>
            <conditonLineDelta>2</conditonLineDelta>
            <regexCodeList><string>^Track (.+)$</string><string>done</string></regexCodeList>
            <regexCodePropertyList><integer>1</integer><integer>3</integer></regexCodePropertyList>
            <Trigger isActive="yes" isColorTrigger="yes" isFilterTrigger="yes"><name>Red</name>
              <regexCodeList><string>FG4BG-2</string></regexCodeList>
              <regexCodePropertyList><integer>6</integer></regexCodePropertyList>
              <Trigger isActive="yes" isColorizerTrigger="yes"><name>Mark</name>
                <mFgColor>#12ab56</mFgColor><mBgColor>transparent</mBgColor>
                <regexCodeList><string>:(.+)$</string></regexCodeList>
                <regexCodePropertyList><integer>1</integer></regexCodePropertyList>
                <script>send(matches[2]..selectCaptureGroup(2),false)</script>
              </Trigger>
            </Trigger>
          </Trigger>
        </TriggerPackage></MudletPackage>"#;
        std::fs::write(&path, zip(&[("Track.xml", xml)])).unwrap();
        let mut session = Session::new("demo", home.path()).unwrap();
        let mut downloads = crate::downloads::Downloads::new(&session, home.path(), None).unwrap();
        let art = crate::art::Art::new(home.path());
        load(&session, &[path], None, &Allowed::default(), &mut downloads, &art).unwrap();
        session.connect("local", 23);
        session
            .receive("Track 😀 \x1b[31m:wolf\x1b[0m\nTrack 😀 \x1b[31m:bear\x1b[0m\n".as_bytes())
            .unwrap();
        assert!(session.take_output().is_empty());
        assert!(session.profile.windows.borrow_mut().main.buffer.delete_line(0));
        session.receive(b"done\n").unwrap();
        assert!(session.profile.automation.borrow().errors.is_empty());
        assert_eq!(session.take_output(), b"wolf0\r\nbear1\r\n");
        let windows = session.profile.windows.borrow();
        let (start, end) = windows.main.selected();
        assert_eq!((start.y, start.x, end.x), (0, 10, 14));
        let green = mud_core::Color::rgb(0x12, 0xab, 0x56);
        for (i, cell) in windows.main.buffer.lines[0].format.iter().enumerate() {
            assert_eq!(cell.fg == green, i >= 10);
        }
        assert!(windows.main.buffer.lines[1].format.iter().all(|cell| cell.fg != green));
    }

    #[test]
    fn multiline_filter_waits_for_spacer_and_stays_open_for_the_next_line() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("watch.mpackage");
        let xml = br#"<MudletPackage><TriggerPackage>
        <Trigger isActive="yes" isMultiline="yes" isFilterTrigger="yes">
          <name>Watch</name><conditonLineDelta>2</conditonLineDelta><mStayOpen>1</mStayOpen>
          <regexCodeList><string>^Track (.+)$</string><string>2</string><string>^End$</string></regexCodeList>
          <regexCodePropertyList><integer>1</integer><integer>5</integer><integer>1</integer></regexCodePropertyList>
          <script>assert(#multimatches[2]==0 and multimatches[3][1]=='End')</script>
          <Trigger isActive="yes"><name>Wolf</name><mCommand>follow</mCommand>
            <regexCodeList><string>wolf</string></regexCodeList>
            <regexCodePropertyList><integer>3</integer></regexCodePropertyList>
          </Trigger>
        </Trigger></TriggerPackage></MudletPackage>"#;
        std::fs::write(&path, zip(&[("Watch.xml", xml)])).unwrap();
        let mut session = Session::new("demo", home.path()).unwrap();
        let mut downloads = crate::downloads::Downloads::new(&session, home.path(), None).unwrap();
        let art = crate::art::Art::new(home.path());
        load(&session, &[path], None, &Allowed::default(), &mut downloads, &art).unwrap();
        session.connect("local", 23);
        session.receive(b"Track wolf\nEnd\n").unwrap();
        assert!(session.take_output().is_empty());
        session.receive(b"End\n").unwrap();
        assert_eq!(session.take_output(), b"follow\r\n");
        session.receive(b"wolf\nwolf\n").unwrap();
        assert_eq!(session.take_output(), b"follow\r\n");
        assert!(session.profile.automation.borrow().errors.is_empty());
    }

    #[test]
    fn multiline_conditions_survive_line_breaks_but_not_disable_or_disconnect() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("travel.mpackage");
        let xml = br#"<MudletPackage><TriggerPackage>
        <TriggerGroup isActive="yes"><name>Travel</name>
        <Trigger isActive="yes" isMultiline="yes"><name>Follow</name>
        <conditonLineDelta>2</conditonLineDelta>
        <regexCodeList><string>^Track (.+)$</string><string>^Heading (.+)$</string></regexCodeList>
        <regexCodePropertyList><integer>1</integer><integer>1</integer></regexCodePropertyList>
        <script>send(multimatches[1][2].." "..multimatches[2][2], false)</script>
        </Trigger></TriggerGroup></TriggerPackage></MudletPackage>"#;
        std::fs::write(&path, zip(&[("Travel.xml", xml)])).unwrap();
        let mut session = Session::new("demo", home.path()).unwrap();
        let mut downloads = crate::downloads::Downloads::new(&session, home.path(), None).unwrap();
        let art = crate::art::Art::new(home.path());
        load(&session, &[path], None, &Allowed::default(), &mut downloads, &art).unwrap();
        session.connect("local", 23);
        session.receive(b"Track fox\nTrack wolf\nHeading east\n").unwrap();
        assert_eq!(session.take_output(), b"fox east\r\nwolf east\r\n");
        session.receive(b"Track mouse\n").unwrap();
        session
            .lua
            .load("disableTrigger('Travel');enableTrigger('Travel')")
            .exec()
            .unwrap();
        session.receive(b"Heading west\nTrack bear\n").unwrap();
        assert!(session.take_output().is_empty());
        session.disconnect();
        session.connect("local", 23);
        session.receive(b"Heading north\n").unwrap();
        assert!(session.take_output().is_empty());
        assert!(session.profile.automation.borrow().errors.is_empty());
    }

    #[test]
    fn package_keys_install_groups_and_run_commands_before_scripts() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("keys.mpackage");
        let xml = br#"<MudletPackage><KeyPackage>
            <KeyGroup isActive="yes"><name>nav</name>
                <Key isActive="no"><name>skip</name><keyCode>70</keyCode></Key>
                <Key isActive="yes"><name>walk</name><keyCode>65</keyCode><keyModifier>33554432</keyModifier>
                  <command>north</command><script>send("look",false)</script></Key>
            </KeyGroup>
        </KeyPackage></MudletPackage>"#;
        std::fs::write(&path, zip(&[("keys.xml", xml)])).unwrap();
        let mut session = Session::new("demo", home.path()).unwrap();
        let mut downloads = crate::downloads::Downloads::new(&session, home.path(), None).unwrap();
        let art = crate::art::Art::new(home.path());
        load(&session, &[path], None, &Allowed::default(), &mut downloads, &art).unwrap();
        session.connect("example", 23);
        let state = &session.profile.automation;
        let [(id, code, mask)] = state.borrow().key_bindings()[..] else {
            panic!()
        };
        assert_eq!((code, mask), (65, 33554432));
        assert!(mud_lua::automation::dispatch_key(&session.lua, state, id, code, mask).unwrap());
        session
            .lua
            .load("assert(disableKey('nav') and not killKey('walk'))")
            .exec()
            .unwrap();
        assert!(state.borrow().key_bindings().is_empty());
        assert_eq!(session.take_output(), b"north\r\nlook\r\n");
    }

    #[test]
    fn alias_groups_are_named_permanent_and_scoped_by_package() {
        let home = tempfile::tempdir().unwrap();
        let mut paths = Vec::new();
        for name in ["First", "Second"] {
            let path = home.path().join(format!("{name}.mpackage"));
            let xml = format!(
                r#"<MudletPackage><AliasPackage>
              <AliasGroup isActive="yes"><name>{name}</name>
                <AliasGroup isActive="yes"><name>Shortcuts</name>
                  <Alias isActive="yes"><name>move</name><regex>^go (.+)$</regex>
                  <command>{name}</command><script>send(matches[2], false)</script></Alias>
                </AliasGroup>
              </AliasGroup>
            </AliasPackage></MudletPackage>"#
            );
            std::fs::write(&path, zip(&[(&format!("{name}.xml"), xml.as_bytes())])).unwrap();
            paths.push(path);
        }
        let mut session = Session::new("demo", home.path()).unwrap();
        let mut downloads = crate::downloads::Downloads::new(&session, home.path(), None).unwrap();
        let art = crate::art::Art::new(home.path());
        load(&session, &paths, None, &Allowed::default(), &mut downloads, &art).unwrap();
        session.connect("example", 23);
        session
            .lua
            .load(
                r#"
            assert(exists("Shortcuts", "alias") == 2 and exists("move", "alias") == 2)
            assert(not killAlias("move"))
            assert(disableAlias("First"))
        "#,
            )
            .exec()
            .unwrap();
        session.input("go east").unwrap();
        assert_eq!(session.take_output(), b"Second\r\neast\r\n");
        session.lua.load(r#"assert(disableAlias("Shortcuts"))"#).exec().unwrap();
        session.input("go east").unwrap();
        assert_eq!(session.take_output(), b"go east\r\n");
        session
            .lua
            .load(r#"assert(enableAlias("Shortcuts") and enableAlias("First"))"#)
            .exec()
            .unwrap();
        session.input("go west").unwrap();
        assert_eq!(session.take_output(), b"First\r\nwest\r\nSecond\r\nwest\r\n");
        session
            .lua
            .load(r#"assert(uninstallPackage("First") and exists("move","alias")==1)"#)
            .exec()
            .unwrap();
        session.input("go home").unwrap();
        assert_eq!(session.take_output(), b"Second\r\nhome\r\n");
    }

    #[tokio::test]
    async fn pinned_key_xml_normalizes_unknown_codes_without_relaxing_the_pin() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Keys.xml");
        let xml = r#"<MudletPackage><KeyPackage>
            <KeyGroup isActive="yes" isFolder="yes"><name>Group</name><keyCode>-1</keyCode>
                <Key isActive="yes"><name>Valid</name><keyCode>16777274</keyCode><keyModifier>33554432</keyModifier></Key>
            </KeyGroup>
            <Key isActive="yes"><name>High</name><keyCode>99999999</keyCode></Key>
            <Key isActive="yes"><name>Low</name><keyCode>-2</keyCode></Key>
            <Key isActive="yes"><name>Malformed</name><keyCode>abc</keyCode><keyModifier>abc</keyModifier></Key>
            <Key isActive="yes"><name>Overflow</name><keyCode>99999999999</keyCode><keyModifier>2147483648</keyModifier></Key>
        </KeyPackage></MudletPackage>"#;
        std::fs::write(&path, xml).unwrap();
        let opts = crate::parse(
            [
                "demo.invalid",
                "23",
                "--home",
                dir.path().to_str().unwrap(),
                "--allow-package-install",
                path.to_str().unwrap(),
            ]
            .into_iter()
            .map(std::ffi::OsString::from),
        )
        .unwrap()
        .unwrap();
        let relay = crate::script_io::peers::Relay::new(false);
        let game = crate::prepare(&opts, &relay, None).unwrap();
        game.session
            .lua
            .load(
                r#"
            local path, xml = ...
            local function write(bytes)
                local f = assert(io.open(path, "wb"))
                assert(f:write(bytes))
                assert(f:close())
            end
            write(xml)
            assert(installPackage(path))
            assert(getKeyCode("Group") == mudlet.key.unknown)
            assert(getKeyCode("Valid") == mudlet.key.F11)
            assert(select(2, getKeyCode("Valid")) == 33554432)
            assert(select(2, getKeyCode("Malformed")) == 0)
            assert(select(2, getKeyCode("Overflow")) == 0)
            assert(getKeyCode("High") == mudlet.key.unknown)
            assert(getKeyCode("Low") == mudlet.key.unknown)
            assert(getKeyCode("Malformed") == 0 and getKeyCode("Overflow") == 0)
            assert(uninstallPackage("Keys"))
            write(xml .. " ")
            local ok, why = installPackage(path)
            assert(not ok and why:find("SHA-256", 1, true))
        "#,
            )
            .call::<()>((path.to_str().unwrap(), xml))
            .unwrap();
    }

    #[tokio::test]
    async fn standalone_xml_packages_load_at_startup_and_from_pinned_lua_paths() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let path = home.join("Harbour.XML");
        let xml = r#"<?xml version="1.0"?>
          <!DOCTYPE MudletPackage>
          <MudletPackage><ScriptPackage><Script><name>init</name>
            <script>boots=(boots or 0)+1</script>
          </Script></ScriptPackage><AliasPackage><Alias><name>dock</name>
            <regex>^dock$</regex><command>west</command>
          </Alias></AliasPackage></MudletPackage>"#;
        std::fs::write(&path, xml).unwrap();
        inspect(&path, false).unwrap();
        let relay = crate::script_io::peers::Relay::new(false);
        let parse = |flag| {
            crate::parse(
                [
                    "demo.invalid",
                    "23",
                    "--home",
                    home.to_str().unwrap(),
                    flag,
                    path.to_str().unwrap(),
                ]
                .into_iter()
                .map(std::ffi::OsString::from),
            )
            .unwrap()
            .unwrap()
        };
        let startup = crate::prepare(&parse("--package"), &relay, None).unwrap();
        let check = r#"
            assert(boots==1 and getPackages()[1]=="Harbour" and #getModules()==0)
            assert(exists("dock","alias")==1)
            assert(uninstallPackage("Harbour"))
            assert(exists("dock","alias")==0)
        "#;
        startup.session.lua.load(check).exec().unwrap();
        let runtime = crate::prepare(&parse("--allow-package-install"), &relay, None).unwrap();
        let lua = &runtime.session.lua;
        lua.globals().set("path", path.to_str().unwrap()).unwrap();
        lua.load("assert(boots==nil); assert(installPackage(path))")
            .exec()
            .unwrap();
        lua.load(check).exec().unwrap();
        std::fs::write(&path, xml.replace("west", "east")).unwrap();
        lua.load(
            "local ok, reason=installPackage(path); assert(not ok and reason:find('SHA-256',1,true) and boots==1)",
        )
        .exec()
        .unwrap();
        std::fs::write(&path, "<MudletPackage><HostPackage/></MudletPackage>").unwrap();
        assert!(inspect(&path, false).is_err());
        assert!(crate::prepare(&parse("--package"), &relay, None).is_err());
    }

    #[tokio::test]
    async fn runtime_install_uses_explicit_launch_pins_and_cleans_up_resources() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        // Pin the exact spellings constructed by the Lua script below.
        // Path::join would introduce a backslash on Windows.
        let path = PathBuf::from(format!("{}/Tool.mpackage", home.display()));
        let broken = PathBuf::from(format!("{}/Broken.mpackage", home.display()));
        let archive = zip(&[
            (
                "Tool.xml",
                br#"<MudletPackage><ScriptPackage>
                <Script isActive="yes"><name>boot</name><script>
                  assert(not installPackage(getMudletHomeDir()..'/Tool.mpackage'))
                  toolAlias=tempAlias('^test$',function() end)
                  toolTimer=tempTimer(100,function() end,true)
                  privateManager=getNewIDManager()
                  assert(privateManager:registerTimer("test",100,function() end))
                  assert(registerNamedTimer("shared","boot",100,function() end))
                  assert(registerNamedTimer("shared","replace",100,function() end))
                  assert(registerNamedTimer("shared","stopped",100,function() end))
                  assert(stopNamedTimer("shared","stopped"))
                  assert(registerNamedEventHandler("shared","test","namedProbe",function() leaked=true end))
                  assert(registerNamedTrigger("shared","test","namedProbe",function() leaked=true end))
                  assert(registerNamedRegexTrigger("shared","regex","namedProbe",function() leaked=true end))
                  toolKey=tempKey(65,function() end)
                  registerAnonymousEventHandler('testTool',function() toolCount=toolCount+1 end)
                  registerAnonymousEventHandler('testTool','userHandler')
                  dofile(getMudletHomeDir()..'/Tool/init.lua')
                </script></Script></ScriptPackage></MudletPackage>"#,
            ),
            (
                "init.lua",
                br#"boots=(boots or 0)+1
            toolTrigger=tempTrigger("hit",function() end)
            registerAnonymousEventHandler('testTool',function()
                toolCount=toolCount+1
                nestedTimer=tempTimer(100,function() end)
            end)"#,
            ),
        ]);
        std::fs::write(&path, &archive).unwrap();
        std::fs::write(
            &broken,
            zip(&[
                (
                    "Broken.xml",
                    br#"<MudletPackage><ScriptPackage>
                <Script isActive="yes"><name>boot</name><script>
                  brokenTimer=tempTimer(100,function() end)
                  registerAnonymousEventHandler('testTool',function() error('leak') end)
                  error('boot failed')</script></Script>
                </ScriptPackage></MudletPackage>"#,
                ),
                ("unmounted.lua", b"error('not installed')"),
            ]),
        )
        .unwrap();
        let relay = crate::script_io::peers::Relay::new(false);
        let parse = |args: &[&str]| {
            crate::parse(
                ["demo.invalid", "23", "--home", home.to_str().unwrap()]
                    .iter()
                    .chain(args)
                    .map(std::ffi::OsString::from),
            )
            .unwrap()
            .unwrap()
        };
        let fresh = crate::prepare(&parse(&[]), &relay, None).unwrap();
        fresh
            .session
            .lua
            .load(
                r#"
            local ok,reason=installPackage(getMudletHomeDir()..'/Tool.mpackage')
            assert(ok==false and reason:find('allow-package-install',1,true))
        "#,
            )
            .exec()
            .unwrap();

        let options = parse(&[
            "--allow-package-install",
            path.to_str().unwrap(),
            "--allow-package-install",
            broken.to_str().unwrap(),
        ]);
        let mut app = crate::prepare(&options, &relay, None).unwrap();
        app.session.connect("demo.invalid", 23);
        app.session
            .lua
            .load(
                r#"
            home=getMudletHomeDir()
            file=home..'/Tool.mpackage'
            assert(not boots and #getPackages()==0)
            assert(not installPackage('https://example.invalid/Tool.mpackage'))
            assert(not installPackage(home..'/./Tool.mpackage'))
            assert(registerNamedTimer("shared","user",100,function() end))
            toolCount,userCount=0,0
            function userHandler() userCount=userCount+1 end
            registerAnonymousEventHandler('testTool','userHandler')
            registerAnonymousEventHandler('sysInstall',function()
                userTimer=tempTimer(100,function() end)
            end)
            assert(not installPackage(home..'/Broken.mpackage'))
            assert(brokenTimer and not killTimer(brokenTimer))
            assert(not io.exists(home..'/Broken/unmounted.lua') and #getPackages()==0)
            events={}
            registerAnonymousEventHandler('sysInstall',function(_,name) table.insert(events,name) end)
            registerAnonymousEventHandler('sysInstallPackage',function(_,name,path)
                assert(name=='Tool' and path==file)
                table.insert(events,'ready')
            end)
            tempAlias('^activate$',function() assert(installPackage(file)) end)
        "#,
            )
            .exec()
            .unwrap();
        app.session.input("activate").unwrap();
        app.session
            .lua
            .load(
                r#"
            assert(boots==1 and getPackages()[1]=='Tool')
            assert(table.concat(events,',')=='Tool,ready')
            assert(not installPackage(file))
            assert(privateManager:stopTimer("test"))
            assert(privateManager:resumeTimer("test"))
            local timer=privateManager.timers.test.handlerID
            assert(registerNamedTimer("shared","replace",100,function() end))
            assert(io.exists(home..'/Tool/init.lua'))
            assert(uninstallPackage('Tool'))
            assert(not io.exists(home..'/Tool/init.lua'))
            raiseEvent("namedProbe")
            assert(not leaked)
            assert(not privateManager:resumeTimer("test"))
            assert(not killTimer(timer))
            assert(stopNamedTimer("shared","replace"))
            assert(not resumeNamedTimer("shared","boot"))
            assert(not resumeNamedTimer("shared","stopped"))
            assert(not resumeNamedEventHandler("shared","test"))
            assert(not resumeNamedTrigger("shared","test"))
            assert(not resumeNamedTrigger("shared","regex"))
            assert(stopNamedTimer("shared","user"))
            assert(not killAlias(toolAlias))
            assert(not killTrigger(toolTrigger))
            assert(not killKey(toolKey))
            assert(not killTimer(toolTimer))
            assert(killTimer(userTimer))
            raiseEvent('testTool')
            assert(toolCount==0 and userCount==1)
            assert(installPackage(file) and boots==2)
            raiseEvent('testTool')
            assert(toolCount==2 and userCount==2)
            assert(uninstallPackage('Tool'))
            assert(nestedTimer and not killTimer(nestedTimer))
            raiseEvent('testTool')
            assert(toolCount==2 and userCount==3)
        "#,
            )
            .exec()
            .unwrap();
        assert!(app.session.profile.automation.borrow().errors.is_empty());
        std::fs::write(&path, zip(&[("Replaced.xml", b"<MudletPackage/>")])).unwrap();
        for session in [
            &app.session,
            &crate::prepare(&options, &relay, Some(&app.session)).unwrap().session,
        ] {
            session
                .lua
                .load(
                    r#"
                local ok,reason=installPackage(getMudletHomeDir()..'/Tool.mpackage')
                assert(not ok and reason:find('SHA-256 changed',1,true))
                assert(#getPackages()==0)
            "#,
                )
                .exec()
                .unwrap();
        }
        assert!(broken.is_file());
    }

    #[cfg(windows)]
    #[test]
    fn approved_paths_match_with_either_slash() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("Tool.mpackage");
        std::fs::write(&file, zip(&[("Demo.xml", b"<MudletPackage/>")])).unwrap();
        let mut allowed = Allowed::default();
        allowed.pin(file.clone()).unwrap();
        let native = file.to_str().unwrap();
        for name in [native.to_owned(), native.replace('\\', "/")] {
            assert!(allowed.contains(&name) && allowed.open(&name).is_ok(), "{name}");
        }
        assert!(!allowed.contains("Tool.mpackage"));
    }

    #[test]
    fn packaged_files_stay_reachable_after_chdir() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("Charts.mpackage");
        std::fs::write(&path, zip(&[("Charts.xml", b"<MudletPackage/>"), ("notes", b"packed")])).unwrap();
        let session = Session::new("demo", home.path()).unwrap();
        let mut downloads = crate::downloads::Downloads::new(&session, home.path(), None).unwrap();
        let art = crate::art::Art::new(home.path());
        load(&session, &[path], None, &Allowed::default(), &mut downloads, &art).unwrap();
        session
            .lua
            .load(
                r#"
                local file = getMudletHomeDir() .. "/Charts/notes"
                assert(not getMudletHomeDir():find("\\", 1, true) or package.config:sub(1, 1) == "/")
                for _ = 1, 2 do
                    local f = assert(io.open(file)); assert(f:read("*a") == "packed"); f:close()
                    assert(lfs.chdir(getMudletHomeDir()))
                end
                local temporary = assert(io.tmpfile())
                assert(temporary:write("kept") and temporary:seek("set") == 0 and temporary:read("*a") == "kept")
                temporary:close()
                "#,
            )
            .exec()
            .unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn runtime_pins_reject_links_even_when_the_bytes_match() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("original.mpackage");
        let link = tmp.path().join("linked.mpackage");
        std::fs::write(&file, zip(&[("Demo.xml", b"<MudletPackage/>")])).unwrap();
        let mut allowed = Allowed::default();
        allowed.pin(file.clone()).unwrap();
        std::fs::rename(&file, &link).unwrap();
        std::os::unix::fs::symlink(&link, &file).unwrap();
        assert!(allowed.open(file.to_str().unwrap()).is_err());
        assert!(allowed.pin(file).is_err());
    }

    #[test]
    fn self_removal_cleans_up_late_registrations_even_if_startup_fails() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("Leave.mpackage");
        let xml = br#"<MudletPackage><ScriptPackage>
          <Script isActive="yes"><name>first</name><script>
            if leave then
              assert(uninstallPackage("Leave"))
              assert(uninstallPackage("Leave"))
              late = tempTimer(60, function() end)
              registerAnonymousEventHandler("checkLeak", function() leaked=true end)
              if fail then error("startup aborted") end
            end
          </script></Script>
          <Script isActive="yes"><name>second</name><script>ran=true</script></Script>
        </ScriptPackage></MudletPackage>"#;
        std::fs::write(&path, zip(&[("Leave.xml", xml)])).unwrap();
        let mut allowed = Allowed::default();
        allowed.pin(path.clone()).unwrap();
        let session = Session::new("demo", home.path()).unwrap();
        let mut downloads = crate::downloads::Downloads::new(&session, home.path(), None).unwrap();
        let art = crate::art::Art::new(home.path());
        load(&session, &[], None, &allowed, &mut downloads, &art).unwrap();
        session.lua.globals().set("file", path.to_str().unwrap()).unwrap();
        session
            .lua
            .load(
                r#"
            local count = 0
            registerAnonymousEventHandler('sysUninstallPackage', function(_, name)
                if name == "Leave" then count = count + 1 end
            end)
            leave = true
            for i=1,2 do
                fail = i == 2
                local ok, reason = installPackage(file)
                assert(not ok and reason:find(fail and "startup aborted" or "removed during startup"))
                assert(not ran and count == i and #getPackages() == 0)
                assert(late and not killTimer(late))
                raiseEvent("checkLeak")
                assert(not leaked)
            end
            leave = false
            assert(installPackage(file) and ran)
            assert(uninstallPackage("Leave") and count == 3)
        "#,
            )
            .exec()
            .unwrap();
    }

    #[test]
    fn art_of_a_package_installed_later_is_served() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("Later.mpackage");
        let ship = crate::glb::tests::sample();
        let xml = br#"<MudletPackage><ScriptPackage><Script isActive="yes"><name>boot</name>
            <script>if fail then error("startup aborted") end</script></Script></ScriptPackage></MudletPackage>"#;
        std::fs::write(&path, zip(&[("Later.xml", xml), ("models/ship.glb", &ship)])).unwrap();
        let mut allowed = Allowed::default();
        allowed.pin(path.clone()).unwrap();
        let session = Session::new("demo", home.path()).unwrap();
        let mut downloads = crate::downloads::Downloads::new(&session, home.path(), None).unwrap();
        let art = crate::art::Art::new(home.path());
        load(&session, &[], None, &allowed, &mut downloads, &art).unwrap();
        let model = format!("{}/Later/models/ship.glb", home.path().display());
        assert!(art.read(&model).is_err());
        session.lua.globals().set("file", path.to_str().unwrap()).unwrap();
        session
            .lua
            .load("fail=true assert(not installPackage(file)) fail=false")
            .exec()
            .unwrap();
        assert!(art.read(&model).is_err(), "a failed install leaves nothing behind");
        session.lua.load("assert(installPackage(file))").exec().unwrap();
        assert_eq!(art.read(&model).unwrap(), (crate::glb::MIME, ship));
    }

    #[test]
    fn only_trusted_first_level_bundles_are_installable() {
        let home = tempfile::tempdir().unwrap();
        let child = zip(&[
            (
                "Child.xml",
                br#"<MudletPackage><ScriptPackage><Script isActive="yes"><name>boot</name><script>
                assert(not installPackage(getMudletHomeDir()..'/Parent/Child.mpackage'))
                counter=(counter or 0)+1
                dofile(getMudletHomeDir()..'/Child/init.lua')
            </script></Script></ScriptPackage></MudletPackage>"#,
            ),
            ("init.lua", b"loaded=true"),
            ("Inner.mpackage", &zip(&[("Inner.xml", b"<MudletPackage/>")])),
        ]);
        let path = home.path().join("parent.mpackage");
        std::fs::write(
            &path,
            zip(&[("Parent.xml", b"<MudletPackage/>"), ("Child.mpackage", &child)]),
        )
        .unwrap();
        std::fs::write(home.path().join("disk.mpackage"), &child).unwrap();
        let session = Session::new("demo", home.path()).unwrap();
        let mut downloads = crate::downloads::Downloads::new(&session, home.path(), None).unwrap();
        let art = crate::art::Art::new(home.path());
        load(&session, &[path], None, &Allowed::default(), &mut downloads, &art).unwrap();
        session
            .lua
            .load(
                r#"
            local home=getMudletHomeDir()
            local child=home..'/Parent/Child.mpackage'
            assert(not installPackage(home..'/disk.mpackage'))
            assert(not installPackage(home..'/Parent/./Child.mpackage'))
            assert(installPackage(child))
            assert(not installPackage(child))
            assert(not installPackage(home..'/Child/Inner.mpackage'))
            assert(loaded and counter==1 and getPackages()[2]=='Child')
            assert(uninstallPackage('Child'))
            assert(installPackage(child) and counter==2)
            assert(uninstallPackage('Parent'))
            assert(uninstallPackage('Child'))
            assert(not installPackage(child) and counter==2)
        "#,
            )
            .exec()
            .unwrap();
    }

    #[test]
    fn patterns_that_grow_when_compiled_are_refused_before_anyone_agrees() {
        let review = |kind: &str, count: usize, pattern: &str| {
            let items = if kind == "Alias" {
                format!(r#"<Alias isActive="yes"><name>a</name><regex>{pattern}</regex></Alias>"#).repeat(count)
            } else {
                format!(
                    r#"<Trigger isActive="yes"><name>a</name><regexCodeList>{}</regexCodeList><regexCodePropertyList>{}</regexCodePropertyList></Trigger>"#,
                    format!("<string>{pattern}</string>").repeat(count),
                    "<integer>1</integer>".repeat(count),
                )
            };
            let xml = format!("<MudletPackage><{kind}Package>{items}</{kind}Package></MudletPackage>");
            check(Package::from_xml("Large", xml.as_bytes()).unwrap()).map_err(|error| error.to_string())
        };
        let large = "(?:(?:(?=a)(?!b)(?&lt;=c)){0,40}){0,40}";
        for kind in ["Trigger", "Alias"] {
            review(kind, 3, large).unwrap();
            review(kind, 5000, r"^(\w+) hits (.+) with (\d+)$").unwrap();
            let error = review(kind, 1000, large).unwrap_err();
            assert!(error.contains("too large"), "{error}");
            assert!(!review(kind, 1, "(").unwrap_err().contains("too large"));
        }
    }
}
