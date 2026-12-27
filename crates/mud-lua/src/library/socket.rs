//! Outbound TCP subset used by Lua map downloaders. Sockets belong to Lua
//! userdata and never share the game connection or its negotiation state.
use crate::interrupt::Interrupt;
use mio::{Events, Interest, Poll, Token};
use mlua::{AnyUserData, IntoLuaMulti, Lua, LuaString, MultiValue, Table, UserData, UserDataMethods, Value};
use std::{
    io::{self, BufRead, BufReader, ErrorKind, Read, Write},
    net::{Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const MAX_READ: usize = 16 * 1024 * 1024;

#[derive(Default)]
struct Tcp {
    stream: Option<BufReader<TimedRead>>,
    timeouts: Timeouts,
    closed: bool,
    received: u64,
    sent: u64,
    started: Option<Instant>,
    age: f64,
}

#[derive(Default, Clone, Copy)]
struct Timeouts {
    block: Option<Duration>,
    total: Option<Duration>,
}

impl Timeouts {
    fn limit(self) -> Option<Duration> {
        match (self.block, self.total) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    // A configured zero means poll once. Exhausting a positive budget
    // instead ends this call, even when the peer keeps sending data.
    fn next_timeout(self, started: Instant) -> io::Result<Option<Duration>> {
        let limit = self.limit();
        let Some(total) = self.total.filter(|_| limit != Some(Duration::ZERO)) else {
            return Ok(limit);
        };
        let left = total.saturating_sub(started.elapsed());
        if left.is_zero() {
            return Err(ErrorKind::TimedOut.into());
        }
        Ok(Some(self.block.map_or(left, |block| block.min(left))))
    }

    /// Repeats a nonblocking operation until it is done or its time is up.
    fn patiently<T>(
        self,
        socket: &TcpStream,
        interest: Interest,
        started: Instant,
        interrupt: Option<&Interrupt>,
        mut operation: impl FnMut() -> io::Result<T>,
    ) -> io::Result<T> {
        loop {
            let limit = self.next_timeout(started)?;
            match operation() {
                Err(e) if e.kind() == ErrorKind::WouldBlock && limit != Some(Duration::ZERO) => {
                    ready(socket, interest, limit, interrupt)?;
                }
                result => return result,
            }
        }
    }
}

/// The longest wait that does not look for a stop from the player.
const PART: Duration = Duration::from_millis(50);

// The system's own socket timeouts are no use here: on Windows a socket may
// lose data after one, and a stop needs many short waits.
fn ready(
    socket: &TcpStream,
    interest: Interest,
    limit: Option<Duration>,
    interrupt: Option<&Interrupt>,
) -> io::Result<()> {
    let mut poll = Poll::new()?;
    let mut stream = mio::net::TcpStream::from_std(socket.try_clone()?);
    poll.registry().register(&mut stream, Token(0), interest)?;
    let mut events = Events::with_capacity(1);
    let end = limit.and_then(|limit| Instant::now().checked_add(limit));
    loop {
        let rest = end.map_or(PART, |end| end.saturating_duration_since(Instant::now()));
        match poll.poll(&mut events, Some(rest.min(PART))) {
            Err(e) if e.kind() != ErrorKind::Interrupted => return Err(e),
            _ => {}
        }
        if !events.is_empty() {
            return Ok(());
        }
        if rest.is_zero() {
            return Err(ErrorKind::TimedOut.into());
        }
        if interrupt.is_some_and(|interrupt| interrupt.stopping().is_some()) {
            return Err(io::Error::other("stopped"));
        }
    }
}

// Keep the timer below BufReader so only network reads spend the budget.
// Each receive starts a new timer without discarding buffered data.
struct TimedRead {
    socket: TcpStream,
    timeouts: Timeouts,
    started: Instant,
    interrupt: Option<Interrupt>,
}

impl TimedRead {
    fn new(socket: TcpStream) -> Self {
        Self {
            socket,
            timeouts: Timeouts::default(),
            started: Instant::now(),
            interrupt: None,
        }
    }
}

impl Read for TimedRead {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let Self {
            socket,
            timeouts,
            started,
            interrupt,
        } = self;
        timeouts.patiently(socket, Interest::READABLE, *started, interrupt.as_ref(), || {
            (&*socket).read(buf)
        })
    }
}

fn timeout(value: Option<f64>) -> mlua::Result<Option<Duration>> {
    value
        .filter(|n| *n >= 0.0)
        .map(|s| Duration::try_from_secs_f64(s).map_err(|_| mlua::Error::runtime("invalid socket timeout")))
        .transpose()
}

fn reason(error: io::Error) -> String {
    match error.kind() {
        ErrorKind::WouldBlock | ErrorKind::TimedOut => "timeout".into(),
        ErrorKind::ConnectionRefused => "connection refused".into(),
        ErrorKind::UnexpectedEof | ErrorKind::ConnectionReset | ErrorKind::BrokenPipe | ErrorKind::NotConnected => {
            "closed".into()
        }
        _ => error.to_string(),
    }
}

fn status(lua: &Lua, result: io::Result<()>) -> mlua::Result<MultiValue> {
    match result {
        Ok(()) => 1.into_lua_multi(lua),
        Err(e) => (Value::Nil, reason(e)).into_lua_multi(lua),
    }
}

/// A script that waited for the network ends here if the player stopped it.
fn pause(lua: &Lua) -> mlua::Result<()> {
    Interrupt::of(lua).map_or(Ok(()), |interrupt| {
        interrupt.pause(lua, None).map_err(mlua::Error::runtime)
    })
}

impl Tcp {
    fn connect(&mut self, host: String, port: u16, interrupt: Option<&Interrupt>) -> io::Result<()> {
        if self.closed {
            return Err(ErrorKind::NotConnected.into());
        }
        if self.stream.is_some() {
            return Err(ErrorKind::AlreadyExists.into());
        }
        let address = (host.as_str(), port)
            .to_socket_addrs()?
            .next()
            .ok_or(ErrorKind::AddrNotAvailable)?;
        let stream: TcpStream = mio::net::TcpStream::connect(address)?.into();
        // Nonblocking connect is completed by polling for writability.
        let poll_once = self.timeouts.limit() == Some(Duration::ZERO);
        let started = Instant::now();
        let mut waited = false;
        let connected = || {
            if !std::mem::replace(&mut waited, true) {
                return Err(ErrorKind::WouldBlock.into());
            }
            if let Some(e) = stream.take_error()? {
                return Err(e);
            }
            match stream.peer_addr() {
                Err(e) if e.kind() == ErrorKind::NotConnected => Err(ErrorKind::WouldBlock.into()),
                result => result.map(drop),
            }
        };
        if !poll_once {
            self.timeouts
                .patiently(&stream, Interest::WRITABLE, started, interrupt, connected)?;
        }
        self.started = Some(Instant::now());
        self.stream = Some(BufReader::new(TimedRead::new(stream)));
        if poll_once {
            return Err(ErrorKind::WouldBlock.into());
        }
        Ok(())
    }

    fn send(&mut self, data: &[u8], last: &mut usize, interrupt: Option<&Interrupt>) -> io::Result<()> {
        let socket = &self.stream.as_ref().ok_or(ErrorKind::NotConnected)?.get_ref().socket;
        let started = Instant::now();
        while *last < data.len() {
            let n = self
                .timeouts
                .patiently(socket, Interest::WRITABLE, started, interrupt, || {
                    (&*socket).write(&data[*last..])
                })?;
            if n == 0 {
                return Err(ErrorKind::BrokenPipe.into());
            }
            self.sent = self.sent.saturating_add(n as u64);
            *last += n;
        }
        Ok(())
    }

    fn receive(&mut self, pattern: &str, bytes: &mut Vec<u8>, interrupt: Option<Interrupt>) -> io::Result<()> {
        // Count consumed wire bytes, including line endings and partial reads.
        // Do not count the caller's prefix or bytes buffered for a future read.
        let before = bytes.len();
        let result = self.read_pattern(pattern, bytes, interrupt);
        self.received = self.received.saturating_add((bytes.len() - before) as u64);
        result?;
        if pattern == "*l" {
            bytes.pop();
            if bytes.last() == Some(&b'\r') {
                bytes.pop();
            }
        }
        Ok(())
    }

    fn read_pattern(&mut self, pattern: &str, bytes: &mut Vec<u8>, interrupt: Option<Interrupt>) -> io::Result<()> {
        let reader = self.stream.as_mut().ok_or(ErrorKind::NotConnected)?;
        reader.get_mut().timeouts = self.timeouts;
        reader.get_mut().started = Instant::now();
        reader.get_mut().interrupt = interrupt;
        let limit = MAX_READ.checked_sub(bytes.len()).ok_or(ErrorKind::InvalidInput)?;
        match pattern {
            "*l" => {
                let n = reader.take(limit as u64).read_until(b'\n', bytes)?;
                if n == 0 || bytes.last() != Some(&b'\n') {
                    return Err(if n == limit {
                        ErrorKind::InvalidData
                    } else {
                        ErrorKind::UnexpectedEof
                    }
                    .into());
                }
            }
            "*a" => {
                if reader.take(limit as u64 + 1).read_to_end(bytes)? > limit {
                    return Err(ErrorKind::InvalidData.into());
                }
            }
            count => {
                let n = count
                    .parse::<usize>()
                    .ok()
                    .filter(|n| *n <= MAX_READ)
                    .ok_or(ErrorKind::InvalidInput)?;
                let need = n.saturating_sub(bytes.len());
                if reader.take(need as u64).read_to_end(bytes)? != need {
                    return Err(ErrorKind::UnexpectedEof.into());
                }
            }
        }
        Ok(())
    }

    fn stream(&self) -> io::Result<&TcpStream> {
        self.stream
            .as_ref()
            .map(|r| &r.get_ref().socket)
            .ok_or_else(|| ErrorKind::NotConnected.into())
    }
}

impl UserData for Tcp {
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method("dirty", |_, client, ()| {
            Ok(client.stream.as_ref().is_some_and(|s| !s.buffer().is_empty()))
        });
        m.add_method("getstats", |_, client, ()| {
            let elapsed = client.started.map_or(0., |t| t.elapsed().as_secs_f64());
            Ok((client.received, client.sent, client.age + elapsed))
        });
        m.add_method_mut(
            "setstats",
            |_, client, (received, sent, age): (Option<u64>, Option<u64>, Option<f64>)| {
                if let Some(age) = age {
                    if !age.is_finite() || age < 0. {
                        return Err(mlua::Error::runtime("invalid socket age"));
                    }
                    client.age = age;
                    client.started = Some(Instant::now());
                }
                if let Some(n) = received {
                    client.received = n;
                }
                if let Some(n) = sent {
                    client.sent = n;
                }
                Ok(1)
            },
        );
        m.add_method("setoption", |lua, client, (key, value): (String, bool)| {
            if key != "tcp-nodelay" {
                return Err(mlua::Error::runtime("unsupported TCP option"));
            }
            status(lua, client.stream().and_then(|s| s.set_nodelay(value)))
        });
        m.add_method("getoption", |lua, client, key: String| {
            if key != "tcp-nodelay" {
                return Err(mlua::Error::runtime("unsupported TCP option"));
            }
            match client.stream().and_then(TcpStream::nodelay) {
                Ok(value) => value.into_lua_multi(lua),
                Err(e) => (Value::Nil, reason(e)).into_lua_multi(lua),
            }
        });
        for (method, peer) in [("getsockname", false), ("getpeername", true)] {
            m.add_method(method, move |lua, client, ()| {
                let addr = client
                    .stream()
                    .and_then(|s| if peer { s.peer_addr() } else { s.local_addr() });
                match addr {
                    Ok(a) => {
                        (a.ip().to_string(), a.port(), if a.is_ipv4() { "inet" } else { "inet6" }).into_lua_multi(lua)
                    }
                    Err(e) => (Value::Nil, reason(e)).into_lua_multi(lua),
                }
            });
        }
        m.add_method("shutdown", |lua, client, how: Option<String>| {
            let side = match how.as_deref() {
                Some("send") => Shutdown::Write,
                Some("receive") => Shutdown::Read,
                Some("both") | None => Shutdown::Both,
                _ => return Err(mlua::Error::runtime("invalid shutdown mode")),
            };
            status(lua, client.stream().and_then(|s| s.shutdown(side)))
        });
        m.add_method("gettimeout", |_, client, ()| {
            let seconds = |d: Duration| d.as_secs_f64();
            Ok((
                client.timeouts.block.map_or(-1., seconds),
                client.timeouts.total.map_or(-1., seconds),
            ))
        });
        m.add_method_mut(
            "settimeout",
            |lua, client, (seconds, mode): (Option<f64>, Option<String>)| {
                let mut next = client.timeouts;
                match mode.as_deref() {
                    None | Some("b") => next.block = timeout(seconds)?,
                    Some("t" | "r") => next.total = timeout(seconds)?,
                    _ => return Err(mlua::Error::runtime("invalid timeout mode")),
                }
                client.timeouts = next;
                status(lua, Ok(()))
            },
        );
        m.add_method_mut("connect", |lua, client, (host, port): (String, u16)| {
            let result = client.connect(host, port, Interrupt::of(lua).as_ref());
            pause(lua)?;
            status(lua, result)
        });
        m.add_method_mut(
            "send",
            |lua, client, (data, first, end): (LuaString, Option<i64>, Option<i64>)| {
                let bytes = data.as_bytes();
                let len = bytes.len() as i64;
                let relative = |i: i64| if i < 0 { len + 1 + i } else { i };
                let mut last = relative(first.unwrap_or(1)).clamp(1, len + 1) as usize - 1;
                let end = relative(end.unwrap_or(-1)).clamp(0, len) as usize;
                let result = client.send(&bytes[..end], &mut last, Interrupt::of(lua).as_ref());
                pause(lua)?;
                match result {
                    Ok(()) => last.into_lua_multi(lua),
                    Err(e) => (Value::Nil, reason(e), last).into_lua_multi(lua),
                }
            },
        );
        m.add_method_mut(
            "receive",
            |lua, client, (pattern, prefix): (Option<String>, Option<LuaString>)| {
                let mut bytes = prefix.map(|s| s.as_bytes().to_vec()).unwrap_or_default();
                let result = client.receive(pattern.as_deref().unwrap_or("*l"), &mut bytes, Interrupt::of(lua));
                pause(lua)?;
                let data = lua.create_string(bytes)?;
                match result {
                    Ok(()) => data.into_lua_multi(lua),
                    Err(e) => (Value::Nil, reason(e), data).into_lua_multi(lua),
                }
            },
        );
        m.add_method_mut("close", |_, client, ()| {
            client.stream = None;
            client.closed = true;
            Ok(1)
        });
    }
}

// Use a fresh descriptor per registration. The same socket may be in
// both sets and a mio source cannot migrate between poll instances.
fn select(
    lua: &Lua,
    adapters: &Table,
    (read, write, seconds): (Option<Table>, Option<Table>, Option<f64>),
) -> mlua::Result<MultiValue> {
    let mut poll = Poll::new()?;
    let mut descriptors = Vec::new();
    let mut dirty = false;
    for (set, reading) in [(read, true), (write, false)] {
        let Some(set) = set else { continue };
        for item in set.sequence_values::<Value>() {
            let handle = item?;
            // Poll an adapter's backing socket but return the original
            // adapter in both the ready sequence and the reverse lookup.
            let tcp = match &handle {
                Value::UserData(tcp) => tcp.clone(),
                _ => adapters.raw_get::<AnyUserData>(handle.clone())?,
            };
            let client = tcp.borrow::<Tcp>()?;
            let Some(reader) = client.stream.as_ref() else { continue };
            let mut stream = mio::net::TcpStream::from_std(reader.get_ref().socket.try_clone()?);
            let interest = if reading {
                Interest::READABLE
            } else {
                Interest::WRITABLE
            };
            poll.registry()
                .register(&mut stream, Token(descriptors.len()), interest)?;
            let ready = reading && !reader.buffer().is_empty();
            dirty |= ready;
            drop(client);
            descriptors.push((handle, stream, reading, ready));
        }
    }
    let limit = if dirty { Some(Duration::ZERO) } else { timeout(seconds)? };
    let mut events = Events::with_capacity(descriptors.len().max(1));
    // A stop from the player must also end a long or endless wait.
    let interrupt = Interrupt::of(lua);
    let end = limit.and_then(|limit| Instant::now().checked_add(limit));
    loop {
        let rest = end.map(|end| end.saturating_duration_since(Instant::now()));
        poll.poll(&mut events, Some(rest.map_or(PART, |rest| rest.min(PART))))?;
        if let Some(interrupt) = &interrupt {
            interrupt.pause(lua, None).map_err(mlua::Error::runtime)?;
        }
        if !events.is_empty() || rest.is_some_and(|rest| rest <= PART) {
            break;
        }
    }
    for event in &events {
        let (_, stream, _, ready) = &mut descriptors[event.token().0];
        if let Some(e) = stream.take_error()? {
            return (lua.create_table()?, lua.create_table()?, reason(e)).into_lua_multi(lua);
        }
        *ready = true;
    }
    let readable = lua.create_table()?;
    let writable = lua.create_table()?;
    for (handle, _, reading, ready) in descriptors {
        if ready {
            let result = if reading { &readable } else { &writable };
            result.raw_push(handle.clone())?;
            result.raw_set(handle, result.raw_len())?;
        }
    }
    if readable.raw_len() + writable.raw_len() == 0 {
        return (readable, writable, "timeout").into_lua_multi(lua);
    }
    (readable, writable).into_lua_multi(lua)
}

/// Only the embedding host can authorize an exact local MMCP endpoint.
/// Lua gets no generic bind operation and cannot change the interface.
#[derive(Clone, Copy)]
pub struct MmcpEndpoint(SocketAddr);

impl MmcpEndpoint {
    pub fn new(address: SocketAddr) -> Option<Self> {
        let ip = address.ip().to_canonical();
        (!ip.is_unspecified() && !ip.is_multicast() && address.port() != 0).then_some(Self(address))
    }
}

struct Listener(Option<TcpListener>);

impl UserData for Listener {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method_mut("close", |_, listener, ()| {
            listener.0.take();
            Ok(())
        });
        methods.add_method("accept", |lua, listener, ()| {
            let Some(server) = &listener.0 else {
                return Ok(MultiValue::new());
            };
            match server.accept() {
                Ok((stream, peer)) => {
                    stream.set_nonblocking(true)?;
                    let tcp = Tcp {
                        stream: Some(BufReader::new(TimedRead::new(stream))),
                        timeouts: Timeouts {
                            block: Some(Duration::ZERO),
                            total: None,
                        },
                        started: Some(Instant::now()),
                        ..Tcp::default()
                    };
                    (tcp, peer.ip().to_string()).into_lua_multi(lua)
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => Ok(MultiValue::new()),
                Err(e) => (Value::Nil, reason(e)).into_lua_multi(lua),
            }
        });
    }
}

pub(super) fn listen(lua: &Lua, port: Option<u16>) -> mlua::Result<MultiValue> {
    let Some(endpoint) = lua.app_data_ref::<MmcpEndpoint>().map(|e| e.0) else {
        return (Value::Nil, "incoming chat requires --mmcp-listen IP:PORT").into_lua_multi(lua);
    };
    if port.is_some_and(|p| p != endpoint.port()) {
        return (Value::Nil, "port differs from --mmcp-listen").into_lua_multi(lua);
    }
    let server = TcpListener::bind(endpoint).and_then(|s| {
        s.set_nonblocking(true)?;
        Ok(s)
    });
    match server {
        Ok(listener) => (Listener(Some(listener)), endpoint.port()).into_lua_multi(lua),
        Err(e) => (Value::Nil, reason(e)).into_lua_multi(lua),
    }
}

pub(super) fn register(lua: &Lua) -> mlua::Result<()> {
    let package = lua.globals().get::<Table>("package")?;
    let preload = package.get::<Table>("preload")?;
    preload.set(
        "ltn12",
        lua.load(include_str!("ltn12.lua")).set_name("=ltn12").into_function()?,
    )?;
    preload.set(
        "socket",
        lua.create_function(|lua, ()| {
            let module = lua.create_table()?;
            module.set("_VERSION", "Mud client LuaSocket TCP")?;
            module.set("tcp", lua.create_function(|_, ()| Ok(Tcp::default()))?)?;
            module.set(
                "gettime",
                lua.create_function(|_, ()| {
                    Ok(SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs_f64())
                })?,
            )?;
            module.set(
                "connect",
                lua.create_function(|lua, (host, port, local): (String, u16, Option<String>)| {
                    if local.is_some() {
                        return (Value::Nil, "local binding is unavailable").into_lua_multi(lua);
                    }
                    let mut tcp = Tcp::default();
                    let result = tcp.connect(host, port, Interrupt::of(lua).as_ref());
                    pause(lua)?;
                    match result {
                        Ok(()) => tcp.into_lua_multi(lua),
                        Err(e) => (Value::Nil, reason(e)).into_lua_multi(lua),
                    }
                })?,
            )?;
            let adapters = lua.create_table()?;
            let lookup = adapters.clone();
            module.set(
                "select",
                lua.create_function(move |lua, args| select(lua, &lookup, args))?,
            )?;
            module.set(
                "skip",
                lua.create_function(|_, (count, mut values): (usize, MultiValue)| {
                    let take = count.min(values.len());
                    values.drain(..take);
                    Ok(values)
                })?,
            )?;
            lua.load(include_str!("socket_helpers.lua"))
                .set_name("=socket helpers")
                .call::<()>((module.clone(), adapters))?;
            Ok(module)
        })?,
    )
}
