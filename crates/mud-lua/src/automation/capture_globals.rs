//! Keep the host's control functions in the Lua registry. The global
//! metatable itself belongs to scripts, which can inspect or replace it.
use mlua::{Function, IntoLua, Lua, Table, Value};

use std::{cell::Cell, rc::Rc};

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

pub(super) fn install(lua: &Lua) -> mlua::Result<()> {
    lua.set_app_data(Building::default());
    let methods = lua
        .load(include_str!("capture_globals.lua"))
        .set_name("=capture_globals")
        .eval::<Table>()?;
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

pub(super) fn build(lua: &Lua, name: &str, build: impl Fn(&Lua) -> mlua::Result<Table> + 'static) -> mlua::Result<()> {
    let builder = lua.create_function(move |lua, ()| {
        let state = lua
            .app_data_ref::<Building>()
            .expect("capture globals installed")
            .clone();
        let prior = state.0.replace(true);
        let _guard = BuildGuard(state.0, prior);
        build(lua)
    })?;
    method(lua, "publish")?.call((name, Value::Nil, builder))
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
