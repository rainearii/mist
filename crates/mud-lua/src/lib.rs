// Ported from Mudlet src/TLuaInterpreter.cpp at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2013-2023, 2025-2026 by Stephen
// Lyons, 2014-2017 by Ahmed Charles, 2016 by Eric Wallace, 2016 by Chris
// Leacy, 2016-2018 by Ian Adkins, 2017 by Chris Reid, 2022-2025 by Lecker
// Kebap. GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

//! Mudlet-compatible Lua API (ported from Mudlet's `TLuaInterpreter*`).
//!
//! Every API function is a plain Rust function over some shared state. It
//! reports problems the way Mudlet does:
//!
//! * a wrong argument *type* raises a Lua error whose value is the message
//!   string ([`ApiError::Raise`]);
//! * a wrong argument *value* returns `nil, message` ([`warn`]).

use std::cell::RefCell;
use std::ffi::c_void;
use std::rc::Rc;

use mlua::{Function, IntoLuaMulti, LightUserData, Lua, MultiValue, Value};

pub mod args;
pub mod automation;
pub mod config;
pub mod console;
pub mod geyser;
pub mod interrupt;
pub mod json;
pub mod library;
mod map_view;
pub mod mapper;
pub mod package_offer;
pub mod profile;

pub use args::Args;

/// Build the state before profile or package code can save native functions.
/// Lua 5.1 shares the io and os tables with package.loaded and require().
pub fn script_lua(allow_spawn: bool) -> mlua::Result<Lua> {
    let lua = Lua::new();
    if !allow_spawn {
        lua.load(
            r#"
            local error = error
            local function refused()
                error("starting processes requires --allow-spawn", 0)
            end
            io.popen, os.execute = refused, refused
            "#,
        )
        .set_name("=process policy")
        .exec()?;
    }
    Ok(lua)
}

/// Why an API function did not return normally.
#[derive(Debug)]
pub enum ApiError {
    /// Raise a Lua error with this string as its value (Mudlet: `lua_error`).
    Raise(String),
    /// An error from the Lua runtime itself.
    Lua(mlua::Error),
}

impl From<mlua::Error> for ApiError {
    fn from(e: mlua::Error) -> Self {
        ApiError::Lua(e)
    }
}

pub type Ret = Result<MultiValue, ApiError>;

/// An API function over state `S`.
pub type ApiFn<S> = fn(&Lua, &mut S, &Args) -> Ret;

/// An API function that borrows the state `S` itself, so that it can call
/// into Lua in between (see [`Registrar::add_shared`]).
pub type SharedFn<S> = fn(&Lua, &Rc<RefCell<S>>, &Args) -> Ret;

/// Returns the given values to Lua.
pub fn ret(lua: &Lua, values: impl IntoLuaMulti) -> Ret {
    Ok(values.into_lua_multi(lua)?)
}

/// Mudlet: `warnArgumentValue()`: returns `nil, message`.
pub fn warn(lua: &Lua, message: impl Into<String>) -> Ret {
    ret(lua, (Value::Nil, message.into()))
}

static RAISE_MARK: u8 = 0;

fn raise_mark() -> Value {
    Value::LightUserData(LightUserData(&RAISE_MARK as *const u8 as *mut c_void))
}

/// Turns the marker pair a Rust function returns for [`ApiError::Raise`] into
/// `error(message, 0)`, so that scripts see the same plain string that Mudlet
/// raises (an error returned from Rust would reach `pcall` as userdata).
const WRAP_CHUNK: &str = r#"
local mark, error, select = ...
local function finish(...)
    if (...) == mark then
        error((select(2, ...)), 0)
    end
    return ...
end
return function(raw)
    return function(...)
        return finish(raw(...))
    end
end
"#;

/// Registers API functions as Lua globals.
pub struct Registrar<'lua> {
    lua: &'lua Lua,
    wrap: Function,
}

impl<'lua> Registrar<'lua> {
    pub fn new(lua: &'lua Lua) -> mlua::Result<Self> {
        let error: Function = lua.globals().get("error")?;
        let select: Function = lua.globals().get("select")?;
        let wrap = lua
            .load(WRAP_CHUNK)
            .set_name("=mud-lua")
            .call((raise_mark(), error, select))?;
        Ok(Registrar { lua, wrap })
    }

    /// Makes `f` available to scripts as the global `name`.
    pub fn add<S: 'static>(&self, name: &'static str, state: &Rc<RefCell<S>>, f: ApiFn<S>) -> mlua::Result<()> {
        let state = Rc::clone(state);
        self.define(name, move |lua, args| {
            let mut state = state
                .try_borrow_mut()
                .map_err(|_| mlua::Error::runtime(format!("{name}: called while its state is in use")))?;
            f(lua, &mut state, args)
        })
    }

    /// Like [`add`](Self::add) for a function that runs scripts: it gets
    /// the shared state and must not hold a borrow of it while they run.
    pub fn add_shared<S: 'static>(
        &self,
        name: &'static str,
        state: &Rc<RefCell<S>>,
        f: SharedFn<S>,
    ) -> mlua::Result<()> {
        let state = Rc::clone(state);
        self.define(name, move |lua, args| f(lua, &state, args))
    }

    /// Register a callback that owns its captured state and uses the same
    /// Lua error and return conventions as the shared profile functions.
    pub fn define(&self, name: &'static str, f: impl Fn(&Lua, &Args) -> Ret + 'static) -> mlua::Result<()> {
        let raw = self.lua.create_function(move |lua, values: MultiValue| {
            let args = Args::new(lua, name, &values);
            match f(lua, &args) {
                Ok(values) => Ok(values),
                Err(ApiError::Raise(message)) => (raise_mark(), message).into_lua_multi(lua),
                Err(ApiError::Lua(e)) => Err(e),
            }
        })?;
        let wrapped: Function = self.wrap.call(raw)?;
        self.lua.globals().set(name, wrapped)
    }
}
