//! Inter-profile events are scoped to one desktop manager. The sender
//! never dispatches a broadcast locally. The parent appends its trusted name.
use super::*;
use crate::profile_protocol::{self, Incoming, Request, Scalar, LIMIT};
use std::{
    env,
    io::{self, Write},
    sync::mpsc::{sync_channel, SyncSender},
    thread,
};

#[derive(Default)]
struct Peers {
    current: String,
    home: Option<std::path::PathBuf>,
    loaded: Vec<String>,
    outgoing: Option<SyncSender<Vec<u8>>>,
}
type Shared = Rc<RefCell<Peers>>;

pub(crate) fn loaded(lua: &Lua, profile: &str) -> bool {
    lua.app_data_ref::<Shared>()
        .is_some_and(|p| p.borrow().loaded.iter().any(|v| v == profile))
}

#[derive(Clone)]
pub(crate) struct Relay {
    shared: Shared,
    input: Rc<tokio::sync::Mutex<mpsc::Receiver<Completion>>>,
}

impl Relay {
    /// Only a live session under the desktop app gets a channel to the other profiles.
    pub fn new(live: bool) -> Self {
        let (tx, input) = mpsc::channel(32);
        let channel = if live {
            env::var("MUD_PROFILE_PIPE")
                .ok()
                .filter(|key| key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()))
        } else {
            None
        };
        let mut peers = Peers::default();
        // A page has one profile and no pipe to a manager.
        #[cfg(target_os = "emscripten")]
        let _ = (channel, tx);
        #[cfg(not(target_os = "emscripten"))]
        if let Some(key) = channel {
            let (out, rx) = sync_channel::<Vec<u8>>(32);
            crate::transport::enable_prompts(out.clone());
            peers.outgoing = Some(out);
            thread::spawn(move || {
                for bytes in rx {
                    // Start on a fresh line even after an unterminated Lua print.
                    let mut stdout = io::stdout().lock();
                    if writeln!(stdout, "\n{key}{}", String::from_utf8_lossy(&bytes)).is_err() {
                        break;
                    }
                }
            });
            thread::spawn(move || {
                let _ = profile_protocol::frames(io::stdin().lock(), |line| {
                    // SSH answers never enter Lua's event queue.
                    if let Ok(answer) = serde_json::from_slice::<profile_protocol::SshAnswer>(line) {
                        crate::transport::answer(answer);
                        return true;
                    }
                    let Ok(event) = serde_json::from_slice(line) else {
                        return true;
                    };
                    tx.blocking_send(Completion::Peer(event)).is_ok()
                });
                let _ = tx.blocking_send(Completion::Peer(Incoming::Profiles(vec![])));
            });
        }
        let shared = Rc::new(RefCell::new(peers));
        Self {
            shared,
            input: Rc::new(tokio::sync::Mutex::new(input)),
        }
    }

    pub async fn recv(&self) -> Option<Completion> {
        self.input.lock().await.recv().await
    }

    pub fn register(
        &self,
        lua: &Lua,
        r: &Registrar,
        current: &str,
        home: Option<std::path::PathBuf>,
    ) -> mlua::Result<()> {
        self.shared.borrow_mut().current = current.to_owned();
        self.shared.borrow_mut().home = home;
        let shared = self.shared.clone();
        r.add("raiseGlobalEvent", &shared, send)?;
        r.add("setActiveProfile", &shared, send)?;
        r.add("loadProfile", &shared, send)?;
        lua.set_app_data(shared);
        Ok(())
    }
}

fn send(lua: &Lua, peers: &mut Peers, a: &Args) -> Ret {
    if a.func() == "raiseGlobalEvent" && a.is_empty() {
        return Err(a.raise("missing argument #1"));
    }
    let name = a.string(1, "name")?;
    let request = if a.func() == "loadProfile" {
        if !a.is_none_or_nil(2) && a.boolean(2, "offline mode")? {
            return warn(lua, "offline profiles require a recording");
        }
        if name.is_empty() || name.len() > 120 || name.chars().any(char::is_control) {
            return warn(lua, "invalid profile name");
        }
        if name == peers.current || peers.loaded.contains(&name) {
            return warn(lua, format!("loadProfile: profile '{name}' is already loaded"));
        }
        let path = crate::profile_root()
            .map_err(mlua::Error::external)?
            .join("connections.json");
        let known = crate::storage::Storage::open(&path)
            .ok()
            .and_then(|f| serde_json::from_slice::<Vec<serde_json::Value>>(f.contents()?).ok())
            .is_some_and(|profiles| profiles.iter().any(|p| p["name"] == name));
        let folder = peers
            .home
            .as_deref()
            .and_then(|home| crate::preferences::sibling(home, &peers.current, &name));
        if !known && folder.is_none() {
            return warn(lua, format!("loadProfile: profile '{name}' does not exist"));
        }
        if peers.outgoing.is_none() {
            return warn(lua, "open the profile from the desktop launcher first");
        }
        let canonical = folder.as_ref().and_then(|p| p.file_name()?.to_str()).unwrap_or(&name);
        Request::Open(canonical.to_owned())
    } else if a.func() == "setActiveProfile" {
        if !peers.loaded.contains(&name) {
            return ret(lua, (false, "profile is not loaded in this launcher"));
        }
        Request::Focus(name)
    } else {
        if name.is_empty() || name.len() > 1024 || a.len() > 129 {
            return warn(lua, "invalid event name or too many arguments");
        }
        let mut values = Vec::new();
        let mut remaining = LIMIT;
        for pos in 2..=a.len() {
            values.push(match a.get(pos) {
                Some(Value::Nil) => Scalar::Nil,
                Some(Value::Boolean(b)) => Scalar::Boolean(*b),
                Some(Value::String(s)) => {
                    let bytes = s.as_bytes();
                    let Some(left) = remaining.checked_sub(bytes.len()) else {
                        return warn(lua, "global event too large");
                    };
                    remaining = left;
                    Scalar::Bytes(bytes.to_vec())
                }
                Some(Value::Integer(n)) => Scalar::Number(*n as f64),
                Some(Value::Number(n)) if n.is_finite() => Scalar::Number(*n),
                Some(Value::Number(_)) => return Err(a.raise(format!("argument #{pos} must be a finite number"))),
                _ => {
                    return Err(a.raise(format!(
                        "bad argument #{pos} type (boolean, number, string or nil expected, got a {}!)",
                        a.type_name(pos)
                    )))
                }
            });
        }
        Request::Broadcast(name, values)
    };
    let bytes = serde_json::to_vec(&request).map_err(mlua::Error::external)?;
    // Leave room for the launcher-assigned profile name and framing.
    if bytes.len() > LIMIT - 1024 {
        return warn(lua, "global event too large");
    }
    if let Some(out) = &peers.outgoing {
        if out.try_send(bytes).is_err() {
            return warn(lua, "profile relay unavailable");
        }
    }
    ret(lua, true)
}

pub(super) fn deliver(s: &Session, event: Incoming) -> mlua::Result<()> {
    let lua = &s.lua;
    match event {
        Incoming::Profiles(names) => {
            if let Some(peers) = lua.app_data_ref::<Shared>() {
                peers.borrow_mut().loaded = names;
            }
        }
        Incoming::Focus => {
            if let Some(key) = crate::desktop_key() {
                eprintln!("MudFocus: {key}");
            }
        }
        Incoming::Event(sender, name, args) => {
            let mut values = MultiValue::new();
            for value in args {
                values.push_back(match value {
                    Scalar::Bytes(b) => Value::String(lua.create_string(b)?),
                    Scalar::Number(n) => Value::Number(n),
                    Scalar::Boolean(b) => Value::Boolean(b),
                    Scalar::Nil => Value::Nil,
                });
            }
            values.push_back(Value::String(lua.create_string(sender)?));
            automation::raise_event(lua, &s.profile.automation, &name, &values);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn broadcast_does_not_echo_and_callbacks_can_reply() {
        let tmp = tempfile::tempdir().unwrap();
        let s = Session::new("Bob", tmp.path()).unwrap();
        let _io = ScriptIo::new(&s).unwrap();
        let (tx, rx) = sync_channel(2);
        s.lua.app_data_ref::<Shared>().unwrap().borrow_mut().outgoing = Some(tx);
        deliver(&s, Incoming::Profiles(vec!["Alice".into(), "Bob".into()])).unwrap();
        s.lua
            .load(
                r#"
            registerAnonymousEventHandler("Party",function(_,msg,n,b,empty,from)
                assert(msg=="a\000b" and n==1.5 and b and empty==nil and from=="Alice")
                got=from
                assert(setActiveProfile(from))
            end)
            assert(not setActiveProfile("missing") and not loadProfile("Alice") and not loadProfile("Bob",true))
            assert(not pcall(raiseGlobalEvent,"Party",{}))
            assert(raiseGlobalEvent("Party","a\000b",1.5,true,nil))
            assert(got==nil)
        "#,
            )
            .exec()
            .unwrap();
        let Request::Broadcast(name, args) = serde_json::from_slice(&rx.try_recv().unwrap()).unwrap() else {
            panic!()
        };
        deliver(&s, Incoming::Event("Alice".into(), name, args)).unwrap();
        s.lua.load("assert(got=='Alice')").exec().unwrap();
        assert_eq!(
            serde_json::from_slice::<Request>(&rx.try_recv().unwrap()).unwrap(),
            Request::Focus("Alice".into())
        );
    }
}
