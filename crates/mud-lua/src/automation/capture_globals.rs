//! Keep the host's control functions in the Lua registry. The global
//! metatable itself belongs to scripts, which can inspect or replace it.
use mlua::{Function, IntoLua, Lua, RegistryKey, Table, Value};

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

#[derive(Default, Clone)]
struct Building(Rc<Cell<bool>>);

struct BuildGuard(Rc<Cell<bool>>, bool);

impl Drop for BuildGuard {
    fn drop(&mut self) {
        self.0.set(self.1);
    }
}

/// Lua finalizers can reenter the host while a capture table is incomplete.
pub fn building_capture_tables(lua: &Lua) -> bool {
    lua.app_data_ref::<Building>().is_some_and(|state| state.0.get())
}

const STATE: &str = "mist.capture_globals";

/// The text of the global `line` until a script reads it. The line before it
/// may still have to be settled while a new one comes in, so they take turns.
struct LineText {
    slots: Rc<[RefCell<String>; 2]>,
    /// Publishes the text of each slot. Looking it up by name took longer than the call.
    publish: [RegistryKey; 2],
    current: Cell<usize>,
}

pub(super) fn install(lua: &Lua) -> mlua::Result<()> {
    lua.set_app_data(Building::default());
    let methods = lua
        .load(include_str!("capture_globals.lua"))
        .set_name("=capture_globals")
        .eval::<Table>()?;
    let slots = Rc::<[RefCell<String>; 2]>::default();
    let publish = |slot: usize| {
        let slots = slots.clone();
        let read = builder(lua, move |lua| lua.create_string(&*slots[slot].borrow()))?;
        lua.create_registry_value(methods.raw_get::<Function>("line")?.call::<Function>(read)?)
    };
    let publish = [publish(0)?, publish(1)?];
    lua.set_app_data(LineText {
        slots,
        publish,
        current: Cell::default(),
    });
    lua.set_named_registry_value(STATE, methods)
}

fn method(lua: &Lua, name: &str) -> mlua::Result<Function> {
    lua.named_registry_value::<Table>(STATE)?.raw_get(name)
}

pub(crate) fn enable(lua: &Lua, enabled: bool) -> mlua::Result<()> {
    method(lua, "enabled")?.call(enabled)
}

pub(super) fn rearm(lua: &Lua) -> mlua::Result<Option<bool>> {
    method(lua, "rearm")?.call(())
}

/// Settle outstanding values before saving or restoring a nested dispatch.
pub fn flush(lua: &Lua) -> mlua::Result<()> {
    method(lua, "flush")?.call(())
}

pub(super) fn publish(lua: &Lua, name: &str, value: impl IntoLua) -> mlua::Result<()> {
    method(lua, "publish")?.call((name, value))
}

/// Most lines are read by no script. Lua also looks at only some characters of
/// a long text to tell it from others, so many similar lines are slow to store.
pub(super) fn publish_line(lua: &Lua, text: &str) -> mlua::Result<()> {
    let publish: Function = {
        let line = lua.app_data_ref::<LineText>().expect("capture globals installed");
        let slot = 1 - line.current.get();
        line.current.set(slot);
        let mut held = line.slots[slot].borrow_mut();
        held.clear();
        held.push_str(text);
        lua.registry_value(&line.publish[slot])?
    };
    publish.call(())
}

pub(super) fn build(lua: &Lua, name: &str, build: impl Fn(&Lua) -> mlua::Result<Table> + 'static) -> mlua::Result<()> {
    method(lua, "publish")?.call((name, Value::Nil, builder(lua, build)?))
}

fn builder<T: IntoLua>(lua: &Lua, build: impl Fn(&Lua) -> mlua::Result<T> + 'static) -> mlua::Result<Function> {
    lua.create_function(move |lua, ()| {
        let state = lua
            .app_data_ref::<Building>()
            .expect("capture globals installed")
            .clone();
        let prior = state.0.replace(true);
        let _guard = BuildGuard(state.0, prior);
        build(lua)
    })
}

pub(super) fn clear(lua: &Lua, empty: Table, multi: Table) -> mlua::Result<()> {
    method(lua, "clear")?.call((empty, multi))
}

#[test]
fn capture_builds_reject_aliases_and_suppress_inner_trigger_dispatch() {
    for lazy in [false, true] {
        let lua = Lua::new();
        let shared = super::SharedAutomation::default();
        super::register(&lua, &shared).unwrap();
        enable(&lua, lazy).unwrap();
        lua.load(
            r#"
            hits=0
            line="outer"
            tempAlias("^inner$",function() hits=hits+1 end)
            tempExactMatchTrigger("inner",function() hits=hits+1 end)
        "#,
        )
        .exec()
        .unwrap();
        for name in ["matches", "multimatches"] {
            let state = shared.clone();
            build(&lua, name, move |lua| {
                let accepted = lua.load("return expandAlias('inner',false)").eval::<bool>()?;
                assert!(!accepted);
                super::process_line(lua, &state, "inner", false)?;
                lua.create_sequence_from(["outer"])
            })
            .unwrap();
            let result: Table = lua.globals().get(name).unwrap();
            assert_eq!(result.get::<String>(1).unwrap(), "outer");
            lua.load("assert(hits==0 and line=='outer')").exec().unwrap();
        }
        enable(&lua, false).unwrap();
        assert!(build(&lua, "matches", |_| Err(mlua::Error::runtime("test builder error"))).is_err());
        lua.load("assert(expandAlias('inner',false))").exec().unwrap();
        super::process_line(&lua, &shared, "inner", false).unwrap();
        lua.load("assert(hits==2)").exec().unwrap();
    }
}

#[test]
fn unread_lines_keep_their_own_text() {
    let lua = Lua::new();
    let shared = super::SharedAutomation::default();
    super::register(&lua, &shared).unwrap();
    enable(&lua, true).unwrap();
    let feed = |text: &str| super::process_line(&lua, &shared, text, false).unwrap();
    for text in ["one", "two", "three"] {
        feed(text);
    }
    lua.load("assert(line == 'three' and line == 'three')").exec().unwrap();
    // Another environment settles the last line there and gets the next one.
    feed("four");
    lua.load("setfenv(0, {assert = assert, real = _G})").exec().unwrap();
    feed("five");
    lua.load("assert(real.rawget(real, 'line') == 'four' and line == 'five')")
        .exec()
        .unwrap();
}

#[test]
fn a_line_reaches_a_script_that_changed_the_globals_metatable() {
    // A script can hold on to its own metatable, which is used again later.
    for (change, kept) in [
        ("setmetatable(_G, {})", false),
        ("setmetatable(_G, nil)", false),
        ("getmetatable(_G).__index = function() end", false),
        ("getmetatable(_G)", false),
        ("mine.__index = function() end", true),
        ("mine.__newindex = function() error('not here') end", true),
        ("off", true),
        ("host", true),
    ] {
        let lua = Lua::new();
        let shared = super::SharedAutomation::default();
        super::register(&lua, &shared).unwrap();
        enable(&lua, true).unwrap();
        let feed = |text: &str| super::process_line(&lua, &shared, text, false).unwrap();
        feed("one");
        if kept {
            lua.load("mine = {}; setmetatable(_G, mine)").exec().unwrap();
            assert_eq!(rearm(&lua).unwrap(), Some(true));
            feed("kept");
        }
        match change {
            "off" => enable(&lua, false).unwrap(),
            "host" => lua.globals().set_metatable(None).unwrap(),
            _ => lua.load(change).exec().unwrap(),
        }
        for text in ["two", "three"] {
            feed(text);
            // Already there, for a script that walks the globals.
            let there: Option<String> = lua.globals().raw_get("line").unwrap();
            assert_eq!(there.as_deref(), Some(text), "{change}");
            lua.load(format!("assert(line == '{text}', line)"))
                .set_name(change)
                .exec()
                .unwrap();
        }
    }
}
