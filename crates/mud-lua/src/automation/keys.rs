//! Qt-compatible key codes. Only registered shortcuts cross the UI bridge.
use super::*;

pub struct KeyBinding {
    pub(super) code: i32,
    pub(super) modifiers: i32,
    command: String,
}

impl KeyBinding {
    pub fn new(code: i32, modifiers: i32, command: String) -> mlua::Result<Self> {
        if !(-1..=0x01ff_ffff).contains(&code) {
            return Err(mlua::Error::runtime(format!("{code} is not a key code")));
        }
        Ok(Self {
            code,
            modifiers,
            command,
        })
    }
}

impl Automation {
    pub fn install_key(
        &mut self,
        lua: &Lua,
        name: &str,
        parent: Option<ItemId>,
        key: KeyBinding,
        action: Option<&Function>,
    ) -> mlua::Result<ItemId> {
        let id = self
            .keys
            .add(Some(name), parent, false, key)
            .ok_or_else(|| mlua::Error::runtime("could not register key"))?;
        if let Some(action) = action {
            self.set_script(lua, Kind::Key, id, action)?;
        }
        Ok(id)
    }

    /// First active match wins in tree order. Never publish scripts or names.
    pub fn key_bindings(&self) -> Vec<(ItemId, i32, i32)> {
        if self.halted() {
            return Vec::new();
        }
        let mut pending: Vec<_> = self.keys.roots().iter().copied().rev().collect();
        let mut bindings = Vec::new();
        let mut seen = HashSet::new();
        while let Some(id) = pending.pop() {
            let Some(item) = self.keys.get(id).filter(|item| item.enabled) else {
                continue;
            };
            let key = &item.data;
            if key.code >= 0 && seen.insert((key.code, key.modifiers)) {
                bindings.push((id, key.code, key.modifiers));
                if bindings.len() == 4096 {
                    break;
                }
            }
            pending.extend(item.children.iter().copied().rev());
        }
        bindings
    }
}

/// Reject stale UI frames, including bindings newly shadowed by another key.
pub fn dispatch_key(lua: &Lua, shared: &SharedAutomation, id: ItemId, code: i32, modifiers: i32) -> mlua::Result<bool> {
    dispatch_key_with_edit(lua, shared, id, code, modifiers).map(|(handled, _)| handled)
}

// An ordinary Lua return string must never modify the command line.
struct InsertText(String);
impl mlua::UserData for InsertText {}

pub(super) fn insert_text(lua: &Lua, _: &mut Automation, a: &Args) -> Ret {
    let text = a.string(1, "text")?;
    if text.is_empty() || text.len() > 8192 || text.chars().any(char::is_control) {
        return warn(lua, "expected one line of text up to 8192 bytes");
    }
    ret(lua, lua.create_userdata(InsertText(text))?)
}

/// Return a requested edit to the originating UI only. The draft stays local.
pub fn dispatch_key_with_edit(
    lua: &Lua,
    shared: &SharedAutomation,
    id: ItemId,
    code: i32,
    modifiers: i32,
) -> mlua::Result<(bool, Option<String>)> {
    let (command, previous) = {
        let mut state = shared.borrow_mut();
        if !state.key_bindings().contains(&(id, code, modifiers)) {
            return Ok((false, None));
        }
        let command = state.keys.get(id).unwrap().data.command.clone();
        (command, std::mem::replace(&mut state.held_modifiers, modifiers))
    };
    let sent = if command.is_empty() {
        Ok(())
    } else {
        queue_command(lua, shared, command)
    };
    let edit = if sent.is_ok() {
        match run_script_value(lua, shared, Kind::Key, id) {
            Value::UserData(value) => value.borrow::<InsertText>().ok().map(|text| text.0.clone()),
            _ => None,
        }
    } else {
        None
    };
    shared.borrow_mut().held_modifiers = previous;
    sent.map(|_| (true, edit))
}

fn chord(a: &Args, pos: usize) -> Result<(usize, i32, i32), ApiError> {
    let (key, modifiers) = if a.len() > pos + 1 {
        (pos + 1, a.int_optional(pos, "key modifier")?)
    } else {
        (pos, 0)
    };
    Ok((key + 1, a.int(key, "key code")?, modifiers))
}

pub(super) fn temp(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    let (pos, code, modifiers) = chord(a, 1)?;
    if !(0..=0x01ff_ffff).contains(&code) {
        return warn(lua, format!("{code} is not a key code"));
    }
    let script =
        match code_arg(lua, a, pos).ok_or_else(|| a.type_error(pos, "lua script", "string or function", false))? {
            Ok(f) => f,
            Err(message) => return ret(lua, (-1, format!("unable to compile key body: {message}"))),
        };
    let Some(id) = s
        .keys
        .add(None, None, true, KeyBinding::new(code, modifiers, String::new())?)
    else {
        return ret(lua, -1);
    };
    s.set_script(lua, Kind::Key, id, &script)?;
    ret(lua, id)
}

pub(super) fn perm(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    let name = a.string(1, "key name")?;
    let parent = a.string(2, "key group/parent")?;
    let (pos, code, modifiers) = chord(a, 3)?;
    let key = KeyBinding::new(code, modifiers, String::new()).map_err(|err| a.raise(err.to_string()))?;
    let source = a.string(pos, "lua script")?;
    let script = compile(lua, a.func(), &source).map_err(|error| a.raise(format!("invalid Lua code: {error}")))?;
    let parent = if parent.is_empty() {
        None
    } else {
        Some(
            s.keys
                .first_named(&parent)
                .ok_or_else(|| a.raise(format!("cannot create key (parent '{parent}' not found)")))?,
        )
    };
    let id = s.install_key(lua, &name, parent, key, (!source.is_empty()).then_some(&script))?;
    s.sources[Kind::Key as usize].insert(id, source);
    s.named_changed = true;
    ret(lua, id)
}

pub(super) fn get(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    let target = match target_arg(lua, a, "itemID or item name")? {
        Ok(t) => t,
        Err(result) => return result,
    };
    let (id, label) = match target {
        Target::Id(id) => (Some(id), format!("ID {id}")),
        Target::Name(name) => (s.keys.named(&name).first().copied(), format!("'{name}'")),
    };
    match id.and_then(|id| s.keys.get(id)) {
        Some(item) => {
            let code = if item.data.code == -1 {
                0x01ff_ffff
            } else {
                item.data.code
            };
            ret(lua, (code, item.data.modifiers))
        }
        None => warn(lua, format!("keybind {label} does not exist")),
    }
}
pub(super) fn toggle(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    set_enabled(
        lua,
        &mut s.keys,
        a,
        a.func() == "enableKey",
        &s.sources[Kind::Key as usize],
        &mut s.named_changed,
    )
}
pub(super) fn kill(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    let name = a.string(1, "key name")?;
    let Some(id) = s.keys.killable(&name) else {
        return ret(lua, false);
    };
    let removed = s.keys.remove(id);
    s.pending_keys.record(&removed);
    for item in &removed {
        s.named_changed |= s.sources[Kind::Key as usize].remove(&item.id).is_some();
    }
    s.free(lua, Kind::Key, &removed);
    ret(lua, true)
}
pub(super) fn holding(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    ret(lua, s.held_modifiers == a.int(1, "key modifier")?)
}
