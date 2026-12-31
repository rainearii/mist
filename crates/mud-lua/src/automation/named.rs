// Ported from Mudlet src/TLuaInterpreterMudletObjects.cpp (permScript,
// setScript, getScript) at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2013-2022, 2024, 2026 by Stephen
// Lyons, 2014-2017 by Ahmed Charles, 2016 by Eric Wallace, 2016 by Chris
// Leacy, 2016-2018 by Ian Adkins, 2017 by Chris Reid, 2022-2025 by Lecker
// Kebap. GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

//! Mudlet TScript bodies run at definition time. Their active flag gates
//! event handlers, independently of globals created by the body.
use super::*;
use mlua::chunk::ChunkMode;

const SLOT: usize = Kind::Script as usize;

pub(super) struct PackageBody {
    pub(super) package: String,
    source: String,
}

impl Automation {
    pub fn install_package_script(&mut self, package: &str, name: &str, source: String, events: Vec<String>) {
        let body = PackageBody {
            package: package.into(),
            source,
        };
        let id = self.named_scripts.add(Some(name), None, false, Some(body)).unwrap();
        for event in events.into_iter().filter(|event| !event.is_empty()) {
            let ids = self.script_events.entry(event).or_default();
            if ids.last() != Some(&id) {
                ids.push(id);
            }
        }
    }

    fn action_roots(&self) -> [&[ItemId]; 4] {
        [
            self.keys.roots(),
            self.aliases.roots(),
            self.triggers.roots(),
            self.timers.store.roots(),
        ]
    }

    /// The importer only appends roots while holding exclusive access. Scripts
    /// run outside this scope so unrelated Lua-created rules stay independent.
    pub fn import_actions<T>(&mut self, name: &str, install: impl FnOnce(&mut Self) -> T) -> T {
        let start = self.action_roots().map(|ids| ids.len());
        let result = install(self);
        let roots = self.action_roots();
        let owned = std::array::from_fn(|i| roots[i][start[i]..].to_vec());
        self.package_roots.insert(name.to_owned(), owned);
        result
    }

    /// Register the exact chunk names used by the host for XML and mounted files.
    pub fn package_source(&mut self, package: &str, source: String) {
        self.package_sources.insert(source, package.to_owned());
    }

    /// Preserve the originating registration across stop/resume and restoration
    /// of an event handler after a failed replacement. User-supplied manager
    /// names are namespaces, not trustworthy package identifiers.
    pub(crate) fn load_id_manager(lua: &Lua, automation: &SharedAutomation) -> mlua::Result<()> {
        let state = automation.clone();
        let owner = lua.create_function(move |lua, ()| {
            let state = state.try_borrow().map_err(mlua::Error::external)?;
            for level in 2..16 {
                let Some(frame) = lua.inspect_stack(level, |f| f.source().source.map(|s| s.into_owned())) else {
                    break;
                };
                match frame.as_deref() {
                    Some("@IDManager.lua") => continue,
                    Some(source) => return Ok(state.package_sources.get(source).cloned()),
                    None => break,
                }
            }
            Ok(None)
        })?;
        let source = include_str!("../../vendor/mudlet-lua/lua/IDManager.lua")
            .replacen("return object", "owners[object] = owner(); return object", 1)
            .replacen("return mgr", "managers[mgr] = true; return mgr", 1)
            .replace(
                "pcall(register, object.trigger",
                "withOwner(object, register, object.trigger",
            )
            .replace(
                "pcall(register, previous.trigger",
                "withOwner(previous, register, previous.trigger",
            );
        let (current, clear): (Function, Function) = lua
            .load(format!(
                r#"
            local owner = ...
            local owners, managers = setmetatable({{}}, {{__mode='k'}}), setmetatable({{}}, {{__mode='k'}})
            local active
            local pcall, next, rawset, rawget, type = pcall, next, rawset, rawget, type
            local function withOwner(object, register, ...)
              local before = active
              active = owners[object]
              local ok, id, refusal = pcall(register, ...)
              active = before
              return ok, id, refusal
            end
            {source}
            -- Native registration cleanup kills live IDs separately. Remove
            -- only the matching records, including stopped callbacks, so
            -- another script cannot resume a removed package later.
            return function() return active end, function(packageName)
              for mgr in next, managers do
                for _, kind in next, {{"timers","events","triggers","regexTriggers"}} do
                  local entries = rawget(mgr, kind)
                  if type(entries) == "table" then
                    for name, object in next, entries do
                      if owners[object] == packageName then rawset(entries, name, nil) end
                    end
                  end
                end
              end
            end
        "#
            ))
            .set_name("@IDManager.lua")
            .call(owner)?;
        lua.set_named_registry_value("mist.named.current", current)?;
        lua.set_named_registry_value("mist.named.clear", clear)
    }

    pub(crate) fn caller_package(&self, lua: &Lua) -> Option<String> {
        if self.package_sources.is_empty() {
            return None;
        }
        // Native registrars and Other.lua both add a single wrapper.
        // Follow only IDManager's protected registration call, never walk
        // through an arbitrary user handler during package startup.
        let source = lua.inspect_stack(2, |f| f.source().source.map(|s| s.into_owned()))??;
        if source == "=[C]" && lua.inspect_stack(3, |f| f.source().source.as_deref() == Some("@IDManager.lua"))? {
            let current = lua.named_registry_value::<Function>("mist.named.current").ok()?;
            return current.call(()).ok()?;
        }
        self.package_sources.get(&source).cloned()
    }

    /// The package of the script that called the native function which is running.
    pub fn package_calling(&self, lua: &Lua) -> Option<String> {
        let source = lua.inspect_stack(1, |f| f.source().source.map(|s| s.into_owned()))??;
        self.package_sources.get(&source).cloned()
    }

    pub fn remove_package_scripts(&mut self, lua: &Lua, package: &str) {
        if let Ok(clear) = lua.named_registry_value::<Function>("mist.named.clear") {
            if let Err(e) = clear.call::<()>(package) {
                self.errors
                    .push(format!("removing named registrations for {package}: {e}"));
            }
        }
        self.package_sources.retain(|_, owner| owner != package);
        if let Some(key) = &self.remove_handlers {
            if let Err(e) = lua.registry_value::<Function>(key).and_then(|f| f.call::<()>(package)) {
                self.errors.push(format!("removing handlers for {package}: {e}"));
            }
        }
        let mut roots = self.package_roots.remove(package).unwrap_or_default();
        let kinds = [Kind::Key, Kind::Alias, Kind::Trigger, Kind::Timer];
        for (ids, kind) in roots.iter_mut().zip(kinds) {
            ids.extend(
                self.temporary_owners[kind as usize]
                    .iter()
                    .filter_map(|(&id, owner)| (owner == package).then_some(id)),
            );
        }
        let [keys, aliases, triggers, timers] = roots;
        for id in keys {
            let removed = self.keys.remove(id);
            self.free(lua, Kind::Key, &removed);
        }
        for id in aliases {
            let removed = self.aliases.remove(id);
            self.free(lua, Kind::Alias, &removed);
        }
        for id in triggers {
            let removed = self.triggers.remove(id);
            self.free(lua, Kind::Trigger, &removed);
        }
        for id in timers {
            let removed = self.timers.store.remove(id);
            self.free(lua, Kind::Timer, &removed);
        }
        for id in self.buttons.roots().to_vec() {
            if self.buttons.get(id).is_some_and(|it| it.data.package == package) {
                let removed = self.buttons.remove(id);
                self.free(lua, Kind::Button, &removed);
            }
        }
        let ids: Vec<_> = self
            .named_scripts
            .ids()
            .filter(|&id| {
                self.named_scripts
                    .get(id)
                    .unwrap()
                    .data
                    .as_ref()
                    .is_some_and(|b| b.package == package)
            })
            .collect();
        for id in ids {
            self.named_scripts.remove(id);
        }
        self.script_events.retain(|_, ids| {
            ids.retain(|id| self.named_scripts.contains(*id));
            !ids.is_empty()
        });
    }
}

/// Only bodies awaiting their first run have a registry key. Take the key
/// before running Lua so a nested enableScript cannot run the body twice.
pub fn run_saved_scripts(lua: &Lua, shared: &SharedAutomation) {
    if shared.borrow().halted() {
        return;
    }
    let mut ids: Vec<_> = shared.borrow().scripts[SLOT].keys().copied().collect();
    ids.sort_unstable();
    for id in ids {
        let key = {
            let mut s = shared.borrow_mut();
            // The rest wait for resume.
            if s.halted() {
                return;
            }
            if !s.named_scripts.is_live(id) {
                continue;
            }
            let Some(key) = s.scripts[SLOT].remove(&id) else {
                continue;
            };
            key
        };
        let origin = shared.borrow().origin(Kind::Script, id);
        if let Err(e) = stuck::call_item(lua, shared, Kind::Script, id, || {
            lua.registry_value::<Function>(&key).and_then(|f| f.call::<()>(()))
        }) {
            shared.borrow_mut().report_callback(origin, format!("script {id}: {e}"));
        }
    }
}

fn position(s: &Automation, name: &str, n: i32) -> Result<ItemId, String> {
    let index = usize::try_from(n).ok().and_then(|n| n.checked_sub(1));
    index
        .and_then(|i| s.named_scripts.named(name).into_iter().rev().nth(i))
        .ok_or_else(|| format!("script \"{name}\" at position {n} not found"))
}

pub(super) fn get(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    let name = a.string(1, "script name")?;
    let n = if a.len() > 1 { a.int(2, "script position")? } else { 1 };
    match position(s, &name, n) {
        Err(msg) => ret(lua, (-1, msg)),
        Ok(id) => {
            let body = match &s.named_scripts.get(id).unwrap().data {
                Some(package) => &package.source,
                None => &s.sources[SLOT][&id],
            };
            ret(lua, (body.as_str(), id))
        }
    }
}

fn execute(lua: &Lua, name: &str, source: &str, func: &str) -> Result<(), ApiError> {
    super::with_caller(lua, false, || {
        let script = lua
            .load(source)
            .set_mode(ChunkMode::Text)
            .set_name(format!("=Script: {name}"))
            .into_function()
            .map_err(|e| ApiError::Raise(format!("{func}: {e}")))?;
        // Catch the original object before traceback conversion can stringify
        // it as a pointer or invoke its __tostring metamethod.
        let protected: Function = lua.named_registry_value("mist.script.pcall")?;
        let (ok, value): (bool, Value) = protected.call(script)?;
        if ok {
            return Ok(());
        }
        let reason = match value {
            Value::String(s) => s.to_string_lossy(),
            Value::Error(e) => e.to_string(),
            other => format!("error object is a {}", other.type_name()),
        };
        Err(ApiError::Raise(format!("{func}: {reason}")))
    })
}

pub(super) fn create(lua: &Lua, shared: &SharedAutomation, a: &Args) -> Ret {
    let name = a.string(1, "script name")?;
    let parent = a.string(2, "script parent name")?;
    let source = a.string(3, "Lua code")?;
    let parent = if parent.is_empty() {
        None
    } else {
        let s = shared.borrow();
        let id = s.named_scripts.first_named(&parent).ok_or_else(|| {
            ApiError::Raise(format!(
                "permScript: cannot create script (parent '{parent}' not found)"
            ))
        })?;
        if s.named_scripts.get(id).unwrap().data.is_some() {
            return Err(ApiError::Raise("permScript: parent belongs to a package".into()));
        }
        Some(id)
    };
    execute(lua, &name, &source, a.func())?;
    let mut s = shared.borrow_mut();
    let id = s.named_scripts.add(Some(&name), parent, false, None).unwrap();
    s.named_scripts.get_mut(id).unwrap().enabled = false;
    s.sources[SLOT].insert(id, source);
    s.named_changed = true;
    ret(lua, id)
}

pub(super) fn set(lua: &Lua, shared: &SharedAutomation, a: &Args) -> Ret {
    let name = a.string(1, "script name")?;
    let source = a.string(2, "Lua code")?;
    let n = if a.len() > 2 { a.int(3, "script position")? } else { 1 };
    if name.is_empty() {
        return Err(ApiError::Raise("setScript: empty script name".into()));
    }
    let id = position(&shared.borrow(), &name, n).map_err(ApiError::Raise)?;
    execute(lua, &name, &source, a.func())?;
    let mut s = shared.borrow_mut();
    let item = s
        .named_scripts
        .get_mut(id)
        .ok_or_else(|| ApiError::Raise("setScript: script removed".into()))?;
    if let Some(package) = &mut item.data {
        package.source = source;
    } else {
        s.script_revision = s.script_revision.wrapping_add(1);
        s.sources[SLOT].insert(id, source);
        s.scripts[SLOT].remove(&id);
        s.named_changed = true;
    }
    ret(lua, id)
}

pub(super) fn toggle(lua: &Lua, shared: &SharedAutomation, a: &Args) -> Ret {
    let name = a.string(1, "script name")?;
    let enable = a.func() == "enableScript";
    let mut s = shared.borrow_mut();
    let ids = s.named_scripts.set_enabled_by_name(&name, enable);
    if ids.is_empty() {
        return warn(lua, format!("script '{name}' not found"));
    }
    s.named_changed |= ids.iter().any(|id| s.sources[SLOT].contains_key(id));
    drop(s);
    if enable {
        run_saved_scripts(lua, shared);
    }
    ret(lua, true)
}
