//! Discord local RPC framing and SET_ACTIVITY (docs.discord.com/developers/topics/rpc).
//! The worker only sees explicitly selected presence fields, never Lua or the session.
use super::{watch, Activity};
use serde_json::{json, Value};
use std::{io, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    time::{sleep, timeout},
};

impl Activity {
    fn payload(&self) -> Value {
        if !self.enabled || self.id().is_none() {
            return Value::Null;
        }
        let mut data = json!({});
        for (key, text) in [("details", &self.details), ("state", &self.state)] {
            if !text.is_empty() {
                data[key] = json!(text);
            }
        }
        for (key, text) in [
            ("large_image", &self.large_image),
            ("large_text", &self.large_text),
            ("small_image", &self.small_image),
            ("small_text", &self.small_text),
        ] {
            if !text.is_empty() {
                data["assets"][key] = json!(text);
            }
        }
        if self.party.1 > 0 {
            data["party"] = json!({"size":self.party});
        }
        if self.times.0 > 0 {
            data["timestamps"] = json!({"start":self.times.0});
        }
        if self.times.1 > 0 {
            data["timestamps"] = json!({"end":self.times.1});
        }
        if data == json!({}) {
            Value::Null
        } else {
            data
        }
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

async fn session(stream: impl AsyncRead + AsyncWrite + Unpin, rx: &mut watch::Receiver<Activity>) -> io::Result<()> {
    let Some(app) = rx.borrow().id() else {
        return Ok(());
    };
    let (mut reader, mut writer) = tokio::io::split(stream);
    let hello = json!({"v":1,"client_id":app.to_string()});
    write(&mut writer, 0, hello.to_string().as_bytes()).await?;
    let (op, body) = timeout(DEADLINE, read(&mut reader)).await??;
    if op != 1 || serde_json::from_slice::<Value>(&body)?["evt"] != "READY" {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut nonce = 0u64;
    let mut dirty = true;
    let mut due = Box::pin(sleep(Duration::ZERO));
    // Keep a partial frame alive when a Lua update wins the select.
    let mut incoming = Box::pin(read(&mut reader));
    loop {
        tokio::select! {
            result = rx.changed() => {
                if result.is_err() {
                    return Ok(());
                }
                dirty = true;
            }
            _ = &mut due, if dirty => {
                let data = rx.borrow_and_update().clone();
                let activity = data.payload();
                if data.id() != Some(app) && !activity.is_null() {
                    return Ok(());
                }
                nonce += 1;
                let clear = activity.is_null();
                let message = json!({
                    "cmd": "SET_ACTIVITY", "nonce": nonce.to_string(),
                    "args": {"pid": std::process::id(), "activity": activity}
                });
                write(&mut writer, 1, message.to_string().as_bytes()).await?;
                if clear {
                    return Ok(());
                }
                dirty = false;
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

pub(super) async fn run(mut rx: watch::Receiver<Activity>) {
    let mut warned = false;
    loop {
        if rx.has_changed().is_err() {
            return;
        }
        while rx.borrow_and_update().payload().is_null() {
            if rx.changed().await.is_err() {
                return;
            }
        }
        if let Ok(Ok(stream)) = timeout(DEADLINE, connect()).await {
            if session(stream, &mut rx).await.is_ok() {
                warned = false;
                continue;
            }
        }
        if !warned {
            eprintln!("Discord IPC unavailable. Retrying while presence is active.");
            warned = true;
        }
        sleep(Duration::from_secs(15)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let (tx, mut rx) = watch::channel(Activity {
            enabled: true,
            default_id: Some(999),
            app: Some(123),
            details: "Fishing".into(),
            large_image: "fish".into(),
            party: (1, 2),
            times: (789, 0),
            ..Activity::default()
        });
        let worker = tokio::spawn(async move { session(client, &mut rx).await });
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
            tx.send_replace(Activity::default());
            let (op, body) = read(&mut server).await.unwrap();
            assert_eq!(op, 1);
            let clear = serde_json::from_slice::<Value>(&body).unwrap();
            assert_eq!(clear["args"].get("activity"), Some(&Value::Null));
            worker.await.unwrap().unwrap();
        })
        .await
        .unwrap();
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
