//! Optional script-driven IRC. Keep the transport task independent of Lua.
//! A generation protects a restarted client from late messages from its predecessor.
use super::*;
use mlua::IntoLuaMulti;
use std::io;
#[cfg(not(target_os = "emscripten"))]
use tokio::net::TcpStream;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    time::timeout,
};
#[cfg(not(target_os = "emscripten"))]
use tokio_rustls::rustls::pki_types::ServerName;
use zeroize::Zeroizing;

// Keep the public profile defaults separate from credentials and live script overrides.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Preferences {
    host: String,
    port: u16,
    tls: bool,
    nick: String,
    channels: Vec<String>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            host: "irc.libera.chat".into(),
            port: 6697,
            tls: true,
            nick: String::new(),
            channels: Vec::new(),
        }
    }
}

impl Preferences {
    pub(crate) fn valid(&self) -> bool {
        self.port != 0
            && self.host.len() <= 253
            && !self.host.is_empty()
            && (self.host.parse::<std::net::IpAddr>().is_ok()
                || self.host.split('.').all(|part| {
                    !part.is_empty()
                        && part.len() <= 63
                        && !part.starts_with('-')
                        && !part.ends_with('-')
                        && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                }))
            && (self.nick.is_empty() || valid_nick(&self.nick))
            && self.channels.len() <= 32
            && self
                .channels
                .iter()
                .enumerate()
                .all(|(i, ch)| valid_channel(ch) && !self.channels[..i].contains(ch))
    }

    pub(crate) fn apply(&self, lua: &Lua) {
        if let Some(client) = lua
            .app_data_ref::<std::rc::Weak<RefCell<Client>>>()
            .and_then(|weak| weak.upgrade())
        {
            client.borrow_mut().config = self.config();
        }
    }

    fn config(&self) -> Config {
        Config {
            host: self.host.clone(),
            port: self.port,
            tls: self.tls,
            nick: if self.nick.is_empty() {
                format!("Mudlet{}", getrandom::u32().unwrap_or(0) % 10000)
            } else {
                self.nick.clone()
            },
            channels: self.channels.clone(),
            password: Default::default(),
        }
    }
}

#[derive(Clone)]
struct Config {
    host: String,
    port: u16,
    tls: bool,
    nick: String,
    channels: Vec<String>,
    password: Zeroizing<String>,
}

// A legacy profile can be edited outside Mist. Reflect those edits in
// getters only. They never redirect a connection or supply a JOIN list.
// An explicit setter overrides the current file until its contents change.
#[derive(Default)]
struct Legacy {
    home: Option<std::path::PathBuf>,
    overrides: std::collections::HashMap<&'static str, String>,
}

impl Legacy {
    fn read(&self, name: &str) -> Option<String> {
        use std::io::Read;
        let path = self.home.as_ref()?.join(name);
        let mut data = Vec::new();
        crate::storage::regular(&path, false)
            .ok()?
            .take(16385)
            .read_to_end(&mut data)
            .ok()?;
        if data.len() > 16384 {
            return None;
        }
        let mut reader = mud_core::map::qdatastream::Reader::new(&data);
        let text = reader.string().ok()?;
        reader.at_end().then_some(text)
    }

    fn changed(&mut self, name: &'static str) -> Option<String> {
        let value = self.read(name);
        if self.overrides.get(name) == value.as_ref() {
            return None;
        }
        self.overrides.remove(name);
        value
    }

    fn override_file(&mut self, name: &'static str) {
        if let Some(text) = self.read(name) {
            self.overrides.insert(name, text);
        } else {
            self.overrides.remove(name);
        }
    }

    fn host(&mut self, config: &Config) -> String {
        self.changed("irc_host")
            .map(|v| {
                if !v.is_empty() && clean(&v) && !v.contains(char::is_whitespace) && v.len() <= 253 {
                    v
                } else {
                    "irc.libera.chat".into()
                }
            })
            .unwrap_or_else(|| config.host.clone())
    }

    fn port(&mut self, config: &Config) -> u16 {
        self.changed("irc_port")
            .map(|v| v.parse::<u16>().ok().filter(|p| *p != 0).unwrap_or(6667))
            .unwrap_or(config.port)
    }

    fn channels(&mut self, config: &Config) -> Vec<String> {
        // Mudlet falls back to #mudlet, its own help channel. Mist's players don't belong there, so none is named.
        if let Some(text) = self.changed("irc_channels") {
            text.split(' ')
                .filter(|s| valid_channel(s))
                .take(32)
                .map(String::from)
                .collect()
        } else {
            config.channels.clone()
        }
    }
}

pub(super) struct Client {
    legacy: Legacy,
    allowed: bool,
    config: Config,
    tx: mpsc::Sender<Completion>,
    generation: u64,
    connected: Option<String>,
    writer: Option<mpsc::Sender<String>>,
    worker: Option<tokio::task::JoinHandle<()>>,
}

impl Drop for Client {
    fn drop(&mut self) {
        if let Some(task) = self.worker.take() {
            task.abort();
        }
    }
}

pub enum Event {
    Ready(String),
    Message(String, String, String),
    Closed(String),
}

pub(super) fn register(
    r: &Registrar,
    tx: mpsc::Sender<Completion>,
    home: Option<std::path::PathBuf>,
) -> mlua::Result<Rc<RefCell<Client>>> {
    let client = Rc::new(RefCell::new(Client {
        legacy: Legacy {
            home,
            ..Default::default()
        },
        allowed: false,
        config: Preferences::default().config(),
        tx,
        generation: 0,
        connected: None,
        writer: None,
        worker: None,
    }));
    for name in [
        "getIrcChannels",
        "getIrcConnectedHost",
        "getIrcNick",
        "getIrcServer",
        "setIrcChannels",
        "setIrcNick",
        "setIrcServer",
        "openIRC",
        "restartIrc",
        "sendIrc",
    ] {
        r.add(name, &client, api)?;
    }
    Ok(client)
}

impl ScriptIo {
    /// Scripts cannot connect until this is called.
    pub fn allow_irc(&self) {
        self.irc.borrow_mut().allowed = true;
    }
}

impl Client {
    fn start(&mut self) {
        if let Some(task) = self.worker.take() {
            task.abort();
        }
        self.generation += 1;
        self.connected = None;
        let id = self.generation;
        let (out, rx) = mpsc::channel(16);
        self.writer = Some(out);
        let tx = self.tx.clone();
        let cfg = self.config.clone();
        self.worker = Some(tokio::spawn(async move {
            let err = run(cfg, rx, &tx, id)
                .await
                .err()
                .map_or_else(|| "connection closed".into(), |e| e.to_string());
            let _ = tx.send(Completion::Irc(id, Event::Closed(err))).await;
        }));
    }
}

/// Drops events from a connection that has since been replaced.
pub(super) fn deliver(client: &RefCell<Client>, session: &Session, id: u64, event: Event) -> mlua::Result<()> {
    let mut c = client.borrow_mut();
    if id != c.generation {
        return Ok(());
    }
    let lua = &session.lua;
    let (name, args) = match event {
        Event::Ready(host) => {
            c.connected = Some(host.clone());
            ("sysIrcConnected", host.into_lua_multi(lua)?)
        }
        Event::Closed(reason) => {
            c.connected = None;
            c.writer = None;
            ("sysIrcDisconnected", reason.into_lua_multi(lua)?)
        }
        Event::Message(from, to, text) => ("sysIrcMessage", (from, to, text).into_lua_multi(lua)?),
    };
    drop(c);
    automation::raise_event(lua, &session.profile.automation, name, &args);
    Ok(())
}

fn clean(s: &str) -> bool {
    !s.is_empty() && !s.contains(['\0', '\r', '\n'])
}
fn target(s: &str) -> bool {
    clean(s) && s.len() <= 100 && !s.contains([',', ':']) && !s.contains(|c: char| c.is_whitespace() || c.is_control())
}

fn valid_nick(nick: &str) -> bool {
    target(nick) && !nick.starts_with(['#', '&', '+', '!']) && !nick.contains(['!', '@'])
}

/// Whether this session was started with `--irc`.
pub(crate) fn allowed(lua: &Lua) -> bool {
    lua.app_data_ref::<std::rc::Weak<RefCell<Client>>>()
        .and_then(|weak| weak.upgrade())
        .is_some_and(|client| client.try_borrow().is_ok_and(|c| c.allowed))
}

fn valid_channel(channel: &str) -> bool {
    target(channel) && channel.starts_with(['#', '&', '+', '!'])
}

pub(super) fn config_option(lua: &Lua, key: &str, a: &Args) -> Ret {
    let Some(client) = lua
        .app_data_ref::<std::rc::Weak<RefCell<Client>>>()
        .and_then(|w| w.upgrade())
    else {
        return warn(lua, "IRC preferences are unavailable");
    };
    let mut client = client
        .try_borrow_mut()
        .map_err(|_| mlua::Error::runtime("IRC preferences in use"))?;
    let Client { config: c, legacy, .. } = &mut *client;
    if a.func() == "getConfig" {
        return match key {
            "ircHostName" => ret(lua, legacy.host(c)),
            "ircHostPort" => ret(lua, legacy.port(c)),
            "ircHostSecure" => ret(lua, c.tls),
            "ircChannels" => ret(lua, legacy.channels(c).join(" ")),
            "ircNickName" => ret(lua, c.nick.as_str()),
            _ => warn(lua, "unknown IRC preference"),
        };
    }
    match key {
        "ircHostName" => {
            let host = a.string(2, "value")?;
            if host.is_empty() {
                return warn(lua, "hostname must not be empty");
            }
            if !clean(&host) || host.contains(char::is_whitespace) || host.len() > 253 {
                return warn(lua, format!("hostname {host:?} must not hold a space or a line break"));
            }
            legacy.override_file("irc_host");
            if c.host != host {
                c.password.clear();
                c.host = host;
            }
        }
        "ircHostPort" => {
            let port = a.int(2, "value")?;
            if !(1..=65535).contains(&port) {
                return warn(
                    lua,
                    format!("invalid port number {port} given, it must be in range 1 to 65535"),
                );
            }
            legacy.override_file("irc_port");
            if c.port != port as u16 {
                c.password.clear();
                c.port = port as u16;
            }
        }
        "ircHostSecure" => {
            let secure = a.boolean(2, "value")?;
            if c.tls != secure {
                c.password.clear();
                c.tls = secure;
            }
        }
        "ircNickName" => {
            let nick = a.string(2, "value")?;
            if nick.is_empty() {
                return warn(lua, "nick must not be empty");
            }
            if !valid_nick(&nick) {
                return warn(lua, "invalid IRC nickname");
            }
            c.nick = nick;
        }
        "ircChannels" => {
            let text = a.string(2, "value")?;
            let mut channels = Vec::new();
            for ch in text.split(' ').filter(|ch| !ch.is_empty()) {
                if !valid_channel(ch) {
                    return warn(
                        lua,
                        format!("channel name \"{ch}\" must start with #, &, + or ! and hold no space or comma"),
                    );
                }
                if !channels.iter().any(|old| old == ch) {
                    if channels.len() == 32 {
                        return warn(lua, "at most 32 IRC channels");
                    }
                    channels.push(ch.to_owned());
                }
            }
            // An empty list is only accepted where there is none yet, so setConfig(getConfig()) works on a fresh client.
            if channels.is_empty() && !legacy.channels(c).is_empty() {
                return warn(lua, "no (valid) channel names provided");
            }
            legacy.override_file("irc_channels");
            c.channels = channels;
        }
        _ => return warn(lua, "unknown IRC preference"),
    }
    ret(lua, true)
}
fn api(lua: &Lua, c: &mut Client, a: &Args) -> Ret {
    let cfg = &mut c.config;
    match a.func() {
        "getIrcServer" => return ret(lua, (c.legacy.host(cfg), c.legacy.port(cfg), cfg.tls)),
        // Match the fresh profile snapshot without opting into an automatic JOIN.
        "getIrcChannels" => return ret(lua, lua.create_sequence_from(c.legacy.channels(cfg))?),
        "getIrcNick" => return ret(lua, cfg.nick.as_str()),
        "getIrcConnectedHost" => {
            return match &c.connected {
                Some(host) => ret(lua, (true, host.as_str())),
                None => ret(
                    lua,
                    (
                        false,
                        if c.worker.is_none() {
                            "no client active"
                        } else {
                            "not yet connected"
                        },
                    ),
                ),
            }
        }
        "setIrcServer" => {
            let host = a.string(1, "hostname")?;
            let port = if a.is_none_or_nil(2) {
                6667
            } else {
                a.int(2, "port number")?
            };
            let tls = !a.is_none_or_nil(3) && a.boolean(3, "secure")?;
            if host.contains(char::is_whitespace) {
                return warn(
                    lua,
                    format!("unable to save hostname, reason: hostname {host:?} must not hold a space or a line break"),
                );
            }
            if host.is_empty() {
                return warn(lua, "hostname must not be empty");
            }
            if !(1..=65535).contains(&port) {
                return warn(lua, format!("invalid port number {port}, expected 1 to 65535"));
            }
            if !clean(&host) || host.len() > 253 {
                return warn(lua, "invalid IRC host or port");
            }
            let port = port as u16;
            if !a.is_none_or_nil(4) {
                let password = Zeroizing::new(a.string(4, "server password")?);
                if !password.is_empty() && (!tls || !clean(&password) || password.len() > 400) {
                    return warn(lua, "IRC passwords require TLS and a single line of at most 400 bytes");
                }
                cfg.password = password;
            } else if host != cfg.host || port != cfg.port || tls != cfg.tls {
                cfg.password.clear();
            }
            c.legacy.override_file("irc_host");
            c.legacy.override_file("irc_port");
            cfg.host = host;
            cfg.port = port;
            cfg.tls = tls;
        }
        "setIrcNick" => {
            let nick = a.string(1, "nick")?;
            if !valid_nick(&nick) {
                return warn(
                    lua,
                    if nick.is_empty() {
                        "nick must not be empty"
                    } else {
                        "unable to save nick name"
                    },
                );
            }
            cfg.nick = nick;
        }
        "setIrcChannels" => {
            let Some(table) = a.raw_table(1) else {
                return Err(a.type_error(1, "channels", "table", false));
            };
            let mut channels = Vec::new();
            for pair in table.clone().pairs::<Value, Value>() {
                if let Value::String(s) = pair?.1 {
                    let s = s.to_str()?.to_string();
                    if valid_channel(&s) && !channels.contains(&s) {
                        if channels.len() == 32 {
                            return warn(lua, "at most 32 IRC channels");
                        }
                        channels.push(s);
                    }
                }
            }
            if channels.is_empty() {
                return warn(lua, "no (valid) channel names provided");
            }
            c.legacy.override_file("irc_channels");
            cfg.channels = channels;
        }
        "restartIrc" if c.worker.is_none() => return ret(lua, false),
        "openIRC" | "restartIrc" => {
            if !c.allowed {
                return warn(lua, "IRC requires --irc");
            }
            if c.writer.is_none() || a.func() == "restartIrc" {
                c.start();
            }
        }
        "sendIrc" => {
            let to = a.string(1, "target")?;
            let msg = a.string(2, "message")?;
            if to.is_empty() {
                return warn(lua, "no target given");
            }
            if msg.is_empty() {
                return warn(lua, "no message given to send");
            }
            for field in [&to, &msg] {
                if !clean(field) {
                    let preview = field.chars().take(128).collect::<String>();
                    return warn(lua, format!("{preview:?} must not contain a line break"));
                }
            }
            if to.contains(char::is_whitespace) {
                return warn(lua, "a target holds no spaces");
            }
            if to.starts_with(':') {
                return warn(lua, "a target must not start with a colon");
            }
            if to.split(',').any(str::is_empty) {
                return warn(lua, "a target has an empty name in its list");
            }
            if !target(&to) || to.len() + msg.len() + 10 > 510 {
                return warn(lua, "invalid or oversized IRC message");
            }
            if !c.allowed {
                return warn(lua, "IRC requires --irc");
            }
            if c.writer.is_none() {
                c.start();
            }
            if c.connected.is_none() {
                return warn(lua, "not ready to send just yet");
            }
            if c.writer
                .as_ref()
                .unwrap()
                .try_send(format!("PRIVMSG {to} :{msg}\r\n"))
                .is_err()
            {
                return warn(lua, "IRC send queue unavailable");
            }
        }
        _ => unreachable!(),
    }
    ret(lua, true)
}

#[cfg(target_os = "emscripten")]
async fn connect(_: &Config) -> io::Result<Box<dyn crate::transport::Stream + Send>> {
    Err(io::Error::other("IRC is not available in the browser version yet"))
}

#[cfg(not(target_os = "emscripten"))]
async fn connect(cfg: &Config) -> io::Result<Box<dyn crate::transport::Stream + Send>> {
    let socket = TcpStream::connect((cfg.host.as_str(), cfg.port)).await?;
    if !cfg.tls {
        return Ok(Box::new(socket));
    }
    let connector = crate::transport::tls_connector(None).map_err(|e| io::Error::other(e.to_string()))?;
    let name = ServerName::try_from(cfg.host.clone()).map_err(io::Error::other)?;
    Ok(Box::new(connector.connect(name, socket).await?))
}

async fn write(stream: &mut (dyn crate::transport::Stream + Send), line: &str) -> io::Result<()> {
    timeout(Duration::from_secs(10), stream.write_all(line.as_bytes())).await?
}

async fn run(cfg: Config, mut rx: mpsc::Receiver<String>, tx: &mpsc::Sender<Completion>, id: u64) -> io::Result<()> {
    let mut socket = timeout(Duration::from_secs(20), connect(&cfg)).await??;
    let stream = socket.as_mut();
    if !cfg.password.is_empty() {
        let line = Zeroizing::new(format!("PASS :{}\r\n", *cfg.password));
        write(stream, &line).await?;
    }
    write(stream, &format!("NICK {}\r\nUSER mudclient 0 * :Mist\r\n", cfg.nick)).await?;
    let mut pending = Vec::new();
    let mut buf = [0; 4096];
    let mut ready = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    loop {
        let n = tokio::select! {
            _=tokio::time::sleep_until(deadline),if !ready=>return Err(io::ErrorKind::TimedOut.into()),
            line=rx.recv()=>{let Some(line)=line else {return Ok(())};write(stream,&line).await?;continue;}
            n=stream.read(&mut buf)=>n?,
        };
        if n == 0 {
            return Ok(());
        }
        for &ch in &buf[..n] {
            if ch != b'\n' {
                if pending.len() >= 8192 {
                    return Err(io::Error::other("oversized IRC line"));
                }
                pending.push(ch);
                continue;
            }
            let raw = String::from_utf8_lossy(&pending).into_owned();
            pending.clear();
            let line = raw.trim_end_matches('\r');
            if !clean(line) {
                continue;
            }
            let line = if line.starts_with('@') {
                line.split_once(' ').map_or("", |(_, s)| s.trim_start())
            } else {
                line
            };
            let (prefix, body) = line
                .strip_prefix(':')
                .and_then(|s| s.split_once(' '))
                .unwrap_or(("", line));
            let (command, rest) = body.trim_start().split_once(' ').unwrap_or((body, ""));
            let rest = rest.trim_start();
            let event = match command {
                "PING" if rest.len() <= 505 => {
                    write(stream, &format!("PONG {rest}\r\n")).await?;
                    continue;
                }
                "001" if !ready => {
                    ready = true;
                    for channel in &cfg.channels {
                        write(stream, &format!("JOIN {channel}\r\n")).await?;
                    }
                    Event::Ready(cfg.host.clone())
                }
                "ERROR" | "433" | "464" => return Err(io::Error::other(format!("IRC server returned {command}"))),
                "PRIVMSG" | "NOTICE" if ready => {
                    let Some((to, text)) = rest.split_once(' ') else {
                        continue;
                    };
                    let from = prefix.split('!').next().unwrap_or_default();
                    Event::Message(from.into(), to.into(), text.strip_prefix(':').unwrap_or(text).into())
                }
                _ => continue,
            };
            if tx.send(Completion::Irc(id, event)).await.is_err() {
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{
        io::{AsyncBufReadExt, BufReader},
        net::TcpListener,
    };

    #[tokio::test]
    async fn profile_defaults_are_validated_and_never_start_irc() {
        let dir = tempfile::tempdir().unwrap();
        let s = Session::new("demo", dir.path()).unwrap();
        let io = ScriptIo::new(&s).unwrap();
        io.allow_irc();
        s.lua
            .load("assert(setIrcServer('example.org',6697,true,'temporary'))")
            .exec()
            .unwrap();
        let mut defaults = Preferences {
            host: "chat.example.org".into(),
            nick: "Pilot".into(),
            channels: vec!["#crew".into()],
            ..Preferences::default()
        };
        assert!(defaults.valid());
        defaults.apply(&s.lua);
        let client = io.irc.borrow();
        assert!(client.config.password.is_empty() && client.worker.is_none());
        assert_eq!(client.config.host, "chat.example.org");
        defaults.channels.push("#crew".into());
        assert!(!defaults.valid());
        defaults.channels = vec!["#crew key".into()];
        assert!(!defaults.valid());
        defaults.channels.clear();
        defaults.host = "user:pass@example.org".into();
        assert!(!defaults.valid());
        defaults.host = "::1".into();
        assert!(defaults.valid());
        let mut profile = serde_json::to_value(defaults).unwrap();
        profile["password"] = "not allowed".into();
        assert!(serde_json::from_value::<Preferences>(profile).is_err());
    }

    #[tokio::test]
    async fn loopback_chat_and_restart() {
        timeout(Duration::from_secs(10), async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let tmp = tempfile::tempdir().unwrap();
            let s = Session::new("demo", tmp.path()).unwrap();
            let mut io = ScriptIo::new(&s).unwrap();
            s.lua
                .globals()
                .set("port", listener.local_addr().unwrap().port())
                .unwrap();
            let run = |script: &str| s.lua.load(script).exec().unwrap();
            run(r#"
                assert(not openIRC() and not restartIrc() and not getIrcConnectedHost())
                assert(setIrcServer('127.0.0.1',port,false))
                assert(not setIrcServer('other',9999,false,'secret'))
                assert(not setIrcServer('other',65536))
                local host,p,tls=getIrcServer()
                assert(host=='127.0.0.1' and p==port and not tls)
                assert(not setIrcNick('bad nick') and setIrcNick('Test') and getIrcNick()=='Test')
                assert(setIrcChannels({'#test','#test',42,'invalid'}))
                assert(#getIrcChannels()==1 and getIrcChannels()[1]=='#test')
                registerAnonymousEventHandler('sysIrcMessage',function(_,from,to,msg)
                    assert(from=='Guest' and to=='#test' and msg=='hello world')
                    assert(not sendIrc(to,'bad\r\nQUIT') and not sendIrc('a,b','msg'))
                    assert(not sendIrc(to,string.rep('a',501)))
                    assert(sendIrc(to,'reply here'))
                    received=true
                end)
            "#);
            io.allow_irc();
            run("assert(openIRC() and openIRC() and not sendIrc('#test','too soon'))");
            let (mut peer, _) = listener.accept().await.unwrap();
            let (reader, mut writer) = peer.split();
            let mut lines = BufReader::new(reader).lines();
            assert_eq!(lines.next_line().await.unwrap().unwrap(), "NICK Test");
            assert!(lines.next_line().await.unwrap().unwrap().starts_with("USER "));
            writer
                .write_all(b"PING :abc\r\n:s 001 Test :welcome\r\n@id=1 :Guest!user@host PRIV")
                .await
                .unwrap();
            assert_eq!(lines.next_line().await.unwrap().unwrap(), "PONG :abc");
            assert_eq!(lines.next_line().await.unwrap().unwrap(), "JOIN #test");
            writer.write_all(b"MSG #test :hello world\r\n").await.unwrap();
            for _ in 0..2 {
                let event = io.recv().await.unwrap();
                io.deliver(&s, event).unwrap();
            }
            run("local ok,h=getIrcConnectedHost();assert(ok and h=='127.0.0.1' and received)");
            assert_eq!(lines.next_line().await.unwrap().unwrap(), "PRIVMSG #test :reply here");
            writer.write_all(b":old!u@host PRIVMSG #test :late\r\n").await.unwrap();
            let stale = io.recv().await.unwrap();
            run("received=nil;assert(restartIrc() and not getIrcConnectedHost())");
            io.deliver(&s, stale).unwrap();
            assert!(s.profile.automation.borrow().errors.is_empty());
            let (mut new_peer, _) = listener.accept().await.unwrap();
            new_peer.write_all(b":s 433 Test :nick taken\r\n").await.unwrap();
            let closed = io.recv().await.unwrap();
            io.deliver(&s, closed).unwrap();
            run("assert(not getIrcConnectedHost() and not received)");
        })
        .await
        .unwrap();
    }
}

#[cfg(test)]
#[tokio::test]
async fn config_round_trips_map_settings_and_shares_the_disconnected_irc_profile() {
    let dir = tempfile::tempdir().unwrap();
    let session = Session::new("test", dir.path()).unwrap();
    let io = ScriptIo::new(&session).unwrap();
    session
        .lua
        .load("assert(#getIrcChannels()==0); assert(setConfig(getConfig()))")
        .exec()
        .unwrap();
    assert!(io.irc.borrow().config.channels.is_empty());
    session
        .lua
        .load(
            r##"
        assert(setConfig("mapSymbolFontScaling",1.25))
        assert(not setConfig("mapSymbolFontScaling",0/0))
        assert(getConfig("mapSymbolFontScaling")==1.25)
        assert(setConfig("mapInfoColor",{8,9,10}))
        assert(not setConfig("mapInfoColor",{8,9,256}))
        assert(table.concat(getConfig("mapInfoColor"),",")=="8,9,10,255")
        local seen = {}
        registerAnonymousEventHandler("sysSettingChanged",function(_,key,v)
            assert(getConfig(key)==v)
            table.insert(seen,key)
        end)
        local flag = not getConfig("accessibleLabels")
        assert(setConfig("accessibleLabels",flag))
        assert(setConfig("accessibleLabels",flag))
        assert(#seen==1 and seen[1]=="accessibleLabels")
        assert(getConfig("ircChannels")=="")
        assert(setConfig(getConfig()))
        assert(#getIrcChannels()==0)
        assert(setIrcServer("example.invalid",6697,true,"temporary"))
        assert(getConfig("ircHostName")=="example.invalid")
        assert(setConfig("ircHostPort",6667))
        assert(select(2,getIrcServer())==6667)
        assert(not setConfig("ircHostPort",65536))
        assert(setConfig("ircChannels","#one #two"))
        assert(not setConfig("ircChannels",""))
        assert(not setConfig("ircChannels","#one bad"))
        assert(getConfig("ircChannels")=="#one #two")
        assert(not getConfig("ircPassword"))
        assert(not openIRC())
    "##,
        )
        .exec()
        .unwrap();
    let state = io.irc.borrow();
    assert!(state.worker.is_none());
    assert!(state.config.password.is_empty());
}
