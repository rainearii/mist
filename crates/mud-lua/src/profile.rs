// Ported from Mudlet src/TLuaInterpreter.cpp, src/Host.cpp (uninstallPackage,
// setPackageInfo) at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2013-2026 by Stephen Lyons,
// 2014-2017 by Ahmed Charles, 2016 by Eric Wallace, 2016 by Chris Leacy,
// 2016-2018 by Ian Adkins, 2017 by Chris Reid, 2022-2025 by Lecker Kebap,
// 2018 by Huadong Qi. GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

//! One profile's Lua globals and installed packages. Ported from Mudlet's
//! TLuaInterpreter.cpp, Host::uninstallPackage and Host::setPackageInfo.

mod diagnostics;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::SystemTime;

use mlua::{Function, IntoLuaMulti, Lua, MultiValue, Value};
use mud_core::map::Map;

use crate::automation::{self, Automation, SharedAutomation};
use crate::config::{self, Config, SharedConfig};
use crate::console::{self, SharedWindows, Windows};
use crate::mapper::{self, SharedMap};
use crate::{ret, warn, Args, Registrar, Ret};

pub(crate) struct DeferredMapper(pub std::rc::Weak<RefCell<Windows>>);

/// Registry table shared by the host archive mount and package removal.
pub const PACKAGE_RESOURCES: &str = "mud-client.resources";

/// Maps virtual resource paths to the Lua require keys they supplied.
pub const PACKAGE_IMPORTS: &str = "mud-client.imports";

/// Mounted paths whose copy on disk is used instead.
pub const PACKAGE_SAVED: &str = "mud-client.package-saved";
/// Approved nested archives belong only to their originating mount.
pub const PACKAGE_BUNDLES: &str = "mud-client.package-bundles";

pub fn unmount(lua: &Lua, files: &mlua::Table, paths: Vec<String>) -> mlua::Result<()> {
    let bundles: Option<mlua::Table> = lua.named_registry_value(PACKAGE_BUNDLES)?;
    let imports: Option<mlua::Table> = lua.named_registry_value(PACKAGE_IMPORTS)?;
    let saved: Option<mlua::Table> = lua.named_registry_value(PACKAGE_SAVED)?;
    let loaded: mlua::Table = lua.named_registry_value("_LOADED")?;
    for key in paths {
        files.raw_set(key.as_str(), Value::Nil)?;
        if let Some(saved) = &saved {
            saved.raw_set(key.as_str(), Value::Nil)?;
        }
        if let Some(bundles) = &bundles {
            bundles.raw_set(key.as_str(), Value::Nil)?;
        }
        if let Some(imports) = &imports {
            if let Some(keys) = imports.raw_get::<Option<mlua::Table>>(key.as_str())? {
                for pair in keys.pairs::<String, bool>() {
                    loaded.raw_set(pair?.0, Value::Nil)?;
                }
                imports.raw_set(key, Value::Nil)?;
            }
        }
    }
    Ok(())
}

/// The host supplies installed packages in load order, including their config.lua fields.
#[derive(Default, Debug)]
pub struct Package {
    pub name: String,
    pub info: BTreeMap<String, String>,
    pub resources: Vec<String>,
}

pub struct Module {
    pub path: PathBuf,
    pub priority: i32,
    pub info: BTreeMap<String, String>,
    pub resources: Vec<String>,
}

type InfoWriter = Box<dyn FnMut(&str, &str) -> Result<(), String>>;

/// The host's side of `getMudletHomeDir()/<package>`, where Mudlet unpacks.
pub trait Folders {
    /// Something was installed from `source`. `new` if that made the folder, or found it empty.
    fn installed(&self, name: &str, source: &Path, new: bool);
    /// Writes the details to the package's config.lua.
    fn describe(&self, lua: &Lua, name: &str, info: &BTreeMap<String, String>) -> Result<(), String>;
    /// A script removed the package or module. `others` are still installed.
    fn remove(&self, lua: &Lua, name: &str, others: &[String]);
}

type Forget = Rc<dyn Fn(&Lua, &str) -> Result<(), String>>;

#[derive(Default)]
pub struct Packages {
    info_writers: BTreeMap<String, InfoWriter>,
    forget: Option<Forget>,
    /// None in a replay, which leaves the profile's files alone.
    pub folders: Option<Rc<dyn Folders>>,
    pub modules: BTreeMap<String, Module>,
    pub installed: Vec<Package>,
    pub saving: bool,
    /// Successful removals in this session.
    pub removed: Vec<String>,
    removing: HashSet<String>,
    // Per package because a startup script may install a trusted child.
    starting: BTreeMap<String, bool>,
}

impl Packages {
    /// Bind host storage only for the lifetime of this installation.
    pub fn on_info_change(&mut self, name: String, write: impl FnMut(&str, &str) -> Result<(), String> + 'static) {
        self.info_writers.insert(name, Box::new(write));
    }

    pub fn keeps_info(&self, name: &str) -> bool {
        self.info_writers.contains_key(name)
    }

    /// Called before a script removes a package, so that it stays removed at the
    /// next start. An error keeps the package and is what the script gets.
    pub fn on_uninstall(&mut self, forget: impl Fn(&Lua, &str) -> Result<(), String> + 'static) {
        self.forget = Some(Rc::new(forget));
    }

    /// Keep ownership through the end of the active startup callback.
    /// Otherwise temporary actions created after uninstallPackage returns
    /// would escape cleanup. Skip all later startup steps on removal.
    pub fn startup_callback(
        lua: &Lua,
        packages: &RefCell<Self>,
        automation: &SharedAutomation,
        name: &str,
        callback: impl FnOnce() -> mlua::Result<()>,
    ) -> mlua::Result<()> {
        packages.borrow_mut().starting.insert(name.to_owned(), false);
        let result = callback();
        let remove = packages.borrow_mut().starting.remove(name);
        if remove == Some(true) {
            remove_package(lua, packages, automation, name.to_owned())?;
        }
        result
    }

    /// Every installed package and module.
    pub fn names(&self) -> Vec<String> {
        let packages = self.installed.iter().map(|p| &p.name);
        packages.chain(self.modules.keys()).cloned().collect()
    }

    /// Remove a package and just its mounted virtual files. Its folder is
    /// left to `folders`, and the trusted source archive stays on disk.
    pub fn detach(&mut self, lua: &Lua, name: &str) -> mlua::Result<()> {
        let Some(index) = self.installed.iter().position(|p| p.name == name) else {
            return Ok(());
        };
        let package = self.installed.remove(index);
        self.info_writers.remove(name);
        if !package.resources.is_empty() {
            let files: mlua::Table = lua.named_registry_value(PACKAGE_RESOURCES)?;
            unmount(lua, &files, package.resources)?;
        }
        Ok(())
    }
}

/// Shared handles keep scripts from borrowing the entire profile during callbacks.
#[derive(Clone)]
pub struct Profile {
    pub map: SharedMap,
    pub windows: SharedWindows,
    pub automation: SharedAutomation,
    pub config: SharedConfig,
    pub packages: Rc<RefCell<Packages>>,
}

impl Profile {
    pub fn new(name: impl Into<String>, home: impl Into<PathBuf>) -> Self {
        let mut map = Map::new();
        map.profile_name = name.into();
        let home = home.into();
        let mut windows = Windows::new();
        windows.widgets.layout_path = Some(home.join("window-layout.json"));
        windows.widgets.own.path = Some(home.join("own-windows.json"));
        map.profile_dir = Some(home);
        let automation = Rc::new(RefCell::new(Automation::new()));
        windows.log.home = map.profile_dir.clone();
        windows.log.profile.clone_from(&map.profile_name);
        windows.log.font.clone_from(&windows.main.font_family);
        let config = Rc::new(RefCell::new(Config::new(automation.clone())));
        let map = Rc::new(RefCell::new(map));
        config.borrow_mut().map = Rc::downgrade(&map);
        windows.log.config = Rc::downgrade(&config);
        windows.shrink_errors = Rc::downgrade(&automation);
        let windows = Rc::new(RefCell::new(windows));
        automation.borrow_mut().wire.windows = Rc::downgrade(&windows);
        Self {
            map,
            windows,
            config,
            automation,
            packages: Default::default(),
        }
    }

    /// Use for hosts without a built-in map until a script opens a widget.
    pub fn defer_mapper(&self, lua: &Lua) {
        lua.set_app_data(DeferredMapper(Rc::downgrade(&self.windows)));
    }

    /// Register once per fresh Lua state. The Lua event API wraps the native
    /// registerAnonymousEventHandler after its wildcard hook is in place.
    pub fn register(&self, lua: &Lua) -> mlua::Result<()> {
        mapper::register_with_events(lua, &self.map, Some(&self.automation))?;
        mapper::install_pump(lua, self)?;
        console::register(lua, &self.windows)?;
        crate::map_view::register(lua, &self.windows, &self.map, &self.config)?;
        automation::register(lua, &self.automation)?;
        config::register(lua, &self.config)?;
        let registrar = Registrar::new(lua)?;
        registrar.add("getProcessID", &self.packages, |lua, _, _| ret(lua, std::process::id()))?;
        diagnostics::register(&registrar, self)?;
        registrar.add_shared(
            "setAppStyleSheet",
            &Rc::new(RefCell::new(self.clone())),
            set_app_style_sheet,
        )?;
        registrar.add("getOS", &self.packages, operating_system)?;
        registrar.add("getProfileName", &self.map, |lua, map, _| {
            ret(lua, map.profile_name.as_str())
        })?;
        registrar.add("getMudletHomeDir", &self.map, |lua, map, _| {
            let home = map.profile_dir.as_deref().unwrap_or(std::path::Path::new(""));
            ret(lua, mud_core::script_path(home))
        })?;
        registrar.add("getEpoch", &self.packages, |lua, _, _| {
            let ms = match SystemTime::now().duration_since(SystemTime::UNIX_EPOCH) {
                Ok(elapsed) => elapsed.as_millis() as f64,
                Err(before) => -(before.duration().as_millis() as f64),
            };
            ret(lua, ms / 1000.0)
        })?;
        registrar.add("getPackages", &self.packages, |lua, packages, _| {
            ret(
                lua,
                lua.create_sequence_from(packages.installed.iter().map(|p| p.name.as_str()))?,
            )
        })?;
        registrar.add("getPackageInfo", &self.packages, get_package_info)?;
        registrar.add("setPackageInfo", &self.packages, set_package_info)?;
        let state = Rc::new(RefCell::new((self.packages.clone(), self.automation.clone())));
        registrar.add_shared("uninstallPackage", &state, uninstall_package)?;
        install_event_handlers(lua, &self.automation)?;
        lua.load(include_str!("stt.lua"))
            .set_name("=stt")
            .call::<()>((std::env::consts::OS, std::env::consts::ARCH))?;
        crate::json::register(lua)?;
        crate::library::register(lua, &self.automation)?;
        crate::geyser::register(lua, &self.windows)
    }
}

fn get_package_info(lua: &Lua, packages: &mut Packages, a: &Args) -> Ret {
    let name = a.string(1, "package name")?;
    let key = if a.len() > 1 {
        a.string_optional(2, "info")?
    } else {
        String::new()
    };
    let package = packages.installed.iter().find(|p| p.name == name);
    if key.is_empty() {
        let info = lua.create_table()?;
        if let Some(package) = package {
            for (key, value) in &package.info {
                info.raw_set(key.as_str(), value.as_str())?;
            }
        }
        ret(lua, info)
    } else {
        ret(lua, package.and_then(|p| p.info.get(&key)).map_or("", String::as_str))
    }
}

fn set_package_info(lua: &Lua, packages: &mut Packages, a: &Args) -> Ret {
    let name = a.string(1, "package name")?;
    let key = a.string(2, "info")?;
    let value = a.string(3, "value")?;
    let Some(package) = packages.installed.iter_mut().find(|p| p.name == name) else {
        return warn(lua, format!("package '{name}' not found"));
    };
    if key == "mpackage" && value != name {
        return warn(
            lua,
            format!("'mpackage' is the name package '{name}' is installed under and cannot be changed"),
        );
    }
    if package.info.get(&key) == Some(&value) {
        return ret(lua, true);
    }
    let mut info = package.info.clone();
    info.entry("mpackage".into()).or_insert_with(|| name.clone());
    info.insert(key.clone(), value.clone());
    if let Some(folders) = &packages.folders {
        if let Err(reason) = folders.describe(lua, &name, &info) {
            return warn(
                lua,
                format!("could not save the details of package '{name}', so nothing was changed: {reason}"),
            );
        }
    }
    if key != "mpackage" {
        if let Some(write) = packages.info_writers.get_mut(&name) {
            if let Err(reason) = write(&key, &value) {
                if let Some(folders) = &packages.folders {
                    let _ = folders.describe(lua, &name, &package.info);
                }
                return warn(lua, reason);
            }
        }
    }
    package.info = info;
    ret(lua, true)
}

// Mudlet TLuaInterpreterUI::setAppStyleSheet. A client process has one
// profile. Release all borrows before the event, which can change the sheet.
fn set_app_style_sheet(lua: &Lua, shared: &Rc<RefCell<Profile>>, a: &Args) -> Ret {
    let sheet = a.string(1, "style sheet")?;
    let tag = if a.len() > 1 {
        a.string(2, "tag")?
    } else {
        String::new()
    };
    if sheet.len() > 64 * 1024 {
        return warn(lua, "application style sheet exceeds 64 KiB");
    }
    let profile = shared.borrow().clone();
    let args = (tag, profile.map.borrow().profile_name.as_str()).into_lua_multi(lua)?;
    profile.windows.borrow_mut().app_style_sheet = sheet;
    automation::raise_event(lua, &profile.automation, "sysAppStyleSheetChange", &args);
    ret(lua, true)
}

type UninstallState = (Rc<RefCell<Packages>>, SharedAutomation);

fn uninstall_package(lua: &Lua, shared: &Rc<RefCell<UninstallState>>, a: &Args) -> Ret {
    let name = a.string(1, "package name")?;
    let (packages, automation) = shared.borrow().clone();
    let forget = {
        let packages = packages.borrow();
        if !packages.installed.iter().any(|p| p.name == name) {
            return warn(lua, format!("package '{name}' is not installed"));
        }
        if packages.saving {
            return warn(lua, "a profile save is in progress, try again once it has finished");
        }
        packages.forget.clone()
    };
    if let Some(forget) = forget {
        if let Err(reason) = forget(lua, &name) {
            return warn(lua, format!("package '{name}' was not uninstalled: {reason}"));
        }
    }
    if let Some(requested) = packages.borrow_mut().starting.get_mut(&name) {
        *requested = true;
        return ret(lua, true);
    }
    remove_package(lua, &packages, &automation, name)?;
    ret(lua, true)
}

fn remove_package(
    lua: &Lua,
    packages: &RefCell<Packages>,
    automation: &SharedAutomation,
    name: String,
) -> mlua::Result<()> {
    let args = MultiValue::from_vec(vec![Value::String(lua.create_string(&name)?)]);
    {
        let mut packages = packages.borrow_mut();
        // A handler may ask for its own package to be removed again.
        if !packages.removing.insert(name.clone()) {
            return Ok(());
        }
    }
    if !name.is_empty() {
        automation::raise_event(lua, automation, "sysUninstall", &args);
        automation::raise_event(lua, automation, "sysUninstallPackage", &args);
    }
    let (folders, others) = {
        let mut packages = packages.borrow_mut();
        automation.borrow_mut().remove_package_scripts(lua, &name);
        packages.removing.remove(&name);
        packages.detach(lua, &name)?;
        if !name.is_empty() {
            packages.removed.push(name.clone());
        }
        (packages.folders.clone(), packages.names())
    };
    if let Some(folders) = folders {
        folders.remove(lua, &name, &others);
    }
    Ok(())
}

/// Load the self-contained event block from Other.lua. Supply only the
/// function source lookup it needs, leaving Lua's debug library disabled.
fn install_event_handlers(lua: &Lua, automation: &SharedAutomation) -> mlua::Result<()> {
    const OTHER: &str = include_str!("../vendor/mudlet-lua/lua/Other.lua");
    let source = OTHER
        .split_once("-- management things")
        .and_then(|(_, body)| body.split_once("local timeframetable = {}"))
        .map(|(body, _)| body)
        .ok_or_else(|| mlua::Error::runtime("cannot locate event handlers in Other.lua"))?;
    let getinfo = lua.create_function(|lua, function: Function| {
        let info = lua.create_table()?;
        info.raw_set("source", function.info().source)?;
        Ok(info)
    })?;
    // Tag only freshly allocated IDs. Registering a duplicate string
    // handler returns its existing ID and must not transfer ownership.
    let state = automation.clone();
    let owner = lua.create_function(move |lua, ()| {
        let state = state.try_borrow().map_err(mlua::Error::external)?;
        Ok(state.caller_package(lua))
    })?;
    let insertion = "handlerIdsToHandlers[highestHandlerId] = {";
    if !source.contains(insertion) {
        return Err(mlua::Error::runtime("cannot locate event handler allocation"));
    }
    let source = source.replacen(insertion, &format!("{insertion} owner = packageOwner(),"), 1);
    let source = source
        .trim_end()
        .strip_suffix("end")
        .ok_or_else(|| mlua::Error::runtime("unterminated event block"))?;
    let (remove, events): (Function, Function) = lua
        .load(format!(
            r#"
        local getinfo, packageOwner = ...
        local debug = {{getinfo = getinfo}}
        do{source}
        local kill, pairs, type = killAnonymousEventHandler, pairs, type
        return function(packageName)
          for id, info in pairs(handlerIdsToHandlers) do
            if info.owner == packageName then kill(id) end
          end
        end, function()
          local events, n = {{}}, 0
          for _, info in pairs(handlerIdsToHandlers) do
            if type(info.event) == "string" then
              n = n + 1
              events[n] = info.event
            end
          end
          return events
        end
        end
    "#
        ))
        .set_name("@Other.lua")
        .call((getinfo, owner))?;
    let mut state = automation.borrow_mut();
    state.remove_handlers = Some(lua.create_registry_value(remove)?);
    state.list_events = Some(lua.create_registry_value(events)?);
    Ok(())
}

fn operating_system(lua: &Lua, _: &mut Packages, _: &Args) -> Ret {
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x86 (64-bit)",
        "x86" => "x86 (32-bit)",
        "aarch64" => "arm (64-bit)",
        other => other,
    };
    match std::env::consts::OS {
        "linux" => {
            let release = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
            let field = |name: &str| {
                release
                    .lines()
                    .find_map(|line| line.strip_prefix(name))
                    .unwrap_or("unknown")
                    .trim_matches(['"', char::from(39)])
            };
            ret(lua, ("linux", field("VERSION_ID="), field("ID="), arch))
        }
        "macos" => ret(lua, ("mac", "unknown", arch)),
        other => ret(lua, (other, "unknown", arch)),
    }
}
