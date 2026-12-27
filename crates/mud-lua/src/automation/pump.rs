// Ported from Mudlet src/TLuaInterpreter.cpp (Wait),
// src/TLuaInterpreterMudletObjects.cpp (waitForEvent, pumpEvents) at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2013-2026 by Stephen Lyons,
// 2014-2017 by Ahmed Charles, 2016 by Eric Wallace, 2016 by Chris Leacy,
// 2016-2018 by Ian Adkins, 2017 by Chris Reid, 2022-2025 by Lecker Kebap.
// GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

//! Mudlet TLuaInterpreter::Wait and test-mode event helpers, e78d575.
//! Drive profile timers and optional local PCM. The host owns its socket and task
//! runtime, which must not be driven recursively from a Lua callback.

use super::{run_timers, Automation, SharedAutomation};
use crate::{ret, warn, ApiError, Args, Ret};
use mlua::{Lua, MultiValue, Value};
use std::time::{Duration, Instant};

const MAX_DEPTH: usize = 16;

pub(super) fn wait(lua: &Lua, state: &mut Automation, args: &Args) -> Ret {
    if args.len() != 1 {
        return Err(args.raise("wrong number of arguments"));
    }
    let ms = args.int(1, "sleep time in msec")?;
    if ms > 0 {
        let rest = Duration::from_millis(ms as u64);
        let stopped = state.interrupt.sleep(lua, Some(state), rest);
        stopped.map_err(|why| ApiError::Raise(why.into()))?;
    }
    ret(lua, ())
}

#[derive(Default)]
pub(super) struct Pump {
    stack: Vec<Frame>,
}

struct Frame {
    name: Option<String>,
    captured: Option<MultiValue>,
}

impl Pump {
    // Host::raiseEvent captures after dispatch, including events without
    // handlers. Lua values keep object identity, binary strings and nil holes.
    pub fn capture(&mut self, name: &str, args: &MultiValue) {
        for frame in &mut self.stack {
            if frame.captured.is_none() && frame.name.as_deref() == Some(name) {
                frame.captured = Some(args.clone());
            }
        }
    }
}

struct Guard<'a>(&'a SharedAutomation);

impl Drop for Guard<'_> {
    fn drop(&mut self) {
        self.0.borrow_mut().pump.stack.pop();
    }
}

pub(super) fn test_helper(lua: &Lua, shared: &SharedAutomation, args: &Args) -> Ret {
    let function = args.func();
    if std::env::var_os("MUDLET_TEST_MODE").is_none() {
        return warn(
            lua,
            format!("{function}: only available in test mode (set the MUDLET_TEST_MODE environment variable)"),
        );
    }
    if function == "rearmLazyGlobals" {
        return match super::capture_globals::rearm(lua)? {
            Some(armed) => ret(lua, (armed, "absent")),
            None => ret(lua, false),
        };
    }
    let (name, position, default, what) = if function == "waitForEvent" {
        let name = args.string(1, "event name")?;
        if name.is_empty() {
            return warn(lua, "event name cannot be empty");
        }
        (Some(name), 2, 3000, "timeout in milliseconds")
    } else {
        (None, 1, 50, "duration in milliseconds")
    };
    let ms = if args.is_none_or_nil(position) {
        default
    } else {
        args.int_optional(position, what)?.clamp(0, 30_000)
    };
    let depth = shared.borrow().pump.stack.len();
    if depth >= MAX_DEPTH {
        return warn(lua, format!("{function}: recursive event pump limit reached"));
    }
    shared.borrow_mut().pump.stack.push(Frame { name, captured: None });
    let _guard = Guard(shared);
    let audio = super::media::null_audio_enabled();
    let deadline = Instant::now() + Duration::from_millis(ms as u64);
    loop {
        // As in EventLoopPump, even a zero timeout delivers one pass.
        let last_pass = Instant::now() >= deadline;
        run_timers(lua, shared);
        crate::mapper::pump_paint(lua);
        let audio_tick = if audio {
            super::media::null_audio::tick(lua, shared)
        } else {
            None
        };
        let pause = {
            let mut state = shared.borrow_mut();
            let frame = &mut state.pump.stack[depth];
            if let Some(name) = &frame.name {
                if let Some(mut values) = frame.captured.take() {
                    values.push_front(Value::String(lua.create_string(name)?));
                    return Ok(values);
                }
                if last_pass {
                    return warn(
                        lua,
                        format!("waitForEvent: timed out after {ms}ms waiting for event '{name}'"),
                    );
                }
            } else if last_pass {
                return ret(lua, true);
            }
            // A zero-period timer or a still-running outer callback must
            // not turn this into a busy loop. Use wall time for the deadline
            // even when a test supplies a frozen automation clock.
            let remaining = deadline.saturating_duration_since(Instant::now());
            state
                .next_timer_in()
                .unwrap_or(remaining)
                .min(audio_tick.unwrap_or(remaining))
                .max(Duration::from_millis(1))
                .min(remaining)
        };
        let interrupt = shared.borrow().interrupt.clone();
        let stopped = interrupt.sleep(lua, None, pause);
        stopped.map_err(|why| ApiError::Raise(why.into()))?;
    }
}
