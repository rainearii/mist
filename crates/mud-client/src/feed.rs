//! Synchronous Lua loopback. Only the decoder and text progress are shared
//! with Session. Each call owns its reply sink and drops it on return.
use super::*;
use mud_lua::{automation::wire::ConnectionRequest, ret, warn, Registrar};
use std::cell::{Cell, RefCell};

pub(super) struct Feed {
    pub offline_row: RefCell<Option<server_wrap::Held>>,
    pub decoder: RefCell<Decoder>,
    pub mxp: RefCell<Option<mud_core::mxp::Mxp>>,
    pub text_gmcp: RefCell<text_gmcp::Reader>,
    pub forced_mxp: [RefCell<Option<mud_core::mxp::Mxp>>; 2],
    pub encoding: Cell<&'static str>,
    pub shown: Cell<usize>,
    depth: Cell<usize>,
    stopped: Cell<bool>,
    pub simulated: Cell<bool>,
    pub hidden: Cell<bool>,
    pub after_prompt: Cell<bool>,
    pub last_was_ga: Cell<Option<bool>>,
    /// Where the echo stream stood when the running trigger pass began.
    pub pass_mark: Cell<Option<usize>>,
    /// A line fed inside that pass arrived before any echo ended its line.
    pub line_broken: Cell<bool>,
}

impl Default for Feed {
    fn default() -> Self {
        Self {
            offline_row: RefCell::default(),
            decoder: Default::default(),
            mxp: RefCell::default(),
            text_gmcp: RefCell::default(),
            forced_mxp: Default::default(),
            encoding: Cell::new("UTF-8"),
            shown: Cell::new(0),
            depth: Cell::new(0),
            stopped: Cell::new(false),
            simulated: Cell::new(false),
            hidden: Cell::new(false),
            after_prompt: Cell::new(false),
            last_was_ga: Cell::new(None),
            pass_mark: Cell::new(None),
            line_broken: Cell::new(false),
        }
    }
}

impl Feed {
    fn run(&self, session: &mut Session, data: &[u8], telnet: bool) -> mlua::Result<()> {
        let depth = self.depth.get();
        if depth == 0 {
            self.stopped.set(false);
        }
        if depth >= 16 || self.stopped.get() {
            self.stopped.set(true);
            return Err(mlua::Error::runtime("recursive game data feed stopped"));
        }
        let globals = session.lua.globals();
        // A fed trigger may assign or expand a command for its caller.
        // A top-level feed leaves the last line (including script edits) in place.
        // A live transport trigger can nest a feed even at feed depth zero.
        let nested = session.profile.automation.borrow().processing_triggers_or_aliases();
        let preserve_globals = nested && !mud_lua::automation::building_capture_tables(&session.lua);
        if preserve_globals {
            mud_lua::automation::materialize_globals(&session.lua)?;
        }
        let saved = preserve_globals.then(|| {
            ["matches", "multimatches", "line"].map(|name| (name, globals.raw_get::<Value>(name).unwrap_or(Value::Nil)))
        });
        let (cursor, marker, prompt) = {
            let windows = session.profile.windows.borrow();
            let cursor = windows.main.cursor();
            let buffer = &windows.main.buffer;
            // TBuffer::commitLineData: only a cursor on the line of the pass
            // around this feed moves with it; any other keeps its row number.
            let marker = buffer
                .lines
                .get(cursor.y as usize)
                .map(|line| line.trigger_row)
                .filter(|row| buffer.pass_rows.last().is_none_or(|pass| pass == row));
            (cursor, marker, windows.processing_prompt)
        };
        self.depth.set(depth + 1);
        if !session.profile.automation.borrow().connected {
            self.simulated.set(true);
        }
        let outer = session.profile.windows.borrow_mut().main.hold_scroll();
        // ctelnet.cpp:6266. A nested trigger feed has its own prompt pair.
        let saved_end = nested.then(|| self.last_was_ga.take());
        let result = if telnet {
            let result = session.receive_events(data, false, |_| {});
            // A real connection closes on decoder errors. Offline feeds instead
            // need a fresh stream for the next independent recording.
            if result.is_err() {
                self.decoder.take();
                self.offline_row.take();
            }
            result
        } else {
            // feedTriggers is a local string, not the next bytes of an
            // unfinished network escape. Keep the displayed line and SGR.
            let saved = session.profile.windows.borrow_mut().main.buffer.take_control_state();
            let result = session.game_text(data);
            session
                .profile
                .windows
                .borrow_mut()
                .main
                .buffer
                .restore_control_state(saved);
            result
        };
        if let Some(end) = saved_end {
            self.last_was_ga.set(end);
        }
        if outer {
            session.profile.windows.borrow_mut().main.release_scroll();
        }
        self.depth.set(depth);
        // An independent trigger on the outer line may feed again. Keep
        // refusing sibling branches while the runaway chain unwinds.
        if depth <= 1 && !telnet {
            self.stopped.set(false);
        }
        if preserve_globals {
            mud_lua::automation::materialize_globals(&session.lua)?;
        }
        for (name, value) in saved.into_iter().flatten() {
            globals.raw_set(name, value)?;
        }
        let mut windows = session.profile.windows.borrow_mut();
        windows.processing_prompt = prompt;
        if depth > 0 || prompt || session.profile.automation.borrow().connected {
            // Nested callbacks may delete or rewrap a row above the caller.
            let y = marker
                .and_then(|id| {
                    let lines = &windows.main.buffer.lines;
                    if lines.get(cursor.y as usize).is_some_and(|row| row.trigger_row == id) {
                        Some(cursor.y)
                    } else {
                        lines.iter().rposition(|row| row.trigger_row == id).map(|y| y as i32)
                    }
                })
                .unwrap_or(cursor.y.min(windows.main.buffer.last_line_number() as i32));
            windows.main.move_cursor(cursor.x, y);
        }
        result.map_err(mlua::Error::external)
    }
}

impl Session {
    // Offline telnet calls share one stream. A callback that renders a held
    // row can leave another paragraph for the current physical row to join.
    pub(super) fn preceding_row(&mut self, joins: impl Fn(&server_wrap::Held) -> bool) -> Option<server_wrap::Held> {
        if !self.synthetic || self.local_text || self.held.is_some() {
            let held = self.held.take()?;
            if joins(&held) {
                return Some(held);
            }
            self.render_line(&[], false, Some(held.row));
            return None;
        }
        let depth = self.feed.depth.get();
        let mut pending = self.feed.offline_row.take();
        while let Some(held) = pending.take_if(|held| !joins(held)) {
            self.render_line(&[], false, Some(held.row));
            // Count deferred feeds against the same recursion limit even
            // though the callback that created each one has returned.
            self.feed.depth.set(self.feed.depth.get() + 1);
            pending = self.feed.offline_row.take();
        }
        self.feed.depth.set(depth);
        pending
    }
}

pub(super) fn register(session: &Session) -> mlua::Result<()> {
    // An offline feed has no socket task to flush a final paragraph.
    // Use the same timer pump as scripts and never hold the row across Lua.
    let feed = session.feed.clone();
    let profile = session.profile.clone();
    let flush = session.lua.create_function(move |lua, ()| {
        let Some(row) = feed.offline_row.take() else {
            return Ok(());
        };
        let mut scratch = Session::from_parts(lua.clone(), profile.clone(), feed.clone());
        scratch.synthetic = true;
        scratch.held = Some(row);
        if scratch.server_wrap_wait().is_some_and(|t| t.is_zero()) {
            scratch.flush_server_wrap();
        } else {
            feed.offline_row.replace(scratch.held.take());
        }
        Ok(())
    })?;
    session.lua.set_named_registry_value("mist.offline.wrap", flush)?;
    let registrar = Registrar::new(&session.lua)?;
    for (name, telnet) in [("feedTriggers", false), ("feedTelnet", true)] {
        let profile = session.profile.clone();
        let feed = session.feed.clone();
        registrar.define(name, move |lua, a| {
            let what = if telnet {
                "imitation game server data"
            } else {
                "imitation game server text"
            };
            // Keep the original Lua bytes, including invalid UTF-8.
            let message = lua
                .coerce_string(a.get(1).cloned().unwrap_or(Value::Nil))?
                .ok_or_else(|| a.type_error(1, what, "string", false))?;
            let reject = |s: &str| warn(lua, format!("{name}: {s}"));
            if !telnet && feed.depth.get() != 0 && feed.stopped.get() {
                return reject("refused, an endless loop further along this chain of fed text was already stopped");
            }
            let utf8 = !telnet && (a.len() == 1 || a.boolean_optional(2, "Utf8Encoded")?);
            if telnet {
                let state = profile.automation.borrow();
                if state.connected || state.wire.request == Some(ConnectionRequest::Reconnect) {
                    return reject("refused while connected or connecting");
                }
            }
            let input = message.as_bytes();
            if input.len() > 1024 * 1024 {
                return reject("input exceeds 1 MiB");
            }
            let bytes = if telnet {
                if input.is_empty() {
                    return ret(lua, (true, "feedTelnet: using table version 2"));
                }
                mud_net::codes::expand(&input)
            } else {
                let mut bytes = input.to_vec();
                let flush = bytes.last() == Some(&b'\r');
                bytes.retain(|b| !matches!(b, 0 | b'\r'));
                if flush {
                    bytes.push(b'\r');
                }
                let encoding = profile.automation.borrow().wire.encoding;
                if utf8 && encoding != "UTF-8" {
                    let Some(encoded) = std::str::from_utf8(&bytes)
                        .ok()
                        .and_then(|s| mud_core::encoding::encode(encoding, s))
                    else {
                        let encoding = profile.automation.borrow().wire.lua_encoding();
                        return reject(&format!(
                            "input cannot be conveyed in the current game server encoding of '{encoding}'"
                        ));
                    };
                    bytes = encoded;
                }
                bytes
            };
            let mut scratch = Session::from_parts(lua.clone(), profile.clone(), feed.clone());
            scratch.synthetic = true;
            scratch.local_text = !telnet;
            scratch.mark_remote_echo(feed.hidden.get());
            feed.run(&mut scratch, &bytes, telnet)?;
            ret(lua, true)
        })?;
    }
    Ok(())
}
