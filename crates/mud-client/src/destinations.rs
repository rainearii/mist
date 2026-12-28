//! Host-side profile lifecycle and TLuaInterpreterNetworking connection requests.
//! Keep the current endpoint until the previous stream is fully disconnected.
use crate::{preferences, storage::Storage, Options, Session};
use mlua::Lua;
use mud_lua::{ret, warn, Registrar};
use serde::{Deserialize, Serialize};
use std::{cell::RefCell, net::IpAddr, path::PathBuf, rc::Rc};

#[derive(Debug, Clone, Serialize)]
pub struct Target {
    host: String,
    port: u16,
    tls: bool,
}

impl Target {
    fn new(host: &str, port: u16, tls: bool) -> Result<Self, &'static str> {
        if port == 0 {
            return Err("port must be between 1 and 65535");
        }
        if host.parse::<IpAddr>().is_err()
            && (host.len() > 253
                || host.strip_suffix('.').unwrap_or(host).split('.').any(|s| {
                    s.is_empty()
                        || s.len() > 63
                        || s.starts_with('-')
                        || s.ends_with('-')
                        || !s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                }))
        {
            return Err("expected a hostname or IP address");
        }
        Ok(Self {
            host: host.to_owned(),
            port,
            tls,
        })
    }

    fn link(uri: &str) -> Result<Self, &'static str> {
        let (scheme, authority) = uri.split_once("://").ok_or("expected a telnet or telnets link")?;
        let tls = match scheme.to_ascii_lowercase().as_str() {
            "telnet" => false,
            "telnets" => true,
            _ => return Err("unsupported game link scheme"),
        };
        let authority = authority.strip_suffix('/').unwrap_or(authority);
        let (host, port) = if let Some(rest) = authority.strip_prefix('[') {
            let (ip, suffix) = rest.split_once(']').ok_or("invalid IPv6 address")?;
            ip.parse::<std::net::Ipv6Addr>().map_err(|_| "invalid IPv6 address")?;
            (
                ip,
                if suffix.is_empty() {
                    None
                } else {
                    Some(suffix.strip_prefix(':').ok_or("invalid game link")?)
                },
            )
        } else {
            let parts = authority.split_once(':');
            parts.map_or((authority, None), |(name, p)| (name, Some(p)))
        };
        let port = match port {
            Some(p) if p.bytes().all(|b| b.is_ascii_digit()) => p.parse::<u16>().map_err(|_| "invalid port")?,
            Some(_) => return Err("invalid port"),
            None => 23,
        };
        Self::new(host, port, tls)
    }
}

pub struct Control {
    profile: String,
    home: PathBuf,
    web: bool,
    ssh: bool,
    tls: bool,
    offline: bool,
    next: u64,
    offer: Option<(u64, Target)>,
    pending: Option<Target>,
    confirmed: bool,
    close: bool,
    reset: bool,
}

pub type Shared = Rc<RefCell<Control>>;

impl Control {
    fn blocked(&self) -> Option<&'static str> {
        if self.offline {
            Some("cannot change servers during replay")
        } else if self.ssh {
            Some("SSH endpoints are fixed for this session")
        } else if self.close {
            Some("profile is closing")
        } else {
            None
        }
    }

    /// Replays stay offline, so no script can switch servers.
    pub fn replay(&mut self) {
        self.offline = true;
        self.cancel_switch();
    }

    pub fn cancel_switch(&mut self) {
        self.pending = None;
        self.confirmed = false;
        self.offer = None;
    }

    pub fn closing(&self) -> bool {
        self.close
    }
    pub fn begin_reset(&mut self) {
        self.reset = true;
    }
    pub fn take_reset(&mut self) -> bool {
        std::mem::take(&mut self.reset)
    }
    pub fn confirmed_switch(&self) -> bool {
        self.confirmed && self.switching()
    }
    pub fn switching(&self) -> bool {
        self.pending.is_some()
    }

    /// Takes the pending server. If it differs, the saved history and Discord are detached first.
    pub fn apply(&mut self, s: &Session, options: &mut Options) {
        self.offer = None;
        self.confirmed = false;
        if let Some(target) = self.pending.take() {
            if options.host != target.host || options.port != target.port || options.tls != target.tls {
                preferences::detach_history(s);
                options.history = None;
                crate::discord::detach(s);
            }
            self.tls = target.tls;
            options.host = target.host;
            options.port = target.port;
            options.tls = target.tls;
            {
                let mut state = s.profile.automation.borrow_mut();
                state.server = (options.host.clone(), options.port);
                if !state.connected {
                    state.transport = options.expected_transport();
                }
            }
            eprintln!(
                "Connecting to {}:{} via {}.",
                options.host,
                options.port,
                if options.expected_transport() == mud_client::Transport::Telnet {
                    "unencrypted Telnet"
                } else {
                    "TLS"
                }
            );
        }
    }
}

pub fn control(s: &Session) -> Shared {
    s.lua
        .app_data_ref::<Shared>()
        .expect("registered destination controls")
        .clone()
}

/// The waiting offer, hidden during password entry.
pub fn snapshot(s: &Session) -> Option<(u64, Target)> {
    if s.remote_echo {
        return None;
    }
    s.lua.app_data_ref::<Shared>()?.borrow().offer.clone()
}

/// Only the current offer can be accepted, and never during hidden input.
pub fn respond(s: &Session, id: u64, accept: bool) {
    let shared = control(s);
    let mut c = shared.borrow_mut();
    if let Some((_, target)) = c.offer.take_if(|(current, _)| *current == id) {
        if accept && !s.remote_echo && c.blocked().is_none() {
            c.confirmed = true;
            c.pending = Some(target);
        }
    }
}

#[derive(Deserialize)]
struct Saved {
    name: String,
    host: String,
    port: u16,
}

fn profiles(lua: &Lua, c: &Control, automation: &mud_lua::automation::Automation) -> mlua::Result<mlua::Table> {
    let list = lua.create_table()?;
    let add = |name: &str, home: PathBuf, host: &str, port: u16, loaded: bool| -> mlua::Result<()> {
        let row = lua.create_table()?;
        if port != 0 {
            row.set("host", host)?;
            row.set("port", port.to_string())?;
        }
        let desc = crate::preferences::description(&home);
        row.set("description", desc)?;
        row.set("loaded", loaded || crate::script_io::peers::loaded(lua, name))?;
        if loaded {
            row.set("connected", automation.connected)?;
        }
        list.raw_set(name, row)
    };
    if let Ok(root) = crate::profile_root() {
        let base = root.join("profiles");
        if c.home == base.join(&c.profile) {
            if let Ok(file) = Storage::open(&root.join("connections.json")) {
                let saved =
                    serde_json::from_slice::<Vec<Saved>>(file.contents().unwrap_or_default()).unwrap_or_default();
                for p in saved {
                    if p.name != c.profile && std::path::Path::new(&p.name).file_name() == Some(p.name.as_ref()) {
                        add(&p.name, base.join(&p.name), &p.host, p.port, false)?;
                    }
                }
            }
        }
    }
    // A profile may exist before it has a saved endpoint. Only enumerate
    // real directories in the named profiles layout, never arbitrary siblings
    // of a custom --home or a link into another tree.
    if let Some(base) = crate::preferences::profile_base(&c.home, &c.profile) {
        if let Ok(entries) = base.read_dir() {
            for entry in entries.flatten() {
                let Ok(name) = entry.file_name().into_string() else {
                    continue;
                };
                if name != c.profile
                    && !name.starts_with('.')
                    && !name.chars().any(char::is_control)
                    && entry.file_type().is_ok_and(|t| t.is_dir())
                    && !list.contains_key(name.as_str())?
                {
                    add(&name, entry.path(), "", 0, false)?;
                }
            }
        }
    }
    add(
        &c.profile,
        c.home.clone(),
        &automation.server.0,
        automation.server.1,
        true,
    )?;
    Ok(list)
}

pub fn register(s: &Session, options: &Options) -> crate::Result<Shared> {
    let shared = Rc::new(RefCell::new(Control {
        profile: options.name.clone(),
        home: std::path::absolute(&options.home)?,
        web: options.web,
        tls: options.tls,
        ssh: options.ssh.is_some(),
        offline: options.replay.is_some(),
        next: 0,
        offer: None,
        pending: None,
        confirmed: false,
        close: false,
        reset: false,
    }));
    let lua = &s.lua;
    let r = Registrar::new(lua)?;
    let state = Rc::new(RefCell::new((shared.clone(), s.profile.automation.clone())));
    r.add("resetProfile", &state, |lua, (control, automation), _| {
        let mut c = control.borrow_mut();
        if c.offline || c.close || c.switching() || c.reset || !automation.borrow().connected {
            return ret(lua, false);
        }
        c.begin_reset();
        ret(lua, true)
    })?;
    r.add("getProfiles", &state, |lua, (control, automation), _| {
        ret(lua, profiles(lua, &control.borrow(), &automation.borrow())?)
    })?;
    r.add("getProfileTabNumber", &s.profile.windows, |lua, windows, _| {
        if windows.headless {
            return warn(lua, "could not retrieve the tab number");
        }
        // Mist opens one profile per window.
        ret(lua, 1)
    })?;
    r.add("closeProfile", &shared, |lua, c, a| {
        if !a.is_empty() && a.string(1, "profile name")? != c.profile {
            return warn(lua, "profile is not loaded in this client");
        }
        c.close = true;
        ret(lua, true)
    })?;
    r.add("closeMudlet", &shared, |lua, c, _| {
        c.close = true;
        ret(lua, ())
    })?;
    r.add("connectToServer", &state, |lua, (control, automation), a| {
        let mut c = control.borrow_mut();
        let host = a.string(1, "url")?;
        let port = if a.is_none_or_nil(2) {
            23
        } else {
            a.int(2, "port number")?
        };
        if !(1..=65535).contains(&port) {
            return warn(lua,format!("invalid port number {port} given, if supplied it must be in range 1 to 65535, {{defaults to 23 if not provided}}"));
        }
        if !a.is_none_or_nil(3) && a.boolean(3, "save host name and port number")? {
            return warn(lua, "save permanent addresses in the connection manager");
        }
        if let Some(error) = c.blocked() {
            return warn(lua, error);
        }
        match Target::new(&host, port as u16, c.tls) {
            Ok(target) => {
                let mut state = automation.borrow_mut();
                if let Some(reason)=state.wire.retry_limit.refusal() {
                    return warn(lua, reason);
                }
                if state.wire.startup_connect {
                    state.wire.request = Some(mud_lua::automation::wire::ConnectionRequest::Reconnect);
                }
                c.pending = Some(target);
                c.confirmed=false;
                c.offer = None;
                ret(lua, true)
            }
            Err(e) => warn(lua, e),
        }
    })?;
    r.add("connectFromGameLink", &state, |lua, (control, automation), a| {
        let mut c = control.borrow_mut();
        let uri = a.string(1, "address")?;
        if let Some(error) = c.blocked() {
            return warn(lua, error);
        }
        if !c.web {
            return warn(lua, "game links require a graphical console");
        }
        match Target::link(&uri) {
            Ok(target) if c.tls && !target.tls => warn(lua, "cannot downgrade a TLS session"),
            Ok(_) if !automation.borrow().connected && automation.borrow().wire.startup_connect => {
                eprintln!("Game link refused: no active connection.");
                warn(lua, "game links require an active connection")
            }
            Ok(target) => {
                c.next += 1;
                c.offer = Some((c.next, target));
                ret(lua, ())
            }
            Err(e) => warn(lua, e),
        }
    })?;
    lua.set_app_data(shared.clone());
    Ok(shared)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parse_game_links_without_userinfo_commands_or_paths() {
        let tls = Target::link("TELNETS://[::1]:444/").unwrap();
        assert!(tls.tls);
        assert_eq!((tls.host.as_str(), tls.port), ("::1", 444));
        assert_eq!(Target::link("telnet://example.org").unwrap().port, 23);
        for bad in [
            "telnet://",
            "telnet://user@host:1",
            "telnet://host:0",
            "telnet://host:65536",
            "telnet://host:",
            "https://host",
            "telnet://host/quit",
            "telnet://host?q=a",
            "telnet://bad\nname",
            "telnet://[127.0.0.1]",
            "telnet://[::1]bad",
        ] {
            assert!(Target::link(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn confirmation_is_bound_to_current_offer_and_transport() {
        let session = Session::new("demo", ".".as_ref()).unwrap();
        let opts = crate::parse(["example.org", "4000", "--tls", "--web"].into_iter().map(Into::into))
            .unwrap()
            .unwrap();
        let shared = register(&session, &opts).unwrap();
        session
            .lua
            .load(
                r#"
            assert(not connectFromGameLink("telnet://localhost"))
            connectFromGameLink("telnets://one")
            connectFromGameLink("telnets://two")
        "#,
            )
            .exec()
            .unwrap();
        respond(&session, 1, true);
        assert!(!shared.borrow().switching());
        respond(&session, 2, true);
        assert!(shared.borrow().pending.as_ref().unwrap().tls);
        shared.borrow_mut().replay();
        session
            .lua
            .load(r#"assert(not connectToServer("localhost") and not connectFromGameLink("telnets://localhost"))"#)
            .exec()
            .unwrap();
        assert!(!shared.borrow().switching());
    }

    #[tokio::test]
    async fn the_connection_type_is_known_before_the_first_connection() {
        use mud_client::Transport;
        let home = tempfile::tempdir().unwrap();
        for (args, expected) in [
            (&[][..], Transport::Telnet),
            (&["--tls"], Transport::Tls),
            (&["--ssh", "hero"], Transport::SshShell),
            (&["--ssh", "hero", "--subsystem", "mud"], Transport::SshSubsystem),
        ] {
            let line = ["example.org", "4000", "--web"].iter().chain(args);
            let mut options = crate::parse(line.map(Into::into)).unwrap().unwrap();
            options.home = home.path().to_owned();
            let relay = crate::script_io::peers::Relay::new(false);
            let game = crate::prepare(&options, &relay, None).unwrap();
            let shown = || game.session.profile.automation.borrow().transport;
            assert_eq!(shown(), expected, "{args:?}");
            if options.ssh.is_none() {
                // A game link moves the profile to a server with TLS.
                let shared = control(&game.session);
                shared.borrow_mut().pending = Some(Target::link("telnets://other.example:5").unwrap());
                shared.borrow_mut().apply(&game.session, &mut options);
                assert_eq!(shown(), Transport::Tls);
            }
        }
    }
}
