//! Profile-local Extensions actions. The host dispatches only an opaque ID.
use super::{raise_event, Automation, SharedAutomation};
use crate::{ret, warn, Args, Registrar, Ret};
use mlua::{Lua, MultiValue, Value};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Commands {
    next: i32,
    search_enabled: bool,
    pub items: BTreeMap<i32, Command>,
}

#[derive(Serialize, Default)]
pub struct Command {
    id: i32,
    name: String,
    tooltip: String,
    icon: String,
    menu: bool,
    toolbar: bool,
    path: Vec<String>,
    shortcut: String,
    sequence: Vec<(i32, i32)>,
    enabled: bool,
    pinned: bool,
    checked: Option<bool>,
    pulse: Option<(String, String, i32)>,
}

fn chord(text: &str) -> Option<(i32, i32)> {
    let upper = text.to_ascii_uppercase();
    let mut parts = upper.split('+').map(str::trim);
    let mut key = parts.next_back()?;
    if key.is_empty() && parts.next_back() == Some("") {
        key = "+";
    }
    let mut mask = 0;
    for part in parts {
        let bit = match part {
            "CTRL" => 0x04000000,
            "SHIFT" => 0x02000000,
            "ALT" => 0x08000000,
            "META" => 0x10000000,
            _ => return None,
        };
        if mask & bit != 0 {
            return None;
        }
        mask |= bit;
    }
    let code = match key {
        "SPACE" => 32,
        "TAB" => 0x01000001,
        "RETURN" => 0x01000004,
        "ESC" => 0x01000000,
        k if k.len() == 1 && k.as_bytes()[0].is_ascii_graphic() => i32::from(k.as_bytes()[0]),
        k => {
            0x0100002f
                + k.strip_prefix('F')?
                    .parse::<i32>()
                    .ok()
                    .filter(|n| (1..=35).contains(n))?
        }
    };
    Some((code, mask))
}

fn sequence(text: &str) -> Result<Vec<(i32, i32)>, &'static str> {
    let mut steps = Vec::new();
    let mut remaining = text.trim();
    while !remaining.is_empty() {
        if steps.len() == 4 {
            return Err("a key sequence can be 4 step(s) long at most");
        }
        // A comma can itself be the key, as in "Ctrl+,, Ctrl+F1".
        let mut end = remaining.find(',').unwrap_or(remaining.len());
        let prefix = remaining[..end].trim_end();
        let comma_key = prefix.is_empty() || (prefix.ends_with('+') && prefix != "+" && !prefix.ends_with("++"));
        if end < remaining.len() && comma_key {
            end += 1;
            if end < remaining.len() && !remaining[end..].starts_with(',') {
                return Err("that is not a key sequence Qt understands");
            }
        }
        let key = chord(remaining[..end].trim()).ok_or("that is not a key sequence Qt understands")?;
        steps.push(key);
        remaining = remaining[end..].strip_prefix(',').unwrap_or_default().trim_start();
    }
    if steps.is_empty() {
        return Err("that is not a key sequence Qt understands");
    }
    Ok(steps)
}

// mudlet::initShortcutsManager reserves these even with the menu hidden.
fn reserved(key: (i32, i32), search: bool) -> Option<String> {
    const CTRL: i32 = 0x04000000;
    const ALT: i32 = 0x08000000;
    const SHIFT: i32 = 0x02000000;
    let menu = if cfg!(target_os = "macos") { CTRL } else { ALT };
    let (code, mods) = key;
    if search && key == (0x01000032, 0) {
        return Some("Search".into());
    }
    if mods == CTRL && (49..=57).contains(&code) {
        return Some(format!("Switch to profile {}", code - 48));
    }
    let tabs = if cfg!(target_os = "macos") { 0x10000000 } else { CTRL };
    if code == 0x01000001 {
        if mods == tabs {
            return Some("Next profile".into());
        }
        if mods == (tabs | SHIFT) {
            return Some("Previous profile".into());
        }
    }
    let ch = char::from_u32(code as u32)?;
    let holder = if mods == (CTRL | ALT) {
        match ch {
            'L' => "Toggle Logging",
            'S' => "Toggle Emergency Stop",
            'T' => "Toggle Timestamps",
            'R' => "Toggle Replay",
            'C' if cfg!(target_os = "macos") => "Play",
            'V' if cfg!(target_os = "macos") => "MultiView",
            _ => return None,
        }
    } else if mods == menu {
        match ch {
            'E' => "Script editor",
            'M' => "Show Map",
            'L' => "Compact input line",
            'P' => "Preferences",
            'N' => "Notepad",
            'O' => "Package manager",
            'I' => "Module manager",
            'K' => "Mute all media",
            'D' => "Disconnect",
            'R' => "Reconnect",
            'W' => "Close profile",
            'V' if !cfg!(target_os = "macos") => "MultiView",
            'C' if !cfg!(target_os = "macos") => "Play",
            _ => return None,
        }
    } else {
        return None;
    };
    Some(holder.into())
}

impl Commands {
    pub(crate) fn search_changed(&mut self, enabled: bool) -> Option<String> {
        self.search_enabled = enabled;
        if !enabled {
            return None;
        }
        self.items
            .values()
            .find(|c| c.sequence == [(0x01000032, 0)])
            .map(|c| c.name.clone())
    }
}

fn add(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    let Some(Value::Table(table)) = a.get(1) else {
        return warn(lua, "addCommand needs a table");
    };
    let mut item = Command {
        enabled: true,
        ..Default::default()
    };
    let mut path = String::new();
    for (key, target) in [
        ("name", &mut item.name),
        ("menuPath", &mut path),
        ("tooltip", &mut item.tooltip),
        ("shortcut", &mut item.shortcut),
        ("icon", &mut item.icon),
    ] {
        let value = table.raw_get::<Value>(key)?;
        if value.is_nil() {
            continue;
        }
        let Some(text) = lua.coerce_string(value.clone())? else {
            return warn(lua, format!("{key} must be a string, got {}", value.type_name()));
        };
        if text.as_bytes().len() > 1024 {
            return warn(lua, format!("{key} exceeds 1024 bytes"));
        }
        *target = text.to_str()?.to_string();
    }
    if item.name.is_empty() {
        return warn(lua, "a command needs a name to show");
    }
    let surfaces = match table.raw_get::<Value>("surfaces")? {
        Value::Nil => {
            item.menu = true;
            item.toolbar = true;
            vec![]
        }
        Value::Table(t) => t
            .pairs::<Value, Value>()
            .map(|pair| pair.map(|(_, v)| v))
            .collect::<mlua::Result<Vec<_>>>()?,
        other => vec![other],
    };
    for surface in surfaces {
        match surface {
            Value::String(v) if v == "menu" => item.menu = true,
            Value::String(v) if v == "toolbar" => item.toolbar = true,
            other => {
                return warn(
                    lua,
                    format!("surfaces must contain menu or toolbar, got {}", other.type_name()),
                )
            }
        }
    }
    if !item.menu {
        if !item.toolbar {
            return warn(lua, "surfaces is empty");
        }
        if !path.is_empty() {
            return warn(
                lua,
                r#"a menu path needs a menu item to go in, so it cannot be used with surfaces = "toolbar""#,
            );
        }
        if !item.shortcut.is_empty() {
            return warn(
                lua,
                r#"a shortcut needs a menu item to hang on, so it cannot be used with surfaces = "toolbar""#,
            );
        }
    }
    item.path = path.split('/').filter(|s| !s.is_empty()).map(str::to_owned).collect();
    if !item.shortcut.is_empty() {
        let shortcut = &item.shortcut;
        item.sequence = match sequence(shortcut) {
            Ok(keys) => keys,
            Err(why) => return warn(lua, why),
        };
        if let [binding] = item.sequence.as_slice() {
            if let Some(owner) = reserved(*binding, s.commands.search_enabled) {
                return warn(lua, format!(r#"{shortcut} is already taken by "{owner}""#));
            }
            // Disabled bindings still own their keys, including children of disabled folders.
            if let Some(owner) = s
                .keys
                .ids()
                .filter_map(|id| s.keys.get(id))
                .find(|key| (key.data.code, key.data.modifiers) == *binding)
            {
                let holder = if owner.temporary || owner.name.is_empty() {
                    "a key binding in this profile".to_string()
                } else {
                    format!(r#"the "{}" key binding"#, owner.name)
                };
                return warn(lua, format!("{shortcut} is already taken by {holder}"));
            }
        }
        if let Some(owner) = s.commands.items.values().find(|c| c.sequence == item.sequence) {
            return warn(lua, format!(r#"{shortcut} is already taken by "{}""#, owner.name));
        }
    }
    if item.menu {
        for old in s.commands.items.values().filter(|c| c.menu) {
            let conflicts =
                |a: &Command, b: &Command| b.path.starts_with(&a.path) && b.path.get(a.path.len()) == Some(&a.name);
            if conflicts(old, &item) || conflicts(&item, old) {
                return warn(lua, "a command and submenu cannot share a label");
            }
        }
    }
    if s.commands.items.len() >= 512 || s.commands.next == i32::MAX {
        return warn(lua, "command limit reached");
    }
    s.commands.next += 1;
    item.id = s.commands.next;
    s.commands.items.insert(item.id, item);
    ret(lua, s.commands.next)
}

fn color(text: &str) -> bool {
    if let Some(hex) = text.strip_prefix('#') {
        matches!(hex.len(), 3 | 6) && hex.bytes().all(|b| b.is_ascii_hexdigit())
    } else {
        matches!(
            text.to_ascii_lowercase().as_str(),
            "red"
                | "green"
                | "blue"
                | "orange"
                | "white"
                | "black"
                | "yellow"
                | "purple"
                | "cyan"
                | "magenta"
                | "pink"
                | "gray"
                | "grey"
                | "transparent"
        )
    }
}

fn change(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    let id = a.int(1, "commandId")?;
    if a.func() == "removeCommand" {
        return ret(lua, s.commands.items.remove(&id).is_some());
    }
    let Some(item) = s.commands.items.get_mut(&id) else {
        return ret(lua, false);
    };
    match a.func() {
        "enableCommand" => item.enabled = true,
        "disableCommand" => item.enabled = false,
        "setCommandChecked" => item.checked = Some(a.boolean(2, "checked")?),
        "setCommandPinned" => item.pinned = a.boolean(2, "pinned")?,
        "setCommandTooltip" | "setCommandIcon" => {
            let value = a.string(2, "value")?;
            if value.len() > 1024 {
                return warn(lua, "command field exceeds 1024 bytes");
            }
            if a.func() == "setCommandIcon" {
                item.icon = value
            } else {
                item.tooltip = value
            }
        }
        "setCommandPulse" => {
            let enabled = a.boolean(2, "enabled")?;
            let first = if a.is_none_or_nil(3) {
                "#ff4444".to_owned()
            } else {
                a.string(3, "color1")?
            };
            let second = if a.is_none_or_nil(4) {
                "#cc0000".to_owned()
            } else {
                a.string(4, "color2")?
            };
            let ms = if a.is_none_or_nil(5) {
                500
            } else {
                a.int(5, "interval")?
            };
            if ms < 1 {
                return warn(lua, "interval must be positive");
            }
            if !item.toolbar {
                return warn(lua, "pulse requires a toolbar button");
            }
            if enabled && (!color(&first) || !color(&second)) {
                return warn(lua, "invalid pulse color");
            }
            item.pulse = enabled.then_some((first, second, ms));
        }
        _ => unreachable!(),
    }
    ret(lua, true)
}

pub fn activate(lua: &Lua, shared: &SharedAutomation, id: i32) -> bool {
    {
        let mut s = shared.borrow_mut();
        if s.halted() {
            return false;
        }
        let Some(item) = s.commands.items.get_mut(&id).filter(|c| c.enabled) else {
            return false;
        };
        if let Some(value) = &mut item.checked {
            *value = !*value;
        }
    }
    raise_event(
        lua,
        shared,
        "sysCommandClicked",
        &MultiValue::from_vec(vec![Value::Integer(id.into())]),
    );
    true
}

pub(super) fn register(lua: &Lua, shared: &SharedAutomation) -> mlua::Result<()> {
    let r = Registrar::new(lua)?;
    r.add("addCommand", shared, add)?;
    for name in [
        "removeCommand",
        "enableCommand",
        "disableCommand",
        "setCommandChecked",
        "setCommandPinned",
        "setCommandIcon",
        "setCommandTooltip",
        "setCommandPulse",
    ] {
        r.add(name, shared, change)?;
    }
    Ok(())
}
