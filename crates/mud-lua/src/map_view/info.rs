//! Map information contributors, corresponding to MapInfoContributorManager.
use super::*;
use crate::profile::Profile;
use mlua::{Function, RegistryKey, Value};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

struct Entry {
    name: String,
    enabled: Cell<bool>,
    callback: Option<RegistryKey>,
    errors: RefCell<Vec<String>>,
}

#[derive(Default)]
pub(crate) struct Contributors(Vec<Rc<Entry>>);

impl Contributors {
    pub(crate) fn set_enabled(&self, name: &str, enabled: bool) -> bool {
        let Some(entry) = self.0.iter().find(|entry| entry.name == name) else {
            return false;
        };
        entry.enabled.set(enabled);
        true
    }

    fn register(&mut self, name: String, callback: Option<RegistryKey>) {
        let enabled = self
            .0
            .iter()
            .find(|e| e.name == name)
            .map_or(callback.is_none() && name == "Short", |e| e.enabled.get());
        self.0.retain(|e| e.name != name);
        self.0.push(Rc::new(Entry {
            name,
            enabled: Cell::new(enabled),
            callback,
            errors: RefCell::default(),
        }));
    }
}

pub(super) fn register(registrar: &Registrar<'_>, windows: &SharedWindows) -> mlua::Result<()> {
    for name in ["Short", "Full"] {
        windows.borrow_mut().contributors.register(name.to_owned(), None);
    }
    for name in [
        "registerMapInfo",
        "killMapInfo",
        "enableMapInfo",
        "disableMapInfo",
        "getMapInfo",
    ] {
        registrar.add(name, windows, manage)?;
    }
    Ok(())
}

fn manage(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let items = &mut w.contributors;
    if a.func() == "getMapInfo" {
        let table = lua.create_table()?;
        for entry in &items.0 {
            table.raw_set(entry.name.as_str(), entry.enabled.get())?;
        }
        return ret(lua, table);
    }
    let name = a.string(1, "label")?;
    if a.func() == "registerMapInfo" {
        let Some(Value::Function(callback)) = a.get(2) else {
            return Err(a.type_error(2, "callback", "function", false));
        };
        items.register(name, Some(lua.create_registry_value(callback.clone())?));
    } else if a.func() == "killMapInfo" {
        let Some(index) = items.0.iter().position(|e| e.name == name) else {
            return warn(lua, format!("map info '{name}' does not exist"));
        };
        items.0.remove(index);
    } else if !items.set_enabled(&name, a.func() == "enableMapInfo") {
        return warn(lua, format!("map info '{name}' does not exist"));
    }
    ret(lua, true)
}

#[derive(serde::Serialize)]
pub struct InfoLine {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub color: Option<String>,
}

type Reply = (Option<String>, bool, bool, Value, Value, Value);

impl Profile {
    /// Evaluate once per shared graphical frame, before borrowing the UI or
    /// automation for serialization. A callback can change its own registry.
    pub fn map_info_lines(&self, lua: &Lua) -> Vec<InfoLine> {
        let (keys, args, short, full) = {
            let map = self.map.borrow();
            let mut w = self.windows.borrow_mut();
            w.sync_map_view(&map);
            let Some(player) = map.player_room.and_then(|id| map.rooms.room(id)) else {
                return Vec::new();
            };
            let room = w
                .map_selection_center(&map)
                .and_then(|id| map.rooms.room(id))
                .unwrap_or(player);
            let area = map.rooms.area_names().get(&room.area()).map_or("", String::as_str);
            let name = if room.name.is_empty() || room.name == room.id().to_string() {
                room.id().to_string()
            } else {
                format!("{} / {}", room.name, room.id())
            };
            let short = format!("{name} ({area})");
            let mut full = format!(
                "{area} ({})\n{name} [{}, {}, {}]",
                room.area(),
                room.x(),
                room.y(),
                room.z()
            );
            if let Some(bounds) = map.rooms.area(room.area()) {
                use std::fmt::Write;
                // Area spans use screen coordinates. Lua and map overlays
                // report north-positive room coordinates instead.
                let _ = write!(
                    full,
                    "\nX {}..{}  Y {}..{}  Z {}..{}",
                    bounds.min_x, bounds.max_x, -bounds.max_y, -bounds.min_y, bounds.min_z, bounds.max_z,
                );
            }
            let keys: Vec<_> = w.contributors.0.iter().map(|e| e.name.clone()).collect();
            (
                keys,
                (room.id(), w.map_selection.len(), room.area(), player.area()),
                short,
                full,
            )
        };
        let mut lines = Vec::new();
        for name in keys {
            let Some(entry) = self
                .windows
                .borrow()
                .contributors
                .0
                .iter()
                .find(|e| e.name == name && e.enabled.get())
                .cloned()
            else {
                continue;
            };
            let (text, bold, italic, r, g, b) = if let Some(key) = &entry.callback {
                match lua
                    .registry_value::<Function>(key)
                    .and_then(|f| crate::mapper::with_map_info_callback(lua, || f.call::<Reply>(args)))
                {
                    Ok(result) => result,
                    Err(error) => {
                        let mut errors = entry.errors.borrow_mut();
                        let message = error.to_string().chars().take(1024).collect::<String>();
                        if errors.len() < 17 && !errors.contains(&message) {
                            errors.push(message.clone());
                            self.automation
                                .borrow_mut()
                                .errors
                                .push(format!("map info '{name}': {message}"));
                        }
                        continue;
                    }
                }
            } else {
                (
                    Some(if name == "Short" { short.clone() } else { full.clone() }),
                    false,
                    false,
                    Value::Nil,
                    Value::Nil,
                    Value::Nil,
                )
            };
            let Some(text) = text.filter(|s| !s.is_empty()) else {
                continue;
            };
            let channel = |x| lua.unpack::<u8>(x).ok();
            let color = match (channel(r), channel(g), channel(b)) {
                (Some(r), Some(g), Some(b)) => Some(format!("#{r:02x}{g:02x}{b:02x}")),
                _ => None,
            };
            lines.push(InfoLine {
                text: text.chars().take(512).collect(),
                bold,
                italic,
                color,
            });
            if lines.len() == 32 {
                break;
            }
        }
        lines
    }
}
