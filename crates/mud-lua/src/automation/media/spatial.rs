// Ported from Mudlet src/TMedia.cpp (stereo pan and direction words) at
// e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2014-2017 by Ahmed Charles,
// 2014-2020, 2022-2026 by Stephen Lyons, 2025 by Mike Conley.
// GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

//! Mudlet TMedia places a sound on a stereo axis. Only absolute bearings
//! rotate with the listener. Explicit pan wins over direction.
use super::{Kind, Media, Track};
use crate::{ret, ApiError, Args, Ret};
use mlua::{Lua, Table, Value};

const COMPASS: [(&str, &str); 8] = [
    ("n", "north"),
    ("ne", "northeast"),
    ("e", "east"),
    ("se", "southeast"),
    ("s", "south"),
    ("sw", "southwest"),
    ("w", "west"),
    ("nw", "northwest"),
];

#[derive(Clone, Copy)]
pub(super) enum Direction {
    Compass(usize),
    Degrees(i32),
    Relative(&'static str, i32),
    Vertical(&'static str),
}

impl Default for Direction {
    fn default() -> Self {
        Self::Compass(0)
    }
}

impl Direction {
    fn parse(value: &Value) -> Option<Self> {
        let degrees = match value {
            Value::Integer(i) => *i as f64,
            Value::Number(n) => *n,
            Value::String(s) => {
                let word = s.to_string_lossy().trim().to_ascii_lowercase();
                if let Some(i) = COMPASS.iter().position(|&(short, long)| word == short || word == long) {
                    return Some(Self::Compass(i));
                }
                match word.as_str() {
                    "u" | "up" => return Some(Self::Vertical("up")),
                    "d" | "down" => return Some(Self::Vertical("down")),
                    "left" => return Some(Self::Relative("left", -100)),
                    "right" => return Some(Self::Relative("right", 100)),
                    "ahead" => return Some(Self::Relative("ahead", 0)),
                    "behind" => return Some(Self::Relative("behind", 0)),
                    _ => word.parse::<f64>().ok()?,
                }
            }
            _ => return None,
        };
        degrees
            .is_finite()
            .then(|| Self::Degrees(((degrees % 360.).round() as i32).rem_euclid(360)))
    }

    pub(super) fn write(self, table: &Table, key: &str) -> mlua::Result<()> {
        match self {
            Self::Degrees(d) => table.raw_set(key, d),
            Self::Compass(i) => table.raw_set(key, COMPASS[i].1),
            Self::Relative(name, _) | Self::Vertical(name) => table.raw_set(key, name),
        }
    }

    fn bearing(self) -> Option<i32> {
        match self {
            Self::Compass(i) => Some(i as i32 * 45),
            Self::Degrees(d) => Some(d),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Placement {
    pub pan: Option<i32>,
    pub direction: Option<Direction>,
}

impl Placement {
    pub fn parse(lua: &Lua, func: &str, table: &Table) -> Result<Self, ApiError> {
        let mut placement = Self::default();
        let pan = table.raw_get::<Value>("pan")?;
        if !pan.is_nil() {
            let n = lua
                .coerce_number(pan)?
                .filter(|n| !n.is_nan())
                .ok_or_else(|| ApiError::Raise(format!("{func}: bad argument value for pan (number expected)")))?;
            placement.pan = Some(n.clamp(-100., 100.).round() as i32);
        }
        let direction = table.raw_get::<Value>("direction")?;
        if !direction.is_nil() {
            if !matches!(direction, Value::Number(_) | Value::Integer(_) | Value::String(_)) {
                return Err(ApiError::Raise(format!(
                    "{func}: bad argument type for direction (string or number expected)"
                )));
            }
            placement.direction = Some(Direction::parse(&direction).ok_or_else(|| ApiError::Raise(format!("{func}: bad argument value for direction (a compass direction, up, down, ahead, behind, left, right or degrees expected)")))?);
        }
        Ok(placement)
    }

    pub fn pan(self, facing: Direction) -> Option<i32> {
        if let Some(pan) = self.pan {
            return Some(pan);
        }
        let direction = self.direction?;
        if let Direction::Relative(_, pan) = direction {
            return Some(pan);
        }
        let angle = f64::from(direction.bearing()? - facing.bearing()?);
        Some((100. * angle.to_radians().sin()).round() as i32)
    }
}

impl Track {
    pub(super) fn place(&mut self, placement: Placement, facing: Direction, duration: u32) {
        if placement.direction.is_some() || placement.pan.is_some() {
            self.placement.pan = placement.pan;
            if placement.direction.is_some() {
                self.placement.direction = placement.direction;
            }
            self.pan = self.placement.pan(facing);
            self.pan_duration = duration;
        }
    }
}

impl Media {
    fn turn(&mut self, facing: Direction) {
        self.facing = facing;
        for track in self.tracks.values_mut().filter(|t| t.kind == Kind::Sound) {
            track.pan = track.placement.pan(facing);
            track.pan_duration = 0;
        }
    }

    pub fn reset_listener(&mut self) {
        self.turn(self.script_facing);
    }

    pub(crate) fn game_listener(&mut self, value: &Value) {
        if let Some(direction) = Direction::parse(value).filter(|d| d.bearing().is_some()) {
            self.turn(direction);
        }
    }

    pub(super) fn listener(&mut self, lua: &Lua, a: &Args) -> Ret {
        if a.func() == "getMediaListener" {
            let table = lua.create_table()?;
            self.facing.write(&table, "facing")?;
            return ret(lua, table);
        }
        let table = options_table(lua, a)?;
        let facing = table.raw_get::<Value>("facing")?;
        if facing.is_nil() {
            return Err(ApiError::Raise(
                "setMediaListener: missing facing (add facing = \"east\" or a number of degrees)".into(),
            ));
        }
        if !matches!(facing, Value::Number(_) | Value::Integer(_) | Value::String(_)) {
            return Err(ApiError::Raise(format!(
                "setMediaListener: bad argument type for facing (string or number expected, got {})",
                facing.type_name()
            )));
        }
        let direction = Direction::parse(&facing)
            .filter(|d| d.bearing().is_some())
            .ok_or_else(|| {
                ApiError::Raise(
                    "setMediaListener: bad argument value for facing (a compass direction or degrees expected)".into(),
                )
            })?;
        self.script_facing = direction;
        self.turn(direction);
        ret(lua, true)
    }
}

// Media option names are case-insensitive. Leave the caller's table alone.
pub(super) fn options_table(lua: &Lua, a: &Args) -> Result<Table, ApiError> {
    let original = a
        .raw_table(1)
        .ok_or_else(|| ApiError::Raise(format!("{}: needs to be a table", a.func())))?;
    let table = lua.create_table()?;
    for pair in original.pairs::<Value, Value>() {
        let (key, value) = pair?;
        let Some(text) = lua.coerce_string(key.clone())? else {
            return Err(a.raise(format!(
                "table keys as string expected, got {}!",
                crate::args::type_name(&key)
            )));
        };
        let key = text.to_string_lossy().to_ascii_lowercase();
        if a.func() == "setMediaListener" {
            table.raw_set(key, value)?;
        } else {
            super::option_value(lua, a, &table, &key, value, None)?;
        }
    }
    Ok(table)
}
