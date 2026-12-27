//! What scripts can see and change of the connection: the text encoding, extra
//! Telnet options, latency, raw bytes, and requests to disconnect or reconnect.
//! Scripts only leave a request in `Wire`; the host acts on it.

use super::{Outgoing, SharedAutomation};
use crate::{ret, warn, Registrar};
use mlua::{Lua, Value};
use mud_core::encoding::{canonical, SERVER_ENCODINGS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectionRequest {
    Disconnect,
    Reconnect,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RetryLimit {
    #[default]
    Available,
    Exhausted,
    Declined,
    Rejected,
}

impl RetryLimit {
    /// Coalesce repeated refusals in the same Lua callback into one notice.
    pub fn refusal(&mut self) -> Option<&'static str> {
        match self {
            Self::Available => None,
            Self::Rejected => Some("handshake rejected, manual reconnect required"),
            Self::Exhausted | Self::Declined => {
                *self = Self::Declined;
                Some("retry limit exhausted")
            }
        }
    }
}

/// What scripts asked of the connection, and what the host tells them about it.
pub struct Wire {
    pub request: Option<ConnectionRequest>,
    /// The host accepts connection requests before a dial or between attempts.
    pub startup_connect: bool,
    pub retry_limit: RetryLimit,
    pub latency: f64,
    pub interactive_login: bool,
    pub(crate) windows: std::rc::Weak<std::cell::RefCell<crate::console::Windows>>,
    pub(crate) ambiguous_width: &'static str,
    lua_label: Option<&'static str>,
    pub encoding: &'static str,
    pub(super) encoding_warned: bool,
    pub channel102: bool,
    pub options: [bool; 256],
}

impl Default for Wire {
    fn default() -> Self {
        Self {
            request: None,
            startup_connect: false,
            retry_limit: RetryLimit::Available,
            latency: 0.0,
            interactive_login: false,
            windows: Default::default(),
            ambiguous_width: "auto",
            encoding: "UTF-8",
            encoding_warned: false,
            lua_label: None,
            channel102: false,
            options: [false; 256],
        }
    }
}

// Mudlet names exposed to Lua in addition to the canonical wire codecs.
const LUA_ALIASES: [&str; 25] = [
    "ISO 8859-1",
    "ISO 8859-2",
    "ISO 8859-3",
    "ISO 8859-4",
    "ISO 8859-5",
    "ISO 8859-6",
    "ISO 8859-7",
    "ISO 8859-8",
    "ISO 8859-10",
    "ISO 8859-13",
    "ISO 8859-14",
    "ISO 8859-15",
    "ISO 8859-16",
    "BIG5",
    "SHIFT_JIS",
    "WINDOWS-1250",
    "WINDOWS-1251",
    "WINDOWS-1252",
    "WINDOWS-1253",
    "WINDOWS-1254",
    "WINDOWS-1255",
    "WINDOWS-1256",
    "WINDOWS-1257",
    "WINDOWS-1258",
    "WINDOWS-874",
];

pub(crate) fn lua_encodings() -> impl Iterator<Item = &'static str> {
    SERVER_ENCODINGS.iter().copied().chain(LUA_ALIASES)
}

impl Wire {
    pub fn lua_encoding(&self) -> &'static str {
        self.lua_label.unwrap_or(self.encoding)
    }

    /// Host::setWideAmbiguousEAsianGlyphs uses the current server codec in auto mode.
    pub(crate) fn sync_width(&self) {
        let Some(windows) = self.windows.upgrade() else { return };
        let wide = match self.ambiguous_width {
            "wide" => true,
            "narrow" => false,
            _ => matches!(
                self.encoding,
                "GBK" | "gb18030" | "Big5" | "BIG5-HKSCS" | "Shift_JIS" | "EUC-KR" | "EUC-JP"
            ),
        };
        let mut windows = windows.borrow_mut();
        windows.main.buffer.wide_ambiguous = wide;
        for console in windows.consoles.values_mut() {
            console.buffer.wide_ambiguous = wide;
        }
    }
}

impl super::Automation {
    // Preserve explicitly selected public names in snapshots. Internal names
    // and other aliases still report the normalized codec.
    pub(crate) fn select_lua_encoding(&mut self, label: &str) -> Result<(), String> {
        let Some(name) = canonical(label) else {
            let choices = lua_encodings().collect::<Vec<_>>().join(", ");
            return Err(format!(
                "encoding '{label}' does not exist. Available encodings: {choices}"
            ));
        };
        self.set_encoding(name);
        self.wire.lua_label = LUA_ALIASES.into_iter().find(|&alias| alias == label);
        Ok(())
    }

    pub fn negotiated_encoding(&mut self, name: &'static str) {
        self.set_encoding(name);
        self.wire.lua_label = LUA_ALIASES.into_iter().find(|alias| canonical(alias) == Some(name));
    }

    pub fn set_encoding(&mut self, name: &'static str) {
        if self.wire.encoding != name {
            self.wire.encoding_warned = false;
        }
        self.wire.encoding = name;
        self.wire.lua_label = None;
        self.wire.sync_width();
        self.ascii_profile = name == "ASCII";
    }
}

pub(super) fn register(lua: &Lua, shared: &SharedAutomation) -> mlua::Result<()> {
    let r = Registrar::new(lua)?;
    lua.globals().raw_set("channel102", lua.create_table()?)?;
    r.add("getServerEncoding", shared, |lua, s, _| ret(lua, s.wire.lua_encoding()))?;
    r.add("getServerEncodingsList", shared, |lua, _, _| {
        ret(lua, lua.create_sequence_from(lua_encodings())?)
    })?;
    r.add("setServerEncoding", shared, |lua, s, a| {
        if let Err(message) = s.select_lua_encoding(&a.string(1, "newEncoding")?) {
            return warn(lua, message);
        }
        ret(lua, true)
    })?;
    r.add("addSupportedTelnetOption", shared, |lua, s, a| {
        let Ok(n) = u8::try_from(a.int(1, "option")?) else {
            return warn(lua, "Telnet option must be between 0 and 255");
        };
        s.wire.options[n as usize] = true;
        ret(lua, ())
    })?;
    r.add("getNetworkLatency", shared, |lua, s, _| ret(lua, s.wire.latency))?;
    r.add("disconnect", shared, |lua, s, _| {
        if s.connected || s.wire.startup_connect {
            s.wire.request = Some(ConnectionRequest::Disconnect);
        } else {
            s.wire.request = None;
        }
        ret(lua, ())
    })?;
    r.add("reconnect", shared, |lua, s, _| {
        if s.wire.interactive_login {
            return warn(lua, "reconnecting requires non-interactive login");
        }
        if let Some(reason) = s.wire.retry_limit.refusal() {
            return warn(lua, reason);
        }
        if s.connected || (s.wire.startup_connect && !s.server.0.is_empty() && s.server.1 != 0) {
            s.wire.request = Some(ConnectionRequest::Reconnect);
        }
        ret(lua, ())
    })?;
    r.add("sendSocket", shared, |lua, s, a| {
        let Some(Value::String(message)) = a.get(1) else {
            return Err(a.type_error(1, "data", "string", false));
        };
        let parse = !a.is_none_or_nil(2) && a.boolean_optional(2, "parse telnet codes")?;
        if !s.connected {
            return warn(
                lua,
                "sendSocket: unable to send any/all of the data, is the Server connected?",
            );
        }
        let data = message.as_bytes();
        let packet = if parse {
            mud_net::codes::expand(&data)
        } else {
            data.to_vec()
        };
        s.outbox.push(Outgoing::Raw(packet));
        ret(lua, true)
    })?;
    r.add("sendTelnetChannel102", shared, |lua, s, a| {
        let Some(Value::String(message)) = a.get(1) else {
            return Err(a.type_error(1, "message bytes", "string", false));
        };
        let Ok(bytes) = message.as_bytes().as_ref().try_into() else {
            return warn(lua, format!(r"invalid message of length {} supplied, it should be two bytes (may use lua \### for each byte where ### is a number between 1 and 254)",message.as_bytes().len()));
        };
        if !s.wire.channel102 {
            return warn(
                lua,
                "unable to send message as the 102 subchannel support has not been enabled by the game server",
            );
        }
        s.outbox
            .push(Outgoing::Channel102(mud_net::telnet::channel102_frame(bytes)));
        ret(lua, true)
    })
}
