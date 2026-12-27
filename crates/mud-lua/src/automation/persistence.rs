//! Portable definitions made by Lua perm* calls. No bytecode, VM state,
//! package-owned actions, temporary callbacks or absolute timer deadlines.
use super::*;
use mlua::{chunk::ChunkMode, Error, Result};
use serde::{Deserialize, Serialize};

const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_DEPTH: usize = 64;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    version: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    stopwatches: Vec<stopwatch::Saved>,
    triggers: Vec<Entry<Vec<SavedPattern>>>,
    aliases: Vec<Entry<Option<String>>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    keys: Vec<Entry<(i32, i32)>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    scripts: Vec<Entry<()>>,
    // None means a folder, distinct from a zero-interval timer.
    timers: Vec<Entry<Option<SavedInterval>>>,
    // Absent without buttons, so that a Mist from before them reads the file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    buttons: Vec<Entry<buttons::Settings>>,
}

// Preserve the numeric format for existing repeating timers. Older readers
// must reject a one-shot instead of silently running it repeatedly.
#[derive(Serialize, Deserialize, PartialEq)]
#[serde(untagged, deny_unknown_fields)]
enum SavedInterval {
    Repeat(u64),
    Once {
        once: u64,
    },
    Staggered {
        interval: u64,
        offset: u64,
    },
    Local {
        at: u64,
        #[serde(rename = "onceAt")]
        once_at: bool,
    },
}

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Entry<T> {
    name: String,
    // Earlier entry in this array. Names can repeat and runtime IDs change.
    parent: Option<usize>,
    enabled: bool,
    source: String,
    data: T,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    options: Option<TriggerOptions>,
}

#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub(super) struct TriggerOptions {
    command: String,
    match_all: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(super) hide_output: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(super) once: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(super) omit_log: bool,
    filter: bool,
    stay_open: u32,
    sound: Option<String>,
    colorizer: Option<[Option<[u8; 3]>; 2]>,
    // Absent preserves permTrigger's parent-dependent default.
    sequence: Option<bool>,
    delta: u32,
}

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum SavedPattern {
    Substring(String),
    Regex(String),
    Begin(String),
    Exact(String),
    Prompt,
    Spacer(u32),
    Color(i32, i32),
    LuaCondition(String),
}

impl SavedPattern {
    fn save(p: &Pattern, source: impl FnOnce() -> String) -> Self {
        match p {
            Pattern::Substring(s) => Self::Substring(s.clone()),
            Pattern::BeginOfLine(s) => Self::Begin(s.clone()),
            Pattern::Exact(s) => Self::Exact(s.clone()),
            Pattern::Regex(re) => Self::Regex(re.as_str().into()),
            Pattern::Prompt => Self::Prompt,
            Pattern::Spacer(n) => Self::Spacer(*n),
            Pattern::Color(fg, bg) => Self::Color(*fg, *bg),
            Pattern::LuaCondition(_) => Self::LuaCondition(source()),
        }
    }
}

fn restore_pattern(p: SavedPattern) -> Result<Pattern> {
    Ok(match p {
        SavedPattern::Substring(s) => Pattern::Substring(s),
        SavedPattern::Begin(s) => Pattern::BeginOfLine(s),
        SavedPattern::Exact(s) => Pattern::Exact(s),
        SavedPattern::Regex(s) => Pattern::Regex(regex(&s).map_err(Error::runtime)?),
        SavedPattern::Prompt => Pattern::Prompt,
        SavedPattern::Spacer(n) => Pattern::Spacer(n),
        SavedPattern::Color(fg @ -2..=255, bg @ -2..=255) if (fg, bg) != (-1, -1) => Pattern::Color(fg, bg),
        SavedPattern::Color(..) => {
            return Err(Error::runtime(
                "Choose at least one ANSI color (0–255) or profile default",
            ))
        }
        SavedPattern::LuaCondition(_) => Pattern::LuaCondition(false),
    })
}

fn check_parent(depths: &mut Vec<usize>, parent: Option<usize>) -> Result<()> {
    let depth = match parent {
        None => 0,
        Some(n) => {
            depths
                .get(n)
                .ok_or_else(|| Error::runtime("invalid automation parent index"))?
                + 1
        }
    };
    if depth > MAX_DEPTH {
        return Err(Error::runtime("automation folders nested too deeply"));
    }
    depths.push(depth);
    Ok(())
}

fn export<T, U>(
    store: &Store<T>,
    sources: &HashMap<ItemId, String>,
    encode: impl Fn(ItemId, &T) -> U,
    options: Option<&HashMap<ItemId, TriggerOptions>>,
) -> Result<Vec<Entry<U>>> {
    let mut ids: Vec<_> = sources.keys().copied().collect();
    ids.sort_unstable();
    let mut indices = HashMap::new();
    let mut depths = Vec::new();
    let mut entries = Vec::new();
    for id in ids {
        let item = store
            .get(id)
            .ok_or_else(|| Error::runtime("missing named automation item"))?;
        let parent = match item.parent {
            None => None,
            Some(p) => Some(*indices.get(&p).ok_or_else(|| {
                Error::runtime(format!(
                    "cannot save {:?}: parent belongs to a package or temporary item",
                    item.name
                ))
            })?),
        };
        check_parent(&mut depths, parent)?;
        indices.insert(id, entries.len());
        entries.push(Entry {
            name: item.name.clone(),
            parent,
            // Off only until M*st restarts, see `stuck`.
            enabled: item.enabled || item.held,
            source: sources[&id].clone(),
            data: encode(id, &item.data),
            options: options.and_then(|map| map.get(&id)).cloned(),
        });
    }
    Ok(entries)
}

type Prepared<T> = Entry<(T, Option<RegistryKey>)>;

// Stage all compilation and registry allocations before publishing a single
// item. Dropping a failed batch releases the staged registry keys.
fn prepare<T, U>(lua: &Lua, entries: Vec<Entry<T>>, decode: impl Fn(T) -> Result<U>) -> Result<Vec<Prepared<U>>> {
    let mut depths = Vec::new();
    entries
        .into_iter()
        .map(|entry| {
            check_parent(&mut depths, entry.parent)?;
            if entry.options.is_some() {
                return Err(Error::runtime("advanced options require a trigger"));
            }
            let data = decode(entry.data)?;
            let script = if entry.source.is_empty() {
                None
            } else {
                let function = lua
                    .load(entry.source.as_str())
                    .set_mode(ChunkMode::Text)
                    .set_name(format!("=saved automation: {}", entry.name))
                    .into_function()?;
                Some(lua.create_registry_value(function)?)
            };
            Ok(Entry {
                name: entry.name,
                parent: entry.parent,
                enabled: entry.enabled,
                source: entry.source,
                data: (data, script),
                options: None,
            })
        })
        .collect()
}

fn restore<T>(
    state: &mut Automation,
    kind: Kind,
    entries: Vec<Prepared<T>>,
    store: impl Fn(&mut Automation) -> &mut Store<T>,
) -> Vec<ItemId> {
    let mut ids = Vec::new();
    for entry in entries {
        let parent = entry.parent.map(|n| ids[n]);
        let (data, script) = entry.data;
        let items = store(state);
        let id = items
            .add(Some(&entry.name), parent, false, data)
            .expect("validated parent already installed");
        items.get_mut(id).unwrap().enabled = entry.enabled;
        if let Some(key) = script {
            state.scripts[kind as usize].insert(id, key);
        }
        state.sources[kind as usize].insert(id, entry.source);
        ids.push(id);
    }
    ids
}

impl Automation {
    /// Save the Lua-created named definitions, preserving their creation order.
    pub fn export_named(&self) -> Result<Vec<u8>> {
        let bytes = serde_json::to_vec(&self.definitions()?).map_err(Error::external)?;
        if bytes.len() > MAX_BYTES {
            return Err(Error::runtime("saved automation exceeds 8 MiB"));
        }
        Ok(bytes)
    }

    fn definitions(&self) -> Result<File> {
        Ok(File {
            version: 1,
            stopwatches: stopwatch::export(self),
            triggers: export(
                &self.triggers,
                &self.sources[Kind::Trigger as usize],
                |id, t| {
                    t.patterns
                        .iter()
                        .enumerate()
                        .map(|(i, p)| SavedPattern::save(p, || self.conditions[&id][&i].1.clone()))
                        .collect()
                },
                Some(&self.named_options),
            )?,
            scripts: export(
                &self.named_scripts,
                &self.sources[Kind::Script as usize],
                |_, _| (),
                None,
            )?,
            keys: export(
                &self.keys,
                &self.sources[Kind::Key as usize],
                |_, k| (k.code, k.modifiers),
                None,
            )?,
            aliases: export(
                &self.aliases,
                &self.sources[Kind::Alias as usize],
                |_, a| a.regex.as_ref().map(|re| re.as_str().to_owned()),
                None,
            )?,
            timers: export(
                &self.timers.store,
                &self.sources[Kind::Timer as usize],
                |_, t| {
                    (!t.group).then(|| {
                        let ms = t.interval.as_millis() as u64;
                        if let Some(at) = t.local_time() {
                            SavedInterval::Local {
                                at,
                                once_at: !t.repeating,
                            }
                        } else if !t.first_advance().is_zero() {
                            SavedInterval::Staggered {
                                interval: ms,
                                offset: t.first_advance().as_millis() as u64,
                            }
                        } else if t.repeating {
                            SavedInterval::Repeat(ms)
                        } else {
                            SavedInterval::Once { once: ms }
                        }
                    })
                },
                None,
            )?,
            buttons: export(
                &self.buttons,
                &self.sources[Kind::Button as usize],
                |_, b| b.settings.clone(),
                None,
            )?,
        })
    }

    /// Append trusted definitions without executing Lua. Enabled intervals
    /// start from import time, local times use the next scheduled occurrence,
    /// and dependent timers wait for their parent to fire.
    pub fn import_named(&mut self, lua: &Lua, bytes: &[u8]) -> Result<()> {
        if bytes.len() > MAX_BYTES {
            return Err(Error::runtime("saved automation exceeds 8 MiB"));
        }
        self.install_file(lua, serde_json::from_slice(bytes).map_err(Error::external)?, || Ok(()))
    }

    fn install_file(&mut self, lua: &Lua, file: File, before_install: impl FnOnce() -> Result<()>) -> Result<()> {
        if file.version != 1 {
            return Err(Error::runtime("unknown saved automation version"));
        }
        let scripts = prepare(lua, file.scripts, |()| Ok(None))?;
        let keys = prepare(lua, file.keys, |(code, modifiers)| {
            KeyBinding::new(code, modifiers, String::new())
        })?;
        let mut entries = file.triggers;
        for entry in &entries {
            if let Some(parent) = entry.parent.and_then(|i| entries.get(i)) {
                if parent.options.as_ref().is_some_and(|o| o.once) {
                    return Err(Error::runtime("a one-shot trigger cannot have children"));
                }
            }
        }
        let mut options = Vec::new();
        for entry in &mut entries {
            let mut conditions = HashMap::new();
            let mut wait = 0u64;
            for (index, pattern) in entry.data.iter().enumerate() {
                match pattern {
                    SavedPattern::LuaCondition(source) => {
                        if source.trim().is_empty() {
                            return Err(Error::runtime("Enter a Lua condition that returns a value"));
                        }
                        let function = lua
                            .load(source.as_str())
                            .set_mode(ChunkMode::Text)
                            .set_name(format!("=trigger {} condition {}", entry.name, index + 1))
                            .into_function()?;
                        conditions.insert(index, (lua.create_registry_value(function)?, source.clone()));
                    }
                    SavedPattern::Spacer(lines) => {
                        wait += u64::from(*lines);
                        if index == 0
                            || !entry
                                .options
                                .as_ref()
                                .is_some_and(|o| o.sequence == Some(true) && wait <= u64::from(o.delta))
                        {
                            return Err(Error::runtime("Place spacers after a pattern, select multiline and allow enough additional lines for all spacers"));
                        }
                    }
                    _ => {}
                }
            }
            if let Some(o) = &entry.options {
                if entry.data.is_empty() || o.delta > mud_core::automation::Multiline::MAX_DELTA || o.stay_open > 10000
                {
                    return Err(Error::runtime(
                        "trigger needs patterns, a line window up to 1024 and fire length up to 10000",
                    ));
                }
                if o.once && o.stay_open != 0 {
                    return Err(Error::runtime("set fire length to zero for a one-shot trigger"));
                }
                if o.command.contains(['\r', '\n', '\0']) {
                    return Err(Error::runtime("trigger command must be a single line"));
                }
                if let Some(path) = &o.sound {
                    if path.contains([':', '\0'])
                        || path.split(['/', '\\']).any(|p| matches!(p.trim(), "" | "." | ".."))
                    {
                        return Err(Error::runtime("choose a sound relative to the profile media folder"));
                    }
                }
            }
            options.push((entry.options.take(), conditions));
        }
        let triggers = prepare(lua, entries, |patterns| {
            Ok(Trigger {
                patterns: patterns.into_iter().map(restore_pattern).collect::<Result<_>>()?,
                ..Default::default()
            })
        })?;
        let aliases = prepare(lua, file.aliases, |pattern| {
            Ok(Alias {
                regex: pattern.map(|s| regex(&s).map_err(Error::runtime)).transpose()?,
                command: String::new(),
            })
        })?;
        for timer in &file.timers {
            if let Some(parent) = timer.parent.and_then(|index| file.timers.get(index)) {
                if matches!(
                    parent.data,
                    Some(SavedInterval::Once { .. } | SavedInterval::Local { once_at: true, .. })
                ) {
                    return Err(Error::runtime("a one-shot timer cannot have children"));
                }
                if parent.data.is_some() && matches!(timer.data, Some(SavedInterval::Local { .. })) {
                    return Err(Error::runtime("a local-time timer cannot depend on a parent timer"));
                }
                if parent.data.is_some() && matches!(timer.data, Some(SavedInterval::Staggered { .. })) {
                    return Err(Error::runtime("a staggered timer cannot depend on a parent timer"));
                }
            }
        }
        let timers = prepare(lua, file.timers, |interval| match interval {
            None => Ok(Timer::group()),
            Some(SavedInterval::Repeat(ms)) if ms < 86_400_000 => Ok(Timer::new(Duration::from_millis(ms), true)),
            Some(SavedInterval::Staggered { interval, offset }) if interval < 86_400_000 => {
                Timer::staggered(Duration::from_millis(interval), Duration::from_millis(offset))
                    .ok_or_else(|| Error::runtime("invalid saved timer offset"))
            }
            Some(SavedInterval::Local { at, once_at }) => {
                Timer::at_local(at, once_at).ok_or_else(|| Error::runtime("invalid saved local time"))
            }
            Some(SavedInterval::Once { once }) if (1..86_400_000).contains(&once) => {
                Ok(Timer::new(Duration::from_millis(once), false))
            }
            _ => Err(Error::runtime("invalid saved timer interval")),
        })?;
        for button in &file.buttons {
            let parent = button.parent.and_then(|index| file.buttons.get(index));
            button
                .data
                .check(&button.name, parent.map(|p| &p.data))
                .map_err(|e| Error::runtime(format!("{:?}: {e}", button.name)))?;
        }
        // The profile's present buttons go when others replace them.
        let others = self.buttons.len() - self.sources[Kind::Button as usize].len();
        if !file.buttons.is_empty() && others + file.buttons.len() > buttons::MAX_BUTTONS {
            return Err(Error::runtime("too many buttons, the limit is 512"));
        }
        let buttons = prepare(lua, file.buttons, |settings| {
            Ok(buttons::Button {
                settings,
                ..Default::default()
            })
        })?;
        let watches = stopwatch::prepare(self, file.stopwatches)?;
        before_install()?;
        self.watches.extend(watches);
        for (id, (options, conditions)) in restore(self, Kind::Trigger, triggers, |s| &mut s.triggers)
            .into_iter()
            .zip(options)
        {
            let item = self.triggers.get_mut(id).unwrap();
            let multiple = item.data.patterns.len() > 1;
            let root = item.parent.is_none();
            if item.data.patterns.iter().any(|p| matches!(p, Pattern::Color(..))) {
                self.color_triggers.insert(id);
            }
            if !conditions.is_empty() {
                self.conditions.insert(id, conditions);
            }
            if let Some(o) = options {
                item.data.command = o.command.clone();
                item.data.match_all = o.match_all;
                if multiple && o.sequence.unwrap_or(root) {
                    self.set_line_delta(id, o.delta);
                }
                if o.filter {
                    self.set_filter(id);
                }
                self.set_stay_open(id, o.stay_open);
                if let Some(name) = &o.sound {
                    self.media.set_trigger_sound(id, name.clone());
                }
                if let Some(colors) = o.colorizer {
                    self.set_colorizer(id, colors.map(|c| c.map(|[r, g, b]| mud_core::Color::rgb(r, g, b))));
                }
                self.named_options.insert(id, o);
            } else if root && multiple {
                if self.conditions.contains_key(&id) {
                    self.set_line_delta(id, 0);
                } else {
                    self.multiline.insert(id);
                }
            }
        }
        restore(self, Kind::Script, scripts, |s| &mut s.named_scripts);
        restore(self, Kind::Key, keys, |s| &mut s.keys);
        restore(self, Kind::Alias, aliases, |s| &mut s.aliases);
        restore(self, Kind::Button, buttons, |s| &mut s.buttons);
        let now = self.now();
        for id in restore(self, Kind::Timer, timers, |s| &mut s.timers.store) {
            if self.timers.store.get(id).is_some_and(|t| t.enabled && !t.data.group) {
                self.timers.start(id, now);
            }
        }
        Ok(())
    }
}

// Store::remove also removes descendants. Reject a mixed tree rather than
// deleting someone else's callback when a named folder disappears.
fn check_children<T>(items: &Store<T>, named: &HashMap<ItemId, String>) -> Result<()> {
    for &id in named.keys() {
        if items
            .get(id)
            .is_some_and(|item| item.children.iter().any(|c| !named.contains_key(c)))
        {
            return Err(Error::runtime("named rule contains an external child"));
        }
    }
    Ok(())
}

/// The same definitions as [`Automation::export_named`] writes them, so that an
/// edit and the next automatic save give one file.
pub fn normal_form(bytes: &[u8]) -> Result<Vec<u8>> {
    let file: File = serde_json::from_slice(bytes).map_err(Error::external)?;
    serde_json::to_vec(&file).map_err(Error::external)
}

/// Apply the live editor's definitions, leaving stopwatches, package rules and
/// temporary callbacks intact. Only changed categories receive new IDs. Editing
/// timers restarts enabled named timers from their initial delay. Script bodies
/// that already ran (same name and source) are not executed again on reorder.
/// Existing Lua side effects cannot be undone. Runtime errors go to the normal
/// script error queue, after the definitions have been installed.
/// The commit callback runs after successful compilation and validation, while
/// the state is borrowed. Returning an error leaves the running rules intact.
pub fn replace_named(
    lua: &Lua,
    shared: &SharedAutomation,
    bytes: &[u8],
    before_install: impl FnOnce() -> Result<()>,
) -> Result<()> {
    if bytes.len() > MAX_BYTES {
        return Err(Error::runtime("saved automation exceeds 8 MiB"));
    }
    let mut file: File = serde_json::from_slice(bytes).map_err(Error::external)?;
    if !file.stopwatches.is_empty() {
        return Err(Error::runtime("live editing cannot replace stopwatches"));
    }
    let mut s = shared.borrow_mut();
    let old = s.definitions()?;
    let mut changed = [false; 6];
    macro_rules! stage {
        ($kind:ident, $field:ident, $store:expr) => {
            if file.$field == old.$field {
                file.$field.clear();
            } else {
                changed[Kind::$kind as usize] = true;
                check_children($store, &s.sources[Kind::$kind as usize])?;
            }
        };
    }
    stage!(Trigger, triggers, &s.triggers);
    stage!(Alias, aliases, &s.aliases);
    stage!(Timer, timers, &s.timers.store);
    stage!(Key, keys, &s.keys);
    stage!(Script, scripts, &s.named_scripts);
    stage!(Button, buttons, &s.buttons);
    let button_states = changed[Kind::Button as usize].then(|| s.button_states());

    // Count identical bodies individually. A duplicate added by the user
    // should run even if another copy already initialized this session.
    let slot = Kind::Script as usize;
    let mut ran = HashMap::new();
    if changed[slot] {
        for (&id, source) in &s.sources[slot] {
            if !s.scripts[slot].contains_key(&id) {
                let name = s.named_scripts.get(id).unwrap().name.clone();
                *ran.entry((name, source.clone())).or_insert(0usize) += 1;
            }
        }
    }
    let mut replaced = Vec::new();
    for kind in [
        Kind::Trigger,
        Kind::Alias,
        Kind::Timer,
        Kind::Key,
        Kind::Script,
        Kind::Button,
    ] {
        if changed[kind as usize] {
            replaced.extend(s.sources[kind as usize].keys().map(|&id| (kind, id)));
        }
    }
    // Compilation, validation and registry allocations must all succeed
    // before install_file publishes any item or we release any old key.
    s.install_file(lua, file, before_install)?;
    s.named_changed |= changed.contains(&true);
    for (kind, id) in replaced {
        macro_rules! release {
            ($store:expr) => {{
                let removed = $store.remove(id);
                s.free(lua, kind, &removed);
            }};
        }
        match kind {
            Kind::Trigger => release!(s.triggers),
            Kind::Alias => release!(s.aliases),
            Kind::Timer => release!(s.timers.store),
            Kind::Key => release!(s.keys),
            Kind::Script => release!(s.named_scripts),
            Kind::Button => release!(s.buttons),
        }
    }
    if let Some(states) = button_states {
        s.restore_button_states(states);
    }
    if changed[slot] {
        let mut ids: Vec<_> = s.sources[slot].keys().copied().collect();
        ids.sort_unstable();
        for id in ids {
            let name = s.named_scripts.get(id).unwrap().name.clone();
            if let Some(count) = ran.get_mut(&(name, s.sources[slot][&id].clone())) {
                if *count > 0 {
                    *count -= 1;
                    s.scripts[slot].remove(&id);
                }
            }
        }
        drop(s);
        run_saved_scripts(lua, shared);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (Lua, SharedAutomation) {
        let lua = Lua::new();
        let state = Rc::new(RefCell::new(Automation::with_clock(|| Duration::ZERO)));
        register(&lua, &state).unwrap();
        (lua, state)
    }

    fn button_file(buttons: serde_json::Value) -> Vec<u8> {
        serde_json::json!({"version":1,"aliases":[],"triggers":[],"timers":[],"buttons":buttons})
            .to_string()
            .into_bytes()
    }

    #[test]
    fn buttons_round_trip_run_and_keep_their_state() {
        use serde_json::json;
        let (lua, state) = setup();
        state.borrow_mut().connected = true;
        let mut buttons = json!([
            {"name":"Bar","enabled":true,"source":"error('never')","data":{"group":true,"location":2,"vertical":true,"columns":3,"offset":2,"css":"color: red"}},
            {"name":"Menu","parent":0,"enabled":true,"source":"opened=true","data":{"group":true,"rotation":1}},
            {"name":"Go","parent":1,"enabled":true,"source":"error('oops')","data":{"down":"go","icon":"→"}},
            {"name":"Guard","parent":0,"enabled":true,"source":"pressed=getButtonState()","data":{"toggle":true,"down":"guard","up":"rest"}},
            {"name":"Guard","parent":0,"enabled":true,"source":"","data":{"toggle":true}},
            {"name":"Off","parent":0,"enabled":false,"source":"","data":{}}
        ]);
        replace_named(&lua, &state, &button_file(buttons.clone()), || Ok(())).unwrap();
        let saved = state.borrow().export_named().unwrap();
        let value: serde_json::Value = serde_json::from_slice(&saved).unwrap();
        assert_eq!(value["buttons"][0]["data"]["columns"], 3);
        let (other, copy) = setup();
        copy.borrow_mut().import_named(&other, &saved).unwrap();
        assert_eq!(saved, copy.borrow().export_named().unwrap());
        state.borrow_mut().take_named_change();

        // The page learns of the scripts and commands no more than it needs.
        let views = serde_json::to_value(state.borrow().button_views()).unwrap();
        assert_eq!(views.as_array().unwrap().len(), 5);
        assert!(!views.to_string().contains("guard\"") && !views.to_string().contains("rest"));
        let ids: Vec<_> = views
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["id"].as_i64().unwrap() as i32)
            .collect();
        let press = |id| buttons::activate(&lua, &state, id).unwrap();

        assert!(!press(ids[0]) && state.borrow().errors.is_empty());
        assert!(!press(ids[1]));
        assert!(lua.globals().get::<bool>("opened").unwrap());
        assert!(press(ids[2]));
        assert!(state.borrow().errors[0].contains("oops"));
        let origin = state.borrow_mut().take_error_origins().remove(&0).unwrap();
        assert_eq!(state.borrow().origin_position(origin), Some(("buttons", 2)));
        assert!(press(ids[3]));
        assert_eq!(lua.globals().get::<i32>("pressed").unwrap(), 2);
        assert!(!state.borrow_mut().take_named_change(), "a click is not an edit");
        assert_eq!(saved, state.borrow().export_named().unwrap());

        // An edit keeps what is pressed, by name and order.
        buttons[3]["data"]["down"] = "guard me".into();
        replace_named(&lua, &state, &button_file(buttons.clone()), || Ok(())).unwrap();
        let views = serde_json::to_value(state.borrow().button_views()).unwrap();
        assert_eq!(
            (&views[3]["checked"], &views[4]["checked"]),
            (&json!(true), &json!(false))
        );
        assert!(!press(ids[3]), "an old number does nothing");
        assert!(press(views[3]["id"].as_i64().unwrap() as i32));
        let sent: Vec<_> = state.borrow().outbox.iter().map(|o| format!("{o:?}")).collect();
        assert!(sent.len() == 3 && sent[2].contains("rest"), "{sent:?}");

        // Disabled parents, a lost connection and a pause all stop a click.
        let guard = views[3]["id"].as_i64().unwrap() as i32;
        lua.load("assert(hideToolBar('Bar'))").exec().unwrap();
        assert!(state.borrow_mut().take_named_change());
        assert!(!press(guard));
        lua.load("assert(showToolBar('Bar'))").exec().unwrap();
        state.borrow_mut().connected = false;
        assert!(!press(guard));
        state.borrow_mut().connected = true;
        state.borrow_mut().paused = true;
        assert!(!press(guard));
        state.borrow_mut().paused = false;
        assert!(press(guard));

        // A file without the section, as every older one, removes them.
        replace_named(
            &lua,
            &state,
            br#"{"version":1,"aliases":[],"triggers":[],"timers":[]}"#,
            || Ok(()),
        )
        .unwrap();
        let s = state.borrow();
        assert!(s.buttons.is_empty() && s.scripts[Kind::Button as usize].is_empty());
        assert!(!String::from_utf8(s.export_named().unwrap())
            .unwrap()
            .contains("buttons"));
    }

    #[test]
    fn buttons_from_a_file_are_checked_before_anything_changes() {
        use serde_json::json;
        let (lua, state) = setup();
        let bar = |data: serde_json::Value| json!({"name":"Bar","enabled":true,"source":"","data":data});
        let under = |data: serde_json::Value| json!([bar(json!({"group":true})),{"name":"b","parent":0,"enabled":true,"source":"","data":data}]);
        let group = |key: &str, value: serde_json::Value| {
            let mut data = json!({"group":true});
            data[key] = value;
            json!([bar(data)])
        };
        let long = "x".repeat(4097);
        for (bad, why) in [
            (json!([bar(json!({}))]), "belongs in"),
            (
                json!([bar(json!({"group":true})), {"name":"a","parent":0,"enabled":true,"source":"","data":{}}, {"name":"b","parent":1,"enabled":true,"source":"","data":{}}]),
                "belongs in",
            ),
            (
                json!([{"name":"","enabled":true,"source":"","data":{"group":true}}]),
                "name",
            ),
            (
                json!([{"name":"x".repeat(257),"enabled":true,"source":"","data":{"group":true}}]),
                "name",
            ),
            (group("location", json!(4)), "position"),
            (group("location", json!(-1)), "position"),
            (group("columns", json!(100)), "position"),
            (group("offset", json!(1)), "position"),
            (group("css", json!(long)), "style sheet"),
            (group("server", json!(true)), "unknown field"),
            (under(json!({"rotation":3})), "position"),
            (under(json!({"icon":"four"})), "icon"),
            (under(json!({"icon":"a\n"})), "icon"),
            (under(json!({"down":"look\nquit"})), "single line"),
            (under(json!({"up":"look\rquit"})), "single line"),
            (under(json!({"down":long})), "single line"),
            (
                json!([{"name":"Bar","enabled":true,"source":"if then","data":{"group":true}}]),
                "saved automation",
            ),
            (
                serde_json::Value::Array(vec![bar(json!({"group":true})); 513]),
                "too many buttons",
            ),
        ] {
            let error = replace_named(&lua, &state, &button_file(bad), || panic!("{why}")).unwrap_err();
            assert!(error.to_string().contains(why), "{why}: {error}");
        }
        assert!(state.borrow().buttons.is_empty());
        // The limit counts the buttons of scripts too, and not the replaced ones.
        lua.load("assert(tempButtonToolbar('temp',0,0))").exec().unwrap();
        let bars = |n| button_file(serde_json::Value::Array(vec![bar(json!({"group":true})); n]));
        assert!(replace_named(&lua, &state, &bars(512), || panic!()).is_err());
        replace_named(&lua, &state, &bars(511), || Ok(())).unwrap();
        assert!(replace_named(&lua, &state, &bars(512), || panic!()).is_err());
        replace_named(&lua, &state, &bars(510), || Ok(())).unwrap();
        lua.load("assert(tempButton('temp','one',0)); assert(not tempButton('temp','two',0))")
            .exec()
            .unwrap();
    }

    #[test]
    fn local_times_round_trip_and_reject_invalid_edits_before_commit() {
        use serde_json::json;
        let (lua, state) = setup();
        let mut file = json!({"version":1,"aliases":[],"triggers":[],"timers":[
            {"name":"folder","enabled":true,"source":"","data":null},
            {"name":"daily","parent":0,"enabled":true,"source":"","data":{"at":0,"onceAt":false}},
            {"name":"last","enabled":false,"source":"","data":{"at":86399999,"onceAt":true}},
            {"name":"child","parent":1,"enabled":true,"source":"","data":1000}
        ]});
        replace_named(&lua, &state, file.to_string().as_bytes(), || Ok(())).unwrap();
        let bytes = state.borrow().export_named().unwrap();
        let saved: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        for i in [1, 2] {
            assert_eq!(saved["timers"][i]["data"], file["timers"][i]["data"]);
        }
        let (lua, state) = setup();
        state.borrow_mut().import_named(&lua, &bytes).unwrap();
        assert_eq!(bytes, state.borrow().export_named().unwrap());
        for (index, invalid) in [
            (2, json!({"at":86400000,"onceAt":false})),
            (2, json!({"at":-1,"onceAt":false})),
            (2, json!({"at":0})),
            (2, json!({"at":0,"onceAt":1})),
            (2, json!({"at":0,"onceAt":false,"offset":10})),
            (3, json!({"at":1,"onceAt":false})),
            (1, json!({"at":0,"onceAt":true})),
        ] {
            let data = std::mem::replace(&mut file["timers"][index]["data"], invalid);
            assert!(replace_named(&lua, &state, file.to_string().as_bytes(), || panic!(
                "invalid timer committed"
            ))
            .is_err());
            file["timers"][index]["data"] = data;
        }
        assert_eq!(bytes, state.borrow().export_named().unwrap());
    }

    #[test]
    fn editor_conditions_are_staged_and_survive_restart() {
        let (lua, state) = setup();
        let mut file = serde_json::json!({"version":1,"aliases":[],"timers":[],"triggers":[
            {"name":"sequence","enabled":true,"source":"hit=multimatches[3][1]","options":{"sequence":true,"delta":1},
              "data":[{"lua_condition":"return line == 'start'"},{"spacer":1},{"exact":"finish"}]},
            {"name":"red","enabled":true,"source":"","data":[{"color":[1,-1]}]}
        ]});
        replace_named(&lua, &state, file.to_string().as_bytes(), || Ok(())).unwrap();
        let bytes = state.borrow().export_named().unwrap();
        let (lua, state) = setup();
        state.borrow_mut().import_named(&lua, &bytes).unwrap();
        assert!(state.borrow().needs_line_styles());
        assert_eq!(bytes, state.borrow().export_named().unwrap());
        for bad in [
            serde_json::json!({"lua_condition":"return ("}),
            serde_json::json!({"spacer":2}),
            serde_json::json!({"color":[256,-1]}),
        ] {
            file["triggers"][0]["data"][0] = bad;
            assert!(replace_named(&lua, &state, file.to_string().as_bytes(), || panic!()).is_err());
        }
        for line in ["start", "finish"] {
            lua.globals().set("line", line).unwrap();
            process_line(&lua, &state, line, false).unwrap();
        }
        assert_eq!(lua.globals().get::<String>("hit").unwrap(), "finish");
        replace_named(
            &lua,
            &state,
            br#"{"version":1,"aliases":[],"timers":[],"triggers":[]}"#,
            || Ok(()),
        )
        .unwrap();
        assert!(!state.borrow().needs_line_styles());
        assert!(state.borrow().conditions.is_empty());
    }

    #[test]
    fn blank_patterns_in_a_saved_file_are_kept_and_match_nothing() {
        let (lua, state) = setup();
        let file = serde_json::json!({"version":1,"aliases":[],"timers":[],"triggers":[
          {"name":"blank","enabled":true,"source":"blank=true","data":[{"substring":""},{"regex":""}]},
          {"name":"pair","enabled":true,"source":"pair=multimatches[2][1]","data":[{"exact":""},{"substring":"rain"},{"begin":""},{"exact":"wind"}],
            "options":{"sequence":true,"delta":1}},
          {"name":"line","enabled":true,"source":"same=#multimatches","data":[{"substring":"rain"},{"substring":""}],
            "options":{"sequence":true,"delta":0}}
        ]});
        replace_named(&lua, &state, file.to_string().as_bytes(), || Ok(())).unwrap();
        for text in ["sun", "rain", "wind"] {
            process_line(&lua, &state, text, false).unwrap();
        }
        lua.load("assert(blank==nil, 'blank'); assert(pair=='wind', pair); assert(same==1, same)")
            .exec()
            .unwrap();
        let saved: serde_json::Value = serde_json::from_slice(&state.borrow().export_named().unwrap()).unwrap();
        for i in 0..3 {
            assert_eq!(saved["triggers"][i]["data"], file["triggers"][i]["data"]);
        }
    }

    #[test]
    fn advanced_named_triggers_roundtrip_and_replace_atomically() {
        let (lua, state) = setup();
        let mut file = serde_json::json!({"version":1,"aliases":[],"timers":[],"triggers":[
          {"name":"storm","enabled":true,"source":"hits=(hits or 0)+1","data":[{"substring":"rain"},{"exact":"wind"}],
            "options":{"sequence":true,"delta":1,"filter":true,"match_all":true,"stay_open":2,"command":"hide","sound":"weather/rain.wav","colorizer":[[1,2,3],null]}}
        ]});
        replace_named(&lua, &state, file.to_string().as_bytes(), || Ok(())).unwrap();
        let saved = state.borrow().export_named().unwrap();
        let (lua, state) = setup();
        state.borrow_mut().import_named(&lua, &saved).unwrap();
        assert_eq!(saved, state.borrow().export_named().unwrap());
        file["triggers"][0]["options"]["sound"] = "../outside.wav".into();
        assert!(replace_named(&lua, &state, file.to_string().as_bytes(), || panic!()).is_err());
        let home = tempfile::tempdir().unwrap();
        let weather = home.path().join("media/weather");
        std::fs::create_dir_all(&weather).unwrap();
        std::fs::write(weather.join("rain.wav"), b"RIFF0000WAVE").unwrap();
        state.borrow_mut().media.home = Some(home.path().into());
        process_line(&lua, &state, "rain", false).unwrap();
        assert!(lua.globals().get::<Option<i32>>("hits").unwrap().is_none());
        process_line(&lua, &state, "wind", false).unwrap();
        assert_eq!(lua.globals().get::<i32>("hits").unwrap(), 1);
        assert_eq!(state.borrow().media.active().len(), 1);
        for _ in 0..3 {
            process_line(&lua, &state, "clear", false).unwrap();
        }
        assert_eq!(lua.globals().get::<i32>("hits").unwrap(), 3);
        replace_named(
            &lua,
            &state,
            br#"{"version":1,"aliases":[],"timers":[],"triggers":[]}"#,
            || Ok(()),
        )
        .unwrap();
        let s = state.borrow();
        assert!(
            s.named_options.is_empty()
                && s.filters.is_empty()
                && s.sequences.is_empty()
                && s.colorizers.is_empty()
                && s.media.triggers.is_empty()
        );
    }

    #[test]
    fn named_filter_passes_first_literal_or_each_regex_capture_to_children() {
        let (lua, state) = setup();
        let mut file = serde_json::json!({"version":1,"aliases":[],"timers":[],"triggers":[
          {"name":"parent","enabled":true,"source":"","data":[{"substring":"rain"}],
            "options":{"filter":true,"match_all":true}},
          {"name":"child","parent":0,"enabled":true,"source":"hits=(hits or 0)+1","data":[{"exact":"rain"}]}
        ]});
        replace_named(&lua, &state, file.to_string().as_bytes(), || Ok(())).unwrap();
        process_line(&lua, &state, "rain and rain", false).unwrap();
        assert_eq!(lua.globals().get::<i32>("hits").unwrap(), 1);
        file["triggers"][0]["data"][0] = serde_json::json!({"regex":"(rain)"});
        replace_named(&lua, &state, file.to_string().as_bytes(), || Ok(())).unwrap();
        lua.globals().set("hits", 0).unwrap();
        process_line(&lua, &state, "rain and rain", false).unwrap();
        assert_eq!(lua.globals().get::<i32>("hits").unwrap(), 2);
    }

    #[test]
    fn live_edits_preserve_unrelated_state_and_reject_invalid_batches() {
        let (lua, state) = setup();
        lua.load(
            r#"
            createStopWatch("watch",true)
            setStopWatchPersistence("watch",true)
            tempAlias("^temp$",function() temp=true end)
            permAlias("old","","^old$","old=true")
            permTimer("clock","",1,"tick=true")
            enableTimer("clock")
        "#,
        )
        .exec()
        .unwrap();
        let id = state.borrow().timers.store.first_named("clock").unwrap();
        state
            .borrow_mut()
            .install_alias(&lua, "package", None, Alias::default(), None)
            .unwrap();
        let mut file = state.borrow().definitions().unwrap();
        file.stopwatches.clear();
        file.aliases[0].name = "new".into();
        file.aliases[0].data = Some("^new$".into());
        file.aliases[0].source = "new=true".into();
        let valid = serde_json::to_vec(&file).unwrap();
        file.timers[0].source = "function(".into();
        state.borrow_mut().take_named_change();
        assert!(
            replace_named(&lua, &state, &serde_json::to_vec(&file).unwrap(), || panic!(
                "invalid batch reached commit"
            ))
            .is_err()
        );
        assert!(!state.borrow_mut().take_named_change());
        assert!(process_command(&lua, &state, "old").unwrap());
        let error = replace_named(&lua, &state, &valid, || Err(Error::runtime("save refused"))).unwrap_err();
        assert!(error.to_string().contains("save refused"));
        assert!(!state.borrow_mut().take_named_change());
        assert!(process_command(&lua, &state, "old").unwrap());
        replace_named(&lua, &state, &valid, || Ok(())).unwrap();
        assert!(state.borrow_mut().take_named_change());
        assert_eq!(state.borrow().timers.store.first_named("clock"), Some(id));
        assert!(state.borrow().aliases.first_named("package").is_some());
        assert_eq!(state.borrow().definitions().unwrap().stopwatches.len(), 1);
        assert!(!process_command(&lua, &state, "old").unwrap());
        assert!(process_command(&lua, &state, "new").unwrap());
        assert!(process_command(&lua, &state, "temp").unwrap());
        lua.load("assert(old and new and temp)").exec().unwrap();
    }

    #[test]
    fn live_scripts_only_initialize_new_changed_or_pending_bodies_once() {
        let (lua, state) = setup();
        let install = |scripts: serde_json::Value| {
            let data = serde_json::json!({"version":1,"scripts":scripts,"aliases":[],"timers":[],"triggers":[]});
            replace_named(&lua, &state, &serde_json::to_vec(&data).unwrap(), || Ok(())).unwrap();
        };
        let body = |name: &str, enabled: bool, source: &str| {
            serde_json::json!({
                "name":name, "enabled":enabled, "source":source, "data":null
            })
        };
        let same = body("same", true, "counter=(counter or 0)+1");
        let pending = body("pending", false, "later=true");
        install(serde_json::json!([same, pending, body("change", true, "value=1")]));
        lua.load("assert(counter==1 and value==1 and not later)")
            .exec()
            .unwrap();
        install(serde_json::json!([body("change", true, "value=2"), same, pending]));
        lua.load("assert(counter==1 and value==2 and not later)")
            .exec()
            .unwrap();
        install(serde_json::json!([same, same, body("pending", true, "later=true")]));
        lua.load("assert(counter==2 and later)").exec().unwrap();
        install(serde_json::json!([]));
        assert!(state.borrow().named_scripts.roots().is_empty());
    }

    #[test]
    fn round_trip_preserves_names_groups_timer_state_and_actions_only() {
        let (lua, source) = setup();
        lua.load(
            r#"
            tempAlias("never", function() end)
            permAlias("folder","","","")
            permAlias("duplicate","folder","^go (.+)$","hit=matches[2]")
            permAlias("duplicate","","^x$","hit='x'")
            disableAlias("folder")
            permRegexTrigger("both","",{"^ok","(yes)$"},"seen=multimatches[2][2]")
            permPromptTrigger("silent","","bad=true")
            disableTrigger("silent")
            permTimer("clock","",1.25,"elapsed=true")
            enableTimer("clock")
            permTimer("off","",0.1,"bad=true")
        "#,
        )
        .exec()
        .unwrap();
        source
            .borrow_mut()
            .install_trigger(&lua, "package-only", None, Trigger::default(), None)
            .unwrap();
        let bytes = source.borrow().export_named().unwrap();
        let (lua, dest) = setup();
        lua.load("tempTrigger('skip',function() end)").exec().unwrap();
        dest.borrow_mut().import_named(&lua, &bytes).unwrap();
        assert_eq!(dest.borrow().export_named().unwrap(), bytes);
        assert_eq!(dest.borrow().next_timer_in(), Some(Duration::from_millis(1250)));
        lua.load(
            r#"
            assert(exists("duplicate","alias")==2 and exists("package-only","trigger")==0)
            assert(hit==nil and seen==nil and elapsed==nil and bad==nil)
        "#,
        )
        .exec()
        .unwrap();
        assert!(!process_command(&lua, &dest, "go home").unwrap());
        lua.load("enableAlias('folder')").exec().unwrap();
        assert!(process_command(&lua, &dest, "go home").unwrap());
        process_line(&lua, &dest, "ok yes", true).unwrap();
        lua.load("assert(hit=='home' and seen=='yes' and bad==nil)")
            .exec()
            .unwrap();
    }

    #[test]
    fn never_promotes_children_of_external_groups() {
        let (lua, state) = setup();
        state
            .borrow_mut()
            .install_alias(&lua, "Package", None, Alias::default(), None)
            .unwrap();
        lua.load(r#"permAlias("child","Package","^look$","hit=true")"#)
            .exec()
            .unwrap();
        assert!(state
            .borrow()
            .export_named()
            .unwrap_err()
            .to_string()
            .contains("parent belongs to a package"));
    }

    #[test]
    fn invalid_last_item_never_installs_a_partial_batch() {
        let (lua, source) = setup();
        lua.load(r#"permPromptTrigger("first","","hit=true"); permTimer("last","",2,"hit=true")"#)
            .exec()
            .unwrap();
        let saved: serde_json::Value = serde_json::from_slice(&source.borrow().export_named().unwrap()).unwrap();
        use serde_json::json;
        for (key, value) in [
            ("source", json!("not valid Lua")),
            ("source", json!("\x1bLua")),
            ("parent", json!(0)),
            ("data", json!(86_400_000)),
        ] {
            let mut bad = saved.clone();
            bad["timers"][0][key] = value;
            let mut state = Automation::new();
            assert!(state.import_named(&lua, &serde_json::to_vec(&bad).unwrap()).is_err());
            assert!(state.triggers.is_empty() && state.timers.store.is_empty());
            assert_eq!(state.script_count(), 0);
        }
    }
}
