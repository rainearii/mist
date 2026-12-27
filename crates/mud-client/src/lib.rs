//! Bind one Mudlet-compatible Lua profile to a streaming game connection.
//! Socket ownership and scheduling stay outside the Lua thread.
use std::{io, path::Path};

use mlua::{Lua, MultiValue, Value};
pub use mud_lua::automation::Transport;
use mud_lua::interrupt::Interrupt;
use mud_lua::{
    automation::{self, Outgoing},
    json,
    package_offer::PackageOffer,
    profile::Profile,
};
use mud_net::{Decoder, Event};

pub mod auth;
mod feed;
pub mod map_autosave;
pub mod room_data;
mod secret_echo;
mod server_wrap;
pub mod snapshot;
mod text_gmcp;
use std::rc::Rc;

/// Offers kept between two host turns.
const MAX_PACKAGE_OFFERS: usize = 8;

/// One game session: the Lua VM, its profile and the connection's decoding state.
pub struct Session {
    pub lua: Lua,
    pub profile: Profile,
    pub remote_echo: bool,
    /// Changes only for nonempty, non-private game output. Never exported to the webview.
    pub incoming_revision: u64,
    inferred_password: bool,
    /// The unfinished line that looked like a password prompt. Whether it was
    /// one is only certain once it ends.
    unfinished_prompt: bool,
    awaiting_echo_end: bool,
    /// The game may echo the answer to an inferred prompt on its next line.
    line_echo: bool,
    /// The recorder has yet to be told of `line_echo`.
    unrecorded_line: bool,
    secret_echo: secret_echo::SecretEcho,
    /// Seconds spent decoding the last live read and running its synchronous callbacks.
    pub processing_seconds: f64,
    pub prompt_marker: Option<&'static str>,
    has_connected: bool,
    feed: Rc<feed::Feed>,
    synthetic: bool,
    local_text: bool,
    held: Option<server_wrap::Held>,
    sent_at: Option<std::time::Instant>,
    msdp_enabled: bool,
    /// The game refused the SSH subsystem the player asked for on this connection.
    pub subsystem_refused: bool,
    pub room_data: room_data::RoomData,
    /// Packages the connected game offered, for the host to put to the player.
    pub package_offers: Vec<PackageOffer>,
    /// The address of the last map the connected game offered, for the host.
    pub map_offer: Option<String>,

    dimensions: (u16, u16),
    /// The output is drawn in a window that wraps it, unlike a terminal's.
    wraps: bool,
    output: Vec<u8>,
    display: String,
    map_autosave: Option<map_autosave::Autosave>,
}

// Send only explicit script diagnostics to the host's stderr stream. Each
// record stays on one line so it cannot become a native window command.
fn debug_message(message: &str) {
    use std::io::Write;
    if auth::private_line(message)
        || auth::credential_command(message)
        || message.contains("http://127.0.0.1:")
        || message.contains("MudWindow:")
        || message.contains("MudFocus:")
        || message.contains("MudReady:")
        || message.contains("MudTab:")
        || std::env::var("MUD_DESKTOP_RESIZE_KEY").is_ok_and(|key| !key.is_empty() && message.contains(&key))
    {
        return;
    }
    let mut line = String::new();
    for ch in message.chars() {
        if line.len() >= 16 * 1024 {
            line.push('…');
            break;
        }
        if ch.is_control() || matches!(ch, '\u{2028}' | '\u{2029}') {
            line.extend(ch.escape_default());
        } else {
            line.push(ch);
        }
    }
    let _ = writeln!(io::stderr().lock(), "Lua debug: {line}");
}

impl Session {
    pub fn new(name: &str, home: &Path) -> mlua::Result<Self> {
        Self::new_with_spawn(name, home, false)
    }

    /// `allow_spawn` lets scripts start programs. `new` keeps it off.
    pub fn new_with_spawn(name: &str, home: &Path, allow_spawn: bool) -> mlua::Result<Self> {
        let lua = mud_lua::script_lua(allow_spawn)?;
        let profile = Profile::new(name, home);
        profile.windows.borrow_mut().terminal_echo = Some(String::new());
        if std::env::var("MUD_DEBUG_CONSOLE_ACTIVE").as_deref() == Ok("1") {
            profile.windows.borrow_mut().widgets.diagnostic_sink = Some(debug_message);
        }
        profile.register(&lua)?;
        let session = Self::from_parts(lua, profile, Rc::default());
        session.watch(&Interrupt::default())?;
        feed::register(&session)?;
        Ok(session)
    }

    fn from_parts(lua: Lua, profile: Profile, feed: Rc<feed::Feed>) -> Self {
        Self {
            lua,
            profile,
            remote_echo: false,
            incoming_revision: 0,
            inferred_password: false,
            unfinished_prompt: false,
            awaiting_echo_end: false,
            line_echo: false,
            unrecorded_line: false,
            secret_echo: Default::default(),
            processing_seconds: 0.0,
            prompt_marker: None,
            has_connected: false,
            feed,
            synthetic: false,
            local_text: false,
            held: None,
            sent_at: None,
            msdp_enabled: false,
            subsystem_refused: false,
            room_data: Default::default(),
            package_offers: vec![],
            map_offer: None,

            dimensions: (80, 24),
            wraps: false,
            output: vec![],
            display: String::new(),
            map_autosave: None,
        }
    }

    /// Keep this session's map in the profile. Never for replays or an explicit map file.
    pub fn enable_map_autosave(&mut self) {
        self.map_autosave = Some(Default::default());
    }

    pub fn map_autosave_enabled(&self) -> bool {
        self.map_autosave.is_some()
    }

    pub fn map_autosave_wait(&mut self) -> Option<std::time::Duration> {
        let map = self.profile.map.try_borrow().ok()?;
        self.map_autosave.as_mut()?.wait(&map, std::time::Instant::now())
    }

    fn autosave_map(&mut self, force: bool) {
        let Some(autosave) = &mut self.map_autosave else { return };
        let Ok(mut map) = self.profile.map.try_borrow_mut() else {
            return;
        };
        if let Some(message) = autosave.run(&mut map, std::time::Instant::now(), force) {
            drop(map);
            let text = format!("\n{message}\n");
            let mut windows = self.profile.windows.borrow_mut();
            windows.main.echo(&text);
            if let Some(output) = &mut windows.terminal_echo {
                output.push_str(&text);
            }
        }
    }

    /// Transfer the live decoder only after a replacement profile has loaded.
    /// Reconnecting here would destroy a negotiated MCCP stream and login state.
    pub fn resume_connection(&mut self, previous: &mut Self) {
        self.feed.decoder.swap(&previous.feed.decoder);
        self.feed.mxp.swap(&previous.feed.mxp);
        self.feed.text_gmcp.swap(&previous.feed.text_gmcp);
        self.profile
            .windows
            .borrow_mut()
            .main
            .resume(&mut previous.profile.windows.borrow_mut().main);
        self.feed.shown.set(previous.feed.shown.get());
        self.feed.simulated.set(false);
        self.feed.encoding.set(previous.feed.encoding.get());
        self.feed.hidden.set(previous.feed.hidden.get());
        self.mark_remote_echo(previous.remote_echo);
        self.sync_diagnostics();
        self.inferred_password = previous.inferred_password;
        self.unfinished_prompt = previous.unfinished_prompt;
        self.awaiting_echo_end = previous.awaiting_echo_end;
        self.line_echo = previous.line_echo;
        self.unrecorded_line = previous.unrecorded_line;
        self.secret_echo = std::mem::take(&mut previous.secret_echo);
        self.dimensions = previous.dimensions;
        self.wraps = previous.wraps;
        self.has_connected = true;
        self.sent_at = previous.sent_at;
        self.processing_seconds = previous.processing_seconds;
        self.incoming_revision = previous.incoming_revision;
        self.prompt_marker = previous.prompt_marker;
        self.msdp_enabled = previous.msdp_enabled;
        self.subsystem_refused = previous.subsystem_refused;
        self.room_data = previous.room_data.clone();
        let old = previous.profile.automation.borrow();
        let mut state = self.profile.automation.borrow_mut();
        state.outbox.clear();
        state.command_echoes.clear();
        state.wire.request = None;
        state.wire.startup_connect = false;
        state.set_connected(old.connected);
        state.peer = old.peer.clone();
        state.transport = old.transport;
        state.gmcp_enabled = old.gmcp_enabled;
        state.atcp_enabled = old.atcp_enabled;
        state.media.msp_enabled = old.media.msp_enabled;
        state.wire.channel102 = old.wire.channel102;
        state.wire.latency = old.wire.latency;
        state.set_encoding(old.wire.encoding);
        drop(state);
        drop(old);
        {
            let old = previous.profile.map.borrow();
            let mut map = self.profile.map.borrow_mut();
            map.player_room_confirmed |= old.player_room_confirmed && map.player_room == old.player_room;
        }
        self.profile_loaded(false);
    }

    /// Run after saved automation, packages and the entry script are ready.
    pub fn profile_loaded(&self, fresh: bool) {
        let mut args = MultiValue::new();
        args.push_back(Value::Boolean(fresh));
        automation::raise_event(&self.lua, &self.profile.automation, "sysLoadEvent", &args);
    }

    /// Called once on final shutdown, never for a reconnect or profile reset.
    pub fn profile_exiting(&mut self) {
        self.event("sysExitEvent", None);
        self.autosave_map(true);
    }

    /// Call once the transport is established. Negotiation is per connection.
    pub fn connect(&mut self, host: &str, port: u16) {
        self.connect_with_transport(host, port, Transport::Telnet);
    }

    /// The first connection preserves startup diagnostics. Drain errors before
    /// reconnecting, since each subsequent connection starts with an empty log.
    pub fn connect_with_transport(&mut self, host: &str, port: u16, transport: Transport) {
        if self.profile.automation.borrow().connected {
            self.disconnect();
        }
        if self.feed.simulated.replace(false) {
            self.reset_stream();
            for name in ["gmcp", "msdp", "mssp", "msspValues", "atcp", "channel102"] {
                self.reset_protocol(name);
            }
            self.profile.automation.borrow_mut().clear_partial_matches();
        }
        self.set_window_size(self.dimensions.0, self.dimensions.1);
        {
            let mut state = self.profile.automation.borrow_mut();
            state.outbox.clear();
            state.command_echoes.clear();
            if self.has_connected {
                state.take_error_origins();
                state.errors.clear();
            }
            self.has_connected = true;
            state.peer = Some((host.to_owned(), port));
            state.transport = transport;
            state.wire.startup_connect = false;
            state.set_connected(true);
            state.wire.channel102 = false;
            state.wire.request = None;
            state.wire.latency = 0.0;
            self.processing_seconds = 0.0;
            self.prompt_marker = None;
            state.media.msp_enabled = false;
            state.media.stop_msp();
            state.gmcp_enabled = false;
            state.atcp_enabled = false;
        }
        self.profile.map.borrow_mut().player_room_confirmed = false;
        self.subsystem_refused = false;
        self.event("sysConnectionEvent", None);
    }

    fn reset_command_fields(&self) {
        for line in self.profile.windows.borrow_mut().widgets.command_lines.values_mut() {
            line.clear_draft();
        }
    }

    /// Flushes wrapped text, drops unsent commands and output, and resets the protocol state.
    pub fn disconnect(&mut self) {
        self.flush_server_wrap();
        let mut state = self.profile.automation.borrow_mut();
        state.wire.request = None;
        if !state.connected {
            return;
        }
        self.profile.windows.borrow_mut().silence_incoming = false;
        state.set_connected(false);
        state.wire.latency = 0.0;
        state.peer = None;
        state.outbox.clear();
        state.command_echoes.clear();
        let channel = std::mem::take(&mut state.wire.channel102);
        let msp = std::mem::take(&mut state.media.msp_enabled);
        state.media.stop_msp();
        state.media.reset_listener();
        let gmcp = std::mem::take(&mut state.gmcp_enabled);
        let atcp = std::mem::take(&mut state.atcp_enabled);
        drop(state);
        self.profile.map.borrow_mut().player_room_confirmed = false;
        let mxp = self.feed.mxp.borrow().is_some();
        let mssp = self.feed.decoder.borrow().telnet.mssp_enabled();
        self.reset_stream();
        if mxp {
            self.event("sysProtocolDisabled", Some("MXP"));
        }
        self.sent_at = None;
        self.output.clear();
        self.mark_remote_echo(false);
        self.sync_diagnostics();
        self.inferred_password = false;
        self.unfinished_prompt = false;
        self.awaiting_echo_end = false;
        self.line_echo = false;
        self.secret_echo = Default::default();
        if channel {
            self.event("sysProtocolDisabled", Some("channel102"));
        }
        if atcp {
            self.event("sysProtocolDisabled", Some("ATCP"));
        }
        if msp {
            self.event("sysProtocolDisabled", Some("MSP"));
        }
        if gmcp {
            self.event("sysProtocolDisabled", Some("GMCP"));
        }
        if std::mem::take(&mut self.msdp_enabled) {
            self.event("sysProtocolDisabled", Some("MSDP"));
        }
        if mssp {
            self.event("sysProtocolDisabled", Some("MSSP"));
        }
        self.event("sysDisconnectionEvent", None);
        self.autosave_map(true);
        self.reset_command_fields();
        // Handlers can inspect the last packet, but their sends must never
        // reach another socket. Retain explicit echo() and script errors.
        {
            let mut state = self.profile.automation.borrow_mut();
            state.outbox.clear();
            state.command_echoes.clear();
        }
        self.reset_protocol("channel102");
        self.reset_protocol("gmcp");
        self.reset_protocol("msdp");
        self.reset_protocol("mssp");
        self.reset_protocol("msspValues");
        self.reset_protocol("atcp");
        self.profile.automation.borrow_mut().clear_partial_matches();
    }

    fn reset_stream(&self) {
        self.feed.offline_row.take();
        self.feed.after_prompt.set(false);
        self.feed.last_was_ga.set(None);
        self.feed.decoder.replace(Decoder::default());
        self.feed.mxp.take();
        self.feed.text_gmcp.take();
        self.feed.forced_mxp.iter().for_each(|slot| {
            slot.take();
        });
        self.feed.encoding.set("UTF-8");
        self.feed.shown.set(0);
        self.feed.hidden.set(false);
        let mut windows = self.profile.windows.borrow_mut();
        windows.clear_mxp_frames();
        windows.main.buffer.reset_stream();
    }

    fn reset_protocol(&mut self, name: &str) {
        self.room_data.clear(name);
        json::forget(&self.profile.automation, name);
        if name == "gmcp" {
            self.profile.automation.borrow_mut().vitals_package = None;
        }
        // Char.Status merges partial updates. Start a fresh tree without
        // replacing profile-level merge preferences or module subscriptions.
        if let Err(error) = self
            .lua
            .create_table()
            .and_then(|table| self.lua.globals().raw_set(name, table))
        {
            self.profile
                .automation
                .borrow_mut()
                .errors
                .push(format!("{name} reset: {error}"));
        }
    }

    /// Tells scripts that a package the game offered is ready.
    pub fn server_gui_installed(&self, package: &str) {
        self.event("sysServerGuiInstalled", Some(package));
    }

    /// Tells scripts that the map the game offered is loaded, in Mudlet's order.
    pub fn map_downloaded(&self) {
        for name in ["sysMapLoaded", "sysMapDownloadEvent", "sysMapDownloaded"] {
            self.event(name, None);
        }
    }

    fn event(&self, name: &str, arg: Option<&str>) {
        let mut args = MultiValue::new();
        if let Some(arg) = arg {
            let Ok(value) = self.lua.create_string(arg) else { return };
            args.push_back(Value::String(value));
        }
        automation::raise_event(&self.lua, &self.profile.automation, name, &args);
    }

    fn publish_mxp(&self, event: mud_core::mxp::Event) -> mlua::Result<()> {
        let globals = self.lua.globals();
        let mxp = match globals.raw_get::<Value>("mxp")? {
            Value::Table(t) => t,
            _ => {
                let t = self.lua.create_table()?;
                globals.raw_set("mxp", t.clone())?;
                t
            }
        };
        let data = self.lua.create_table_from(event.attrs)?;
        data.raw_set("text", event.text)?;
        data.raw_set("actions", self.lua.create_table()?)?;
        mxp.raw_set(event.name.as_str(), data)?;
        self.event(&format!("mxp.{}", event.name), None);
        Ok(())
    }

    /// Sends the size to the game only if NAWS is on.
    pub fn set_window_size(&mut self, cols: u16, rows: u16) {
        self.dimensions = (cols, rows);
        self.profile.windows.borrow_mut().main_grid = Some((i32::from(cols), i32::from(rows)));
        self.report_size();
    }

    /// Wraps the main console at the window's width, unless a script chose a
    /// narrower one, and tells the game the width that results.
    pub fn fit_window(&mut self, cols: u16, rows: u16) {
        self.wraps = true;
        self.set_window_size(cols, rows);
    }

    fn report_size(&mut self) {
        let (mut cols, rows) = self.dimensions;
        if self.wraps {
            cols = self.profile.windows.borrow_mut().fit_wrap(cols);
        }
        if let Some(frame) = self.feed.decoder.borrow_mut().telnet.set_window_size(cols, rows) {
            if self.profile.config.borrow().switch("enableNAWS") == Some(true) {
                self.output.extend(frame);
            }
        }
    }

    /// The consoles need the flag too: they print a sent command before
    /// the session sees it.
    pub fn mark_remote_echo(&mut self, on: bool) {
        self.remote_echo = on;
        self.profile.windows.borrow_mut().remote_echo = on;
    }

    fn sync_diagnostics(&self) {
        if std::env::var("MUD_DEBUG_CONSOLE_ACTIVE").as_deref() == Ok("1") {
            self.profile.windows.borrow_mut().widgets.diagnostic_sink =
                if self.remote_echo { None } else { Some(debug_message) };
        }
    }

    /// Show text held back as a possible password echo once it cannot be one.
    fn settle_echo(&mut self) -> io::Result<()> {
        let text = self.secret_echo.settle();
        if text.is_empty() {
            return Ok(());
        }
        self.game_text(&text)
    }

    fn set_hidden(&mut self, on: bool, inferred: bool) {
        // Commit an unterminated password prompt while it is still private.
        // Otherwise the next CRLF would detect the same prompt a second time.
        if !on && self.remote_echo && !self.profile.windows.borrow().main.buffer.pending_units().is_empty() {
            self.text(&[255], true);
        }
        self.inferred_password = inferred;
        self.unfinished_prompt = false;
        if !on {
            self.awaiting_echo_end = false;
            self.line_echo = false;
            self.secret_echo = Default::default();
        }
        if self.remote_echo != on {
            // The hidden-input box covers the main field: what was left in
            // it stays, as in Mudlet, and is not published while hidden.
            self.profile
                .windows
                .borrow_mut()
                .widgets
                .command_lines
                .entry("main".into())
                .or_default()
                .hidden = on;
            self.flush_server_wrap();
            self.mark_remote_echo(on);
            if on {
                self.room_data = Default::default();
            }
            self.feed.hidden.set(on);
            self.sync_diagnostics();
        }
    }

    /// While the game hides typing, or for a credential command, the line bypasses aliases, history and Lua globals.
    pub fn input(&mut self, line: &str) -> mlua::Result<()> {
        if self.remote_echo || auth::credential_command(line) {
            // Don't route potential passwords through aliases, command history or Lua globals.
            let encoding = self.profile.automation.borrow().wire.encoding;
            if let Some(bytes) = mud_core::encoding::encode(encoding, line) {
                if self.inferred_password {
                    self.set_hidden(false, false);
                    self.line_echo = true;
                    self.unrecorded_line = true;
                    self.secret_echo.submitted(&bytes);
                } else if self.remote_echo {
                    self.awaiting_echo_end = true;
                    self.secret_echo.submitted(&bytes);
                }
                self.output
                    .extend(mud_net::command_payload(&bytes, self.unix_endings()));
            } else {
                self.profile
                    .automation
                    .borrow_mut()
                    .errors
                    .push("input cannot be represented in the server encoding".into());
            }
            return Ok(());
        }
        automation::submit(&self.lua, &self.profile.automation, line)?;
        self.drain();
        Ok(())
    }

    /// Lets `interrupt` stop this session's Lua. Call before scripts load.
    pub fn watch(&self, interrupt: &Interrupt) -> mlua::Result<()> {
        self.profile.automation.borrow_mut().interrupt = interrupt.clone();
        interrupt.watch(&self.lua, &self.profile.automation)
    }

    /// Every loop that waits for input calls this first. True if the player
    /// pressed Emergency stop since the last call.
    pub fn take_stop(&mut self) -> bool {
        let mut state = self.profile.automation.borrow_mut();
        let stopped = state.interrupt.take();
        state.paused |= stopped;
        stopped
    }

    /// Runs due server wraps, script timers, queued output and the map autosave.
    pub fn tick(&mut self) {
        if self.server_wrap_wait().is_some_and(|delay| delay.is_zero()) {
            self.flush_server_wrap();
        }
        automation::run_timers(&self.lua, &self.profile.automation);
        self.drain();
        self.autosave_map(false);
    }

    fn unix_endings(&self) -> bool {
        self.profile.config.borrow().switch("inputLineStrictUnixEndings") == Some(true)
    }

    fn drain(&mut self) {
        if self.synthetic {
            return;
        }
        let mut state = self.profile.automation.borrow_mut();
        let unix = self.unix_endings();
        let as_text = self.gmcp_as_text();
        let connected = state.connected;
        for packet in state.outbox.drain(..) {
            if connected {
                match packet {
                    // Text GMCP only comes in. A shell would read the frame as typing.
                    Outgoing::Gmcp(_) if as_text => {}
                    Outgoing::Command(line) => self.output.extend(mud_net::command_bytes(&line, unix)),
                    Outgoing::EncodedCommand(bytes) => self.output.extend(mud_net::command_payload(&bytes, unix)),
                    Outgoing::Raw(frame)
                    | Outgoing::Channel102(frame)
                    | Outgoing::Atcp(frame)
                    | Outgoing::Gmcp(frame)
                    | Outgoing::Msdp(frame) => self.output.extend(frame),
                }
            }
        }
        let mut windows = self.profile.windows.borrow_mut();
        for command in state.command_echoes.drain(..) {
            if !self.remote_echo {
                windows.print_command(&command);
            }
        }
        windows.expire_link_callbacks(&self.lua);
        windows.destroy_doomed();
        if let Some(text) = &mut windows.terminal_echo {
            self.display.push_str(text);
            text.clear();
        }
    }

    /// Resolve an ephemeral room field only from a negotiated room feed.
    pub fn live_room_field(
        &self,
        field: &str,
        choices: &std::collections::BTreeMap<String, String>,
        id: i32,
    ) -> Option<&str> {
        self.live_room_observation(field, choices, id).map(|o| o.value)
    }

    /// None while input is hidden or the game is disconnected.
    pub fn live_room_observation(
        &self,
        field: &str,
        choices: &std::collections::BTreeMap<String, String>,
        id: i32,
    ) -> Option<room_data::Observation<'_>> {
        let state = self.profile.automation.borrow();
        if self.remote_echo || !state.connected {
            return None;
        }
        self.room_data
            .matched_observation(field, choices, id, state.gmcp_enabled, self.msdp_enabled)
    }

    /// The width the game was told on this connection.
    pub fn reported_width(&self) -> Option<u16> {
        let size = self.feed.decoder.borrow().telnet.reported_size()?;
        (self.profile.config.borrow().switch("enableNAWS") == Some(true)).then_some(size.0)
    }

    /// GMCP has arrived as text on this connection's plain SSH shell.
    pub fn gmcp_as_text(&self) -> bool {
        self.feed.text_gmcp.borrow().active
    }

    /// Only bytes from a live shell. Telnet, TLS and the SSH subsystem negotiate
    /// GMCP. Text a script feeds never comes this way, and `feedTelnet` is
    /// refused while connected.
    fn takes_text_gmcp(&self) -> bool {
        let state = self.profile.automation.borrow();
        state.connected
            && state.transport == Transport::SshShell
            && (!state.gmcp_enabled || self.gmcp_as_text())
            && self.profile.config.borrow().switch("enableGMCP") == Some(true)
    }

    /// Drains the bytes to send to the game.
    pub fn take_output(&mut self) -> Vec<u8> {
        self.drain();
        if self.wraps {
            // A script may have changed the wrap, or the player the timestamps.
            self.report_size();
        }
        if self.feed.decoder.borrow().telnet.environment_watched() && self.profile.automation.borrow().connected {
            let config = self.profile.config.borrow();
            let telnet = &mut self.feed.decoder.borrow_mut().telnet;
            telnet.charset = self.profile.automation.borrow().wire.encoding;
            telnet.allow_new_environ = config.switch("enableNEWENVIRON") == Some(true);
            telnet.allow_mnes = config.switch("enableMNES") == Some(true);
            if let Some(info) = telnet.environment_update() {
                self.output.extend(info);
            }
        }
        if !self.output.is_empty() {
            self.sent_at = Some(std::time::Instant::now());
        }
        std::mem::take(&mut self.output)
    }

    /// Only plain text is forwarded. Do not hand escape sequences from the
    /// game, a user alias or a script to the local terminal.
    pub fn take_display(&mut self) -> String {
        self.drain();
        let windows = self.profile.windows.borrow();
        let pending = windows.main.buffer.pending_units();
        if self.held.is_none() && !Self::msp_pending(&self.profile, pending) {
            self.display.push_str(&String::from_utf16_lossy(
                pending.get(self.feed.shown.get()..).unwrap_or_default(),
            ));
            self.feed.shown.set(pending.len());
        }
        let mut text = std::mem::take(&mut self.display);
        text.retain(|c| !c.is_control() || matches!(c, '\n' | '\t'));
        text
    }

    /// Feed a single read. Discard the connection on a codec error.
    pub fn receive(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.receive_observed(bytes, |_| {})
    }

    /// Supply a recorder with the incoming Telnet stream before Lua runs.
    pub fn receive_observed(&mut self, bytes: &[u8], mut observe: impl FnMut(&[u8])) -> io::Result<()> {
        self.receive_step(bytes, &mut observe)?;
        while self.receiving() {
            self.receive_step(&[], &mut observe)?;
        }
        Ok(())
    }

    /// A password went out since the last call at a prompt the game did not hide. A
    /// recorder must leave out the next line, as it may be the echo.
    pub fn take_private_line(&mut self) -> bool {
        std::mem::take(&mut self.unrecorded_line)
    }

    /// Compressed text of the last read is still waiting to be handled.
    pub fn receiving(&self) -> bool {
        self.feed.decoder.borrow().pending()
    }

    /// Handle one read, or a first part of it when it inflates to a lot. While
    /// `receiving`, call again with no bytes before reading more.
    pub fn receive_step(&mut self, bytes: &[u8], observe: impl FnMut(&[u8])) -> io::Result<()> {
        if !self.profile.automation.borrow().connected {
            return Err(io::Error::new(io::ErrorKind::NotConnected, "no active game connection"));
        }
        if !bytes.is_empty() {
            if let Some(start) = self.sent_at.take() {
                let elapsed = start.elapsed().as_secs_f64();
                if elapsed < 30.0 {
                    self.profile.automation.borrow_mut().wire.latency = elapsed;
                }
            }
        }
        let started = std::time::Instant::now();
        let result = self.receive_events(bytes, false, observe);
        self.processing_seconds = started.elapsed().as_secs_f64();
        result
    }

    /// A recording contains server bytes, not Lua's textual Telnet tags.
    pub fn replay_packet(&mut self, bytes: &[u8]) -> io::Result<()> {
        if self.profile.automation.borrow().connected {
            return Err(io::Error::other("cannot play a replay while connected"));
        }
        self.feed.simulated.set(true);
        let result = self.receive_events(bytes, true, |_| {});
        self.output.clear();
        result
    }

    fn receive_events(&mut self, bytes: &[u8], recorded: bool, observe: impl FnMut(&[u8])) -> io::Result<()> {
        let outer = self.profile.windows.borrow_mut().main.hold_scroll();
        let result = self.process_packet(bytes, recorded, observe);
        if outer {
            self.profile.windows.borrow_mut().main.release_scroll();
        }
        result
    }

    fn process_packet(&mut self, bytes: &[u8], recorded: bool, observe: impl FnMut(&[u8])) -> io::Result<()> {
        self.drain();
        let events = {
            let mut decoder = self.feed.decoder.borrow_mut();
            let config = self.profile.config.borrow();
            let state = self.profile.automation.borrow();
            decoder.telnet.report_unhandled = true;
            decoder.telnet.charset = state.wire.encoding;
            decoder.telnet.resolve_charset = Some(mud_core::encoding::canonical);
            decoder.telnet.extra_options = state.wire.options;
            decoder.telnet.allow_mxp = config.switch("enableMXP") == Some(true);
            decoder.telnet.allow_msp = config.switch("enableMSP") == Some(true);
            decoder.telnet.allow_mssp = config.switch("enableMSSP") == Some(true);
            decoder.telnet.allow_msdp = config.switch("enableMSDP") == Some(true);
            decoder.telnet.allow_gmcp = config.switch("enableGMCP") == Some(true);
            // Only feedTelnet's offline scratch session may omit the GMCP handshake.
            decoder.telnet.offline_gmcp = self.synthetic && !self.local_text && !recorded && !state.connected;
            decoder.telnet.allow_atcp = !decoder.telnet.allow_gmcp;
            decoder.telnet.allow_naws = config.switch("enableNAWS") == Some(true);
            decoder.telnet.allow_charset = config.switch("enableCHARSET") == Some(true);
            decoder.telnet.allow_new_environ = config.switch("enableNEWENVIRON") == Some(true);
            decoder.telnet.allow_mnes = config.switch("enableMNES") == Some(true);
            decoder.telnet.allow_mtts = config.switch("enableMTTS") == Some(true);
            decoder.telnet.advertise_screen_reader = config.switch("advertiseScreenReader") == Some(true);
            decoder.telnet.version_in_ttype = config.switch("versionInTTYPE") == Some(true);
            // Mudlet stores inflated bytes even when a compression marker survives.
            decoder.telnet.allow_mccp2 = !recorded && config.switch("specialForceCompressionOff") != Some(true);
            if state.connected && !recorded {
                decoder.feed_step(bytes, observe)?
            } else {
                decoder.feed_observed(bytes, observe)?
            }
        };
        let events = if self.takes_text_gmcp() {
            self.feed.text_gmcp.borrow_mut().split(events)
        } else {
            events
        };
        let mut events = events.into_iter();
        while let Some(event) = events.next() {
            match event {
                Event::Data(mut data) => {
                    // CR is the text parser's private flush marker. Wire CRLF
                    // can straddle packets and must commit only once.
                    data.retain(|b| !matches!(*b, 0 | b'\r'));
                    if !data.is_empty() {
                        self.feed.last_was_ga.set(None);
                    }
                    // A subnegotiation can separate this text from the GA
                    // that ends its prompt. Preserve line feeds after text.
                    if !data.is_empty()
                        && self.feed.after_prompt.replace(false)
                        && data[0] == b'\n'
                        && self.profile.config.borrow().switch("fixUnnecessaryLinebreaks") == Some(true)
                        && events
                            .as_slice()
                            .iter()
                            .any(|e| matches!(e, Event::GoAhead | Event::EndOfRecord))
                    {
                        data.remove(0);
                    }
                    // A remote echo can reflect the submitted password, even as
                    // an unfinished line spanning the return to visible mode.
                    if self.awaiting_echo_end {
                        data = self.secret_echo.filter(data);
                        if data.is_empty() {
                            continue;
                        }
                    } else if self.line_echo {
                        let end = self.secret_echo.line_end(&data);
                        let after = end.map(|at| data.split_off(at));
                        data = self.secret_echo.filter(data);
                        if let Some(after) = after {
                            data.extend(after);
                            self.secret_echo = Default::default();
                            self.line_echo = false;
                        }
                        if data.is_empty() {
                            continue;
                        }
                    }
                    self.game_text(&data)?;
                    if !self.remote_echo && !self.synthetic {
                        let prompt = {
                            let windows = self.profile.windows.borrow();
                            let units = windows.main.buffer.pending_units();
                            !units.is_empty()
                                && units.len() <= 160
                                && auth::password_prompt(&String::from_utf16_lossy(units))
                        };
                        if prompt {
                            self.set_hidden(true, true);
                            self.unfinished_prompt = true;
                        }
                    }
                }
                Event::GoAhead | Event::EndOfRecord => {
                    // ctelnet.cpp:4013. Opposite terminators form one pair,
                    // including across packets. Repeated GA or EOR still fire.
                    let ga = matches!(event, Event::GoAhead);
                    if self.feed.last_was_ga.take() == Some(!ga) {
                        continue;
                    }
                    self.feed.last_was_ga.set(Some(ga));
                    self.settle_echo()?;
                    if self.profile.config.borrow().switch("specialForceGAOff") != Some(true) {
                        self.prompt_marker = Some(if matches!(event, Event::GoAhead) { "GA" } else { "EOR" });
                        self.text(&[255], true);
                        self.feed.after_prompt.set(true);
                    }
                }
                Event::Charset(name) => self.profile.automation.borrow_mut().negotiated_encoding(name),
                Event::Send(frame) => self.output.extend(frame),
                Event::ProtocolRejected(name) => self.event("sysProtocolRejected", Some(name)),
                Event::TerminalOption(name, on) => self.event(
                    if on {
                        "sysProtocolEnabled"
                    } else {
                        "sysProtocolDisabled"
                    },
                    Some(name),
                ),
                Event::RemoteEcho(on) => {
                    self.settle_echo()?;
                    self.set_hidden(on, false);
                }
                Event::AtcpEnabled(on) => {
                    self.profile.automation.borrow_mut().atcp_enabled = on;
                    self.event(
                        if on {
                            "sysProtocolEnabled"
                        } else {
                            "sysProtocolDisabled"
                        },
                        Some("ATCP"),
                    );
                    if !on {
                        self.reset_protocol("atcp");
                    }
                }
                Event::Atcp(data) => {
                    let encoding = self.profile.automation.borrow().wire.encoding;
                    self.package_offer(recorded, || mud_lua::package_offer::atcp(encoding, &data));
                    match json::receive_atcp(&self.lua, &self.profile.automation, &data) {
                        Ok(Some(id)) => {
                            let mut map = self.profile.map.borrow_mut();
                            map.player_room = Some(id);
                            map.player_room_confirmed = true;
                        }
                        Ok(None) => {}
                        Err(error) => self
                            .profile
                            .automation
                            .borrow_mut()
                            .errors
                            .push(format!("ATCP decoder: {error}")),
                    }
                }
                Event::MxpEnabled(on) => {
                    if on {
                        self.profile.windows.borrow_mut().main.buffer.retain_mxp_style(None);
                        let processor = if self.force_mxp() {
                            mud_core::mxp::Mxp::secure()
                        } else {
                            Default::default()
                        };
                        self.feed.mxp.replace(Some(processor));
                    } else if self.force_mxp() {
                        if let Some(m) = self.feed.mxp.take() {
                            self.feed.forced_mxp[0].replace(Some(m));
                        }
                    } else if let Some(mut m) = self.feed.mxp.take() {
                        let mut windows = self.profile.windows.borrow_mut();
                        windows.main.buffer.flush_mxp(&mut m);
                        windows.main.buffer.retain_mxp_style(Some(&m));
                        windows.clear_mxp_frames();
                    }
                    self.event(
                        if on {
                            "sysProtocolEnabled"
                        } else {
                            "sysProtocolDisabled"
                        },
                        Some("MXP"),
                    );
                }
                Event::MspEnabled(on) => {
                    {
                        let mut state = self.profile.automation.borrow_mut();
                        state.media.msp_enabled = on;
                        if !on {
                            state.media.stop_msp();
                        }
                    }
                    self.event(
                        if on {
                            "sysProtocolEnabled"
                        } else {
                            "sysProtocolDisabled"
                        },
                        Some("MSP"),
                    );
                }
                Event::MsspEnabled(on) => {
                    self.event(
                        if on {
                            "sysProtocolEnabled"
                        } else {
                            "sysProtocolDisabled"
                        },
                        Some("MSSP"),
                    );
                    if !on {
                        self.reset_protocol("mssp");
                        self.reset_protocol("msspValues");
                    }
                }
                Event::Mssp(data) => {
                    if let Err(error) = json::receive_mssp(&self.lua, &self.profile.automation, &data) {
                        self.profile
                            .automation
                            .borrow_mut()
                            .errors
                            .push(format!("MSSP decoder: {error}"));
                    }
                }
                Event::MsdpEnabled(on) => {
                    self.msdp_enabled = on;
                    self.event(
                        if on {
                            "sysProtocolEnabled"
                        } else {
                            "sysProtocolDisabled"
                        },
                        Some("MSDP"),
                    );
                    if !on {
                        self.reset_protocol("msdp");
                    }
                }
                Event::Msdp(data) => {
                    if let Err(error) = json::receive_msdp(&self.lua, &self.profile.automation, &data) {
                        self.profile
                            .automation
                            .borrow_mut()
                            .errors
                            .push(format!("MSDP decoder: {error}"));
                    } else if !self.remote_echo {
                        self.room_data.observe_msdp(&data);
                    }
                }
                Event::GmcpEnabled(on) => {
                    self.profile.automation.borrow_mut().gmcp_enabled = on;
                    if on {
                        self.output
                            .extend_from_slice(b"\xff\xfa\xc9Core.Hello {\"client\":\"Mist\",\"version\":\"");
                        self.output.extend_from_slice(env!("CARGO_PKG_VERSION").as_bytes());
                        self.output.extend_from_slice(b"\"}\xff\xf0");
                        self.output.extend_from_slice(b"\xff\xfa\xc9Core.Supports.Set [\"Char 1\",\"Char.Skills 1\",\"Char.Items 1\",\"Room 1\"]\xff\xf0");
                    }
                    self.event(
                        if on {
                            "sysProtocolEnabled"
                        } else {
                            "sysProtocolDisabled"
                        },
                        Some("GMCP"),
                    );
                    if !on {
                        self.reset_protocol("gmcp");
                    }
                }
                Event::Gmcp(data) => {
                    if self.gmcp_as_text() && !self.profile.automation.borrow().gmcp_enabled {
                        self.profile.automation.borrow_mut().gmcp_enabled = true;
                        self.event("sysProtocolEnabled", Some("GMCP"));
                    }
                    self.package_offer(recorded, || mud_lua::package_offer::gmcp(&data));
                    if !recorded {
                        self.map_offer = mud_lua::package_offer::map(&data).or(self.map_offer.take());
                    }
                    let accept_gui = self.profile.config.borrow().switch("acceptServerGUI") == Some(true);
                    if json::receive_gmcp_with_gui_preference(&self.lua, &self.profile.automation, &data, accept_gui)
                        .is_err()
                    {
                        self.profile
                            .automation
                            .borrow_mut()
                            .errors
                            .push("GMCP decoder: invalid message".into());
                    } else if !self.remote_echo {
                        self.room_data.observe_gmcp(&data);
                    }
                }
                Event::SubnegotiationTooLong(option) => {
                    self.profile
                        .automation
                        .borrow_mut()
                        .errors
                        .push(format!("Telnet option {option} exceeded 1 MiB"));
                }
                Event::Channel102Enabled(on) => {
                    self.profile.automation.borrow_mut().wire.channel102 = on;
                    self.event(
                        if on {
                            "sysProtocolEnabled"
                        } else {
                            "sysProtocolDisabled"
                        },
                        Some("channel102"),
                    );
                    // Withdrawal blocks new messages and sends. Disconnect
                    // clears the last values from the profile table.
                }
                Event::Channel102(key, value) => {
                    let globals = self.lua.globals();
                    let table = globals.raw_get::<Value>("channel102").and_then(|value| match value {
                        Value::Table(table) => Ok(table),
                        _ => {
                            let table = self.lua.create_table()?;
                            globals.raw_set("channel102", table.clone())?;
                            Ok(table)
                        }
                    });
                    if let Err(e) = table.and_then(|t| t.raw_set(key, value)) {
                        self.profile.automation.borrow_mut().errors.push(e.to_string());
                    }
                    let args = MultiValue::from_vec(vec![Value::Integer(key.into()), Value::Integer(value.into())]);
                    automation::raise_event(&self.lua, &self.profile.automation, "channel102Message", &args);
                }
                Event::UnhandledCommand(verb, option) => {
                    let data = [255, verb, option.unwrap_or_default()];
                    self.telnet_event(verb, data[2], &data[..2 + usize::from(option.is_some())])?;
                }
                Event::Subnegotiation(option, data) => self.telnet_event(250, option, &data)?,
                Event::StartCompression => {}
            }
            self.drain();
        }
        Ok(())
    }

    fn telnet_event(&self, verb: u8, option: u8, data: &[u8]) -> io::Result<()> {
        let raw = self
            .lua
            .create_string(data)
            .map_err(|e| io::Error::other(e.to_string()))?;
        let args = MultiValue::from_vec(vec![
            Value::Integer(verb.into()),
            Value::Integer(option.into()),
            Value::String(raw),
        ]);
        automation::raise_event(&self.lua, &self.profile.automation, "sysTelnetEvent", &args);
        Ok(())
    }

    fn msp_pending(profile: &Profile, units: &[u16]) -> bool {
        !units.is_empty()
            && units.len() <= 4105
            && [b"!!SOUND(", b"!!MUSIC("]
                .iter()
                .any(|prefix| prefix.iter().zip(units).all(|(&a, &b)| u16::from(a) == b))
            && profile.automation.borrow().media.msp_enabled
            && profile.config.borrow().switch("enableMSP") == Some(true)
    }

    /// Keeps an offer that came from the live game, not from a recording. Data
    /// fed by a script goes through a scratch session, whose offers are dropped.
    fn package_offer(&mut self, recorded: bool, read: impl FnOnce() -> Option<PackageOffer>) {
        if recorded
            || self.package_offers.len() >= MAX_PACKAGE_OFFERS
            || self.profile.config.borrow().switch("acceptServerGUI") != Some(true)
        {
            return;
        }
        self.package_offers.extend(read());
    }

    fn read_ahead_eligible(&self, data: &[u8]) -> bool {
        data.contains(&0x1b)
            && !self.synthetic
            && !self.local_text
            && self.feed.mxp.borrow().is_none()
            && !self.force_mxp()
            && self.wrap_width().is_none()
            && data.iter().filter(|&&b| b == b'\n').nth(15).is_some()
    }

    fn game_text(&mut self, data: &[u8]) -> io::Result<()> {
        // Pin the decoder for this read. A nested feed starts its own read
        // and may replace the shared decoder before we resume.
        let encoding = self.profile.automation.borrow().wire.encoding;
        if encoding != self.feed.encoding.get() {
            if let Some(decoder) = mud_core::TextDecoder::for_label(encoding) {
                self.profile.windows.borrow_mut().main.buffer.set_decoder(decoder);
                self.feed.encoding.set(encoding);
            }
        }
        // Reading ahead needs a second thread, which a page does not have.
        let eligible = !cfg!(target_os = "emscripten") && self.read_ahead_eligible(data);
        let worker = eligible
            .then(|| self.profile.windows.borrow().main.buffer.ingest_pipeline())
            .flatten();
        let Some(mut worker) = worker else {
            return self.serial_text(data);
        };
        std::thread::scope(|scope| {
            let (tx, rx) = std::sync::mpsc::sync_channel(8);
            let task = std::thread::Builder::new()
                .name("mud-ingest".into())
                .spawn_scoped(scope, move || {
                    for part in data.split_inclusive(|b| *b == b'\n') {
                        let Some(row) = worker.predict(part) else { break };
                        if tx.send(row).is_err() {
                            break;
                        }
                    }
                });
            if task.is_err() {
                return self.serial_text(data);
            }
            let mut rest = data;
            while let Ok(prediction) = rx.recv() {
                if self.feed.mxp.borrow().is_some()
                    || self.force_mxp()
                    || self.wrap_width().is_some()
                    || encoding != self.feed.encoding.get()
                {
                    break;
                }
                let row = self
                    .profile
                    .windows
                    .borrow_mut()
                    .main
                    .buffer
                    .accept_prediction(prediction);
                let Some(row) = row else { break };
                self.flush_server_wrap();
                self.render_line(&[], false, Some(row));
                rest = &rest[rest.iter().position(|&b| b == b'\n').unwrap() + 1..];
            }
            drop(rx);
            self.serial_text(rest)
        })
    }

    fn serial_text(&mut self, data: &[u8]) -> io::Result<()> {
        for part in data.split_inclusive(|b| *b == b'\n' || *b == 4) {
            self.text(part, false);
            if self.profile.windows.borrow().main.buffer.pending_units().len() > 1024 * 1024 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "unterminated game line exceeds 1M characters",
                ));
            }
        }
        Ok(())
    }

    fn wrap_width(&self) -> Option<usize> {
        let config = self.profile.config.borrow();
        (config.switch("undoServerWrap") == Some(true)).then_some(config.undo_server_wrap_width as usize)
    }

    fn force_mxp(&self) -> bool {
        self.profile.config.borrow().switch("specialForceMXPProcessorOn") == Some(true)
    }

    fn text(&mut self, bytes: &[u8], prompt: bool) {
        let forced = self.force_mxp();
        // Explicit local markup must never inherit a half-read tag from
        // the network or alter the negotiated processor's token state.
        let processor = if forced && !self.local_text && self.feed.mxp.borrow().is_some() {
            &self.feed.mxp
        } else if forced {
            let slot = &self.feed.forced_mxp[usize::from(self.local_text)];
            slot.borrow_mut().get_or_insert_with(|| {
                if self.local_text {
                    mud_core::mxp::Mxp::secure_local()
                } else {
                    mud_core::mxp::Mxp::secure()
                }
            });
            slot
        } else {
            self.feed.forced_mxp.iter().for_each(|slot| {
                slot.take();
            });
            &self.feed.mxp
        };
        if forced || (!self.local_text && processor.borrow().is_some()) {
            let rows = {
                let mut mxp = processor.borrow_mut();
                let mut windows = self.profile.windows.borrow_mut();
                let processor = mxp.as_mut().unwrap();
                processor.set_forced_wire(forced && !self.local_text);
                if forced || self.profile.config.borrow().switch("enableMXP") == Some(true) {
                    processor.set_private_input(self.remote_echo || self.awaiting_echo_end);
                    let lines = windows.decode_mxp_frames(bytes, prompt, processor);
                    if self.remote_echo || self.awaiting_echo_end {
                        processor.discard_events();
                    }
                    Some((lines, std::mem::take(&mut processor.events)))
                } else {
                    windows.main.buffer.flush_mxp(processor);
                    *processor = Default::default();
                    None
                }
            };
            let Some((rows, events)) = rows else {
                self.plain_text(bytes, prompt);
                return;
            };
            for (row, newline) in rows {
                if newline && !self.local_text && !self.remote_echo {
                    if let Some(width) = self.wrap_width() {
                        self.wrap_row(row, width);
                        continue;
                    }
                }
                self.flush_server_wrap();
                self.render_line(&[], row.prompt, Some(row));
            }
            // Call Lua only after releasing the processor borrow and
            // processing the text, so handlers can safely feed another line.
            for event in events {
                if self.remote_echo || self.awaiting_echo_end {
                    break;
                }
                if let Err(err) = self.publish_mxp(event) {
                    self.profile.automation.borrow_mut().errors.push(err.to_string());
                }
            }
            return;
        }
        self.plain_text(bytes, prompt);
    }

    fn plain_text(&mut self, bytes: &[u8], prompt: bool) {
        if !self.local_text && !self.remote_echo && bytes.ends_with(b"\n") {
            if let Some(width) = self.wrap_width() {
                self.wrap_segment(bytes, width);
                return;
            }
        }
        if prompt || matches!(bytes.last(), Some(b'\r' | b'\n' | 4)) {
            self.flush_server_wrap();
        }
        self.render_line(bytes, prompt, None);
    }

    fn render_line(&mut self, bytes: &[u8], prompt: bool, prepared: Option<mud_core::buffer::Line>) {
        let mut line = None;
        let mut removed;
        let display_start = self.display.len();
        let mut staged = false;
        let mut broke = false;
        let mut consumed_msp = false;
        let needs_styles = self.profile.automation.borrow().needs_line_styles();
        {
            let mut windows = self.profile.windows.borrow_mut();
            // A line fed from inside a trigger pass is a line of its own: it
            // ends the one the pass left open for echoes.
            let nested = windows.in_trigger_pass();
            let mud_lua::console::Windows {
                main: console,
                log,
                terminal_echo,
                ..
            } = &mut *windows;
            let mut capture = |buffer: &mut mud_core::TBuffer, index: usize| {
                let row = &buffer.lines[index];
                if Self::msp_pending(&self.profile, &row.text)
                    && self.profile.automation.borrow_mut().media.receive_msp(
                        &row.text_string(),
                        self.profile.config.borrow().switch("muteMediaGame") == Some(true),
                    )
                {
                    consumed_msp = true;
                    buffer.delete_line(index as i32);
                    self.feed.shown.set(0);
                    return;
                }
                if !self.remote_echo {
                    if log.active() && self.profile.automation.borrow().filters_transcript() {
                        log.stage_line(&buffer.lines[index], prompt);
                        staged = true;
                    } else {
                        log.committed(&buffer.lines[index], prompt);
                    }
                }
                if let Some(echo) = terminal_echo.as_mut().filter(|_| nested) {
                    if Some(echo.len()) == self.feed.pass_mark.get() {
                        self.feed.line_broken.set(true);
                        broke = true;
                    } else if !echo.is_empty() && !echo.ends_with('\n') {
                        echo.push('\n');
                    }
                }
                let raw = &buffer.lines[index].text;
                self.display.push_str(&String::from_utf16_lossy(
                    raw.get(self.feed.shown.get()..).unwrap_or_default(),
                ));
                self.feed.shown.set(0);
                let styles = needs_styles.then(|| (buffer.lines[index].format.clone(), buffer.palette.clone()));
                let text = buffer.lines[index].text_string();
                let regex_text = text
                    .contains(char::REPLACEMENT_CHARACTER)
                    .then(|| char::decode_utf16(raw.iter().copied()).flatten().collect::<String>());
                line = Some((text, index, styles, regex_text));
            };
            // Triggers see each line unwrapped; the pass wraps it.
            console.buffer.defer_wrap = true;
            if let Some(row) = prepared {
                console.buffer.commit_decoded(row, &mut capture);
            } else if prompt {
                console.buffer.feed_with(bytes, true, &mut capture);
            } else {
                console.buffer.feed_text_with(bytes, &mut capture);
            }
            console.buffer.defer_wrap = false;
            if line.is_none() {
                // Every committed row was deleted again, so no pass follows.
                console.buffer.deferred_from = None;
            }
            removed = console.apply_trims();
            if let Some((_, index, _, _)) = &mut line {
                *index = index.saturating_sub(removed);
                console.move_cursor(0, *index as i32);
            }
        }
        if consumed_msp {
            if let Err(e) = mud_lua::automation::media::report_msp_refusal(
                &self.lua,
                &self.profile.automation,
                self.remote_echo || self.awaiting_echo_end,
            ) {
                self.profile.automation.borrow_mut().errors.push(e.to_string());
            }
        }
        let changed = self.profile.windows.borrow_mut().main.buffer.take_palette_change();
        if let Some(palette) = changed {
            if let Err(error) = mud_lua::config::publish_palette(&self.lua, &palette) {
                self.profile.automation.borrow_mut().errors.push(error.to_string());
            }
        }
        if let Some((text, index, styles, regex_text)) = line {
            if !self.synthetic && !self.local_text {
                // Chat can end in "password?" too. A line the game ended by
                // itself must read like a prompt from its first word.
                let asks = if prompt {
                    auth::password_prompt(&text)
                } else {
                    auth::password_line(&text)
                };
                if !self.remote_echo && asks {
                    self.set_hidden(true, true);
                } else if !text.trim().is_empty() && std::mem::take(&mut self.unfinished_prompt) && !asks {
                    self.set_hidden(false, false);
                }
            }
            if !self.remote_echo && !self.synthetic && !self.local_text && !prompt && !text.trim().is_empty() {
                self.incoming_revision = self.incoming_revision.wrapping_add(1);
            }
            let mut echoed = None;
            if self.synthetic {
                if let Some(echo) = &mut self.profile.windows.borrow_mut().terminal_echo {
                    echoed = Some(echo.len() + display_start..echo.len() + self.display.len());
                    echo.push_str(&self.display);
                    self.display.clear();
                }
            }
            // Trigger echoes join this line, so it ends after the pass.
            let line_end = (
                self.display.len(),
                self.profile.windows.borrow().terminal_echo.as_ref().map(String::len),
            );
            let outer = (
                self.feed.pass_mark.replace(line_end.1),
                self.feed.line_broken.replace(false),
            );
            self.profile.windows.borrow_mut().processing_prompt = prompt;
            let (output, result) = automation::process_console_output(
                &self.lua,
                &self.profile.automation,
                mud_core::automation::LineInput {
                    regex_text: regex_text.as_deref(),
                    text: &text,
                    is_prompt: prompt,
                    style: styles.as_ref().map(|(styles, palette)| (styles.as_slice(), palette)),
                },
                &self.profile.windows,
                index,
            );
            removed += output.trimmed;
            self.feed.pass_mark.set(outer.0);
            let broken = self.feed.line_broken.replace(outer.1);
            if broke && output.hide_output {
                // The fed line is not shown, so it ends nothing.
                self.feed.line_broken.set(false);
            }
            if staged {
                let mut windows = self.profile.windows.borrow_mut();
                let mud_lua::console::Windows { log, .. } = &mut *windows;
                log.finish_line(output.omit_log, output.row.as_ref(), output.joined.filter(|_| !prompt));
            }
            if !prompt {
                let mut windows = self.profile.windows.borrow_mut();
                let (text, at) = match (&mut windows.terminal_echo, line_end.1) {
                    (Some(echo), Some(at)) => (echo, at),
                    _ => (&mut self.display, line_end.0),
                };
                match output.joined {
                    // A fed line came first: it starts below this one.
                    _ if broken => {
                        if !output.hide_output {
                            text.insert(at.min(text.len()), '\n');
                        }
                    }
                    // The row below was already open: the line ended first.
                    None if !output.hide_output => text.insert(at.min(text.len()), '\n'),
                    Some(true) if !output.hide_output || text.len() > at => text.push('\n'),
                    _ => {}
                }
            }
            if output.hide_output {
                self.display.truncate(display_start);
                if let Some(range) = echoed {
                    if let Some(echo) = &mut self.profile.windows.borrow_mut().terminal_echo {
                        echo.replace_range(range, "");
                    }
                }
            }
            if let Err(err) = result {
                self.profile.automation.borrow_mut().errors.push(err.to_string());
            }
            self.profile.windows.borrow_mut().processing_prompt = false;
            self.drain();
        }
        if let Err(e) = mud_lua::console::notify_shrink(&self.lua, &self.profile.windows, "main", removed) {
            self.profile.automation.borrow_mut().errors.push(e.to_string());
        }
    }
}

#[test]
fn short_plain_bursts_stay_serial_and_ansi_bursts_use_read_ahead() {
    let home = tempfile::tempdir().unwrap();
    let mut session = Session::new("test", home.path()).unwrap();
    session.connect("example.invalid", 4000);
    let plain = ("x".repeat(80) + "\n").repeat(100);
    assert!(!session.read_ahead_eligible(plain.as_bytes()));
    let ansi = ("\x1b[31m".to_owned() + &"x".repeat(1024) + "\x1b[0m\n").repeat(100);
    assert!(session.read_ahead_eligible(ansi.as_bytes()));
    assert!(!session.read_ahead_eligible(b"\x1b[31mshort\n"));
}
