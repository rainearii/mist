// Ported from Mudlet src/TLuaInterpreterMudletObjects.cpp, src/Host.cpp
// (raiseEvent) at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2013-2026 by Stephen Lyons,
// 2014-2017 by Ahmed Charles, 2016 by Eric Wallace, 2016 by Chris Leacy,
// 2016-2018 by Ian Adkins, 2017 by Chris Reid, 2022-2025 by Lecker Kebap,
// 2018 by Huadong Qi. GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

//! Triggers, aliases, timers and events for scripts (ported from Mudlet's
//! `TLuaInterpreterMudletObjects` and `Host::raiseEvent`), over
//! [`mud_core::automation`].
//!
//! Function names, arguments, return values and messages are Mudlet's. The
//! engine below them is not: the core says what matches or is due, and
//! [`process_line`], [`process_command`], [`run_timers`] and [`raise_event`]
//! here run the scripts, with no borrow of the state held while a script
//! runs. A script may therefore create, disable or kill anything, itself
//! included; what it removes is gone at once (Mudlet marks it and deletes it
//! later).

pub(crate) mod capture_globals;
mod complex;
pub use capture_globals::{building_capture_tables, flush as materialize_globals};
mod inspect;
mod keys;
mod named;
pub use named::run_saved_scripts;
pub(crate) mod stuck;
pub use stuck::release;
pub use stuck::with_caller;
mod linetrigger;
mod pass;
mod probe;
pub use probe::Probe;
mod permtimer;
mod permtrigger;
mod persistence;
pub use persistence::{normal_form, replace_named};
mod pump;
pub use keys::{dispatch_key, dispatch_key_with_edit, KeyBinding};
pub mod buttons;
pub mod commands;
pub mod media;
pub mod speech;
mod stopwatch;
pub mod wire;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use mlua::{Function, Lua, MultiValue, RegistryKey, Value};
use mud_core::automation::{
    trigger_fired, Alias, Aliases, Capture, Item, ItemId, LineInput, Match, Pattern, Regex, Store, Timer, Timers,
    Trigger, Triggers,
};

use crate::{ret, warn, ApiError, ApiFn, Args, Registrar, Ret, SharedFn};

#[derive(Clone, Copy)]
pub(crate) enum Kind {
    Trigger,
    Alias,
    Key,
    Script,
    Timer,
    Button,
}

/// The host sends these in order. Only commands need the game encoding and line ending.
#[derive(Debug, PartialEq, Eq)]
pub enum Outgoing {
    Command(String),
    EncodedCommand(Vec<u8>),
    Raw(Vec<u8>),
    Channel102(Vec<u8>),
    /// Complete Telnet subnegotiation, ready for a raw write.
    Gmcp(Vec<u8>),
    Atcp(Vec<u8>),
    Msdp(Vec<u8>),
}

/// Transport selected by the host. SSH reports the channel actually opened.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Transport {
    #[default]
    Telnet,
    Tls,
    SshShell,
    SshSubsystem,
}

/// Combined requests from every rule matching this logical line.
#[derive(Default)]
pub struct LineOutput {
    pub hide_output: bool,
    pub omit_log: bool,
    /// Trigger output joined the line that fired. `Some(true)`: the pass
    /// left that line unterminated, so the caller ends it in its own streams.
    pub joined: Option<bool>,
    /// The line that fired as the triggers left it, before it was wrapped.
    pub row: Option<mud_core::buffer::Line>,
    /// Rows the final wrap pushed out of the buffer.
    pub trimmed: usize,
}

/// What a profile runs by itself, and the script functions that belong to it.
pub struct Automation {
    pub triggers: Triggers,
    pass: pass::Pass,
    index: mud_core::automation::TriggerIndex,
    pending_triggers: inspect::Pending,
    pending_aliases: inspect::Pending,
    pending_keys: inspect::Pending,
    pub(crate) killed_timers: HashSet<ItemId>,
    offline_purge: Duration,
    line_output: LineOutput,
    named_options: HashMap<ItemId, persistence::TriggerOptions>,
    multiline: HashSet<ItemId>,
    trigger_groups: HashSet<ItemId>,
    filters: HashSet<ItemId>,
    color_triggers: HashSet<ItemId>,
    colorizers: HashMap<ItemId, [Option<mud_core::Color>; 2]>,
    conditions: HashMap<ItemId, HashMap<usize, (RegistryKey, String)>>,
    stay_open: HashMap<ItemId, u32>,
    remaining_open: HashMap<ItemId, u32>,
    /// Goes up whenever a trigger is held open.
    opened: u64,
    sequences: HashMap<ItemId, mud_core::automation::Multiline<Option<Rc<Source>>>>,
    // Retain source only for named Lua constructors. XML is reloaded
    // from its trusted archive, and callbacks can be arbitrary closures.
    sources: [HashMap<ItemId, String>; 6],
    watches: stopwatch::Watches,
    named_changed: bool,
    line_skips: HashMap<ItemId, u32>,
    pub aliases: Aliases,
    keys: Store<KeyBinding>,
    named_scripts: Store<Option<named::PackageBody>>,
    script_events: HashMap<String, Vec<ItemId>>,
    package_roots: HashMap<String, [Vec<ItemId>; 4]>,
    package_sources: HashMap<String, String>,
    temporary_owners: [HashMap<ItemId, String>; 6],
    pub(crate) remove_handlers: Option<RegistryKey>,
    pub(crate) list_events: Option<RegistryKey>,
    held_modifiers: i32,
    pub timers: Timers,
    running_timers: Vec<ItemId>,
    pump: pump::Pump,
    /// Script functions by item, one map per [`Kind`].
    scripts: [HashMap<ItemId, RegistryKey>; 6],
    /// Names of the global functions to call, by event name.
    handlers: HashMap<String, Vec<String>>,
    /// Commands that triggers, aliases and timers want sent to the game;
    /// the host takes them out.
    pub outbox: Vec<Outgoing>,
    /// Session-only emergency stop. Leave individual enabled flags and timer
    /// deadlines alone. Overdue timers fire once on the next tick after resume.
    pub paused: bool,
    /// The game was opened with nothing running, so that the player can repair
    /// it. Nothing in this session ends it, and nothing saves it.
    pub safe: bool,
    /// A host that only asks what triggers match. No script or action runs while set.
    pub probe: Option<Probe>,
    /// A stop the session's loop has not taken yet. It may come mid-line.
    pub interrupt: crate::interrupt::Interrupt,
    pub(crate) mmcp_active: bool,
    /// Connection state supplied by the host for sendGMCP.
    pub connected: bool,
    pub transport: Transport,
    /// Configured server and optional address used by the current connection.
    pub server: (String, u16),
    pub peer: Option<(String, u16)>,
    pub gmcp_enabled: bool,
    pub atcp_enabled: bool,
    /// Original spelling of the last successfully decoded Char.Vitals package.
    pub vitals_package: Option<String>,
    /// Modules that send partial updates instead of replacing the whole table.
    pub gmcp_merge: HashSet<String>,
    pub(crate) held: crate::json::Held,
    /// Mudlet passes arbitrary Lua bytes through on ASCII profiles.
    pub ascii_profile: bool,
    pub wire: wire::Wire,
    buttons: Store<buttons::Button>,
    last_button_state: i32,
    pub commands: commands::Commands,
    pub speech: speech::Speech,
    pub media: media::Media,
    /// Unsplit commands requested for display, including those caught by aliases.
    pub command_echoes: Vec<String>,
    /// An empty separator disables splitting.
    pub command_separator: String,
    pub command_echo_mode: crate::config::CommandEchoMode,
    // Command temporarily restored to an alias, and the value owed after its pass.
    parked_command: Option<(Value, Value)>,
    alias_depth: usize,
    alias_stopped: bool,
    send_allowed: Option<bool>,
    /// Errors of scripts that ran here; the host takes them out to show.
    held_items: Vec<stuck::Held>,
    pub errors: Vec<String>,
    error_origins: HashMap<usize, RuleOrigin>,
    script_revision: u64,
    clock: Box<dyn Fn() -> Duration>,
}

/// Host-only identity captured at callback dispatch, independent of Lua error text.
/// IDs increase within each store. Only setScript can change a body in place.
#[derive(Clone, Copy)]
pub struct RuleOrigin {
    kind: Kind,
    id: ItemId,
    /// Zero-based pattern index for a failure in a Lua condition.
    pub condition: Option<usize>,
    script_revision: u64,
}

impl Automation {
    fn origin(&self, kind: Kind, id: ItemId) -> RuleOrigin {
        RuleOrigin {
            kind,
            id,
            condition: None,
            script_revision: self.script_revision,
        }
    }

    fn report_callback(&mut self, origin: RuleOrigin, message: String) {
        if self.active_origin(origin) {
            self.error_origins.insert(self.errors.len(), origin);
        }
        self.errors.push(message);
    }

    fn active_origin(&self, origin: RuleOrigin) -> bool {
        (!matches!(origin.kind, Kind::Script) || origin.script_revision == self.script_revision)
            && self.sources[origin.kind as usize].contains_key(&origin.id)
    }

    pub fn take_error_origins(&mut self) -> HashMap<usize, RuleOrigin> {
        std::mem::take(&mut self.error_origins)
    }

    pub fn origin_category(&self, origin: RuleOrigin) -> Option<&'static str> {
        self.active_origin(origin).then_some(match origin.kind {
            Kind::Trigger => "triggers",
            Kind::Alias => "aliases",
            Kind::Timer => "timers",
            Kind::Key => "keys",
            Kind::Script => "scripts",
            Kind::Button => "buttons",
        })
    }

    /// Same ascending ItemId order as persistence::export. Called on editor open only.
    pub fn origin_position(&self, origin: RuleOrigin) -> Option<(&'static str, usize)> {
        let category = self.origin_category(origin)?;
        let index = self.sources[origin.kind as usize]
            .keys()
            .filter(|&&id| id < origin.id)
            .count();
        Some((category, index))
    }
}

pub type SharedAutomation = Rc<RefCell<Automation>>;

impl Default for Automation {
    fn default() -> Self {
        Self::new()
    }
}

impl Automation {
    /// With timers on the system's monotonic clock.
    pub fn new() -> Self {
        let start = Instant::now();
        Self::with_clock(move || start.elapsed())
    }

    /// With timers on `clock`: the time since any fixed start.
    pub fn with_clock(clock: impl Fn() -> Duration + 'static) -> Self {
        Self {
            triggers: Triggers::new(),
            pass: pass::Pass::default(),
            index: Default::default(),
            pending_triggers: Default::default(),
            pending_aliases: Default::default(),
            pending_keys: Default::default(),
            killed_timers: Default::default(),
            offline_purge: clock().saturating_add(Self::PURGE_INTERVAL),
            line_output: LineOutput::default(),
            named_options: HashMap::new(),
            multiline: HashSet::new(),
            trigger_groups: HashSet::new(),
            filters: HashSet::new(),
            color_triggers: HashSet::new(),
            colorizers: HashMap::new(),
            conditions: HashMap::new(),
            stay_open: HashMap::new(),
            remaining_open: HashMap::new(),
            opened: 0,
            sequences: HashMap::new(),
            sources: Default::default(),
            watches: Default::default(),
            named_changed: false,
            line_skips: HashMap::new(),
            aliases: Aliases::new(),
            timers: Timers::new(),
            running_timers: Vec::new(),
            pump: pump::Pump::default(),
            scripts: Default::default(),
            keys: Store::new(),
            named_scripts: Store::new(),
            script_events: HashMap::new(),
            package_roots: HashMap::new(),
            package_sources: HashMap::new(),
            temporary_owners: Default::default(),
            remove_handlers: None,
            list_events: None,
            held_modifiers: 0,
            handlers: HashMap::new(),
            outbox: Vec::new(),
            paused: false,
            safe: false,
            probe: None,
            interrupt: Default::default(),
            mmcp_active: false,
            connected: false,
            transport: Transport::default(),
            server: Default::default(),
            peer: None,
            gmcp_enabled: false,
            atcp_enabled: false,
            vitals_package: None,
            gmcp_merge: HashSet::from(["Char.Status".into()]),
            held: Default::default(),
            ascii_profile: false,
            wire: wire::Wire::default(),
            buttons: Store::new(),
            last_button_state: 1,
            commands: Default::default(),
            speech: Default::default(),
            media: Default::default(),
            command_echoes: Vec::new(),
            command_separator: ";;".into(),
            command_echo_mode: crate::config::CommandEchoMode::Script,
            parked_command: None,
            alias_depth: 0,
            alias_stopped: false,
            send_allowed: None,
            held_items: Vec::new(),
            errors: Vec::new(),
            error_origins: HashMap::new(),
            script_revision: 0,
            clock: Box::new(clock),
        }
    }

    pub fn take_named_change(&mut self) -> bool {
        std::mem::take(&mut self.named_changed)
    }

    pub fn named_change(&self) -> bool {
        self.named_changed
    }

    /// For a change that was taken but could not be saved.
    pub fn keep_named_change(&mut self) {
        self.named_changed = true;
    }

    pub fn set_trigger_group(&mut self, id: ItemId) {
        self.trigger_groups.insert(id);
    }

    /// Pass the captures of this XML trigger to its children as separate lines.
    pub fn set_filter(&mut self, id: ItemId) {
        self.filters.insert(id);
    }

    pub fn set_colorizer(&mut self, id: ItemId, colors: [Option<mud_core::Color>; 2]) {
        self.colorizers.insert(id, colors);
    }

    pub fn needs_line_styles(&self) -> bool {
        !self.color_triggers.is_empty()
    }

    /// Compiled predicates and editable source keyed by their index in the mixed pattern list.
    pub fn set_conditions(&mut self, lua: &Lua, id: ItemId, conditions: Vec<(usize, Function)>) -> mlua::Result<()> {
        for (index, function) in conditions {
            self.conditions
                .entry(id)
                .or_default()
                .insert(index, (lua.create_registry_value(function)?, String::new()));
        }
        Ok(())
    }

    /// XML trigger conditions can span a configurable number of lines.
    pub fn set_line_delta(&mut self, id: ItemId, delta: u32) {
        self.sequences
            .insert(id, mud_core::automation::Multiline::with_sources(delta));
    }

    /// XML default. Scripts can independently override the live countdown.
    pub fn set_stay_open(&mut self, id: ItemId, lines: u32) {
        if lines == 0 {
            self.stay_open.remove(&id);
        } else {
            self.stay_open.insert(id, lines);
        }
    }

    pub fn filters_transcript(&self) -> bool {
        // Any trigger can gag a line with deleteLine(), including temporary
        // and anonymous scripts that have no named omit_log option.
        !self.triggers.is_empty()
    }

    fn hold_open(&mut self, id: ItemId, lines: u32) {
        self.remaining_open.insert(id, lines);
        self.opened += 1;
    }

    fn begin_trigger_match(&mut self, id: ItemId) {
        if let Some(options) = self.named_options.get(&id) {
            self.line_output.hide_output |= options.hide_output;
            self.line_output.omit_log |= options.omit_log;
            if options.once {
                // Disarm before Lua can feed another matching line. Retain
                // the definition so users can activate it again.
                if let Some(item) = self.triggers.get_mut(id) {
                    item.enabled = false;
                    self.named_changed = true;
                }
                if let Some(sequence) = self.sequences.get_mut(&id) {
                    sequence.clear();
                }
            }
        }
        if let Some(&lines) = self.stay_open.get(&id) {
            self.hold_open(id, lines);
        } else {
            self.remaining_open.remove(&id);
        }
    }

    fn forget_disabled_matches(&mut self) {
        self.remaining_open.retain(|id, _| self.triggers.is_live(*id));
        for (id, sequence) in &mut self.sequences {
            if !self.triggers.is_live(*id) {
                sequence.clear();
            }
        }
    }

    pub fn clear_partial_matches(&mut self) {
        self.remaining_open.clear();
        for sequence in self.sequences.values_mut() {
            sequence.clear();
        }
    }

    pub fn now(&self) -> Duration {
        (self.clock)()
    }

    // Mudlet Host::slot_purgeTemps runs once per minute while offline.
    const PURGE_INTERVAL: Duration = Duration::from_secs(60);

    pub fn set_connected(&mut self, connected: bool) {
        if self.connected && !connected {
            self.offline_purge = self.now().saturating_add(Self::PURGE_INTERVAL);
        }
        self.connected = connected;
    }

    /// No script may start.
    pub fn halted(&self) -> bool {
        self.safe || self.paused || self.interrupt.raised() || self.probe.as_ref().is_some_and(Probe::cancelled)
    }

    /// How long the host may sleep before [`run_timers`] has work.
    pub fn next_timer_in(&self) -> Option<Duration> {
        if self.halted() {
            return None;
        }
        let now = self.now();
        let mut timer = self.timers.next_wait(now);
        if !self.connected
            && (self.pending_triggers.total != 0 || self.pending_aliases.total != 0 || self.pending_keys.total != 0)
        {
            let purge = self.offline_purge.saturating_sub(now);
            timer = Some(timer.unwrap_or(purge).min(purge));
        }
        if self.mmcp_active {
            let poll = Duration::from_millis(50);
            Some(timer.unwrap_or(poll).min(poll))
        } else {
            timer
        }
    }

    /// Install an already compiled package definition. Parent IDs are scoped
    /// to the importing package, even if two archives share group names.
    pub fn install_trigger(
        &mut self,
        lua: &Lua,
        name: &str,
        parent: Option<ItemId>,
        trigger: Trigger,
        action: Option<&Function>,
    ) -> mlua::Result<ItemId> {
        let color = trigger
            .patterns
            .iter()
            .any(|pattern| matches!(pattern, Pattern::Color(..)));
        let id = self
            .triggers
            .add(Some(name), parent, false, trigger)
            .ok_or_else(|| mlua::Error::runtime("could not register package trigger"))?;
        if color {
            self.color_triggers.insert(id);
        }
        if let Some(action) = action {
            self.set_script(lua, Kind::Trigger, id, action)?;
        }
        Ok(id)
    }

    pub fn install_alias(
        &mut self,
        lua: &Lua,
        name: &str,
        parent: Option<ItemId>,
        alias: Alias,
        action: Option<&Function>,
    ) -> mlua::Result<ItemId> {
        let id = self
            .aliases
            .add(Some(name), parent, false, alias)
            .ok_or_else(|| mlua::Error::runtime("could not register package alias"))?;
        if let Some(action) = action {
            self.set_script(lua, Kind::Alias, id, action)?;
        }
        Ok(id)
    }

    /// Package timers start active. Groups hold child timers without
    /// scheduling a separate callback.
    pub fn install_timer(
        &mut self,
        lua: &Lua,
        name: &str,
        parent: Option<ItemId>,
        timer: Timer,
        action: Option<&Function>,
    ) -> mlua::Result<ItemId> {
        let id = self
            .timers
            .add(Some(name), parent, false, timer, self.now())
            .ok_or_else(|| mlua::Error::runtime("could not register package timer"))?;
        if let Some(action) = action {
            self.set_script(lua, Kind::Timer, id, action)?;
        }
        Ok(id)
    }

    fn set_script(&mut self, lua: &Lua, kind: Kind, id: ItemId, function: &Function) -> mlua::Result<()> {
        let key = lua.create_registry_value(function)?;
        let temporary = match kind {
            Kind::Alias => self.aliases.get(id).is_some_and(|i| i.temporary),
            Kind::Timer => self.timers.store.get(id).is_some_and(|i| i.temporary),
            Kind::Trigger => self.triggers.get(id).is_some_and(|i| i.temporary),
            Kind::Key => self.keys.get(id).is_some_and(|i| i.temporary),
            Kind::Button => self.buttons.get(id).is_some_and(|i| i.temporary),
            Kind::Script => false,
        };
        if temporary {
            self.remember_temporary_owner(lua, kind, id);
        }
        if let Some(old) = self.scripts[kind as usize].insert(id, key) {
            lua.remove_registry_value(old)?;
        }
        Ok(())
    }

    fn remember_temporary_owner(&mut self, lua: &Lua, kind: Kind, id: ItemId) {
        if let Some(owner) = self.caller_package(lua) {
            self.temporary_owners[kind as usize].insert(id, owner);
        }
    }

    // An empty source has no callback. An anonymous function, even one
    // with an empty body, still receives its own capture tables.
    fn trigger_reaches_lua(&self, id: ItemId, command: &str) -> bool {
        !command.is_empty()
            || self.scripts[Kind::Trigger as usize].contains_key(&id)
            || self.media.triggers.contains_key(&id)
    }

    fn retire_triggers(&mut self, lua: &Lua, removed: &[Item<Trigger>]) {
        self.pending_triggers.record(removed);
        for item in removed {
            self.pending_triggers.patterns += item.data.conditions().count();
        }
        self.free(lua, Kind::Trigger, removed);
    }

    /// Lets go of the script functions of removed items.
    fn free<T>(&mut self, lua: &Lua, kind: Kind, removed: &[Item<T>]) {
        for item in removed {
            self.temporary_owners[kind as usize].remove(&item.id);
            // A temporary trigger can own named child triggers.
            self.named_changed |= self.sources[kind as usize].remove(&item.id).is_some();
            if matches!(kind, Kind::Trigger) {
                self.line_skips.remove(&item.id);
                self.named_options.remove(&item.id);
                self.multiline.remove(&item.id);
                self.trigger_groups.remove(&item.id);
                self.filters.remove(&item.id);
                self.color_triggers.remove(&item.id);
                self.colorizers.remove(&item.id);
                self.media.triggers.remove(&item.id);
                self.conditions.remove(&item.id);
                self.remaining_open.remove(&item.id);
                self.stay_open.remove(&item.id);
                self.sequences.remove(&item.id);
            }
            if let Some(key) = self.scripts[kind as usize].remove(&item.id) {
                // Fails only for a key of another Lua state.
                let _ = lua.remove_registry_value(key);
            }
        }
    }

    pub(crate) fn handler_count(&self) -> usize {
        self.handlers.values().map(Vec::len).sum::<usize>() + self.script_events.values().map(Vec::len).sum::<usize>()
    }

    /// Number of script functions kept (for tests of clean-up).
    pub fn script_count(&self) -> usize {
        self.scripts.iter().map(HashMap::len).sum()
    }
}

fn script(lua: &Lua, shared: &SharedAutomation, kind: Kind, id: ItemId) -> Option<Function> {
    let s = shared.borrow();
    lua.registry_value(s.scripts[kind as usize].get(&id)?).ok()
}

/// Runs the script of an item; true when it returned `true`. An error goes
/// to [`Automation::errors`] and does not stop the caller.
fn run_script(lua: &Lua, shared: &SharedAutomation, kind: Kind, id: ItemId) -> bool {
    run_script_value(lua, shared, kind, id) == Value::Boolean(true)
}

fn run_script_value(lua: &Lua, shared: &SharedAutomation, kind: Kind, id: ItemId) -> Value {
    let Some(function) = script(lua, shared, kind, id) else {
        return Value::Nil;
    };
    let origin = shared.borrow().origin(kind, id);
    match stuck::call_item(lua, shared, kind, id, || function.call::<Value>(())) {
        Ok(value) => value,
        Err(error) => {
            let what = match kind {
                Kind::Trigger => "trigger",
                Kind::Alias => "alias",
                Kind::Timer => "timer",
                Kind::Key => "keybind",
                Kind::Script => "script",
                Kind::Button => "button",
            };
            shared
                .borrow_mut()
                .report_callback(origin, format!("{what} {id}: {error}"));
            Value::Nil
        }
    }
}

/// Mudlet: the global `matches` a trigger or alias script reads.
fn captures_table(lua: &Lua, found: &Match) -> mlua::Result<mlua::Table> {
    let table = lua.create_table()?;
    for (index, capture) in found.captures.iter().enumerate() {
        table.raw_set(index + 1, capture.text.as_str())?;
    }
    for (name, text) in &found.named {
        table.raw_set(name.as_str(), text.as_str())?;
    }
    Ok(table)
}

// Track tables by Lua identity across nested feeds and alias restores.
// Weak keys never keep a capture table or its contents alive.
const USED_MULTIMATCHES: &str = "mist.used_multimatches";

fn publish_multimatches(lua: &Lua, table: mlua::Table) -> mlua::Result<()> {
    let used = lua.named_registry_value::<mlua::Table>(USED_MULTIMATCHES)?;
    used.raw_set(&table, true)?;
    lua.globals().raw_set("multimatches", table)
}

// Allocate clean globals before publishing captures. Even an allocation
// failure in queue_command must detach both tables before the next fire.
fn with_trigger_globals(lua: &Lua, publish: bool, fire: impl FnOnce() -> mlua::Result<bool>) -> mlua::Result<bool> {
    if !publish {
        return fire();
    }
    let empty = lua.create_table()?;
    let multi = lua.create_table()?;
    let used = lua.named_registry_value::<mlua::Table>(USED_MULTIMATCHES)?;
    used.raw_set(&multi, true)?;
    let result = fire();
    capture_globals::clear(lua, empty, multi)?;
    result
}

fn set_multimatches(lua: &Lua, rows: &[Match]) -> mlua::Result<()> {
    capture_globals::publish(lua, "matches", lua.create_table()?)?;
    let rows = rows.to_vec();
    capture_globals::build(lua, "multimatches", move |lua| {
        let captures = lua.create_table()?;
        for (index, row) in rows.iter().enumerate() {
            captures.raw_set(index + 1, captures_table(lua, row)?)?;
        }
        let used = lua.named_registry_value::<mlua::Table>(USED_MULTIMATCHES)?;
        used.raw_set(&captures, true)?;
        Ok(captures)
    })
}

fn set_matches(lua: &Lua, found: &Match) -> mlua::Result<()> {
    let globals = lua.globals();
    let used = lua.named_registry_value::<mlua::Table>(USED_MULTIMATCHES)?;
    // A single-line fire leaves a table supplied by Lua in place. Once
    // handed out, even an empty table must not be reused by a later fire.
    match globals.raw_get::<Value>("multimatches")? {
        Value::Table(table) if !used.raw_get::<bool>(&table)? => used.raw_set(table, true)?,
        _ => capture_globals::build(lua, "multimatches", |lua| {
            let table = lua.create_table()?;
            let used = lua.named_registry_value::<mlua::Table>(USED_MULTIMATCHES)?;
            used.raw_set(&table, true)?;
            Ok(table)
        })?,
    }
    let found = found.clone();
    capture_globals::build(lua, "matches", move |lua| captures_table(lua, &found))
}

/// Only a running trigger has positions in the main console. Keep this
/// separate from the script-editable matches table and restore it after
/// nested dispatch, even if the callback reports a Lua error.
pub(crate) struct TriggerCapture {
    pub found: Option<Match>,
    layout: Option<Rc<Layout>>,
    offset: i32,
    edits_before: usize,
    rows: Vec<TriggerCapture>,
}

impl TriggerCapture {
    pub fn row(&self, index: usize) -> Option<&Self> {
        self.rows.get(index)
    }

    fn multiple(conditions: &[Match], sources: &[Option<Rc<Source>>]) -> Self {
        let rows = conditions
            .iter()
            .zip(sources)
            .map(|(row, source)| Self {
                found: Some(row.clone()),
                layout: source.as_ref().and_then(|s| s.layout.clone()),
                offset: source.as_ref().map_or(0, |s| s.offset),
                edits_before: source
                    .as_ref()
                    .and_then(|s| s.layout.as_ref())
                    .map_or(0, |layout| layout.edits.borrow().len()),
                rows: Vec::new(),
            })
            .collect();
        Self {
            found: None,
            layout: None,
            offset: 0,
            edits_before: 0,
            rows,
        }
    }

    pub fn select(&self, w: &mut crate::console::Windows, start: i32, len: i32, text: &str) -> bool {
        let start = start.saturating_add(self.offset);
        let Some(layout) = self.layout.as_ref().or(w.active_line.as_ref()) else {
            return w.main.select_section(start, len);
        };
        // Explicit cursor moves to unrelated lines retain Mudlet's
        // cursor-relative selection. Deferred filters stay on the source row.
        if self.layout.is_none() {
            let marker = w
                .main
                .buffer
                .lines
                .get(w.main.cursor().y as usize)
                .map(|line| line.trigger_row);
            if !layout.rows.borrow().iter().any(|row| Some(row.marker) == marker) {
                return w.main.select_section(start, len);
            }
        }
        let start = start as usize;
        let rows = layout.rows.borrow();
        let index = rows.partition_point(|r| r.end <= start);
        let Some(row) = rows.get(index) else {
            return false;
        };
        if start < row.start || start + len as usize > row.end {
            return false;
        }
        let Some(y) = layout.locate(&w.main.buffer, index) else {
            return false;
        };
        let original = (row.indent + start - row.start) as i32;
        let Some((x, length, capture_width)) = layout.adjusted_span(row, original, len, self.edits_before) else {
            return false;
        };
        // Edits before this callback define its initial range. Subsequent
        // partial deletions retain its width, while expansions stay selectable.
        let length = length.max(capture_width);
        // Reject a stale range without disturbing the previous selection.
        if x.saturating_add(capture_width) as usize > w.main.buffer.lines[y].text.len() {
            return false;
        }
        // Old rows no longer have an edit journal. Never select unrelated
        // text if a script has since changed the original span.
        if self
            .layout
            .as_ref()
            .is_some_and(|l| !w.active_line.as_ref().is_some_and(|active| Rc::ptr_eq(l, active)))
        {
            let from = x as usize;
            let Some(body) = w.main.buffer.lines[y].text.get(from..from + length as usize) else {
                return false;
            };
            if !body.iter().copied().eq(text.encode_utf16()) {
                return false;
            }
        }
        length > 0 && w.main.select_section_at(y as i32, x, length)
    }
}

fn run_with_captures(
    lua: &Lua,
    shared: &SharedAutomation,
    kind: Kind,
    id: ItemId,
    found: Option<Match>,
    target: Option<&PaintTarget>,
) -> bool {
    run_in_context(
        lua,
        shared,
        kind,
        id,
        TriggerCapture {
            found,
            layout: target.map(|t| t.layout.clone()),
            edits_before: target.map_or_else(
                || {
                    shared
                        .borrow()
                        .wire
                        .windows
                        .upgrade()
                        .and_then(|w| w.try_borrow().ok()?.active_line.clone())
                        .map_or(0, |layout| layout.edits.borrow().len())
                },
                |t| t.layout.edits.borrow().len(),
            ),
            offset: 0,
            rows: Vec::new(),
        },
    )
}

fn run_in_context(lua: &Lua, shared: &SharedAutomation, kind: Kind, id: ItemId, context: TriggerCapture) -> bool {
    let outer = lua.set_app_data(context);
    let keep = run_script(lua, shared, kind, id);
    if let Some(outer) = outer {
        lua.set_app_data(outer);
    } else {
        lua.remove_app_data::<TriggerCapture>();
    }
    keep
}

/// Gives a line of game text to the triggers.
pub fn process_line(lua: &Lua, shared: &SharedAutomation, text: &str, is_prompt: bool) -> mlua::Result<()> {
    process_formatted_line(lua, shared, text, is_prompt, None)
}

pub fn process_formatted_line(
    lua: &Lua,
    shared: &SharedAutomation,
    text: &str,
    is_prompt: bool,
    style: Option<(&[mud_core::TChar], &mud_core::Palette)>,
) -> mlua::Result<()> {
    dispatch_line(
        lua,
        shared,
        LineInput {
            regex_text: None,
            text,
            is_prompt,
            style,
        },
        None,
        false,
    )
}

/// The host supplies the original logical line plus the first row it occupies.
/// Colours are applied directly to cells without disturbing the Lua selection.
pub fn process_console_line(
    lua: &Lua,
    shared: &SharedAutomation,
    line: LineInput<'_>,
    windows: &crate::console::SharedWindows,
    index: usize,
) -> mlua::Result<()> {
    process_console_output(lua, shared, line, windows, index, false).1
}

/// Removes the rows of a hidden line. The filter hides game text and whatever
/// scripts made of it; what triggers echoed onto the line stays. Markers
/// survive cursor changes, but a callback may already have deleted the matching
/// row or echoed unrelated text below it.
fn hide_rows(main: &mut mud_core::Console, mut positions: Vec<usize>, fired: Option<u64>) {
    use mud_core::Attr;
    // A continuation row goes with the row it continues.
    let all = positions.clone();
    positions.retain(|&y| {
        main.buffer.lines[y].time != mud_core::buffer::WRAPPED_TIMESTAMP || y == 0 || !all.contains(&(y - 1))
    });
    // The fired row is the last of its input: wrapLine() split every later one from it.
    let fired = fired.and_then(|marker| main.buffer.lines.iter().rposition(|line| line.trigger_row == marker));
    for first in positions.into_iter().rev() {
        // wrapLine() may have split the row during the pass.
        let rows = wrapped_rows(&main.buffer, first, None);
        let marked = fired.is_some_and(|y| first >= y);
        let mut started = false;
        for (offset, part) in rows.iter().enumerate() {
            let y = first + offset;
            // A script may have edited the line: only the flag tells its text from an echo.
            let whole = main.buffer.lines[y].format[part.indent..]
                .iter()
                .all(|cell| cell.flags.contains(Attr::ECHO));
            let mut kept = started;
            main.buffer.retain_cells(y, |x, unit, cell| {
                if x < part.indent {
                    return marked && started && whole;
                }
                // Not wrapped yet: the newline that ended the game text goes with it.
                let keep = marked && cell.flags.contains(Attr::ECHO) && (kept || unit != 10);
                kept |= cell.flags.contains(Attr::ECHO);
                keep
            });
            let line = &mut main.buffer.lines[y];
            if !started && !line.is_empty() {
                started = true;
                line.wrap_gap = 0;
            }
        }
        for y in (first..first + rows.len()).rev() {
            if main.buffer.lines[y].is_empty() && main.move_cursor(0, y as i32) {
                main.delete_line_at_cursor();
            }
        }
    }
}

/// Apply display decisions only after all siblings have seen the same input.
/// Preserve the decision even if a later callback raises an error.
pub fn process_console_output(
    lua: &Lua,
    shared: &SharedAutomation,
    line: LineInput<'_>,
    windows: &crate::console::SharedWindows,
    index: usize,
    keep_row: bool,
) -> (LineOutput, mlua::Result<()>) {
    let outer = std::mem::take(&mut shared.borrow_mut().line_output);
    let track = {
        let s = shared.borrow();
        s.needs_line_styles() || !s.colorizers.is_empty() || !s.sequences.is_empty() || !s.multiline.is_empty()
    };
    let target = PaintTarget::new(windows, index, line.text);
    if let (Some((cells, _)), Some(first)) = (line.style, target.layout.rows.borrow().first()) {
        if let Some(body) = cells.get(..first.end).filter(|s| !s.is_empty()) {
            let mut colors = vec![body[0]; first.indent];
            colors.extend_from_slice(body);
            *target.layout.colors.borrow_mut() = Some(colors);
        }
    }
    let (previous, cursor, open_row, fired, from, above, passes) = {
        let mut model = windows.borrow_mut();
        let b = &mut model.main.buffer;
        // The first row this feed committed; triggers may delete rows above.
        let from = b
            .deferred_from
            .take()
            .or_else(|| b.lines.get(index).map(|row| row.trigger_row));
        let above = b
            .lines
            .iter()
            .rposition(|row| Some(row.trigger_row) == from)
            .and_then(|y| y.checked_sub(1))
            .map(|y| b.lines[y].trigger_row);
        let passes = b.pass_rows.len();
        let marker = b.lines.get(index).map(|row| row.trigger_row);
        b.pass_rows.extend(marker);
        let open_row = model.main.buffer.close_open_row(index);
        (
            model.active_line.replace(target.layout.clone()),
            model.engine_cursor.replace(index),
            open_row,
            // The last row of the input, to tell joined echoes from it later.
            model.main.buffer.lines.back().map(|row| row.trigger_row),
            from,
            above,
            passes,
        )
    };
    let result = dispatch_line(lua, shared, line, track.then_some(&target), true);
    let mut model = windows.borrow_mut();
    let mut output = std::mem::replace(&mut shared.borrow_mut().line_output, outer);
    let b = &mut model.main.buffer;
    // Ending the pass forgets which rows it deleted.
    let removed: Vec<u64> = b.detached.iter().map(|row| row.trigger_row).collect();
    *target.layout.removed.borrow_mut() = removed.clone();
    let find = |b: &mud_core::TBuffer, marker: u64| {
        (!removed.contains(&marker))
            .then(|| b.lines.iter().rposition(|row| row.trigger_row == marker))
            .flatten()
    };
    b.end_passes(passes);
    output.row = fired
        .filter(|_| keep_row)
        .and_then(|marker| find(b, marker))
        .map(|y| unwrapped_row(b, y, line.text));
    if output.hide_output {
        let positions = target.layout.positions(&model.main.buffer);
        let fired = fired.filter(|_| open_row.is_some());
        hide_rows(&mut model.main, positions, fired);
    }
    // TBuffer::commitLineData wraps after the triggers: the rows of this
    // input and anything the pass added.
    let b = &mut model.main.buffer;
    let first = from
        .and_then(|marker| find(b, marker))
        .or_else(|| above.and_then(|marker| find(b, marker)))
        .unwrap_or_else(|| index.min(b.last_line_number()));
    let joined = open_row.map(|closed| !b.has_fresh_row(closed));
    b.finish_wrap(first);
    // Reopening can trim too, so the trims are applied after it.
    if let Some(closed) = open_row {
        b.reopen_row(closed);
    }
    output.trimmed = model.main.apply_trims();
    if output.hide_output {
        model.main.move_cursor_end();
    } else {
        target.reshape(&model.main.buffer);
        model.finish_announcements();
    }
    let mut joined = joined;
    // clearWindow() leaves one empty row that stands for the line that
    // fired: as in Mudlet, the next line goes below it.
    let lines = &model.main.buffer.lines;
    let cleared = lines.len() == 1
        && lines
            .back()
            .zip(fired)
            .is_some_and(|(row, before)| row.is_empty() && row.trigger_row > before);
    if cleared {
        model.main.buffer.reopen_row(u64::MAX);
        joined = None;
    }
    // Multiline filters may retain this layout beyond the trigger pass.
    // Do not keep an unbounded journal alongside their saved rows.
    *target.layout.edits.borrow_mut() = Vec::new();
    target.layout.colors.borrow_mut().take();
    target.layout.outer.borrow_mut().take();
    output.joined = joined;
    model.engine_cursor = cursor.map(|y| {
        y.saturating_sub(output.trimmed)
            .min(model.main.buffer.last_line_number())
    });
    if let Some(message) = shared.borrow_mut().pass.warning.take() {
        model.echo_main(&format!("\n{message}\n"));
    }
    model.active_line = previous;
    (output, result)
}

fn dispatch_line(
    lua: &Lua,
    shared: &SharedAutomation,
    line: LineInput<'_>,
    target: Option<&PaintTarget>,
    console_row: bool,
) -> mlua::Result<()> {
    if building_capture_tables(lua) || shared.borrow().halted() {
        return Ok(());
    }
    // The trigger snapshot is independent of selections and edits. A nested
    // feed restores the outer globals before returning to the calling script.
    capture_globals::publish_line(lua, line.text)?;
    // Host::runTriggers appends LF to each console row, even an empty
    // row or prompt. Filtered captures and direct matcher inputs are
    // already complete subjects. The global and display retain row text.
    let result = if console_row && !shared.borrow().triggers.is_empty() {
        let mut text = std::mem::take(&mut shared.borrow_mut().pass.subject);
        text.push_str(line.text);
        text.push('\n');
        let regex_text = line.regex_text.map(|s| format!("{s}\n"));
        let result = pass::run(
            lua,
            shared,
            LineInput {
                regex_text: regex_text.as_deref(),
                text: &text,
                ..line
            },
            target,
        );
        text.clear();
        shared.borrow_mut().pass.subject = text;
        result
    } else {
        pass::run(lua, shared, line, target)
    };
    shared.borrow_mut().errors.extend(mud_core::automation::take_gave_up());
    result
}

// No window references survive dispatch. Each sequence only retains
// the layout, styles and logical offset needed to replay a filtered capture.
struct Source {
    offset: i32,
    prompt: bool,
    layout: Option<Rc<Layout>>,
    style: Option<(Vec<mud_core::TChar>, mud_core::Palette)>,
}

impl Source {
    fn snapshot(line: LineInput, offset: i32, target: Option<&PaintTarget>) -> (Rc<Self>, usize) {
        let layout = target.map(|t| t.layout.clone());
        let style = line.style.map(|(cells, palette)| {
            let n = line.text.encode_utf16().count().min(cells.len());
            (cells[..n].to_vec(), palette.clone())
        });
        let bytes = std::mem::size_of::<Self>()
            + layout
                .as_ref()
                .map_or(0, |l| std::mem::size_of_val(l.rows.borrow().as_slice()))
            + style
                .as_ref()
                .map_or(0, |(cells, _)| std::mem::size_of_val(cells.as_slice()));
        (
            Rc::new(Self {
                offset,
                prompt: line.is_prompt,
                layout,
                style,
            }),
            bytes,
        )
    }
}

struct Row {
    marker: u64,
    start: usize,
    end: usize,
    indent: usize,
}

struct PaintTarget<'a> {
    windows: &'a crate::console::SharedWindows,
    deferred: bool,
    layout: Rc<Layout>,
}

// Matches are snapshots. Replay edits only when selecting their current
// spans, including edits from aliases invoked by the trigger.
struct Edit {
    marker: u64,
    at: i32,
    removed: i32,
    added: i32,
}

pub(crate) struct Layout {
    edits: RefCell<Vec<Edit>>,
    // TBuffer::preTriggerPassLine follows text edits but ignores recoloring.
    colors: RefCell<Option<Vec<mud_core::TChar>>>,
    first: usize,
    // Reshaped when the pass wraps the line; filters may still hold it.
    rows: RefCell<Vec<Row>>,
    // Rows wrapped off an edited row: part of the line, but no capture maps to them.
    tail: RefCell<Vec<u64>>,
    split_in_pass: Cell<bool>,
    // Rows of the pass that were deleted, so nothing searches scrollback for them.
    removed: RefCell<Vec<u64>>,
    // The pass this one is nested in, while it runs.
    outer: RefCell<Option<Rc<Layout>>>,
}

impl Layout {
    pub(crate) fn edit(&self, buffer: &mud_core::TBuffer, at: mud_core::Point, removed: i32, text: &str) {
        let Some(line) = buffer.lines.get(at.y as usize) else {
            return;
        };
        if at.x < 0 || removed < 0 || !self.rows.borrow().iter().any(|r| r.marker == line.trigger_row) {
            return;
        }
        let added = text.encode_utf16().count() as i32;
        if self.rows.borrow()[0].marker == line.trigger_row {
            let start = at.x as usize;
            if let Some(cells) = self.colors.borrow_mut().as_mut() {
                // The line may have outgrown its original colours: erase what
                // they cover, and pad them up to an insertion further on.
                let known = cells.len();
                cells.drain(start.min(known)..(start + removed as usize).min(known));
                if let Some(insert) = line.format.get(start..start + added as usize).filter(|i| !i.is_empty()) {
                    if start > cells.len() {
                        cells.extend_from_slice(&line.format[cells.len()..start]);
                    }
                    cells.splice(start..start, insert.iter().copied());
                }
            }
        }
        if added != removed {
            self.edits.borrow_mut().push(Edit {
                marker: line.trigger_row,
                at: at.x,
                removed,
                added,
            });
        }
    }

    /// Follows wrapLine() through this pass and the ones around it.
    pub(crate) fn wrapped(&self, splits: &[mud_core::wrap::Split]) {
        for split in splits {
            self.split(split);
        }
        if let Some(outer) = self.outer.borrow().as_ref() {
            outer.wrapped(splits);
        }
    }

    fn split(&self, split: &mud_core::wrap::Split) {
        let Some(head) = split.pieces.first() else {
            return;
        };
        let rest = split.pieces[1..].iter().map(|piece| piece.row);
        let mut rows = self.rows.borrow_mut();
        let mut tail = self.tail.borrow_mut();
        let Some(index) = rows.iter().position(|row| row.marker == split.row) else {
            if tail.contains(&split.row) {
                tail.extend(rest);
            }
            return;
        };
        self.split_in_pass.set(true);
        if index == 0 {
            // TBuffer::wrapPreTriggerPassLine: the indent has the first cell's colours.
            if let Some(cells) = self.colors.borrow_mut().as_mut() {
                cells.truncate(head.end);
                if let Some(first) = cells.first().copied() {
                    cells.splice(0..0, std::iter::repeat_n(first, head.indent));
                }
            }
        }
        let mut edits = self.edits.borrow_mut();
        if edits.iter().any(|edit| edit.marker == split.row) {
            // Offsets in an edited row are only known up to its first break.
            tail.extend(rest);
            edits.push(Edit {
                marker: split.row,
                at: 0,
                removed: 0,
                added: head.indent as i32,
            });
            return;
        }
        let old = &rows[index];
        let (start, end, indent) = (old.start, old.end, old.indent);
        let logical = |x: usize| (start + x.saturating_sub(indent)).min(end);
        let pieces: Vec<_> = split
            .pieces
            .iter()
            .map(|piece| Row {
                marker: piece.row,
                start: logical(piece.start),
                end: logical(piece.end),
                // Part of the old indent may still lead the text.
                indent: piece.indent + indent.saturating_sub(piece.start).min(piece.end - piece.start),
            })
            .collect();
        rows.splice(index..=index, pieces);
    }

    /// Every row the line has now, in order.
    pub(crate) fn positions(&self, buffer: &mud_core::TBuffer) -> Vec<usize> {
        let mut found: Vec<_> = (0..self.rows.borrow().len())
            .filter_map(|i| self.locate(buffer, i))
            .collect();
        for marker in self.tail.borrow().iter() {
            found.extend(buffer.lines.iter().rposition(|line| line.trigger_row == *marker));
        }
        found.sort_unstable();
        found.dedup();
        found
    }

    // Painting and selecting must use the same coordinates after earlier
    // triggers have edited the row. All offsets count UTF-16 units.
    fn adjusted_span(&self, row: &Row, mut x: i32, mut length: i32, edits_before: usize) -> Option<(i32, i32, i32)> {
        let mut capture_width = length;
        for (index, edit) in self
            .edits
            .borrow()
            .iter()
            .enumerate()
            .filter(|(_, e)| e.marker == row.marker)
        {
            let end = edit.at.saturating_add(edit.removed);
            let delta = edit.added - edit.removed;
            if end <= x {
                x = x.saturating_add(delta);
            } else if edit.at < x.saturating_add(length) {
                // Keep the enclosing capture selectable. If an edit crosses
                // its boundary, we cannot identify the original substring.
                if edit.at < x || end > x.saturating_add(length) {
                    return None;
                }
                length = length.saturating_add(delta);
                if index < edits_before {
                    capture_width = length;
                } else if edit.at == x && edit.removed == capture_width {
                    capture_width = edit.added;
                }
                if length == 0 {
                    return None;
                }
            }
        }
        Some((x, length, capture_width))
    }

    fn locate(&self, buffer: &mud_core::TBuffer, index: usize) -> Option<usize> {
        let y = self.first + index;
        let marker = self.rows.borrow()[index].marker;
        if buffer.lines.get(y).is_some_and(|line| line.trigger_row == marker) {
            return Some(y);
        }
        if self.removed.borrow().contains(&marker) || buffer.detached.iter().any(|line| line.trigger_row == marker) {
            return None;
        }
        // Scrollback trimming or a script may have removed earlier lines.
        buffer.lines.iter().rposition(|line| line.trigger_row == marker)
    }
}

/// The physical rows of the logical line starting at `first`, up to where
/// they stop matching `original` (if given).
fn wrapped_rows(buffer: &mud_core::TBuffer, first: usize, original: Option<&[u16]>) -> Vec<Row> {
    let mut rows = Vec::new();
    refill_rows(&mut rows, buffer, first, original);
    rows
}

/// `wrapped_rows` in the place of rows that are no longer needed.
fn refill_rows(rows: &mut Vec<Row>, buffer: &mud_core::TBuffer, first: usize, original: Option<&[u16]>) {
    rows.clear();
    let mut start = 0;
    for (index, row) in buffer.lines.iter().skip(first).enumerate() {
        let indent = if index == 0 {
            // A script may have shortened the row below its indent.
            usize::from(row.wrap_gap).min(row.text.len())
        } else {
            if row.time != mud_core::buffer::WRAPPED_TIMESTAMP {
                break;
            }
            start += usize::from(row.wrap_gap);
            let n = buffer.wrap_hanging_indent;
            let n = if n > 0 && n < buffer.wrap_at {
                n.min(buffer.wrap_at / 2) as usize
            } else {
                0
            };
            // A script may have changed the indent after the row was wrapped.
            let leading = |text: &[u16]| text.iter().take_while(|&&unit| unit == u16::from(b' ')).count();
            match original {
                Some(text) => leading(&row.text).saturating_sub(leading(text.get(start..).unwrap_or_default())),
                None => leading(&row.text).min(n),
            }
        };
        let body = &row.text[indent..];
        let end = start + body.len();
        if original.is_some_and(|text| text.get(start..end) != Some(body)) {
            break;
        }
        rows.push(Row {
            marker: row.trigger_row,
            start,
            end,
            indent,
        });
        start = end;
        if original.is_some_and(|text| end == text.len()) {
            break;
        }
    }
}

/// The row at `first` as it was before a script wrapped it: `text` in the
/// colors it has now. An edited line comes back as the row it is.
fn unwrapped_row(buffer: &mud_core::TBuffer, first: usize, text: &str) -> mud_core::buffer::Line {
    let mut whole = buffer.lines[first].clone();
    let original: Vec<_> = text.encode_utf16().collect();
    let rows = wrapped_rows(buffer, first, Some(&original));
    if let Some(row) = rows.first().filter(|row| row.indent > 0) {
        whole.text.drain(..row.indent);
        whole.format.drain(..row.indent);
    }
    for (offset, pair) in rows.windows(2).enumerate() {
        let row = &buffer.lines[first + offset + 1];
        // Wrapping dropped the spaces between the rows.
        if let Some(&cell) = whole.format.last() {
            let gap = &original[pair[0].end..pair[1].start];
            whole.text.extend_from_slice(gap);
            whole.format.extend(gap.iter().map(|_| cell));
        }
        whole.text.extend_from_slice(&row.text[pair[1].indent..]);
        whole.format.extend_from_slice(&row.format[pair[1].indent..]);
    }
    whole
}

impl<'a> PaintTarget<'a> {
    fn new(windows: &'a crate::console::SharedWindows, first: usize, text: &str) -> Self {
        let rows = {
            let model = windows.borrow();
            let buffer = &model.main.buffer;
            let whole =
                |row: &&mud_core::buffer::Line| row.wrap_gap == 0 && text.encode_utf16().eq(row.text.iter().copied());
            match buffer.lines.get(first).filter(whole) {
                // The usual case: the row is the line.
                Some(row) => vec![Row {
                    marker: row.trigger_row,
                    start: 0,
                    end: row.text.len(),
                    indent: 0,
                }],
                None => wrapped_rows(buffer, first, Some(&text.encode_utf16().collect::<Vec<_>>())),
            }
        };
        Self {
            windows,
            deferred: false,
            layout: Rc::new(Layout {
                first,
                rows: RefCell::new(rows),
                tail: RefCell::default(),
                split_in_pass: Cell::default(),
                removed: RefCell::default(),
                outer: RefCell::new(windows.borrow().active_line.clone()),
                edits: RefCell::default(),
                colors: RefCell::default(),
            }),
        }
    }

    // Point the layout at the rows the final wrap made of the line.
    fn reshape(&self, buffer: &mud_core::TBuffer) {
        if self.layout.rows.borrow().is_empty() {
            return;
        }
        let Some(y) = self.layout.locate(buffer, 0) else {
            return;
        };
        refill_rows(&mut self.layout.rows.borrow_mut(), buffer, y, None);
    }

    // TTrigger::match_color_pattern reads the live row with its pre-pass
    // colors. Its capture positions already include earlier edits and indent.
    fn current_colors(
        &self,
        trigger: &mud_core::automation::Trigger,
        pattern: &Pattern,
        input: LineInput,
    ) -> Option<(Match, PaintTarget<'a>)> {
        let (_, palette) = input.style?;
        let windows = self.windows.borrow();
        let buffer = &windows.main.buffer;
        let located = self.layout.locate(buffer, 0);
        let marker = self.layout.rows.borrow().first()?.marker;
        let row = located
            .map(|y| &buffer.lines[y])
            .or_else(|| buffer.detached.iter().rfind(|line| line.trigger_row == marker))?;
        let colors = self.layout.colors.borrow();
        let cells = colors.as_deref()?;
        let text = row.text_string();
        let mut extended;
        let styles = if cells.len() < row.format.len() {
            extended = cells.to_vec();
            extended.extend_from_slice(&row.format[cells.len()..]);
            &extended
        } else {
            cells
        };
        let live = LineInput {
            regex_text: None,
            text: &text,
            style: Some((styles, palette)),
            ..input
        };
        let Some(index) = located else {
            // A deleted input still participates in the rest of its pass.
            // Never borrow the colours of the row that moved into its slot.
            return Some((
                trigger.match_pattern(pattern, live)?,
                PaintTarget {
                    windows: self.windows,
                    deferred: true,
                    layout: self.layout.clone(),
                },
            ));
        };
        // A wrap above can move all physical rows of the current input.
        // Match the original logical line in that case, then paint through
        // its row markers. Edits to the input itself still use live cells.
        if !self.layout.split_in_pass.get()
            && self.layout.rows.borrow().len() > 1
            && index != self.layout.first
            && self.layout.edits.borrow().is_empty()
            && self.layout.rows.borrow().iter().enumerate().all(|(i, row)| {
                buffer
                    .lines
                    .get(index + i)
                    .is_some_and(|line| line.trigger_row == row.marker)
            })
        {
            return Some((
                trigger.match_pattern(pattern, input)?,
                PaintTarget {
                    windows: self.windows,
                    deferred: true,
                    layout: self.layout.clone(),
                },
            ));
        }
        let found = trigger.match_pattern(pattern, live)?;
        let current = PaintTarget {
            windows: self.windows,
            deferred: true,
            layout: Rc::new(Layout {
                first: index,
                rows: RefCell::new(vec![Row {
                    marker: row.trigger_row,
                    start: 0,
                    end: row.text.len(),
                    indent: 0,
                }]),
                colors: RefCell::default(),
                edits: RefCell::default(),
                tail: RefCell::default(),
                split_in_pass: Cell::default(),
                removed: RefCell::default(),
                outer: RefCell::default(),
            }),
        };
        Some((found, current))
    }

    fn paint(&self, _pattern: &Pattern, found: &Match, offset: i32, [fg, bg]: [Option<mud_core::Color>; 2]) {
        let mut model = self.windows.borrow_mut();
        for group in found.groups() {
            // Skip the full regex match if any subgroup participated.
            let captures = if group[1..].iter().any(|c| c.position >= 0) {
                &group[1..]
            } else {
                group
            };
            for capture in captures {
                let Ok(pos) = usize::try_from(capture.position) else {
                    continue;
                };
                let start = pos + offset as usize;
                let end = start + capture.text.encode_utf16().count();
                let rows = self.layout.rows.borrow();
                let first = rows.partition_point(|r| r.end <= start);
                for (index, row) in rows.iter().enumerate().skip(first) {
                    if row.start >= end {
                        break;
                    }
                    let Some(y) = self.layout.locate(&model.main.buffer, index) else {
                        continue;
                    };
                    let line = &mut model.main.buffer.lines[y];
                    let from = row.indent + start.saturating_sub(row.start);
                    let to = row.indent + end.min(row.end) - row.start;
                    let Some((x, len, _)) = self
                        .layout
                        .adjusted_span(row, from as i32, (to - from) as i32, usize::MAX)
                    else {
                        continue;
                    };
                    if let Some(cells) = line.format.get_mut(x as usize..x.saturating_add(len) as usize) {
                        for cell in cells {
                            if let Some(color) = fg {
                                cell.fg = color;
                            }
                            if let Some(color) = bg {
                                cell.bg = color;
                            }
                        }
                    }
                }
            }
        }
    }
}

// No automation borrow may span a Lua predicate. It can send commands or
// disable this trigger or another member of its parent group.
fn call_condition(lua: &Lua, shared: &SharedAutomation, id: ItemId, index: usize) -> bool {
    let (function, origin) = {
        let state = shared.borrow();
        if !state.triggers.is_live(id) {
            return false;
        }
        let Some((key, _)) = state.conditions.get(&id).and_then(|map| map.get(&index)) else {
            return false;
        };
        // A probe never runs Lua. Count the condition as true only where every pattern must match.
        if state.probe.is_some() {
            return state.sequences.contains_key(&id);
        }
        let mut origin = state.origin(Kind::Trigger, id);
        origin.condition = Some(index);
        (lua.registry_value::<Function>(key), origin)
    };
    match stuck::call_item(lua, shared, Kind::Trigger, id, || {
        function.and_then(|f| f.call::<Value>(()))
    }) {
        Ok(value) => !matches!(value, Value::Nil | Value::Boolean(false)),
        Err(error) => {
            shared
                .borrow_mut()
                .report_callback(origin, format!("trigger {id} condition {}: {error}", index + 1));
            false
        }
    }
}

// Mudlet passes a literal once, but visits each nonempty regex subgroup.
// With /g the captures are flattened, with a whole match at each boundary.
fn filter_captures(pattern: &Pattern, found: &Match) -> Vec<Capture> {
    match pattern {
        // Mudlet only runs the regex filter loop for multiple capture entries.
        Pattern::Color(..) => found.captures.clone(),
        Pattern::Regex(_) if found.captures.len() <= 1 => Vec::new(),
        Pattern::Regex(regex) => {
            let width = regex.capture_count();
            found
                .groups()
                .flat_map(|row| if width > 1 { &row[1..] } else { row })
                .filter(|cap| !cap.text.is_empty())
                .cloned()
                .collect()
        }
        _ => found
            .captures
            .first()
            .filter(|cap| !cap.text.is_empty())
            .cloned()
            .into_iter()
            .collect(),
    }
}

fn run_children(
    lua: &Lua,
    shared: &SharedAutomation,
    id: ItemId,
    line: LineInput,
    offset: i32,
    target: Option<&PaintTarget>,
    picks: Option<&pass::Picks>,
) -> mlua::Result<()> {
    let mut walk = pass::Walk::new(&shared.borrow(), Some(id), picks);
    while let Some(child) = walk.next(shared, picks) {
        if !shared.borrow().triggers.is_live(id) {
            break;
        }
        run_trigger(lua, shared, child, line, offset, target, picks)?;
    }
    Ok(())
}

// TTrigger::match counts down on a miss only. A leaf repeats its action,
// while an open chain forwards the original line, even for a filter.
// Scripts can also open a chain for one more than its configured duration,
// causing the parent's action to run when the count reaches that duration.
fn run_open(
    lua: &Lua,
    shared: &SharedAutomation,
    id: ItemId,
    line: LineInput,
    offset: i32,
    target: Option<&PaintTarget>,
    picks: Option<&pass::Picks>,
) -> mlua::Result<()> {
    let action = {
        let mut state = shared.borrow_mut();
        let Some(left) = state.remaining_open.get_mut(&id) else {
            return Ok(());
        };
        *left -= 1;
        let remaining = *left;
        if remaining == 0 {
            state.remaining_open.remove(&id);
        }
        let Some(item) = state.triggers.get(id) else {
            return Ok(());
        };
        (item.children.is_empty() || remaining == state.stay_open.get(&id).copied().unwrap_or(0))
            .then(|| item.data.command.clone())
    };
    if let Some(command) = action {
        if !command.is_empty() {
            queue_command(lua, shared, command)?;
        }
        run_with_captures(lua, shared, Kind::Trigger, id, None, None);
    }
    run_children(lua, shared, id, line, offset, target, picks)
}

fn run_trigger(
    lua: &Lua,
    shared: &SharedAutomation,
    id: ItemId,
    line: LineInput,
    offset: i32,
    target: Option<&PaintTarget>,
    picks: Option<&pass::Picks>,
) -> mlua::Result<()> {
    // Emergency stop reaches the rest of a line already being matched.
    if shared.borrow().halted() {
        return Ok(());
    }
    if linetrigger::process(lua, shared, id) {
        return Ok(());
    }
    if line.text.is_empty() {
        return Ok(());
    }
    // Snapshot only rules containing Lua. XML multiline checks every Lua
    // predicate once per line, including when earlier rows are still pending.
    // Ordinary OR triggers stop evaluating at the first matching alternative.
    let mut snapshot = {
        let state = shared.borrow();
        let Some(item) = state.triggers.get(id).filter(|item| item.enabled) else {
            return Ok(());
        };
        state.conditions.contains_key(&id).then(|| item.data.clone())
    };
    if let Some(trigger) = &mut snapshot {
        if shared.borrow().sequences.contains_key(&id) {
            for (i, pattern) in trigger.patterns.iter_mut().enumerate() {
                if let Pattern::LuaCondition(result) = pattern {
                    *result = call_condition(lua, shared, id, i);
                }
            }
            if !shared.borrow().triggers.is_live(id) {
                return Ok(());
            }
        }
    }
    let colors = target.and_then(|target| {
        shared
            .borrow()
            .colorizers
            .get(&id)
            .copied()
            .map(|colors| (target, colors))
    });
    let paint = |pattern: &Pattern, row: &Match| {
        if let Some((target, colors)) = colors {
            target.paint(pattern, row, offset, colors);
        }
    };
    // Detach the completions before invoking Lua. A callback can disable
    // its own folder, which must cancel any remaining overlapping matches.
    let completed = {
        let mut state = shared.borrow_mut();
        let Automation {
            sequences,
            triggers,
            filters,
            ..
        } = &mut *state;
        if let Some(sequence) = sequences.get_mut(&id) {
            let Some(item) = triggers.get(id).filter(|item| item.enabled) else {
                return Ok(());
            };
            let mut saved = None;
            Some((
                sequence.feed_tracked(snapshot.as_ref().unwrap_or(&item.data), line, |pattern, row| {
                    paint(pattern, row);
                    if row.captures.is_empty() || (target.is_none() && !filters.contains(&id)) {
                        return (None, 0);
                    }
                    let (source, bytes) = saved.get_or_insert_with(|| {
                        let mut input = line;
                        if !filters.contains(&id) {
                            input.style = None;
                        }
                        Source::snapshot(input, offset, target)
                    });
                    (Some(source.clone()), *bytes)
                }),
                item.data.command.clone(),
            ))
        } else {
            None
        }
    };
    if let Some((rows, command)) = completed {
        if rows.is_empty() {
            return run_open(lua, shared, id, line, offset, target, picks);
        }
        let filter = shared.borrow().filters.contains(&id);
        for conditions in rows {
            if !shared.borrow().triggers.is_live(id) {
                break;
            }
            if let Some(probe) = &mut shared.borrow_mut().probe {
                probe.record(line, conditions.iter().map(|(row, _)| row));
                continue;
            }
            shared.borrow_mut().begin_trigger_match(id);
            let (conditions, sources): (Vec<_>, Vec<_>) = conditions.into_iter().unzip();
            let publish = shared.borrow().trigger_reaches_lua(id, &command);
            let keep = with_trigger_globals(lua, publish, || {
                if publish {
                    set_multimatches(lua, &conditions)?;
                }
                if !command.is_empty() {
                    queue_command(lua, shared, command.clone())?;
                }
                shared.borrow_mut().media.trigger(id);
                let keep = run_in_context(
                    lua,
                    shared,
                    Kind::Trigger,
                    id,
                    TriggerCapture::multiple(&conditions, &sources),
                );
                Ok(keep)
            })?;
            {
                let mut s = shared.borrow_mut();
                let removed = trigger_fired(&mut s.triggers, id, keep);
                s.retire_triggers(lua, &removed);
            }
            if filter {
                for (index, (row, source)) in conditions.into_iter().zip(sources).enumerate() {
                    let Some(source) = source else { continue };
                    let original = target.zip(source.layout.as_ref()).map(|(t, layout)| PaintTarget {
                        windows: t.windows,
                        layout: layout.clone(),
                        deferred: true,
                    });
                    let color = shared
                        .borrow()
                        .triggers
                        .get(id)
                        .is_some_and(|item| matches!(item.data.conditions().nth(index), Some(Pattern::Color(..))));
                    let skip = usize::from(!color && row.captures.len() > 1);
                    for cap in row.captures.into_iter().skip(skip).filter(|c| !c.text.is_empty()) {
                        run_children(
                            lua,
                            shared,
                            id,
                            LineInput {
                                regex_text: None,
                                text: &cap.text,
                                is_prompt: source.prompt,
                                style: source
                                    .style
                                    .as_ref()
                                    .and_then(|(cells, palette)| Some((cells.get(cap.position as usize..)?, palette))),
                            },
                            source.offset.saturating_add(cap.position),
                            original.as_ref(),
                            None,
                        )?;
                    }
                }
            }
        }
        if !filter {
            run_children(lua, shared, id, line, offset, target, picks)?;
        }
        return Ok(());
    }
    let mut current = None;
    let (mut found, multi, group, command, filtered) = {
        let filter = shared.borrow().filters.contains(&id);
        let multiline = shared.borrow().multiline.contains(&id);
        // Only the snapshot branch can enter Lua.
        let state;
        let trigger = if let Some(trigger) = &snapshot {
            trigger
        } else {
            state = shared.borrow();
            let Some(item) = state.triggers.get(id) else {
                return Ok(());
            };
            &item.data
        };
        let (found, multi, filtered) = if multiline {
            (None, trigger.match_all_conditions(line), None)
        } else {
            let hit = trigger.patterns.iter().enumerate().find_map(|(i, pattern)| {
                let found = match pattern {
                    Pattern::LuaCondition(_) => call_condition(lua, shared, id, i).then(Match::default),
                    Pattern::Color(..)
                        if offset == 0
                            && target.is_some_and(|t| {
                                !t.deferred && !t.layout.rows.borrow().is_empty() && t.layout.colors.borrow().is_some()
                            }) =>
                    {
                        let (matched, revised) = target?.current_colors(trigger, pattern, line)?;
                        current = Some(revised);
                        Some(matched)
                    }
                    _ => trigger.match_pattern(pattern, line),
                }?;
                Some((found, pattern))
            });
            if let Some((found, pattern)) = &hit {
                if let Some((revised, (_, colors))) = current.as_ref().zip(colors) {
                    revised.paint(pattern, found, 0, colors);
                } else {
                    paint(pattern, found);
                }
            }
            let captures = if filter {
                hit.as_ref().map(|(found, pattern)| filter_captures(pattern, found))
            } else {
                None
            };
            (hit.map(|(found, _)| found), None, captures)
        };
        (found, multi, trigger.is_group(), trigger.command.clone(), filtered)
    };
    if snapshot.is_some() && !shared.borrow().triggers.is_live(id) {
        return Ok(());
    }
    // Child matching uses the filtered text, but console selection uses
    // absolute UTF-16 positions. Keep -1 for unmatched groups.
    if let Some(found) = found.as_mut().filter(|_| offset != 0) {
        for capture in &mut found.captures {
            if capture.position >= 0 {
                capture.position = offset.saturating_add(capture.position);
            }
        }
    }
    let matched = found.is_some() || multi.is_some();
    if matched {
        if let Some(probe) = &mut shared.borrow_mut().probe {
            probe.record(line, found.iter().chain(multi.iter().flatten()));
            return Ok(());
        }
        // Set the default before the callback, so its explicit override wins.
        shared.borrow_mut().begin_trigger_match(id);
        let publish = shared.borrow().trigger_reaches_lua(id, &command);
        let keep = with_trigger_globals(lua, publish, || {
            if publish {
                if let Some(rows) = &multi {
                    set_multimatches(lua, rows)?;
                } else if let Some(found) = &found {
                    set_matches(lua, found)?;
                }
            }
            if !command.is_empty() {
                queue_command(lua, shared, command)?;
            }
            shared.borrow_mut().media.trigger(id);
            let keep = if let Some(rows) = multi {
                let source = target.map(|t| {
                    Rc::new(Source {
                        offset,
                        prompt: line.is_prompt,
                        layout: Some(t.layout.clone()),
                        style: None,
                    })
                });
                let sources = vec![source; rows.len()];
                run_in_context(
                    lua,
                    shared,
                    Kind::Trigger,
                    id,
                    TriggerCapture::multiple(&rows, &sources),
                )
            } else {
                run_with_captures(
                    lua,
                    shared,
                    Kind::Trigger,
                    id,
                    found,
                    current.as_ref().or_else(|| target.filter(|t| t.deferred)),
                )
            };
            Ok(keep)
        })?;
        let mut s = shared.borrow_mut();
        let removed = trigger_fired(&mut s.triggers, id, keep);
        s.retire_triggers(lua, &removed);
    }
    if !matched && !group {
        return run_open(lua, shared, id, line, offset, target, picks);
    }
    if let Some(captures) = filtered {
        for capture in captures {
            let child_line = LineInput {
                regex_text: None,
                text: &capture.text,
                style: line
                    .style
                    .and_then(|(styles, palette)| Some((styles.get(capture.position as usize..)?, palette))),
                ..line
            };
            run_children(
                lua,
                shared,
                id,
                child_line,
                offset.saturating_add(capture.position),
                target,
                // Part of the same line, so it matches nothing that the line cannot.
                picks,
            )?;
        }
        Ok(())
    } else {
        run_children(lua, shared, id, line, offset, target, picks)
    }
}

/// cTelnet::sendData raises the event before writing. Each nested send
/// gets a fresh decision and completes before its caller resumes.
fn queue_command(lua: &Lua, shared: &SharedAutomation, command: String) -> mlua::Result<()> {
    let text = command.replace('\n', "");
    let args = MultiValue::from_vec(vec![Value::String(lua.create_string(text)?)]);
    let previous = shared.borrow_mut().send_allowed.replace(true);
    raise_event(lua, shared, "sysDataSendRequest", &args);
    let mut state = shared.borrow_mut();
    if std::mem::replace(&mut state.send_allowed, previous) == Some(true) {
        if state.wire.encoding == "UTF-8" {
            state.outbox.push(Outgoing::Command(command));
        } else if let Some(bytes) = mud_core::encoding::encode(state.wire.encoding, &command) {
            state.outbox.push(Outgoing::EncodedCommand(bytes));
        } else {
            state
                .errors
                .push("command cannot be represented in the server encoding".into());
            if state.wire.encoding_warned {
                return Ok(());
            }
            // A script may have sent a secret with echo disabled. Never
            // include the command itself, even on a visible connection.
            state.wire.encoding_warned = true;
            let message = format!(
                "Command not sent. The server is unlikely to understand it in {}.",
                state.wire.lua_encoding()
            );
            if let Some(windows) = state.wire.windows.upgrade() {
                if let Ok(mut windows) = windows.try_borrow_mut() {
                    windows.echo_main(&format!("\n{message}\n"));
                }
            }
        }
    }
    Ok(())
}

fn deny_current_send(lua: &Lua, state: &mut Automation, _: &Args) -> Ret {
    let Some(allowed) = &mut state.send_allowed else {
        return warn(
            lua,
            "no command is being sent, call it from a sysDataSendRequest event handler",
        );
    };
    *allowed = false;
    Ok(MultiValue::new())
}

/// Mudlet's Host::send. Echo once before splitting, even if an alias eats
/// the command. The separator belongs to this pass, including across callbacks.
fn dispatch(lua: &Lua, shared: &SharedAutomation, text: &str, echo: bool, expand: bool) -> mlua::Result<()> {
    let separator = {
        let mut state = shared.borrow_mut();
        if state.command_echo_mode.should_echo(echo) {
            // Scripts read the echo back at once. The queue is only for a
            // caller that holds the consoles while it sends.
            let printed = state.wire.windows.upgrade().is_some_and(|windows| {
                windows
                    .try_borrow_mut()
                    .map(|mut windows| windows.print_command(text))
                    .is_ok()
            });
            if !printed {
                state.command_echoes.push(text.to_owned());
            }
        }
        state.command_separator.clone()
    };
    let limit = if separator.is_empty() { 1 } else { usize::MAX };
    let mut blank = true;
    for part in text.splitn(limit, &separator).filter(|part| !part.is_empty()) {
        blank = false;
        let command = part.replace('\n', "");
        if !expand || !process_command(lua, shared, &command)? {
            queue_command(lua, shared, command)?;
        }
    }
    if blank {
        queue_command(lua, shared, "\n".into())?;
    }
    Ok(())
}

fn command_args(a: &Args, text_name: &str, echo_name: &str) -> Result<(String, bool), ApiError> {
    let mut text = a.string(1, text_name)?;
    // Both Mudlet calls read a NUL-terminated lua_tostring.
    if let Some(end) = text.find('\0') {
        text.truncate(end);
    }
    let echo = a.is_none_or_nil(2) || a.boolean_optional(2, echo_name)?;
    Ok((text, echo))
}

fn send(lua: &Lua, shared: &SharedAutomation, a: &Args) -> Ret {
    let (text, echo) = command_args(a, "command", "showOnScreen")?;
    dispatch(lua, shared, &text, echo, false)?;
    ret(lua, true)
}

/// Subscriptions can be sent from sysConnectionEvent before negotiation.
fn send_msdp(lua: &Lua, state: &mut Automation, a: &Args) -> Ret {
    let mut args = vec![a.string(1, "variable name")?];
    for pos in 2..=a.len() {
        args.push(a.string(pos, "value")?);
    }
    if !state.connected {
        return warn(lua, "not connected to game server - connect first before sending MSDP");
    }
    let frame = match mud_net::msdp::encode(&args) {
        Ok(frame) => frame,
        Err(reason) => return warn(lua, reason),
    };
    state.outbox.push(Outgoing::Msdp(frame));
    ret(lua, true)
}

fn send_gmcp(lua: &Lua, state: &mut Automation, a: &Args) -> Ret {
    send_protocol(lua, state, a, "GMCP", state.gmcp_enabled, 201, Outgoing::Gmcp)
}

fn send_atcp(lua: &Lua, state: &mut Automation, a: &Args) -> Ret {
    send_protocol(lua, state, a, "ATCP", state.atcp_enabled, 200, Outgoing::Atcp)
}

/// Preserve binary Lua strings until the profile's UTF-8 policy has been
/// applied, then double literal IACs.
fn send_protocol(
    lua: &Lua,
    state: &mut Automation,
    a: &Args,
    name: &str,
    enabled: bool,
    option: u8,
    packet: fn(Vec<u8>) -> Outgoing,
) -> Ret {
    let arg = |pos, name| {
        lua.coerce_string(a.get(pos).cloned().unwrap_or(Value::Nil))?
            .ok_or_else(|| a.type_error(pos, name, "string", pos == 2))
    };
    let message = arg(1, "message")?;
    let what = (!a.is_none_or_nil(2)).then(|| arg(2, "what")).transpose()?;
    if !state.connected {
        return warn(
            lua,
            format!("not connected to game server - connect first before sending {name}"),
        );
    }
    if !enabled {
        return warn(lua, format!("{name} is not currently enabled"));
    }

    const IAC: u8 = 255;
    let mut frame = vec![IAC, 250, option];
    for (index, value) in [Some(message), what].into_iter().enumerate() {
        let Some(value) = value else { continue };
        let bytes = value.as_bytes();
        let text = bytes.split(|&b| b == 0).next().unwrap_or_default();
        if index == 1 && !text.is_empty() {
            frame.push(b' ');
        }
        if state.ascii_profile {
            for &byte in text {
                frame.push(byte);
                if byte == IAC {
                    frame.push(IAC);
                }
            }
        } else {
            frame.extend_from_slice(String::from_utf8_lossy(text).as_bytes());
        }
    }
    if option == 201 && crate::json::private_gmcp(&frame[3..]) {
        return warn(lua, "reserved GMCP login module");
    }
    frame.extend([IAC, 240]); // SE
    state.outbox.push(packet(frame));
    ret(lua, true)
}

fn expand_alias(lua: &Lua, shared: &SharedAutomation, a: &Args) -> Ret {
    let (text, echo) = command_args(a, "text to parse", "echo")?;
    if building_capture_tables(lua) {
        return ret(lua, false);
    }
    // TLuaInterpreter::pushNestedDispatchState saves the tables by reference.
    // Outside an alias, scripts expect command to retain the last expanded text.
    let globals = lua.globals();
    materialize_globals(lua)?;
    let matches = globals.raw_get::<Value>("matches")?;
    let multi = globals.raw_get::<Value>("multimatches")?;
    let command = if stuck::alias_is_calling(lua) {
        Some(globals.raw_get::<Value>("command")?)
    } else {
        None
    };
    let result = dispatch(lua, shared, &text, echo, true);
    materialize_globals(lua)?;
    globals.raw_set("matches", matches)?;
    globals.raw_set("multimatches", multi)?;
    if let Some(command) = command {
        // Empty expansions run no alias pass. Preserve the earlier value
        // unless the script has since assigned something else.
        let current = globals.raw_get::<Value>("command")?;
        let earlier = shared.borrow_mut().parked_command.take();
        let owed = match earlier {
            Some((restored, value)) if restored == current => value,
            _ => current,
        };
        globals.raw_set("command", command.clone())?;
        shared.borrow_mut().parked_command = Some((command, owed));
    }
    result?;
    ret(lua, true)
}

/// Submit a complete input line using the same separators and aliases as expandAlias.
pub fn submit(lua: &Lua, shared: &SharedAutomation, line: &str) -> mlua::Result<()> {
    dispatch(lua, shared, line, true, true)
}

/// Gives a typed command to the aliases. True when one matched: the command
/// itself is then not sent to the game.
pub fn process_command(lua: &Lua, shared: &SharedAutomation, command: &str) -> mlua::Result<bool> {
    const MAX_DEPTH: usize = 50;
    {
        let mut state = shared.borrow_mut();
        if state.alias_stopped {
            return Ok(true);
        }
        if state.alias_depth >= MAX_DEPTH {
            state.alias_stopped = true;
            // Never put the unexpanded argument on the wire or in diagnostics.
            state
                .errors
                .push(format!("Alias expansion stopped at depth {MAX_DEPTH}."));
            return Ok(true);
        }
        if state.halted() {
            return Ok(false);
        }
        state.alias_depth += 1;
    }
    let result = match_command(lua, shared, command);
    let mut state = shared.borrow_mut();
    state.alias_depth -= 1;
    if state.alias_depth == 0 {
        state.pending_aliases = Default::default();
    }
    // Suppress sibling calls on the way out of a runaway chain. Independent
    // expansions made by the outermost alias are still allowed.
    if state.alias_depth <= 1 {
        state.alias_stopped = false;
    }
    result
}

fn match_command(lua: &Lua, shared: &SharedAutomation, command: &str) -> mlua::Result<bool> {
    shared.borrow_mut().parked_command = None;
    let globals = lua.globals();
    globals.raw_set("command", command)?;
    let roots = shared.borrow().aliases.roots().to_vec();
    let matched = roots.into_iter().try_fold(false, |hit, id| {
        run_alias(lua, shared, id, command).map(|found| hit || found)
    });
    shared.borrow_mut().errors.extend(mud_core::automation::take_gave_up());
    // Settle only when no script replaced the value it got back. Value
    // equality is raw and never invokes the script's __eq metamethod.
    let ending = shared.borrow_mut().parked_command.take();
    if let Some((restored, owed)) = ending {
        if globals.raw_get::<Value>("command")? == restored {
            globals.raw_set("command", owed)?;
        }
    }
    matched
}

fn run_alias(lua: &Lua, shared: &SharedAutomation, id: ItemId, typed: &str) -> mlua::Result<bool> {
    let (found, command) = {
        let s = shared.borrow();
        let Some(item) = s.aliases.get(id).filter(|item| item.enabled && !s.halted()) else {
            return Ok(false);
        };
        (item.data.matches(typed), item.data.command.clone())
    };
    let mut matched = found.is_some();
    if let Some(found) = &found {
        set_matches(lua, found)?;
        if !command.is_empty() {
            queue_command(lua, shared, command)?;
        }
        run_with_captures(lua, shared, Kind::Alias, id, None, None);
    }
    // Mudlet: what is inside an alias is tried whether it matched or not.
    let children = shared.borrow().aliases.get(id).map(|item| item.children.clone());
    for child in children.unwrap_or_default() {
        matched |= run_alias(lua, shared, child, typed)?;
    }
    Ok(matched)
}

/// Runs the timers whose time has come.
pub fn run_timers(lua: &Lua, shared: &SharedAutomation) {
    if shared.borrow().halted() {
        return;
    }
    if let Ok(Some(flush)) = lua.named_registry_value::<Option<Function>>("mist.offline.wrap") {
        if let Err(error) = flush.call::<()>(()) {
            shared.borrow_mut().errors.push(error.to_string());
        }
    }
    if shared.borrow().mmcp_active {
        if let Err(error) = lua
            .named_registry_value::<Function>("mist.mmcp.poll")
            .and_then(|poll| poll.call::<()>(()))
        {
            shared.borrow_mut().errors.push(error.to_string());
        }
    }
    let now = shared.borrow().now();
    {
        let mut state = shared.borrow_mut();
        if !state.connected && now >= state.offline_purge {
            state.release_pending_counts();
            state.offline_purge = now.saturating_add(Automation::PURGE_INTERVAL);
        }
        state.killed_timers.clear();
        state.timers.sync_local_clock(now);
    }
    let due = shared.borrow().timers.due(now);
    for id in due {
        let command = {
            let s = shared.borrow();
            if s.halted() {
                return;
            }
            // A timer that ran before it may have stopped or removed it.
            // A timer callback can pump other timers before this one is
            // rearmed or removed. Never dispatch that same callback again.
            let still_due = !s.running_timers.contains(&id)
                && s.timers.store.is_live(id)
                && s.timers
                    .store
                    .get(id)
                    .and_then(|item| item.data.due())
                    .is_some_and(|due| due <= now);
            if !still_due {
                continue;
            }
            s.timers
                .store
                .get(id)
                .map(|item| item.data.command.clone())
                .unwrap_or_default()
        };
        {
            let mut state = shared.borrow_mut();
            state.running_timers.push(id);
            if state.timers.arm_offsets(id, now) && state.sources[Kind::Timer as usize].contains_key(&id) {
                state.named_changed = true;
            }
        }
        if !command.is_empty() {
            if let Err(error) = queue_command(lua, shared, command) {
                shared.borrow_mut().errors.push(error.to_string());
            }
        }
        run_script(lua, shared, Kind::Timer, id);
        let mut s = shared.borrow_mut();
        s.running_timers.pop();
        let removed = s.timers.fired(id, now);
        s.free(lua, Kind::Timer, &removed);
    }
}

/// Whether Mist itself raises events of this name, so that a protocol with
/// bare event names must not. Names are compared exactly, as handlers do.
pub fn own_event(name: &str) -> bool {
    ["sys", "mist", "tts", "AdjustableContainer"]
        .iter()
        .any(|prefix| name.starts_with(prefix))
        || ["*", "mapOpenEvent", "channel102Message", "onConnect"].contains(&name)
}

/// The events that scripts handle now, by any of the ways to register for one.
pub fn handled_events(lua: &Lua, shared: &SharedAutomation) -> Vec<String> {
    let state = shared.borrow();
    let mut events: Vec<String> = state.handlers.keys().cloned().collect();
    let live = |ids: &Vec<ItemId>| ids.iter().any(|&id| state.named_scripts.is_live(id));
    events.extend(
        state
            .script_events
            .iter()
            .filter(|(_, ids)| live(ids))
            .map(|(event, _)| event.clone()),
    );
    let list = state
        .list_events
        .as_ref()
        .and_then(|key| lua.registry_value::<Function>(key).ok());
    drop(state);
    let anonymous = list.and_then(|list| list.call::<Vec<mlua::LuaString>>(()).ok());
    events.extend(anonymous.into_iter().flatten().map(|name| name.to_string_lossy()));
    events
}

/// Mudlet: `Host::raiseEvent()`: calls the handlers of the event, then those
/// of every event (`"*"`), each with the event name and the arguments.
pub fn raise_event(lua: &Lua, shared: &SharedAutomation, name: &str, arguments: &MultiValue) {
    let handlers: Vec<(String, Option<ItemId>)> = {
        let s = shared.borrow();
        if s.halted() {
            return;
        }
        let of = |event: &str| s.handlers.get(event).into_iter().flatten().cloned();
        let scripts = |event: &str| {
            s.script_events
                .get(event)
                .into_iter()
                .flatten()
                .filter_map(|&id| Some((s.named_scripts.get(id)?.name.clone(), Some(id))))
        };
        scripts(name)
            .chain(scripts("*"))
            .chain(of(name).chain(of("*")).map(|n| (n, None)))
            .collect()
    };
    for (handler, owner) in handlers {
        if shared.borrow().halted() {
            break;
        }
        if owner.is_some_and(|id| !shared.borrow().named_scripts.is_live(id)) {
            continue;
        }
        let Ok(Value::Function(function)) = lua.globals().get::<Value>(handler.as_str()) else {
            continue;
        };
        let mut values = Vec::with_capacity(arguments.len() + 1);
        match lua.create_string(name) {
            Ok(name) => values.push(Value::String(name)),
            Err(_) => return,
        }
        values.extend(arguments.iter().cloned());
        let run = || function.call::<()>(MultiValue::from_vec(values));
        let result = match owner {
            Some(id) => stuck::call_item(lua, shared, Kind::Script, id, run),
            None => stuck::call_handler(lua, name, run),
        };
        if let Err(error) = result {
            shared
                .borrow_mut()
                .errors
                .push(format!("event handler {handler} ({name}): {error}"));
        }
    }
    shared.borrow_mut().pump.capture(name, arguments);
}

const FUNCTIONS: &[(&str, ApiFn<Automation>)] = &[
    ("wait", pump::wait),
    ("adjustStopWatch", stopwatch::operation),
    ("createStopWatch", stopwatch::create),
    ("deleteStopWatch", stopwatch::operation),
    ("getStopWatchBrokenDownTime", stopwatch::operation),
    ("getStopWatchTime", stopwatch::operation),
    ("getStopWatches", stopwatch::list),
    ("resetStopWatch", stopwatch::operation),
    ("setStopWatchName", stopwatch::operation),
    ("setStopWatchPersistence", stopwatch::operation),
    ("startStopWatch", stopwatch::operation),
    ("stopStopWatch", stopwatch::operation),
    ("denyCurrentSend", deny_current_send),
    ("disableAlias", disable_alias),
    ("disableTimer", disable_timer),
    ("disableTrigger", disable_trigger),
    ("enableAlias", enable_alias),
    ("enableTimer", enable_timer),
    ("enableTrigger", enable_trigger),
    ("setTriggerStayOpen", set_trigger_stay_open),
    ("exists", exists),
    ("getCommandSeparator", get_command_separator),
    ("getConnectionInfo", get_connection_info),
    ("getConnectionTransport", get_connection_transport),
    ("isActive", is_active),
    ("killAlias", kill_alias),
    ("getScript", named::get),
    ("getProfileStats", inspect::stats),
    ("findItems", inspect::query),
    ("ancestors", inspect::query),
    ("isAncestorsActive", inspect::query),
    ("mistInsertText", keys::insert_text),
    ("tempKey", keys::temp),
    ("permKey", keys::perm),
    ("getKeyCode", keys::get),
    ("enableKey", keys::toggle),
    ("disableKey", keys::toggle),
    ("killKey", keys::kill),
    ("holdingModifiers", keys::holding),
    ("killTimer", kill_timer),
    ("killTrigger", kill_trigger),
    ("permAlias", perm_alias),
    (
        "permBeginOfLineStringTrigger",
        permtrigger::perm_begin_of_line_string_trigger,
    ),
    ("permExactMatchTrigger", permtrigger::perm_exact_match_trigger),
    ("permPromptTrigger", permtrigger::perm_prompt_trigger),
    ("permRegexTrigger", permtrigger::perm_regex_trigger),
    ("permSubstringTrigger", permtrigger::perm_substring_trigger),
    ("permTimer", permtimer::perm_timer),
    ("registerAnonymousEventHandler", register_anonymous_event_handler),
    ("sendGMCP", send_gmcp),
    ("sendATCP", send_atcp),
    ("sendMSDP", send_msdp),
    ("setMergeTables", set_merge_tables),
    ("showHandlerError", show_handler_error),
    ("tempAlias", temp_alias),
    ("tempBeginOfLineTrigger", temp_begin_of_line_trigger),
    ("tempAnsiColorTrigger", temp_color_trigger),
    ("tempColorTrigger", temp_color_trigger),
    ("tempExactMatchTrigger", temp_exact_match_trigger),
    ("tempLineTrigger", linetrigger::temp_line_trigger),
    ("tempPromptTrigger", temp_prompt_trigger),
    ("tempComplexRegexTrigger", complex::create),
    ("tempRegexTrigger", temp_regex_trigger),
    ("tempTimer", temp_timer),
    ("tempTrigger", temp_trigger),
];

const SHARED_FUNCTIONS: &[(&str, SharedFn<Automation>)] = &[
    ("waitForEvent", pump::test_helper),
    ("pumpEvents", pump::test_helper),
    ("rearmLazyGlobals", pump::test_helper),
    ("permScript", named::create),
    ("setScript", named::set),
    ("enableScript", named::toggle),
    ("disableScript", named::toggle),
    ("expandAlias", expand_alias),
    ("raiseEvent", raise_event_function),
    ("send", send),
];

/// Names of the functions [`register`] defines.
pub fn function_names() -> impl Iterator<Item = &'static str> {
    let plain = FUNCTIONS.iter().map(|(name, _)| *name);
    plain.chain(SHARED_FUNCTIONS.iter().map(|(name, _)| *name))
}

/// Defines the functions as Lua globals working on `automation`.
pub fn register(lua: &Lua, automation: &SharedAutomation) -> mlua::Result<()> {
    // Capture tables are always readable, including before the first
    // trigger. Never leak one kind of capture into the next kind of fire.
    lua.globals().raw_set("matches", lua.create_table()?)?;
    let used = lua.create_table()?;
    let metatable = lua.create_table()?;
    metatable.raw_set("__mode", "k")?;
    used.set_metatable(Some(metatable))?;
    lua.set_named_registry_value(USED_MULTIMATCHES, used)?;
    lua.set_named_registry_value("mist.script.pcall", lua.globals().get::<Function>("pcall")?)?;
    publish_multimatches(lua, lua.create_table()?)?;
    capture_globals::install(lua)?;
    wire::register(lua, automation)?;
    buttons::register(lua, automation)?;
    commands::register(lua, automation)?;
    speech::register(lua, automation)?;
    media::register(lua, automation)?;
    let registrar = Registrar::new(lua)?;
    for (name, function) in FUNCTIONS {
        registrar.add(name, automation, *function)?;
    }
    for (name, function) in SHARED_FUNCTIONS {
        registrar.add_shared(name, automation, *function)?;
    }
    Ok(())
}

/// Code given as a function or as Lua source (Mudlet takes a number as
/// source too, as `lua_isstring()` does).
fn code_arg(lua: &Lua, a: &Args, pos: usize) -> Option<Result<Function, String>> {
    if let Some(Value::Function(function)) = a.get(pos) {
        return Some(Ok(function.clone()));
    }
    let source = a.to_string(pos)?;
    Some(compile(lua, a.func(), &source))
}

fn compile(lua: &Lua, name: &str, source: &str) -> Result<Function, String> {
    lua.load(source)
        .set_name(format!("={name}"))
        .into_function()
        .map_err(|error| error.to_string())
}

fn regex(pattern: &str) -> Result<Regex, String> {
    Regex::new(pattern).map_err(|error| {
        // Keep the PCRE2 byte offset and diagnostic, replacing only the
        // library's prefix with Mudlet's identification of the pattern.
        let prefix = format!("regex pattern \"{pattern}\" failed to compile");
        match error.strip_prefix("PCRE2: error compiling pattern at offset ") {
            Some(detail) => format!("{prefix} at offset {detail}"),
            None => format!("{prefix}: {error}"),
        }
    })
}

// TTrigger strips literal line feeds before compiling. Alias patterns and
// escaped regex sequences such as \n are unaffected.
fn trigger_regex(pattern: &str) -> Result<Regex, String> {
    if pattern.contains('\n') {
        regex(&pattern.replace('\n', ""))
    } else {
        regex(pattern)
    }
}

/// Turns the pattern argument of a temporary trigger into its pattern.
type PatternOf = fn(String) -> Result<Pattern, String>;

/// The shared body of the `temp…Trigger` functions. `pattern` is the position
/// of the pattern argument (0 for none); the code and the expiry count
/// follow it.
fn temp_trigger_of(lua: &Lua, s: &mut Automation, a: &Args, pattern: Option<(&str, PatternOf)>) -> Ret {
    let code_pos = if pattern.is_some() { 2 } else { 1 };
    let text = match pattern {
        Some((what, _)) => a.string(1, what)?,
        None => String::new(),
    };
    let pattern = match pattern {
        Some((_, make)) => match make(text) {
            Ok(pattern) => pattern,
            Err(message) => return warn(lua, message),
        },
        None => Pattern::Prompt,
    };
    add_temp_trigger(lua, s, a, code_pos, pattern)
}

fn temp_color_trigger(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    let legacy = a.func() == "tempColorTrigger";
    let has_bg = legacy || a.len() >= 4 || a.to_number(2).is_some();
    let channel = |n| {
        if legacy {
            match n {
                0 => -2,
                1..=16 => (n - 1) / 2 + if n % 2 == 1 { 8 } else { 0 },
                _ => n,
            }
        } else {
            n
        }
    };
    let fg = channel(a.int(1, "foreground color")?);
    let bg = if has_bg {
        channel(a.int(2, "background color")?)
    } else {
        -1
    };
    if fg == -1 && bg == -1 {
        if legacy {
            return warn(lua, "only one of foreground and background colors can be -1 (ignored)");
        }
        if a.len() < 2 {
            return warn(lua, "invalid ANSI color number -1, it cannot be used (to ignore the foreground color) if the background color is omitted");
        }
        let suffix = if has_bg { "" } else { " (omitted)" };
        return warn(
            lua,
            format!("invalid ANSI color number -1, you cannot ignore both foreground and background color{suffix}"),
        );
    }
    // Legacy out-of-range codes are retained and never match a color.
    if !legacy {
        for (channel, value) in [("foreground", fg), ("background", bg)] {
            if !(-2..=255).contains(&value) {
                return warn(lua, format!(
                    "invalid ANSI color number {value}, only -1 (ignore {channel} color), -2 (default {channel} color) or 0 to 255 recognised"
                ));
            }
        }
    }
    add_temp_trigger(lua, s, a, if has_bg { 3 } else { 2 }, Pattern::Color(fg, bg))
}

fn add_temp_trigger(lua: &Lua, s: &mut Automation, a: &Args, code_pos: usize, pattern: Pattern) -> Ret {
    let expiry = match complex::expiry(a, code_pos + 1)? {
        Ok(count) => count,
        Err(message) => return warn(lua, message),
    };
    let Some(code) = code_arg(lua, a, code_pos) else {
        return Err(a.raise(format!(
            "bad argument #{code_pos} type (code to run as a string or a function expected, got {}!)",
            a.type_name(code_pos)
        )));
    };
    let color = matches!(pattern, Pattern::Color(..));
    let trigger = Trigger {
        patterns: vec![pattern],
        expiry,
        ..Trigger::default()
    };
    let Some(id) = s.add_trigger(None, None, true, trigger) else {
        return ret(lua, -1);
    };
    if color {
        s.color_triggers.insert(id);
    }
    match code {
        Ok(_) if matches!(a.get(code_pos), Some(Value::String(text)) if text.as_bytes().is_empty()) => {
            s.remember_temporary_owner(lua, Kind::Trigger, id);
        }
        Ok(function) => s.set_script(lua, Kind::Trigger, id, &function)?,
        // Mudlet: the trigger exists all the same; the error is shown.
        Err(error) => s.errors.push(format!("trigger {id}: {error}")),
    }
    ret(lua, id)
}

fn temp_trigger(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    temp_trigger_of(
        lua,
        s,
        a,
        Some(("substring pattern", |text| Ok(Pattern::Substring(text)))),
    )
}

fn temp_begin_of_line_trigger(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    temp_trigger_of(lua, s, a, Some(("pattern", |text| Ok(Pattern::BeginOfLine(text)))))
}

fn temp_exact_match_trigger(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    temp_trigger_of(
        lua,
        s,
        a,
        Some(("exact match pattern", |text| Ok(Pattern::Exact(text)))),
    )
}

fn temp_regex_trigger(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    temp_trigger_of(
        lua,
        s,
        a,
        Some(("regex pattern", |text| trigger_regex(&text).map(Pattern::Regex))),
    )
}

fn temp_prompt_trigger(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    temp_trigger_of(lua, s, a, None)
}

fn temp_timer(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    let time = a.number(1, "time in seconds {maybe decimal}")?;
    // Mudlet: `timerDelayFits()`: whole milliseconds within one day.
    let milliseconds = (time * 1000.0 + 0.5).floor();
    if !(0.0..86_400_000.0).contains(&milliseconds) {
        return Err(a.raise(format!(
            "bad argument #1 value (time in seconds must be at least 0 and less than 86400, got {time:.6})"
        )));
    }
    let function = match a.get(2) {
        Some(Value::Function(function)) => Ok(function.clone()),
        _ => {
            let source = a.string(2, "script or function name")?;
            permtimer::compile_timer(lua, "temporary", &source).map_err(|error| (source, error))
        }
    };
    let repeating = a.len() > 2 && a.boolean_optional(3, "repeating")?;
    let function = match function {
        Ok(function) => function,
        Err((source, error)) => {
            return ret(lua, (-1, format!("unable to compile \"{source}\", reason: {error}")));
        }
    };
    let timer = Timer::new(Duration::from_millis(milliseconds as u64), repeating);
    let now = s.now();
    let Some(id) = s.timers.add(None, None, true, timer, now) else {
        return ret(lua, -1);
    };
    s.set_script(lua, Kind::Timer, id, &function)?;
    ret(lua, id)
}

fn temp_alias(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    let pattern = a.string(1, "regex-type pattern")?;
    let Some(code) = code_arg(lua, a, 2) else {
        return Err(a.raise(format!(
            "bad argument #2 type (lua script as string or function expected, got {}!)",
            a.type_name(2)
        )));
    };
    let regex = match regex(&pattern) {
        Ok(regex) => regex,
        Err(message) => return warn(lua, message),
    };
    let alias = Alias {
        regex: (!pattern.is_empty() && code.is_ok()).then_some(regex),
        command: String::new(),
    };
    let Some(id) = s.aliases.add(None, None, true, alias) else {
        return ret(lua, -1);
    };
    match code {
        Ok(function) => s.set_script(lua, Kind::Alias, id, &function)?,
        Err(error) => {
            if let Some(item) = s.aliases.get_mut(id) {
                item.enabled = false;
            }
            s.errors.push(format!("alias {id}: {error}"));
        }
    }
    ret(lua, id)
}

fn perm_alias(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    let name = a.string(1, "alias name")?;
    let parent = a.string(2, "alias group/parent")?;
    let pattern = a.string(3, "regexp pattern")?;
    let source = a
        .to_string(4)
        .ok_or_else(|| a.type_error(4, "lua script", "string", false))?;
    let function = compile(lua, a.func(), &source)
        .map_err(|error| a.raise(format!("bad argument #4 (invalid Lua code: {error})")))?;
    let regex = match regex(&pattern) {
        Ok(regex) => regex,
        Err(message) => return warn(lua, message),
    };
    let parent_id = if parent.is_empty() {
        None
    } else {
        match s.aliases.first_named(&parent) {
            Some(id) => Some(id),
            None => return Err(a.raise(format!("cannot create alias (parent '{parent}' not found)"))),
        }
    };
    // Mudlet: neither pattern nor code makes a group.
    let alias = Alias {
        regex: (!pattern.is_empty()).then_some(regex),
        command: String::new(),
    };
    let Some(id) = s.aliases.add(Some(&name), parent_id, false, alias) else {
        return ret(lua, -1);
    };
    if !source.is_empty() {
        s.set_script(lua, Kind::Alias, id, &function)?;
    }
    s.sources[Kind::Alias as usize].insert(id, source);
    s.named_changed = true;
    ret(lua, id)
}

fn set_enabled<T>(
    lua: &Lua,
    store: &mut Store<T>,
    a: &Args,
    enabled: bool,
    sources: &HashMap<ItemId, String>,
    changed: &mut bool,
) -> Ret {
    let name = a.string(1, "name")?;
    let ids = store.set_enabled_by_name(&name, enabled);
    *changed |= ids.iter().any(|id| sources.contains_key(id));
    ret(lua, !ids.is_empty())
}

fn set_trigger_stay_open(_lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    let (name, pos) = if a.len() > 1 {
        (a.string(1, "trigger name")?, 2)
    } else {
        (String::new(), 1)
    };
    let lines = a.number(pos, "number of lines")? as u32;
    for id in s.triggers.named(&name) {
        if lines == 0 {
            s.remaining_open.remove(&id);
        } else {
            s.hold_open(id, lines);
        }
    }
    Ok(MultiValue::new())
}

fn enable_trigger(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    set_enabled(
        lua,
        &mut s.triggers,
        a,
        true,
        &s.sources[Kind::Trigger as usize],
        &mut s.named_changed,
    )
}

fn disable_trigger(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    let result = set_enabled(
        lua,
        &mut s.triggers,
        a,
        false,
        &s.sources[Kind::Trigger as usize],
        &mut s.named_changed,
    );
    s.forget_disabled_matches();
    result
}

fn enable_alias(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    set_enabled(
        lua,
        &mut s.aliases,
        a,
        true,
        &s.sources[Kind::Alias as usize],
        &mut s.named_changed,
    )
}

fn disable_alias(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    set_enabled(
        lua,
        &mut s.aliases,
        a,
        false,
        &s.sources[Kind::Alias as usize],
        &mut s.named_changed,
    )
}

fn enable_timer(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    let name = a.string(1, "name")?;
    let ids = s.timers.store.named(&name);
    s.named_changed |= ids.iter().any(|id| s.sources[Kind::Timer as usize].contains_key(id));
    let now = s.now();
    for id in &ids {
        if s.scripts[Kind::Timer as usize].contains_key(id) {
            s.timers.enable_scripted(*id, now);
        } else {
            s.timers.start(*id, now);
        }
    }
    ret(lua, !ids.is_empty())
}

fn disable_timer(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    let name = a.string(1, "name")?;
    let ids = s.timers.store.named(&name);
    s.named_changed |= ids.iter().any(|id| s.sources[Kind::Timer as usize].contains_key(id));
    for id in &ids {
        s.timers.stop(*id);
    }
    ret(lua, !ids.is_empty())
}

fn kill_trigger(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    let text = a.string(1, "ID")?;
    let temporary = |s: &Automation, id: ItemId| s.triggers.get(id).is_some_and(|item| item.temporary);
    // Mudlet: `TriggerUnit::killTrigger()`: by name, else the text as an id.
    let by_name = s.triggers.named(&text).into_iter().find(|id| temporary(s, *id));
    let id = by_name.or_else(|| text.trim().parse().ok().filter(|id| temporary(s, *id)));
    let Some(id) = id else {
        return ret(lua, false);
    };
    let removed = s.triggers.remove(id);
    s.retire_triggers(lua, &removed);
    ret(lua, true)
}

fn kill_timer(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    let name = a.string(1, "ID")?;
    let Some(id) = s.timers.store.killable(&name) else {
        return ret(lua, false);
    };
    let removed = s.timers.store.remove(id);
    // Drop callbacks at once but preserve the inactive diagnostic until
    // the timer unit's next cleanup pass.
    s.killed_timers.insert(id);
    s.free(lua, Kind::Timer, &removed);
    ret(lua, true)
}

fn kill_alias(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    let name = a.string(1, "name")?;
    let Some(id) = s.aliases.killable(&name) else {
        return ret(lua, false);
    };
    let removed = s.aliases.remove(id);
    s.pending_aliases.record(&removed);
    s.free(lua, Kind::Alias, &removed);
    ret(lua, true)
}

/// Mudlet: `csmItemTypes`.
const ITEM_TYPES: &str = "\"alias\", \"button\", \"script\", \"keybind\", \"timer\" or \"trigger\"";

/// An item named by id or by name (Mudlet: `getVerifiedStringOrInteger()`).
enum Target {
    Id(ItemId),
    Name(String),
}

/// `Err` holds the `nil, message` answer for an id that is not one.
fn target_arg(lua: &Lua, a: &Args, what: &str) -> Result<Result<Target, Ret>, ApiError> {
    match a.get(1) {
        Some(Value::Integer(_) | Value::Number(_)) => {
            let rounded = a.to_number(1).unwrap_or(f64::NAN).round();
            if rounded >= 0.0 && rounded <= f64::from(i32::MAX) {
                return Ok(Ok(Target::Id(rounded as ItemId)));
            }
            let shown = a.to_string(1).unwrap_or_default();
            Ok(Err(warn(
                lua,
                format!("item ID as {shown} does not seem to be parseable as a positive integer"),
            )))
        }
        Some(Value::String(_)) => Ok(Ok(Target::Name(a.to_string(1).unwrap_or_default()))),
        _ => Err(a.type_error(1, what, "string or integer", false)),
    }
}

/// How many of the target's items there are; with `active`, how many are
/// enabled, and with `ancestors`, enabled in every group above too.
fn count<T>(store: &Store<T>, target: &Target, active: bool, ancestors: bool) -> i32 {
    let ids = match target {
        Target::Id(id) => vec![*id],
        Target::Name(name) => store.named(name),
    };
    let counts = |id: &ItemId| {
        store.get(*id).is_some_and(|item| !active || item.enabled) && (!ancestors || store.ancestors_enabled(*id))
    };
    ids.iter().filter(|id| counts(id)).count() as i32
}

fn count_of_type(lua: &Lua, s: &Automation, target: &Target, kind: &str, active: bool, ancestors: bool) -> Ret {
    let count = match kind.to_lowercase().as_str() {
        "trigger" => count(&s.triggers, target, active, ancestors),
        "alias" => count(&s.aliases, target, active, ancestors),
        "timer" if active && !ancestors => {
            let timers = &s.timers.store;
            let ids = match target {
                Target::Id(id) => vec![*id],
                Target::Name(name) => timers.named(name),
            };
            ids.into_iter()
                .filter_map(|id| timers.get(id))
                .filter(|item| item.enabled && !item.data.suspended)
                .count() as i32
        }
        "timer" => count(&s.timers.store, target, active, ancestors),
        "keybind" => count(&s.keys, target, active, ancestors),
        "script" => count(&s.named_scripts, target, active, ancestors),
        "button" => count(&s.buttons, target, active, ancestors),
        _ => return warn(lua, format!("item type must be {ITEM_TYPES}, got \"{kind}\"")),
    };
    ret(lua, count)
}

fn exists(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    let what = "itemID or item name";
    if !matches!(a.get(1), Some(Value::Integer(_) | Value::Number(_) | Value::String(_))) {
        return Err(a.type_error(1, what, "string or integer", false));
    }
    let kind = a.string(2, "item type")?.to_lowercase();
    match target_arg(lua, a, what)? {
        Ok(target) => count_of_type(lua, s, &target, &kind, false, false),
        Err(answer) => answer,
    }
}

fn is_active(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    let what = "item name or ID";
    if !matches!(a.get(1), Some(Value::Integer(_) | Value::Number(_) | Value::String(_))) {
        return Err(a.type_error(1, what, "string or integer", false));
    }
    let kind = a.string(2, "item type")?;
    let target = match target_arg(lua, a, what)? {
        Ok(target) => target,
        Err(answer) => return answer,
    };
    let ancestors = a.len() > 2 && a.boolean_optional(3, "also check ancestors")?;
    count_of_type(lua, s, &target, &kind, true, ancestors)
}

/// Mudlet's C function of this name: `(event name, function name)`. Its Lua
/// layer puts the version that takes functions and returns ids on top.
fn register_anonymous_event_handler(_lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    let event = a.string(1, "event name")?;
    let function = a.string(2, "function name")?;
    let handlers = s.handlers.entry(event).or_default();
    if !handlers.contains(&function) {
        handlers.push(function);
    }
    Ok(MultiValue::new())
}

fn raise_event_function(lua: &Lua, shared: &SharedAutomation, a: &Args) -> Ret {
    let name = a.string(1, "event name")?;
    let mut arguments = Vec::new();
    for pos in 2..=a.len() {
        match a.get(pos) {
            Some(
                value @ (Value::String(_)
                | Value::Integer(_)
                | Value::Number(_)
                | Value::Boolean(_)
                | Value::Table(_)
                | Value::Function(_)
                | Value::Nil),
            ) => arguments.push(value.clone()),
            _ => {
                return Err(a.raise(format!(
                    "bad argument #{pos} type (string, number, boolean, table, function, or nil expected, got a {}!)",
                    a.type_name(pos)
                )));
            }
        }
    }
    raise_event(lua, shared, &name, &MultiValue::from_vec(arguments));
    ret(lua, true)
}

fn get_command_separator(lua: &Lua, s: &mut Automation, _: &Args) -> Ret {
    ret(lua, s.command_separator.as_str())
}

/// TLuaInterpreterNetworking::getConnectionInfo and cTelnet::getConnectionInfo.
fn get_connection_info(lua: &Lua, s: &mut Automation, _: &Args) -> Ret {
    let (host, port) = s
        .peer
        .as_ref()
        .filter(|(host, port)| !host.is_empty() && *port != 0)
        .unwrap_or(&s.server);
    ret(lua, (host.as_str(), *port, s.connected))
}

fn show_handler_error(_: &Lua, s: &mut Automation, a: &Args) -> Ret {
    let event = a.string(1, "event name")?;
    let message = a.string(2, "error message")?;
    s.errors.push(format!("event handler ({event}): {message}"));
    Ok(MultiValue::new())
}

fn set_merge_tables(_: &Lua, state: &mut Automation, args: &Args) -> Ret {
    let names = (1..=args.len())
        .map(|i| args.string(i, "module"))
        .collect::<Result<Vec<_>, _>>()?;
    state.gmcp_merge.extend(names);
    Ok(MultiValue::new())
}

/// The Lua API added by the Mudlet SSH branch.
fn get_connection_transport(lua: &Lua, s: &mut Automation, _: &Args) -> Ret {
    let info = match (s.connected, s.transport) {
        (false, _) => ("none", false, ""),
        (true, Transport::Telnet) => ("telnet", false, ""),
        (true, Transport::Tls) => ("tls", true, ""),
        (true, Transport::SshShell) => ("ssh", true, "shell"),
        (true, Transport::SshSubsystem) => ("ssh", true, "subsystem"),
    };
    ret(lua, info)
}

#[test]
fn a_line_is_laid_out_on_its_own_rows_only() {
    let windows = Rc::new(RefCell::new(crate::console::Windows::new()));
    {
        let b = &mut windows.borrow_mut().main.buffer;
        b.wrap_at = 5;
        b.feed("ab\u{1f600}\none two\n".as_bytes(), true);
        b.wrap_at = 80;
        b.feed(b"  in\n", true);
        b.lines[3].wrap_gap = 2;
    }
    let spans = |first, text: &str| -> Vec<_> {
        let target = PaintTarget::new(&windows, first, text);
        let rows = target.layout.rows.borrow();
        rows.iter().map(|r| (r.start, r.end, r.indent)).collect()
    };
    assert_eq!(spans(0, "ab\u{1f600}"), [(0, 4, 0)]);
    assert_eq!(spans(1, "one two"), [(0, 4, 0), (4, 7, 0)]);
    assert_eq!(spans(3, "in"), [(0, 2, 2)]);
    // The row has an indent that the line does not.
    assert_eq!(spans(3, "  in"), []);
    assert_eq!(spans(0, "xyzz"), []);
    assert_eq!(spans(9, "gone"), []);
}
