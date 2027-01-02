//! Discord local RPC framing and SET_ACTIVITY (docs.discord.com/developers/topics/rpc).
//! The worker only sees explicitly selected presence fields, never Lua or the session.
use super::{change, follow, watch, Activity};
use serde_json::{json, Value};
use std::{io, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    time::{sleep, timeout, Instant},
};

impl Activity {
    /// The application and what it shows. None clears the status.
    fn payload(&self) -> Option<(u64, Value)> {
        let (id, card) = self.card()?;
        let mut data = json!({});
        for (key, text) in [("details", &card.details), ("state", &card.state)] {
            if !text.is_empty() {
                data[key] = json!(text);
            }
        }
        for (key, text) in [
            ("large_image", &card.large_image),
            ("large_text", &card.large_text),
            ("small_image", &card.small_image),
            ("small_text", &card.small_text),
        ] {
            if !text.is_empty() {
                data["assets"][key] = json!(text);
            }
        }
        // Discord takes no party of nobody, and would refuse the rest with it.
        if card.party.0 > 0 && card.party.1 > 0 {
            data["party"] = json!({"size":card.party});
        }
        if card.times.0 > 0 {
            data["timestamps"] = json!({"start":card.times.0});
        }
        if card.times.1 > 0 {
            data["timestamps"] = json!({"end":card.times.1});
        }
        Some((id, data))
    }
}

#[cfg(unix)]
async fn connect() -> io::Result<tokio::net::UnixStream> {
    let base = ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(std::path::PathBuf::from)
        .find(|p| p.is_absolute())
        .unwrap_or_else(|| "/tmp".into());
    connect_at(&base).await
}

#[cfg(unix)]
async fn connect_at(base: &std::path::Path) -> io::Result<tokio::net::UnixStream> {
    for n in 0..10 {
        if let Ok(socket) = tokio::net::UnixStream::connect(base.join(format!("discord-ipc-{n}"))).await {
            if socket.peer_cred()?.uid() == rustix::process::geteuid().as_raw() {
                return Ok(socket);
            }
        }
    }
    Err(io::ErrorKind::NotFound.into())
}

#[cfg(windows)]
async fn connect() -> io::Result<tokio::net::windows::named_pipe::NamedPipeClient> {
    for n in 0..10 {
        if let Ok(pipe) =
            tokio::net::windows::named_pipe::ClientOptions::new().open(format!(r"\\?\pipe\discord-ipc-{n}"))
        {
            return Ok(pipe);
        }
    }
    Err(io::ErrorKind::NotFound.into())
}

const DEADLINE: Duration = Duration::from_secs(5);
/// How soon another open game's choice counts here.
const FOLLOW: Duration = Duration::from_secs(10);

async fn write(stream: &mut (impl AsyncWrite + Unpin), op: u32, bytes: &[u8]) -> io::Result<()> {
    timeout(DEADLINE, async {
        stream.write_u32_le(op).await?;
        stream.write_u32_le(bytes.len() as u32).await?;
        stream.write_all(bytes).await?;
        stream.flush().await
    })
    .await?
}

async fn read(stream: &mut (impl AsyncRead + Unpin)) -> io::Result<(u32, Vec<u8>)> {
    let op = stream.read_u32_le().await?;
    let len = stream.read_u32_le().await?;
    if len > 65536 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = vec![0; len as usize];
    stream.read_exact(&mut bytes).await?;
    Ok((op, bytes))
}

async fn session(stream: impl AsyncRead + AsyncWrite + Unpin, tx: &watch::Sender<Activity>) -> io::Result<()> {
    let mut rx = tx.subscribe();
    let Some((app, _)) = rx.borrow().payload() else {
        return Ok(());
    };
    let (mut reader, mut writer) = tokio::io::split(stream);
    let hello = json!({"v":1,"client_id":app.to_string()});
    write(&mut writer, 0, hello.to_string().as_bytes()).await?;
    // No deadline, as in Discord's own library. Discord answers an application only a few times in
    // a row and then keeps it waiting for half a minute or more. Asking again makes that longer.
    let (op, body) = read(&mut reader).await?;
    if op != 1 || serde_json::from_slice::<Value>(&body)?["evt"] != "READY" {
        return Err(io::ErrorKind::InvalidData.into());
    }
    // The player can have turned it off in the meantime.
    follow(tx);
    if tx.borrow().payload().is_none() {
        return Ok(());
    }
    let mut nonce = 0u64;
    let mut dirty = true;
    let mut shown = None;
    let mut due = Box::pin(sleep(Duration::ZERO));
    // Keep a partial frame alive when a Lua update wins the select.
    let mut incoming = Box::pin(read(&mut reader));
    loop {
        tokio::select! {
            Ok(()) = rx.changed() => dirty = true,
            _ = &mut due, if dirty => {
                dirty = false;
                let new = rx.borrow_and_update().payload();
                if new.as_ref().is_some_and(|(id, _)| *id != app) {
                    return Ok(());
                }
                if new == shown {
                    continue;
                }
                nonce += 1;
                let activity = new.as_ref().map(|(_, activity)| activity);
                let message = json!({
                    "cmd": "SET_ACTIVITY", "nonce": nonce.to_string(),
                    "args": {"pid": std::process::id(), "activity": activity}
                });
                write(&mut writer, 1, message.to_string().as_bytes()).await?;
                if new.is_none() {
                    return Ok(());
                }
                shown = new;
                change(tx, |data| data.reached = true);
                due = Box::pin(sleep(Duration::from_secs(4)));
            }
            reply = &mut incoming => {
                let (op, body) = reply?;
                match op {
                    1 => {
                        if serde_json::from_slice::<Value>(&body)?["evt"] == "ERROR" {
                            eprintln!("Discord rejected a presence update.");
                        }
                    }
                    3 => write(&mut writer, 4, &body).await?,
                    4 => {},
                    _ => return Err(io::ErrorKind::ConnectionAborted.into()),
                }
                drop(incoming);
                incoming = Box::pin(read(&mut reader));
            }
        }
    }
}

pub(super) async fn run(tx: watch::Sender<Activity>) {
    tokio::select! {
        _ = keep_following(&tx) => {}
        _ = keep_showing(&tx) => {}
    }
}

/// Also while nothing is shown, or Discord is not there.
async fn keep_following(tx: &watch::Sender<Activity>) {
    while super::file().is_some() {
        follow(tx);
        sleep(FOLLOW).await;
    }
    std::future::pending().await
}

async fn keep_showing(tx: &watch::Sender<Activity>) {
    let mut rx = tx.subscribe();
    follow(tx);
    // Most players do not run Discord all day, so looking for it must cost next to nothing.
    let mut wait = 15;
    loop {
        while rx.borrow_and_update().payload().is_none() {
            if rx.changed().await.is_err() {
                return;
            }
        }
        if let Ok(Ok(stream)) = timeout(DEADLINE, connect()).await {
            let began = Instant::now();
            if session(stream, tx).await.is_ok() {
                wait = 15;
                continue;
            }
            // Discord closed, which is not the same as refusing the application at once.
            if began.elapsed() > Duration::from_secs(60) {
                wait = 15;
            }
        } else if rx.borrow().launch_id.is_some() && wait == 15 {
            eprintln!("Discord was not found. M*st keeps looking.");
        }
        sleep(Duration::from_secs(wait)).await;
        wait = 60;
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::{tests::test_activity, Fields, Mode},
        *,
    };

    #[cfg(unix)]
    #[tokio::test]
    async fn discord_discovers_local_socket_after_empty_slots() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            connect_at(dir.path()).await.unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        let path = dir.path().join("discord-ipc-3");
        let listener = tokio::net::UnixListener::bind(&path).unwrap();
        let client = connect_at(dir.path()).await.unwrap();
        assert_eq!(client.peer_addr().unwrap().as_pathname(), Some(path.as_path()));
        drop(listener);
    }

    #[tokio::test]
    async fn discord_mock_handshake_presence_ping_and_clear() {
        let (mut server, client) = tokio::io::duplex(4096);
        let (tx, _rx) = watch::channel(Activity {
            own_id: Some(999),
            script: Fields {
                app: Some(123),
                details: "Fishing".into(),
                large_image: "fish".into(),
                party: (1, 2),
                times: (789, 0),
                ..Fields::default()
            },
            ..test_activity(Mode::Game)
        });
        let sender = tx.clone();
        let worker = tokio::spawn(async move { session(client, &sender).await });
        timeout(Duration::from_secs(10), async {
            let (op, body) = read(&mut server).await.unwrap();
            assert_eq!(op, 0);
            assert_eq!(
                serde_json::from_slice::<Value>(&body).unwrap(),
                json!({"v":1,"client_id":"123"})
            );
            write(&mut server, 1, br#"{"evt":"READY"}"#).await.unwrap();
            let (op, body) = read(&mut server).await.unwrap();
            assert_eq!(op, 1);
            assert_eq!(
                serde_json::from_slice::<Value>(&body).unwrap(),
                json!({
                    "cmd":"SET_ACTIVITY","nonce":"1",
                    "args":{"pid":std::process::id(),"activity":{
                        "details":"Fishing","assets":{"large_image":"fish"},
                        "party":{"size":[1,2]},"timestamps":{"start":789}
                    }}
                })
            );
            write(&mut server, 3, b"probe").await.unwrap();
            assert_eq!(read(&mut server).await.unwrap(), (4, b"probe".to_vec()));
            assert!(tx.borrow().reached);
            tx.send_modify(|data| data.choose(Mode::Off));
            let (op, body) = read(&mut server).await.unwrap();
            assert_eq!(op, 1);
            let clear = serde_json::from_slice::<Value>(&body).unwrap();
            assert_eq!(clear["args"].get("activity"), Some(&Value::Null));
            worker.await.unwrap().unwrap();
        })
        .await
        .unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn discord_may_answer_late() {
        for mode in [Mode::App, Mode::Off] {
            let (mut server, client) = tokio::io::duplex(4096);
            let (tx, _rx) = watch::channel(Activity {
                mist_id: Some(7),
                ..test_activity(Mode::App)
            });
            let sender = tx.clone();
            let worker = tokio::spawn(async move { session(client, &sender).await });
            read(&mut server).await.unwrap();
            sleep(Duration::from_secs(100)).await;
            tx.send_modify(|data| data.choose(mode));
            write(&mut server, 1, br#"{"evt":"READY"}"#).await.unwrap();
            let status = timeout(Duration::from_secs(60), read(&mut server)).await.unwrap();
            if mode == Mode::App {
                assert_eq!(status.unwrap().0, 1);
                worker.abort();
            } else {
                assert!(status.is_err());
                worker.await.unwrap().unwrap();
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn every_open_game_follows_also_without_discord() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("discord-status");
        super::super::tests::FILE_HERE.set(Some(path.clone()));
        // No application, so nothing is sent to a Discord that runs on this computer.
        let (tx, _rx) = watch::channel(Activity {
            mist_id: None,
            ..test_activity(Mode::Game)
        });
        let worker = tokio::spawn(run(tx.clone()));
        for (name, mode) in [("off", Mode::Off), ("game", Mode::Game), ("app", Mode::App)] {
            sleep(Duration::from_secs(1)).await;
            std::fs::write(&path, name).unwrap();
            sleep(FOLLOW).await;
            assert_eq!(tx.borrow().mode, mode);
        }
        worker.abort();
    }

    #[test]
    fn a_party_of_nobody_is_left_out() {
        for (party, sent) in [((0, 4), false), ((1, 4), true)] {
            let mut data = test_activity(Mode::Game);
            data.game.party = party;
            assert_eq!(data.payload().unwrap().1.get("party").is_some(), sent);
        }
    }

    #[tokio::test]
    async fn discord_oversized_reply_rejected_before_allocation() {
        let (mut server, mut client) = tokio::io::duplex(64);
        server.write_u32_le(1).await.unwrap();
        server.write_u32_le(65537).await.unwrap();
        drop(server);
        assert_eq!(read(&mut client).await.unwrap_err().kind(), io::ErrorKind::InvalidData);
    }
}
