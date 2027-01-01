//! One relay per connection manager. Child I/O runs outside the shared
//! routing table so one blocked profile cannot stall other profiles.
#[path = "../../../crates/mud-client/src/profile_protocol.rs"]
mod protocol;
use super::pulse;
use protocol::{Incoming, Request, LIMIT};
use std::{
    collections::BTreeMap,
    io::{self, BufReader, Write},
    process::{Child, Command, Stdio},
    sync::{
        mpsc::{sync_channel, SyncSender},
        Mutex, OnceLock,
    },
    thread,
};

struct Peer {
    key: String,
    sender: SyncSender<Vec<u8>>,
    asks: bool,
    prompt: Option<protocol::SshPrompt>,
}

#[derive(Default)]
struct Hub(BTreeMap<String, Peer>, Option<(String, String)>);
impl Hub {
    fn send(&self, packet: Incoming, include: impl Fn(&str) -> bool) {
        let Ok(mut line) = serde_json::to_vec(&packet) else {
            return;
        };
        if line.len() >= LIMIT {
            return;
        }
        line.push(b'\n');
        for (name, peer) in &self.0 {
            if include(name) {
                let _ = peer.sender.try_send(line.clone());
            }
        }
    }
    fn notify(&self) {
        self.send(Incoming::Profiles(self.0.keys().cloned().collect()), |_| true);
    }
    fn receive(&mut self, name: &str, key: &str, line: &[u8]) {
        if !self.0.get(name).is_some_and(|p| p.key == key) {
            return;
        }
        let Some(payload) = line.strip_prefix(key.as_bytes()) else {
            return;
        };
        match serde_json::from_slice(payload) {
            Ok(Request::SshFinished) => {
                let peer = self.0.get_mut(name).unwrap();
                peer.asks = false;
                peer.prompt = None;
                pulse::ring();
            }
            Ok(Request::Ssh(prompt)) if self.0[name].asks => {
                self.0.get_mut(name).unwrap().prompt = Some(prompt);
                pulse::ring();
            }
            Ok(Request::Broadcast(event, args)) if args.len() <= 128 && !event.is_empty() => {
                self.send(Incoming::Event(name.into(), event, args), |other| other != name);
            }
            Ok(Request::Open(target))
                if !target.is_empty() && target.len() <= 120 && !self.0.contains_key(&target) && self.1.is_none() =>
            {
                self.1 = Some((name.to_owned(), target));
                pulse::ring();
            }
            Ok(Request::Focus(target)) => self.send(Incoming::Focus, |other| other == target),
            _ => {}
        }
    }
    fn reply(&mut self, name: &str, id: String, answer: Option<String>) -> Result<(), String> {
        let peer = self
            .0
            .get_mut(name)
            .filter(|peer| peer.prompt.as_ref().is_some_and(|prompt| prompt.id == id))
            .ok_or("SSH prompt expired.")?;
        let mut line =
            serde_json::to_vec(&protocol::SshAnswer { id, answer }).map_err(|_| "Could not encode SSH reply.")?;
        if line.len() >= LIMIT {
            return Err("Passphrase is too long.".into());
        }
        line.push(b'\n');
        peer.sender.try_send(line).map_err(|_| "SSH reply unavailable.")?;
        peer.prompt = None;
        pulse::ring();
        Ok(())
    }
    fn detach(&mut self, name: &str, key: &str) {
        if self.0.get(name).is_some_and(|p| p.key == key) {
            self.0.remove(name);
            if self.1.as_ref().is_some_and(|(from, _)| from == name) {
                self.1 = None;
            }
            self.notify();
            pulse::ring();
        }
    }
}

fn hub() -> &'static Mutex<Hub> {
    static HUB: OnceLock<Mutex<Hub>> = OnceLock::new();
    HUB.get_or_init(Default::default)
}

/// Answers the SSH question `id` of a running client. None cancels it.
#[tauri::command]
pub(super) fn answer_ssh(name: String, id: String, answer: Option<String>) -> Result<(), String> {
    hub().lock().unwrap().reply(&name, id, answer)
}

#[derive(serde::Serialize)]
pub(super) struct Requests {
    profile: Option<(String, String)>,
    ssh: Option<(String, protocol::SshPrompt)>,
}

/// What the running clients ask of the launcher. The profile request is only taken, and so handed over once,
/// when the launcher is `available`.
pub(super) fn request(available: bool) -> Requests {
    let mut peers = hub().lock().unwrap();
    Requests {
        profile: if available { peers.1.take() } else { None },
        ssh: peers
            .0
            .iter()
            .find_map(|(name, peer)| Some((name.clone(), peer.prompt.clone()?))),
    }
}

/// Whether a running client asks something of the launcher.
pub(super) fn waiting() -> bool {
    let peers = hub().lock().unwrap();
    peers.1.is_some() || peers.0.values().any(|peer| peer.prompt.is_some())
}

/// Starts a client with a private message pipe. Output lines count as messages only when they start with the
/// random key returned here, so game text cannot pose as one.
pub fn spawn(mut cmd: Command, name: String, asks: bool) -> io::Result<(Child, String)> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|e| io::Error::other(e.to_string()))?;
    let key: String = bytes.iter().map(|v| format!("{v:02x}")).collect();
    let mut child = cmd
        .env("MUD_PROFILE_PIPE", &key)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut input = child.stdin.take().unwrap();
    let output = child.stdout.take().unwrap();
    let (sender, rx) = sync_channel(32);
    {
        let mut hub = hub().lock().unwrap();
        hub.0.insert(
            name.clone(),
            Peer {
                key: key.clone(),
                sender,
                asks,
                prompt: None,
            },
        );
        hub.notify();
    }
    thread::spawn(move || {
        for line in rx {
            let line = zeroize::Zeroizing::new(line);
            if input.write_all(&line).is_err() {
                break;
            }
        }
    });
    let id = key.clone();
    thread::spawn(move || {
        let _ = protocol::frames(BufReader::new(output), |line| {
            hub().lock().unwrap().receive(&name, &id, line);
            true
        });
        detach(&name, &id);
    });
    Ok((child, key))
}

/// Forgets a client that has ended. The key must match, so a late call cannot remove its successor.
pub fn detach(name: &str, key: &str) {
    hub().lock().unwrap().detach(name, key);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_peers_receive_typed_events_and_stale_pipes_are_ignored() {
        let mut hub = Hub::default();
        let mut join = |name: &str| {
            let (sender, rx) = sync_channel(2);
            hub.0.insert(
                name.into(),
                Peer {
                    key: "key".into(),
                    sender,
                    asks: true,
                    prompt: None,
                },
            );
            rx
        };
        let a = join("a");
        let b = join("b");
        hub.receive(
            "a",
            "key",
            br#"key{"Ssh":{"id":"challenge","address":"gateway","fingerprint":null}}"#,
        );
        assert!(hub.reply("a", "stale".into(), Some("x".into())).is_err());
        assert!(hub.reply("b", "challenge".into(), Some("x".into())).is_err());
        hub.reply("a", "challenge".into(), Some("x".into())).unwrap();
        assert!(hub.reply("a", "challenge".into(), Some("x".into())).is_err());
        let response: protocol::SshAnswer = serde_json::from_slice(&a.try_recv().unwrap()).unwrap();
        assert_eq!(response.answer.as_deref(), Some("x"));
        hub.receive("a", "key", br#"key"SshFinished""#);
        hub.receive(
            "a",
            "key",
            br#"key{"Ssh":{"id":"spoof","address":"gateway","fingerprint":null}}"#,
        );
        assert!(hub.0["a"].prompt.is_none());
        assert!(b.try_recv().is_err());
        let line = br#"key{"Broadcast":["Party",[{"Bytes":[255,0]},"Nil",{"Boolean":true}]]}"#;
        hub.receive("a", "wrong", line);
        hub.receive("a", "key", b"nonprotocol");
        assert!(b.try_recv().is_err());
        hub.receive("a", "key", line);
        let packet: Incoming = serde_json::from_slice(&b.try_recv().unwrap()).unwrap();
        assert!(matches!(packet,Incoming::Event(sender,event,args) if sender=="a"&&event=="Party"&&args.len()==3));
        assert!(a.try_recv().is_err());
        hub.receive("a", "key", br#"key{"Open":"b"}"#);
        assert!(hub.1.is_none());
        hub.receive("a", "key", br#"key{"Open":"new"}"#);
        assert_eq!(hub.1.take(), Some(("a".into(), "new".into())));
        hub.detach("a", "old");
        hub.receive("a", "key", br#"key{"Focus":"b"}"#);
        assert_eq!(
            serde_json::from_slice::<Incoming>(&b.try_recv().unwrap()).unwrap(),
            Incoming::Focus
        );
        hub.detach("a", "key");
        assert_eq!(
            serde_json::from_slice::<Incoming>(&b.try_recv().unwrap()).unwrap(),
            Incoming::Profiles(vec!["b".into()])
        );
    }

    #[test]
    fn a_certificate_question_ends_with_the_seal_and_plain_connections_have_none() {
        let line = br#"key{"Ssh":{"id":"one","address":"game:443","fingerprint":"AA","certificate":{"reasons":["It has expired."],"dates":["a","b"]}}}"#;
        let ask = |asks, seal: bool| {
            let mut hub = Hub::default();
            let (sender, _answers) = sync_channel(2);
            hub.0.insert(
                "game".into(),
                Peer {
                    key: "key".into(),
                    sender,
                    asks,
                    prompt: None,
                },
            );
            if seal {
                hub.receive("game", "key", br#"key"SshFinished""#);
            }
            hub.receive("game", "key", line);
            hub.0.remove("game").unwrap().prompt
        };
        let prompt = ask(true, false).unwrap();
        assert_eq!(prompt.certificate.unwrap().reasons, ["It has expired."]);
        // Scripts start after the seal, so nothing later may look like a question.
        assert!(ask(true, true).is_none());
        assert!(ask(false, false).is_none());
    }
}
