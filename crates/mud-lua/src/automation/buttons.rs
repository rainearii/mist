//! Button bars, menus and buttons (Mudlet's TAction), from the editor, from
//! packages and from scripts. Distinct from the extension commands.
use super::*;
use serde::{Deserialize, Serialize};

/// Bars, menus and buttons together, whoever made them.
pub const MAX_BUTTONS: usize = 512;
/// Of rows or columns, as in Mudlet's editor.
pub const MAX_COLUMNS: u32 = 99;
const MAX_NAME: usize = 256;
const MAX_TEXT: usize = 4096;

/// What the player sets for one entry, and what the profile saves of it.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// A bar at the top level, a menu below it.
    pub group: bool,
    /// Of a bar: 0 top, 1 left, 2 right, 3 floating.
    pub location: i32,
    pub vertical: bool,
    /// Of a bar: columns when vertical, else rows.
    pub columns: u32,
    /// Of a bar: empty cells before the first button.
    pub offset: u32,
    /// 0 none, 1 reads downwards, 2 reads upwards.
    pub rotation: u8,
    /// A push-down button, which stays on until the next click.
    pub toggle: bool,
    pub down: String,
    pub up: String,
    pub css: String,
    /// A short text symbol, never a file.
    pub icon: String,
}

impl Settings {
    fn check_size(&self, name: &str) -> Result<(), &'static str> {
        if name.is_empty() || name.len() > MAX_NAME {
            return Err("a button needs a name of up to 256 bytes");
        }
        if self.css.len() > MAX_TEXT {
            return Err("a button style sheet is limited to 4096 bytes");
        }
        if !(0..=3).contains(&self.location)
            || self.columns > MAX_COLUMNS
            || self.offset >= self.columns.max(1)
            || self.rotation > 2
        {
            return Err("invalid button bar position, columns, offset or rotation");
        }
        if self.icon.chars().count() > 3 || self.icon.chars().any(char::is_control) {
            return Err("a button icon is a text symbol of up to three characters");
        }
        Ok(())
    }

    /// For an entry of the profile. `parent` is `None` at the top level.
    pub(super) fn check(&self, name: &str, parent: Option<&Self>) -> Result<(), &'static str> {
        self.check_size(name)?;
        if !parent.map_or(self.group, |p| p.group) {
            return Err("a button belongs in a button bar or menu");
        }
        for command in [&self.down, &self.up] {
            if command.len() > MAX_TEXT || command.contains(['\r', '\n', '\0']) {
                return Err("a button command is a single line of up to 4096 bytes");
            }
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct Button {
    pub settings: Settings,
    pub checked: bool,
    /// Empty for the profile's own buttons and those made by scripts.
    pub package: String,
}

/// What the page draws. Commands stay here.
#[derive(Serialize)]
pub struct View<'a> {
    id: ItemId,
    name: &'a str,
    parent: Option<ItemId>,
    group: bool,
    location: i32,
    vertical: bool,
    columns: u32,
    offset: u32,
    rotation: u8,
    css: &'a str,
    icon: &'a str,
    toggle: bool,
    checked: bool,
    /// A menu with a script, which runs when the menu opens.
    script: bool,
}

impl Automation {
    pub fn button_views(&self) -> Vec<View<'_>> {
        let mut views = Vec::new();
        let mut pending: Vec<_> = self.buttons.roots().iter().rev().copied().collect();
        while let Some(id) = pending.pop() {
            let Some(it) = self.buttons.get(id).filter(|it| it.enabled) else {
                continue;
            };
            let b = &it.data.settings;
            views.push(View {
                id: it.id,
                name: &it.name,
                parent: it.parent,
                group: b.group,
                location: b.location,
                vertical: b.vertical,
                columns: b.columns,
                offset: b.offset,
                rotation: b.rotation,
                css: &b.css,
                icon: &b.icon,
                toggle: b.toggle,
                checked: it.data.checked,
                script: b.group && self.scripts[Kind::Button as usize].contains_key(&id),
            });
            pending.extend(it.children.iter().rev().copied());
        }
        views
    }

    /// Adds a button of a package or of a script.
    pub fn install_button(
        &mut self,
        lua: &Lua,
        parent: Option<ItemId>,
        name: &str,
        button: Button,
        script: Option<&Function>,
    ) -> mlua::Result<ItemId> {
        button.settings.check_size(name).map_err(mlua::Error::runtime)?;
        if self.buttons.len() >= MAX_BUTTONS {
            return Err(mlua::Error::runtime("too many buttons"));
        }
        let id = self
            .buttons
            .add(Some(name), parent, button.package.is_empty(), button)
            .ok_or_else(|| mlua::Error::runtime("missing button bar"))?;
        if let Some(function) = script {
            self.set_script(lua, Kind::Button, id, function)?;
        }
        Ok(id)
    }

    /// The states of the profile's push-down buttons by name, oldest first.
    pub(super) fn button_states(&self) -> HashMap<String, std::collections::VecDeque<bool>> {
        let mut states = HashMap::<_, std::collections::VecDeque<_>>::new();
        for id in self.own_buttons() {
            let item = self.buttons.get(id).unwrap();
            if item.data.settings.toggle {
                states
                    .entry(item.name.clone())
                    .or_default()
                    .push_back(item.data.checked);
            }
        }
        states
    }

    /// Gives them to the buttons that replaced those.
    pub(super) fn restore_button_states(&mut self, mut states: HashMap<String, std::collections::VecDeque<bool>>) {
        for id in self.own_buttons() {
            let item = self.buttons.get_mut(id).unwrap();
            if item.data.settings.toggle {
                let old = states.get_mut(&item.name).and_then(|s| s.pop_front());
                item.data.checked = old.unwrap_or(false);
            }
        }
    }

    fn own_buttons(&self) -> Vec<ItemId> {
        let mut ids: Vec<_> = self.sources[Kind::Button as usize].keys().copied().collect();
        ids.sort_unstable();
        ids
    }

    /// Changes one entry from Lua. The profile is saved only for its own
    /// buttons, and only when the change is one.
    fn change_button(&mut self, id: ItemId, change: impl FnOnce(&mut Item<Button>) -> bool) {
        if self.buttons.get_mut(id).is_some_and(change) {
            self.named_changed |= self.sources[Kind::Button as usize].contains_key(&id);
        }
    }

    /// Mudlet: `ActionUnit::setToolBarActive()`: the first bar of that name
    /// that does not float, else every such bar of the package.
    fn show_toolbar(&mut self, name: &str, show: bool) -> Result<(), String> {
        let bars = |wanted: &dyn Fn(&Item<Button>) -> bool| -> Vec<_> {
            let items = self.buttons.roots().iter().filter_map(|&id| self.buttons.get(id));
            items.filter(|it| wanted(it)).map(|it| it.id).collect()
        };
        let fixed = |it: &Item<Button>| it.data.settings.location != 3;
        let mut ids = bars(&|it| fixed(it) && it.name == name);
        ids.truncate(1);
        if ids.is_empty() && !name.is_empty() {
            ids = bars(&|it| fixed(it) && it.data.package == name);
        }
        if ids.is_empty() {
            return Err(if bars(&|it| it.name == name).is_empty() {
                format!("toolbar '{name}' not found")
            } else {
                format!("toolbar '{name}' is set to float, which showToolBar() and hideToolBar() do not move")
            });
        }
        for id in ids {
            self.change_button(id, |it| {
                let saved = std::mem::take(&mut it.held) || it.enabled;
                it.enabled = show;
                saved != show
            });
        }
        Ok(())
    }

    /// Mudlet: `getTActionFromIdOrName()`.
    fn push_down_button(&self, a: &Args) -> Result<Result<ItemId, String>, ApiError> {
        let found = match a.get(1) {
            Some(Value::Integer(_) | Value::Number(_)) => {
                let number = a.number(1, "ID")?;
                let id = number.round();
                if !(f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&id) {
                    return Ok(Err(format!("no button item with ID {number} found")));
                }
                let id = id as i32;
                if id < 0 {
                    return Ok(Err(format!(
                        "item ID ({id}) invalid, it must be equal or greater than zero"
                    )));
                }
                match self.buttons.get(id) {
                    None => Err(format!("no button item with ID {id} found")),
                    Some(it) if it.data.settings.toggle => Ok(id),
                    Some(_) => Err(format!("item ID with {id} is not a push-down button")),
                }
            }
            Some(Value::String(_)) => {
                let name = a.string(1, "name")?;
                if name.is_empty() {
                    return Ok(Err("item name must not be an empty string".into()));
                }
                match self.buttons.first_named(&name).and_then(|id| self.buttons.get(id)) {
                    None => Err(format!("no button item with name '{name}' found")),
                    Some(it) if it.data.settings.toggle => Ok(it.id),
                    Some(_) => Err(format!("item with name '{name}' is not a push-down button")),
                }
            }
            _ => {
                return Err(ApiError::Raise(format!(
                    "{}: bad argument #1 type (ID as number or name as string expected, got {}!)",
                    a.func(),
                    a.type_name(1)
                )))
            }
        };
        Ok(found)
    }
}

pub(super) fn register(lua: &Lua, state: &SharedAutomation) -> mlua::Result<()> {
    let r = Registrar::new(lua)?;
    for name in [
        "tempButtonToolbar",
        "tempButton",
        "showToolBar",
        "hideToolBar",
        "setButtonStyleSheet",
        "getButtonState",
        "setButtonState",
    ] {
        r.add(name, state, call)?;
    }
    Ok(())
}

fn call(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    match a.func() {
        "getButtonState" if a.is_empty() => ret(lua, s.last_button_state),
        "getButtonState" | "setButtonState" => {
            let id = match s.push_down_button(a)? {
                Ok(id) => id,
                Err(message) => return warn(lua, message),
            };
            let set = (a.func() == "setButtonState")
                .then(|| a.boolean(2, "checked"))
                .transpose()?;
            let checked = &mut s.buttons.get_mut(id).unwrap().data.checked;
            match set {
                None => ret(lua, *checked),
                Some(set) => ret(lua, std::mem::replace(checked, set) != set),
            }
        }
        "showToolBar" | "hideToolBar" => {
            let name = a.string(1, "name")?;
            match s.show_toolbar(&name, a.func() == "showToolBar") {
                Ok(()) => ret(lua, true),
                Err(message) => warn(lua, message),
            }
        }
        "setButtonStyleSheet" => {
            let name = a.string(1, "name")?;
            let css = a.string(2, "css")?;
            if css.len() > MAX_TEXT {
                return warn(lua, "stylesheet exceeds 4096 bytes");
            }
            let ids = s.buttons.named(&name);
            if ids.is_empty() {
                return warn(lua, format!("no button named '{name}' found"));
            }
            for id in ids {
                s.change_button(id, |it| {
                    let changed = it.data.settings.css != css;
                    it.data.settings.css.clone_from(&css);
                    changed
                });
            }
            ret(lua, true)
        }
        _ => create(lua, s, a),
    }
}

fn create(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    let (parent, name, settings) = if a.func() == "tempButton" {
        let bar = a.string(1, "toolbar name")?;
        let name = a.string(2, "button text")?;
        // Mudlet ignores the orientation here; Mist turns the text with it.
        let rotation = u8::from(a.int(3, "orientation")? != 0);
        let Some(parent) = s.buttons.first_named(&bar).and_then(|id| s.buttons.get(id)) else {
            return warn(lua, format!("toolbar '{bar}' not found"));
        };
        if !parent.data.settings.group {
            return warn(lua, format!("'{bar}' is a button, not a toolbar or menu"));
        }
        let settings = Settings {
            rotation,
            ..Default::default()
        };
        (Some(parent.id), name, settings)
    } else {
        let name = a.string(1, "name")?;
        let location = a.int(2, "location")?;
        let vertical = a.int(3, "orientation")? != 0;
        if !(0..=3).contains(&location) {
            return warn(
                lua,
                format!("location {location} invalid, it should be 0 (top), 1 (left), 2 (right) or 3 (floating)"),
            );
        }
        let settings = Settings {
            group: true,
            location,
            vertical,
            ..Default::default()
        };
        (None, name, settings)
    };
    if s.buttons.first_named(&name).is_some() {
        return warn(lua, format!("a button or toolbar named '{name}' already exists"));
    }
    let button = Button {
        settings,
        ..Default::default()
    };
    match s.install_button(lua, parent, &name, button, None) {
        Ok(id) => ret(lua, id),
        Err(_) => warn(lua, "invalid name or button limit exceeded"),
    }
}

/// Re-check the current hierarchy before dispatch, and release the state
/// before running aliases, button scripts or click handlers. For a menu this
/// is its opening, which runs its script only.
pub fn activate(lua: &Lua, shared: &SharedAutomation, id: ItemId) -> mlua::Result<bool> {
    let (name, cmd) = {
        let mut guard = shared.borrow_mut();
        let s = &mut *guard;
        if s.halted() || !s.connected || !s.buttons.is_live(id) {
            return Ok(false);
        }
        let Some(item) = s.buttons.get_mut(id).filter(|it| it.parent.is_some()) else {
            return Ok(false);
        };
        let (settings, checked) = (&item.data.settings, &mut item.data.checked);
        if settings.group {
            drop(guard);
            run_script(lua, shared, Kind::Button, id);
            return Ok(false);
        }
        *checked = settings.toggle && !*checked;
        let released = settings.toggle && !*checked;
        let cmd = if released { &settings.up } else { &settings.down };
        s.last_button_state = if *checked { 2 } else { 1 };
        (item.name.clone(), cmd.clone())
    };
    if !cmd.is_empty() {
        submit(lua, shared, &cmd)?;
    }
    run_script(lua, shared, Kind::Button, id);
    let args = MultiValue::from_vec(vec![Value::Integer(id.into()), Value::String(lua.create_string(name)?)]);
    raise_event(lua, shared, "sysButtonClicked", &args);
    Ok(true)
}
