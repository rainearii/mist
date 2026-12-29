//! Compile XML actions before any startup code runs. Commands stay separate
//! from Lua source so quotes and backslashes reach the game unchanged.
use super::{ChunkMode, Function, Lua, Package, Result};
use mud_core::automation::{Alias, ItemId, Pattern, Regex, Timer, Trigger};
use mud_lua::automation::{KeyBinding, SharedAutomation};
use mud_package::Pattern as XmlPattern;
use std::{collections::HashMap, time::Duration};

/// Room for all compiled patterns of a package. A few bytes such as `(?:…){0,40}` can take 64 KB each,
/// and this runs before the player has agreed to anything.
const PATTERN_ROOM: usize = 16 << 20;

struct Rule {
    group: bool,
    trigger: Trigger,
    delta: Option<u32>,
    filter: bool,
    sound: Option<String>,
    stay_open: u32,
    colorizer: Option<[Option<mud_core::Color>; 2]>,
    conditions: Vec<(usize, Function)>,
}

struct Named<T> {
    parent: Option<usize>,
    name: String,
    groups: Vec<String>,
    data: T,
    script: Option<Function>,
}

pub(super) struct Actions {
    aliases: Vec<Named<Alias>>,
    keys: Vec<Named<KeyBinding>>,
    triggers: Vec<Named<Rule>>,
    timers: Vec<Named<Timer>>,
}

// Only share folders inside the same archive and the same parent.
#[derive(Default)]
struct Groups(HashMap<(Option<ItemId>, String), ItemId>);

impl Groups {
    fn resolve(
        &mut self,
        mut parent: Option<ItemId>,
        path: Vec<String>,
        mut add: impl FnMut(&str, Option<ItemId>) -> mlua::Result<ItemId>,
    ) -> Result<Option<ItemId>> {
        for name in path {
            let key = (parent, name);
            let id = if let Some(&id) = self.0.get(&key) {
                id
            } else {
                let id = add(&key.1, parent)?;
                self.0.insert(key, id);
                id
            };
            parent = Some(id);
        }
        Ok(parent)
    }
}

impl Actions {
    pub(super) fn compile(lua: &Lua, package: &mut Package) -> Result<Self> {
        let compile = |name: &str, code: String| {
            if code.is_empty() {
                return Ok(None);
            }
            lua.load(code)
                .set_name(format!("@{}/{}", package.name, name))
                .set_mode(ChunkMode::Text)
                .into_function()
                .map(Some)
        };
        let mut room = PATTERN_ROOM;
        let mut regex = |pattern: &str| {
            room = room
                .checked_sub(mud_lua::library::compiled_size(pattern))
                .ok_or("the patterns of this package are too large")?;
            Regex::new(pattern)
        };
        let mut keys = Vec::new();
        for def in package.keys.drain(..) {
            keys.push(Named {
                parent: None,
                script: compile(&def.name, def.code)?,
                name: def.name,
                groups: def.groups,
                data: KeyBinding::new(def.key_code, def.modifiers, def.command)?,
            });
        }
        let mut aliases = Vec::new();
        for def in package.aliases.drain(..) {
            let regex = if def.regex.is_empty() {
                None
            } else {
                Some(regex(&def.regex).map_err(|err| format!("{} alias {}: {err}", package.name, def.name))?)
            };
            aliases.push(Named {
                parent: None,
                script: compile(&def.name, def.code)?,
                name: def.name,
                groups: def.groups,
                data: Alias {
                    regex,
                    command: def.command,
                },
            });
        }
        let mut triggers = Vec::new();
        for def in package.triggers.drain(..) {
            let mut patterns = Vec::new();
            let mut conditions = Vec::new();
            for pattern in def.patterns {
                patterns.push(match pattern {
                    XmlPattern::Substring(s) => Pattern::Substring(s),
                    XmlPattern::Regex(s) => Pattern::Regex(
                        regex(&s).map_err(|err| format!("{} trigger {}: {err}", package.name, def.name))?,
                    ),
                    XmlPattern::Begin(s) => Pattern::BeginOfLine(s),
                    XmlPattern::Exact(s) => Pattern::Exact(s),
                    XmlPattern::Spacer(lines) => Pattern::Spacer(lines),
                    XmlPattern::LuaCondition(source) => {
                        let index = patterns.len();
                        let label = format!("{} condition {}", def.name, index + 1);
                        let function = compile(&label, source)?.ok_or("empty Lua condition")?;
                        conditions.push((index, function));
                        Pattern::LuaCondition(false)
                    }
                    XmlPattern::Color(fg, bg) => Pattern::Color(fg, bg),
                    XmlPattern::Prompt => Pattern::Prompt,
                });
            }
            triggers.push(Named {
                parent: def.parent,
                script: compile(&def.name, def.code)?,
                name: def.name,
                groups: def.groups,
                data: Rule {
                    group: def.group,
                    trigger: Trigger {
                        patterns,
                        command: def.command,
                        match_all: def.match_all,
                        expiry: None,
                    },
                    delta: def.line_delta,
                    filter: def.filter,
                    sound: def.sound,
                    stay_open: def.stay_open,
                    colorizer: def
                        .colorizer
                        .map(|channels| channels.map(|c| c.map(|[r, g, b]| mud_core::Color::rgb(r, g, b)))),
                    conditions,
                },
            });
        }
        let mut timers = Vec::new();
        for def in package.timers.drain(..) {
            let mut data = Timer::new(Duration::from_millis(def.interval_ms), true);
            data.command = def.command;
            timers.push(Named {
                parent: def.parent,
                script: compile(&def.name, def.code)?,
                name: def.name,
                groups: def.groups,
                data,
            });
        }
        Ok(Self {
            aliases,
            keys,
            triggers,
            timers,
        })
    }

    pub(super) fn install(self, lua: &Lua, shared: &SharedAutomation, name: &str) -> Result<()> {
        shared
            .borrow_mut()
            .import_actions(name, |state| self.install_into(lua, state))
    }

    fn install_into(self, lua: &Lua, state: &mut mud_lua::automation::Automation) -> Result<()> {
        let mut groups = Groups::default();
        for item in self.keys {
            let parent = groups.resolve(None, item.groups, |name, parent| {
                state.install_key(lua, name, parent, KeyBinding::new(-1, 0, String::new())?, None)
            })?;
            state.install_key(lua, &item.name, parent, item.data, item.script.as_ref())?;
        }
        let mut groups = Groups::default();
        for item in self.aliases {
            let parent = groups.resolve(None, item.groups, |name, parent| {
                state.install_alias(lua, name, parent, Alias::default(), None)
            })?;
            state.install_alias(lua, &item.name, parent, item.data, item.script.as_ref())?;
        }
        let mut groups = Groups::default();
        let mut ids = Vec::new();
        for item in self.triggers {
            let parent = groups.resolve(item.parent.map(|i| ids[i]), item.groups, |name, parent| {
                state.install_trigger(lua, name, parent, Trigger::default(), None)
            })?;
            let Rule {
                group,
                trigger,
                delta,
                filter,
                sound,
                stay_open,
                colorizer,
                conditions,
            } = item.data;
            let id = state.install_trigger(lua, &item.name, parent, trigger, item.script.as_ref())?;
            ids.push(id);
            if group {
                state.set_trigger_group(id);
            }
            state.set_conditions(lua, id, conditions)?;
            state.set_stay_open(id, stay_open);
            if let Some(name) = sound {
                state.media.set_trigger_sound(id, name);
            }
            if let Some(colors) = colorizer {
                state.set_colorizer(id, colors);
            }
            if filter {
                state.set_filter(id);
            }
            if let Some(delta) = delta {
                state.set_line_delta(id, delta);
            }
        }
        let mut groups = Groups::default();
        ids.clear();
        for item in self.timers {
            let parent = groups.resolve(item.parent.map(|i| ids[i]), item.groups, |name, parent| {
                state.install_timer(lua, name, parent, Timer::group(), None)
            })?;
            ids.push(state.install_timer(lua, &item.name, parent, item.data, item.script.as_ref())?);
        }
        Ok(())
    }
}
