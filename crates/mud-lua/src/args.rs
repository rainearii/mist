// Ported from Mudlet src/TLuaInterpreter.cpp (getVerifiedInt, checkIntArg,
// errorArgumentType, dirToString, dirToNumber) at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2013-2023, 2025-2026 by Stephen
// Lyons, 2014-2017 by Ahmed Charles, 2016 by Eric Wallace, 2016 by Chris
// Leacy, 2016-2018 by Ian Adkins, 2017 by Chris Reid, 2022-2025 by Lecker
// Kebap. GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

//! Argument checks with Mudlet's error texts (Mudlet: `getVerifiedInt()` and
//! friends, `errorArgumentType()`, `dirToString()`, `dirToNumber()`).

use mlua::{Lua, MultiValue, Table, Value};

use crate::ApiError;

/// The arguments of one API call. Positions are 1-based, as in Lua.
pub struct Args<'a> {
    lua: &'a Lua,
    func: &'static str,
    values: &'a MultiValue,
}

impl<'a> Args<'a> {
    pub fn new(lua: &'a Lua, func: &'static str, values: &'a MultiValue) -> Self {
        Args { lua, func, values }
    }

    /// Name of the API function, for messages.
    pub fn func(&self) -> &'static str {
        self.func
    }

    /// Mudlet: `lua_gettop()`.
    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn get(&self, pos: usize) -> Option<&Value> {
        pos.checked_sub(1).and_then(|i| self.values.get(i))
    }

    /// Mudlet: `lua_isnoneornil()`.
    pub fn is_none_or_nil(&self, pos: usize) -> bool {
        matches!(self.get(pos), None | Some(Value::Nil))
    }

    /// Mudlet: `luaL_typename()`.
    pub fn type_name(&self, pos: usize) -> &'static str {
        self.get(pos).map_or("no value", type_name)
    }

    /// A real Lua number (Mudlet: `lua_type() == LUA_TNUMBER`).
    pub fn raw_number(&self, pos: usize) -> Option<f64> {
        match self.get(pos) {
            Some(Value::Integer(i)) => Some(*i as f64),
            Some(Value::Number(n)) => Some(*n),
            _ => None,
        }
    }

    /// A real Lua string (Mudlet: `lua_type() == LUA_TSTRING`).
    pub fn raw_string(&self, pos: usize) -> Option<String> {
        match self.get(pos) {
            Some(Value::String(s)) => Some(s.to_string_lossy()),
            _ => None,
        }
    }

    pub fn raw_table(&self, pos: usize) -> Option<&Table> {
        match self.get(pos) {
            Some(Value::Table(t)) => Some(t),
            _ => None,
        }
    }

    /// A number or a string that converts to one (Mudlet: `lua_isnumber()`
    /// then `lua_tonumber()`).
    pub fn to_number(&self, pos: usize) -> Option<f64> {
        match self.get(pos)? {
            Value::Integer(i) => Some(*i as f64),
            Value::Number(n) => Some(*n),
            v @ Value::String(_) => self.lua.coerce_number(v.clone()).ok().flatten(),
            _ => None,
        }
    }

    /// A string or a number (Mudlet: `lua_isstring()` then `lua_tostring()`).
    pub fn to_string(&self, pos: usize) -> Option<String> {
        match self.get(pos)? {
            Value::String(s) => Some(s.to_string_lossy()),
            v @ (Value::Integer(_) | Value::Number(_)) => self
                .lua
                .coerce_string(v.clone())
                .ok()
                .flatten()
                .map(|s| s.to_string_lossy()),
            _ => None,
        }
    }

    /// Mudlet: `lua_toboolean()`.
    pub fn truthy(&self, pos: usize) -> bool {
        !matches!(self.get(pos), None | Some(Value::Nil | Value::Boolean(false)))
    }

    /// Mudlet: `errorArgumentType()`.
    pub fn type_error(&self, pos: usize, what: &str, kind: &str, optional: bool) -> ApiError {
        let relation = if optional { "is optional" } else { "expected" };
        ApiError::Raise(format!(
            "{}: bad argument #{} type ({} as {} {}, got {}!)",
            self.func,
            pos,
            what,
            kind,
            relation,
            self.type_name(pos)
        ))
    }

    /// Raises `"<func>: <message>"` (for the hand-written type errors).
    pub fn raise(&self, message: impl AsRef<str>) -> ApiError {
        ApiError::Raise(format!("{}: {}", self.func, message.as_ref()))
    }

    fn checked_int(&self, pos: usize, what: &str, optional: bool) -> Result<i32, ApiError> {
        let Some(number) = self.to_number(pos) else {
            return Err(self.type_error(pos, what, "number", optional));
        };
        // The negated test also refuses NaN.
        if !(number > i32::MIN as f64 - 1.0 && number < i32::MAX as f64 + 1.0) {
            return Err(ApiError::Raise(format!(
                "{}: integer over/under-flow in argument #{} ({} as an integer, provided value {} is outside of valid range {} to {}!)",
                self.func,
                pos,
                what,
                self.to_string(pos).unwrap_or_default(),
                i32::MIN,
                i32::MAX
            )));
        }
        Ok(number as i32)
    }

    /// Mudlet: `getVerifiedInt()`.
    pub fn int(&self, pos: usize, what: &str) -> Result<i32, ApiError> {
        self.checked_int(pos, what, false)
    }

    /// Mudlet: `getVerifiedInt(..., true)`: for an argument that may be left out.
    pub fn int_optional(&self, pos: usize, what: &str) -> Result<i32, ApiError> {
        self.checked_int(pos, what, true)
    }

    /// Mudlet: `getVerifiedFloat()` and `getVerifiedDouble()`.
    pub fn number(&self, pos: usize, what: &str) -> Result<f64, ApiError> {
        self.to_number(pos)
            .ok_or_else(|| self.type_error(pos, what, "number", false))
    }

    /// Mudlet: `checkStringArg(..., true)` then `lua_tostring()`.
    pub fn string_optional(&self, pos: usize, what: &str) -> Result<String, ApiError> {
        self.to_string(pos)
            .ok_or_else(|| self.type_error(pos, what, "string", true))
    }

    /// A string decoded as `QString::fromUtf8()` decodes it: every byte
    /// of a sequence that is not valid UTF-8 becomes its own U+FFFD.
    pub fn qt_string(&self, pos: usize, what: &str) -> Result<String, ApiError> {
        let Some(Value::String(s)) = self.get(pos) else {
            return self.string(pos, what);
        };
        let bytes = s.as_bytes();
        let mut rest: &[u8] = &bytes;
        let mut out = String::with_capacity(rest.len());
        loop {
            match std::str::from_utf8(rest) {
                Ok(valid) => {
                    out.push_str(valid);
                    return Ok(out);
                }
                Err(e) => {
                    let (valid, bad) = rest.split_at(e.valid_up_to());
                    out.push_str(std::str::from_utf8(valid).unwrap_or_default());
                    let n = e.error_len().unwrap_or(bad.len());
                    out.extend(std::iter::repeat_n('\u{fffd}', n));
                    rest = &bad[n..];
                }
            }
        }
    }

    /// Mudlet: `getVerifiedString()`.
    pub fn string(&self, pos: usize, what: &str) -> Result<String, ApiError> {
        self.to_string(pos)
            .ok_or_else(|| self.type_error(pos, what, "string", false))
    }

    fn checked_bool(&self, pos: usize, what: &str, optional: bool) -> Result<bool, ApiError> {
        match self.get(pos) {
            Some(Value::Boolean(b)) => Ok(*b),
            _ => Err(self.type_error(pos, what, "boolean", optional)),
        }
    }

    /// Mudlet: `getVerifiedBool()`.
    pub fn boolean(&self, pos: usize, what: &str) -> Result<bool, ApiError> {
        self.checked_bool(pos, what, false)
    }

    /// Mudlet: `getVerifiedBool(..., true)`.
    pub fn boolean_optional(&self, pos: usize, what: &str) -> Result<bool, ApiError> {
        self.checked_bool(pos, what, true)
    }

    /// Mudlet: `dirToString()`: the short name of a normal exit, an unknown
    /// string unchanged (a special exit), or an empty string.
    pub fn dir_to_string(&self, pos: usize) -> String {
        if let Some(number) = self.raw_number(pos) {
            return mud_core::map::dir_code_to_short_string(number as i32)
                .unwrap_or_default()
                .to_owned();
        }
        let Some(text) = self.raw_string(pos) else {
            return String::new();
        };
        let short = match text.to_lowercase().as_str() {
            "n" | "north" => "n",
            "e" | "east" => "e",
            "s" | "south" => "s",
            "w" | "west" => "w",
            "u" | "up" => "up",
            "d" | "down" => "down",
            "ne" | "northeast" | "north-east" => "ne",
            "se" | "southeast" | "south-east" => "se",
            "sw" | "southwest" | "south-west" => "sw",
            "nw" | "northwest" | "north-west" => "nw",
            "i" | "in" => "in",
            "o" | "out" => "out",
            _ => return text,
        };
        short.to_owned()
    }

    /// Mudlet: `dirToNumber()`: the code of a normal exit (1 to 12) or 0.
    pub fn dir_to_number(&self, pos: usize) -> i32 {
        if let Some(text) = self.raw_string(pos) {
            return match text.to_lowercase().as_str() {
                "n" | "north" => 1,
                "ne" | "northeast" => 2,
                "nw" | "northwest" => 3,
                "e" | "east" => 4,
                "w" | "west" => 5,
                "s" | "south" => 6,
                "se" | "southeast" => 7,
                "sw" | "southwest" => 8,
                "u" | "up" => 9,
                "d" | "down" => 10,
                "i" | "in" => 11,
                "o" | "out" => 12,
                _ => 0,
            };
        }
        match self.raw_number(pos) {
            Some(number) if (1.0..13.0).contains(&number) => number as i32,
            _ => 0,
        }
    }
}

/// The type of a value as `luaL_typename()` names it.
pub fn type_name(value: &Value) -> &'static str {
    match value {
        Value::Nil => "nil",
        Value::Boolean(_) => "boolean",
        Value::Integer(_) | Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Table(_) => "table",
        Value::Function(_) => "function",
        Value::Thread(_) => "thread",
        _ => "userdata",
    }
}
