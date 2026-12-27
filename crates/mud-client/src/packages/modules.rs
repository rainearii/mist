//! Mudlet Host module lifecycle. Only explicit trusted local files are read.
//! Modules have separate metadata but share the package automation namespace.
use super::*;
use mud_lua::{ret, warn, Args, Registrar, Ret};
use std::{cell::Cell, io::Read, rc::Rc};

/// Inspection and installation use the same format and file restrictions.
pub(super) fn read(path: &Path) -> Result<Package> {
    let data = bytes(path)?;
    parse(path, &data)
}

pub(crate) fn bytes(path: &Path) -> Result<Vec<u8>> {
    let xml = path.extension().is_some_and(|v| v.eq_ignore_ascii_case("xml"));
    let mut data = Vec::new();
    let limit = if xml {
        16 * 1024 * 1024
    } else {
        mud_package::MAX_ARCHIVE
    };
    crate::storage::regular(path, false)?
        .take(limit + 1)
        .read_to_end(&mut data)?;
    if data.len() as u64 > limit {
        return Err("module exceeds size limit".into());
    }
    Ok(data)
}

pub(crate) fn parse(path: &Path, data: &[u8]) -> Result<Package> {
    Ok(if path.extension().is_some_and(|v| v.eq_ignore_ascii_case("xml")) {
        let name = path
            .file_stem()
            .and_then(|v| v.to_str())
            .ok_or("invalid module filename")?;
        Package::from_xml(name, data)?
    } else {
        Package::from_bytes(data)?
    })
}

/// The installed modules. Only one change can run at a time.
#[derive(Clone)]
pub struct Modules {
    records: Rc<RefCell<Packages>>,
    automation: mud_lua::automation::SharedAutomation,
    busy: Rc<Cell<bool>>,
    watches: crate::script_io::Watches,
}

impl Modules {
    fn change<T>(&self, action: impl FnOnce() -> Result<T>) -> Result<T> {
        if self.busy.replace(true) {
            return Err("recursive module change".into());
        }
        let result = action();
        self.busy.set(false);
        result
    }

    /// Refused if the file now holds a module with another name.
    pub fn reload(&self, lua: &Lua, name: &str) -> Result<()> {
        let path = self
            .records
            .borrow()
            .modules
            .get(name)
            .ok_or("module doesn't exist")?
            .path
            .clone();
        // Invalidate queued events for this version before reading the file.
        // A failed stat keeps the watch so a later replacement can recover.
        if self.watches.borrow().watching(name) {
            let _ = self.watches.borrow_mut().watch(name.to_owned(), path.clone());
        }
        self.install(lua, &path, Some(name))
    }

    pub fn install(&self, lua: &Lua, path: &Path, reload: Option<&str>) -> Result<()> {
        let path = std::path::absolute(path)?;
        self.install_from(lua, &path, reload, || read(&path))
    }

    /// Installs the copy already verified, without reading the file again.
    pub fn install_parsed(&self, lua: &Lua, path: &Path, package: Package) -> Result<()> {
        self.install_from(lua, path, None, || Ok(package))
    }

    fn install_from(
        &self,
        lua: &Lua,
        path: &Path,
        reload: Option<&str>,
        load: impl FnOnce() -> Result<Package>,
    ) -> Result<()> {
        self.change(|| {
            let package = load()?;
            let name = package.name.clone();
            if reload.is_some_and(|old| old != name) {
                return Err("module name changed on reload".into());
            }
            let priority = {
                let records = self.records.borrow();
                if records.installed.iter().any(|p| p.name == name)
                    || (reload.is_none() && records.modules.contains_key(&name))
                {
                    return Err(format!("duplicate package or module {name}").into());
                }
                records.modules.get(&name).map_or(0, |m| m.priority)
            };
            // Validate the replacement before detaching any live definitions.
            let prepared = Prepared::new(lua, package)?;
            let files = mount(lua)?;
            if reload.is_some() {
                self.remove(lua, &name, &files, true)?;
            }
            if let Err(error) = activate(
                lua,
                &self.records,
                &self.automation,
                &files,
                prepared,
                path,
                Some(priority),
            ) {
                self.watches.borrow().remove(&name);
                self.remove(lua, &name, &files, false)?;
                return Err(error);
            }
            Ok(())
        })
    }

    fn remove(&self, lua: &Lua, name: &str, files: &Table, notify: bool) -> Result<()> {
        if !self.records.borrow().modules.contains_key(name) {
            return Ok(());
        }
        if notify {
            let event = lua.globals().get::<Function>("raiseEvent")?;
            for kind in ["sysUninstall", "sysLuaUninstallModule"] {
                event.call::<()>((kind, name))?;
            }
        }
        self.automation.borrow_mut().remove_package_scripts(lua, name);
        if let Some(module) = self.records.borrow_mut().modules.remove(name) {
            mud_lua::profile::unmount(lua, files, module.resources)?;
        }
        Ok(())
    }
}

fn change(lua: &Lua, shared: &Rc<RefCell<Modules>>, a: &Args) -> Ret {
    let modules = shared.borrow().clone();
    let target = a.string(
        1,
        if a.func() == "installModule" {
            "module location"
        } else {
            "module name"
        },
    )?;
    let result = match a.func() {
        "installModule" => modules.install(lua, Path::new(&target), None),
        "reloadModule" => modules.reload(lua, &target),
        _ => {
            if !modules.records.borrow().modules.contains_key(&target) {
                return ret(lua, false);
            }
            modules.change(|| {
                modules.remove(lua, &target, &mount(lua)?, true)?;
                modules.watches.borrow().remove(&target);
                let (folders, others) = {
                    let records = modules.records.borrow();
                    (records.folders.clone(), records.names())
                };
                if let Some(folders) = folders {
                    folders.remove(lua, &target, &others);
                }
                Ok(())
            })
        }
    };
    match result {
        Ok(()) => ret(lua, true),
        Err(e) => warn(lua, e.to_string()),
    }
}

fn metadata(lua: &Lua, p: &mut Packages, a: &Args) -> Ret {
    if a.func() == "getModules" {
        return ret(lua, lua.create_sequence_from(p.modules.keys().map(String::as_str))?);
    }
    let name = a.string(1, "module name")?;
    let entry = p.modules.get_mut(&name);
    if a.func() == "getModuleInfo" {
        let key = if a.len() > 1 {
            a.string_optional(2, "info")?
        } else {
            String::new()
        };
        if !key.is_empty() {
            return ret(lua, entry.and_then(|m| m.info.get(&key)).map_or("", String::as_str));
        }
        let info = lua.create_table()?;
        if let Some(m) = entry {
            for (k, v) in &m.info {
                info.raw_set(k.as_str(), v.as_str())?;
            }
        }
        return ret(lua, info);
    }
    let Some(module) = entry else {
        return warn(lua, "module doesn't exist");
    };
    match a.func() {
        "getModulePath" => ret(lua, mud_core::script_path(&module.path)),
        "getModulePriority" => ret(lua, module.priority),
        "setModulePriority" => {
            module.priority = a.int(2, "module priority")?;
            ret(lua, ())
        }
        "setModuleInfo" => {
            let key = a.string(2, "info")?;
            let value = a.string(3, "value")?;
            if key == "mpackage" && value != name {
                return warn(lua, "module name cannot be changed");
            }
            module.info.insert(key, value);
            ret(lua, true)
        }
        _ => unreachable!(),
    }
}

fn sync(lua: &Lua, modules: &mut Modules, a: &Args) -> Ret {
    let name = a.string(1, "module name")?;
    if name.is_empty() {
        return warn(lua, "module name cannot be an empty string");
    }
    let records = modules.records.borrow();
    let Some(module) = records.modules.get(&name) else {
        return warn(lua, format!("module name '{name}' not found"));
    };
    let mut watches = modules.watches.borrow_mut();
    match a.func() {
        "getModuleSync" => return ret(lua, watches.watching(&name)),
        "enableModuleSync" if !watches.watching(&name) => {
            if let Err(err) = watches.watch(name, module.path.clone()) {
                return warn(lua, err);
            }
        }
        "disableModuleSync" => {
            watches.remove(&name);
        }
        _ => {}
    }
    ret(lua, true)
}

pub fn register(s: &Session, watches: crate::script_io::Watches) -> mlua::Result<Modules> {
    let r = Registrar::new(&s.lua)?;
    let modules = Modules {
        records: s.profile.packages.clone(),
        automation: s.profile.automation.clone(),
        busy: Default::default(),
        watches,
    };
    let shared = Rc::new(RefCell::new(modules.clone()));
    for name in ["enableModuleSync", "disableModuleSync", "getModuleSync"] {
        r.add(name, &shared, sync)?;
    }
    for name in ["installModule", "uninstallModule", "reloadModule"] {
        r.add_shared(name, &shared, change)?;
    }
    for name in [
        "getModules",
        "getModulePath",
        "getModulePriority",
        "setModulePriority",
        "getModuleInfo",
        "setModuleInfo",
    ] {
        r.add(name, &modules.records, metadata)?;
    }
    Ok(modules)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[tokio::test]
    async fn sync_tracks_replacements_and_rejects_stale_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Shared.xml");
        let xml = |v| {
            format!(
                r#"<MudletPackage><ScriptPackage><Script isActive="yes"><name>init</name>
        <script>version={v}; boots=(boots or 0)+1</script></Script></ScriptPackage></MudletPackage>"#
            )
        };
        fs::write(&path, xml(1)).unwrap();
        let s = Session::new("test", dir.path()).unwrap();
        let mut io = crate::script_io::ScriptIo::new(&s).unwrap();
        io.modules.install(&s.lua, &path, None).unwrap();
        let run = |code: &str| s.lua.load(code).exec().unwrap();
        run(r#"assert(boots==1 and getModuleSync('Shared')==false)
            assert(not enableModuleSync('unknown') and not disableModuleSync(''))
            assert(enableModuleSync('Shared') and getModuleSync('Shared'))
            assert(not removeFileWatch('Shared'))"#);
        for v in [2, 3, 4, 5] {
            let tmp = dir.path().join("tmp");
            fs::write(&tmp, if v == 2 { "invalid".to_string() } else { xml(v) }).unwrap();
            fs::rename(tmp, &path).unwrap();
            let change = tokio::time::timeout(std::time::Duration::from_secs(5), io.recv())
                .await
                .unwrap()
                .unwrap();
            if v == 4 {
                run("assert(disableModuleSync('Shared') and enableModuleSync('Shared'))");
            }
            if v == 5 {
                run("assert(reloadModule('Shared'))");
            }
            io.deliver(&s, change).unwrap();
            match v {
                2 => {
                    run("assert(boots==1 and version==1 and getModuleSync('Shared'))");
                    assert_eq!(s.profile.automation.borrow().errors.len(), 1);
                }
                3 | 4 => run("assert(boots==2 and version==3)"),
                _ => run("assert(boots==3 and version==5)"),
            }
        }
        run("local path=getModulePath('Shared'); assert(uninstallModule('Shared')); assert(installModule(path)); assert(getModuleSync('Shared')==false)");
    }

    #[tokio::test]
    async fn xml_reload_replaces_only_owned_definitions_and_validates_first() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Nav.xml");
        let xml = r#"<MudletPackage>
        <ScriptPackage><Script isActive="yes"><name>navInit</name>
          <script>assert(getModulePath("Nav")==source); assert(setModuleInfo("Nav","author","Robin")); boots=(boots or 0)+1</script>
        </Script></ScriptPackage>
        <AliasPackage><AliasGroup isActive="yes"><name>nav</name>
          <Alias isActive="yes"><name>walk</name><regex>^nav$</regex><command>north</command></Alias>
        </AliasGroup></AliasPackage>
        <TriggerPackage><Trigger isActive="yes"><name>watch</name>
          <regexCodeList><string>hi</string></regexCodeList><regexCodePropertyList><integer>0</integer></regexCodePropertyList>
          <script>seen=(seen or 0)+1</script></Trigger></TriggerPackage>
        <KeyPackage><Key isActive="yes"><name>step</name><keyCode>65</keyCode><keyModifier>0</keyModifier>
          <command>north</command></Key></KeyPackage>
        <TimerPackage><Timer isActive="yes"><name>clock</name><time>00:01:00</time><command>look</command></Timer></TimerPackage>
        </MudletPackage>"#;
        fs::write(&path, xml).unwrap();
        let mut s = Session::new("demo", dir.path()).unwrap();
        let _io = crate::script_io::ScriptIo::new(&s).unwrap();
        s.connect("local", 23);
        s.lua.globals().set("source", mud_core::script_path(&path)).unwrap();
        s.lua
            .load(
                r#"
            events={}
            for _,e in ipairs({"sysInstall","sysLuaInstallModule","sysUninstall","sysLuaUninstallModule"}) do
                registerAnonymousEventHandler(e,function(kind,name)
                    assert(name=="Nav" and getModulePath(name)==source)
                    assert(not reloadModule(name))
                    table.insert(events,kind)
                end)
            end
            assert(installModule(source))
            assert(not installModule(source))
            assert(#getPackages()==0 and getModules()[1]=="Nav")
            assert(getModuleInfo("Nav").author=="Robin" and getModuleInfo("Nav","author")=="Robin")
            assert(not setModuleInfo("Nav","mpackage","Other"))
            assert(getModulePriority("Nav")==0)
            setModulePriority("Nav",-4)
            assert(not uninstallPackage("Nav"))
            other=tempAlias("^other$",function() send("safe",false) end)
        "#,
            )
            .exec()
            .unwrap();
        fs::write(&path, xml.replace("seen=(seen or 0)+1", "if then")).unwrap();
        s.lua
            .load("assert(not reloadModule('Nav') and boots==1)")
            .exec()
            .unwrap();
        s.input("nav").unwrap();
        assert_eq!(s.take_output(), b"north\r\n");
        fs::write(&path, xml.replace("north", "south")).unwrap();
        s.lua.load(r#"
            assert(reloadModule("Nav") and boots==2 and getModulePriority("Nav")==-4)
            assert(exists("watch","trigger")==1 and exists("walk","alias")==1 and exists("clock","timer")==1 and exists("step","keybind")==1)
        "#).exec().unwrap();
        s.input("nav").unwrap();
        assert_eq!(s.take_output(), b"south\r\n");
        s.receive(b"hi\n").unwrap();
        s.lua.load(r#"
            assert(seen==1 and uninstallModule("Nav"))
            assert(not uninstallModule("Nav") and not getModulePath("Nav") and #getModules()==0)
            assert(exists("watch","trigger")==0 and exists("walk","alias")==0 and exists("clock","timer")==0 and exists("step","keybind")==0)
            assert(table.concat(events,",")==string.rep("sysInstall,sysLuaInstallModule,sysUninstall,sysLuaUninstallModule,",2):sub(1,-2))
        "#).exec().unwrap();
        s.input("other").unwrap();
        assert_eq!(s.take_output(), b"safe\r\n");
        assert!(s.profile.automation.borrow().errors.is_empty());
    }
}
