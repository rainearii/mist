//! Browser passkey sign-in through the gateway of a game's website. No web ticket enters the game process.
#[path = "passkey_error.rs"]
#[cfg_attr(test, allow(dead_code))] // Tests replace the connection that uses them.
mod failure;
use crate::{passkey_site::Site, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use futures_util::{SinkExt, StreamExt};
use mud_client::auth::public_gmcp;
use mud_net::telnet::{Event, Telnet};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{path::Path, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::timeout,
};
#[cfg(not(test))]
use tokio_rustls::rustls::pki_types::ServerName;
use tokio_tungstenite::{tungstenite::Message, WebSocketStream};
use zeroize::Zeroizing;

const FAILED: &str = "Passkey sign-in unavailable, expired or refused. Start a new connection.";

fn random() -> Result<String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| FAILED)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn hex_id(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

// None for a request that is not the answer to this attempt.
fn callback_code<'a>(
    req: &'a str,
    port: u16,
    state: &str,
    site: &Site,
) -> Option<std::result::Result<&'a str, &'static str>> {
    let mut lines = req.strip_suffix("\r\n\r\n")?.split("\r\n");
    let query = lines
        .next()?
        .strip_prefix("GET /callback?")?
        .strip_suffix(" HTTP/1.1")?;
    let mut host = false;
    for line in lines {
        let (key, value) = line.split_once(':')?;
        if key.trim() != key {
            return None;
        }
        if key.eq_ignore_ascii_case("host") {
            if host || value.trim() != format!("127.0.0.1:{port}") {
                return None;
            }
            host = true;
        }
    }
    let mut code = None;
    let mut matched = false;
    let mut from = None;
    for field in query.split('&') {
        match field.split_once('=')? {
            ("state", s) if !matched && s == state => matched = true,
            ("code", c) if code.is_none() && hex_id(c) => code = Some(c),
            ("site", _) if from.is_none() => from = Some(field),
            _ => return None,
        }
    }
    let code = code.filter(|_| host && matched)?;
    Some(if site.returned(from) {
        Ok(code)
    } else {
        Err(failure::SITE)
    })
}

async fn callback(listener: TcpListener, state: &str, site: &Site) -> std::result::Result<String, &'static str> {
    let port = listener.local_addr().map_err(|_| failure::CALLBACK)?.port();
    loop {
        let (mut stream, _) = listener.accept().await.map_err(|_| failure::CALLBACK)?;
        let read = async {
            let mut buf = Vec::new();
            while buf.len() < 8192 {
                let mut chunk = [0; 1024];
                let n = stream.read(&mut chunk).await.ok()?;
                if n == 0 {
                    return None;
                }
                buf.extend_from_slice(&chunk[..n]);
                if buf.ends_with(b"\r\n\r\n") {
                    return callback_code(std::str::from_utf8(&buf).ok()?, port, state, site)
                        .map(|code| code.map(str::to_owned));
                }
            }
            None
        };
        if let Ok(Some(code)) = timeout(Duration::from_secs(2), read).await {
            let text = match code {
                Ok(_) => "Return to M*st to finish signing in. You may close this tab.",
                Err(_) => "M*st stopped this sign-in: this is not the site you chose there. You may close this tab.",
            };
            let head = "HTTP/1.1 200 OK\r\nConnection: close\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Type: text/plain\r\n\r\n";
            let _ = stream.write_all(format!("{head}{text}").as_bytes()).await;
            return code;
        }
    }
}

async fn event<S: AsyncRead + AsyncWrite + Unpin>(
    ws: &mut WebSocketStream<S>,
) -> std::result::Result<Value, Box<dyn std::error::Error + Send + Sync>> {
    loop {
        match ws.next().await.ok_or(FAILED)?? {
            Message::Text(t) => {
                let v: Value = serde_json::from_str(&t)?;
                if v["type"] != "status" {
                    return Ok(v);
                }
            }
            Message::Ping(_) => ws.flush().await?,
            Message::Pong(_) => (),
            _ => return Err(FAILED.into()),
        }
    }
}

// True when the gateway also takes GMCP from the client.
async fn authenticate<S: AsyncRead + AsyncWrite + Unpin>(
    ws: &mut WebSocketStream<S>,
    site: &Site,
    open: impl FnOnce(&str) -> bool + Send + 'static,
) -> std::result::Result<bool, &'static str> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.map_err(|_| failure::LOCAL)?;
    let state = random().map_err(|_| failure::LOCAL)?;
    let verifier = Zeroizing::new(random().map_err(|_| failure::LOCAL)?);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let begin = json!({"type":"desktop.begin","port":listener.local_addr().map_err(|_|failure::LOCAL)?.port(),"state":state,"challenge":challenge});
    ws.send(Message::text(begin.to_string()))
        .await
        .map_err(|_| failure::PENDING)?;
    let pending = event(ws).await.map_err(|_| failure::PENDING)?;
    let id = pending["id"].as_str().ok_or(failure::PENDING)?;
    if pending["echo"] != true || pending["type"] != "desktop.pending" || !hex_id(id) {
        return Err(failure::PENDING);
    }
    let page = site.page(id);
    let answer = async {
        tokio::select! {
            code=callback(listener,&state,site)=>code,
            _=event(ws)=>Err(failure::CALLBACK),
        }
    };
    let code = crate::bridge::browse(move || open(&page), answer)
        .await
        .ok_or(failure::OPEN)??;
    let redeem = json!({"type":"desktop.redeem","code":code,"verifier":verifier.as_str()});
    ws.send(Message::text(redeem.to_string()))
        .await
        .map_err(|_| failure::GAME)?;
    if event(ws).await.map_err(|_| failure::GAME)?["type"] != "desktop.accepted" {
        return Err(failure::GAME);
    }
    Ok(pending["gmcp"] == true)
}

// The complete UTF-8 input so far, as a message for the gateway.
fn input(text: &mut Vec<u8>) -> Result<Option<Message>> {
    let end = match std::str::from_utf8(text) {
        Ok(_) => text.len(),
        Err(e) if e.error_len().is_none() => e.valid_up_to(),
        Err(_) => return Err(FAILED.into()),
    };
    let data: Vec<u8> = text.drain(..end).collect();
    Ok(
        (end > 0)
            .then(|| Message::text(json!({"type":"input","data":std::str::from_utf8(&data).unwrap()}).to_string())),
    )
}

// The proxy owns Telnet. Strip negotiation and subnegotiations even across
// fragmented reads. Only ordinary UTF-8 input can travel to the game, and
// public GMCP when the gateway takes it.
async fn relay<S: AsyncRead + AsyncWrite + Unpin>(
    mut ws: WebSocketStream<S>,
    mut pipe: tokio::io::DuplexStream,
    gmcp: bool,
) -> Result<()> {
    pipe.write_all(b"\xff\xfb\xc9").await?;
    let mut telnet = Telnet::new();
    let mut text = Vec::new();
    let mut buf = [0; 8192];
    loop {
        tokio::select! {
            result=event(&mut ws)=>{
                let msg=result.map_err(|_|FAILED)?;
                match msg["type"].as_str(){
                    Some("desktop.echo")=>{
                        let hidden=msg["hidden"].as_bool().ok_or(FAILED)?;
                        pipe.write_all(if hidden { b"\xff\xfb\x01" } else { b"\xff\xfc\x01" }).await?;
                    }
                    Some("text")=>pipe.write_all(msg["data"].as_str().ok_or(FAILED)?.as_bytes()).await?,
                    Some("gmcp")=>{
                        let raw=msg["raw"].as_str().ok_or(FAILED)?;
                        if !public_gmcp(raw) {continue}
                        pipe.write_all(b"\xff\xfa\xc9").await?;
                        pipe.write_all(raw.as_bytes()).await?;
                        pipe.write_all(b"\xff\xf0").await?;
                    }
                    _=>break,
                }
            }
            n=pipe.read(&mut buf)=>{
                let n=n?;
                if n==0 {break}
                let mut events=Vec::new();
                if telnet.feed(&buf[..n], &mut events)!=n {break}
                for item in events {
                    match item {
                        Event::Data(data)=>text.extend(data),
                        Event::Gmcp(data) if gmcp=>{
                            let Ok(raw)=std::str::from_utf8(&data) else {continue};
                            if !public_gmcp(raw) {continue}
                            let typed=input(&mut text)?;
                            if let Some(typed)=typed {ws.send(typed).await?}
                            ws.send(Message::text(json!({"type":"gmcp","raw":raw}).to_string())).await?;
                        }
                        _=>{}
                    }
                }
                let typed=input(&mut text)?;
                if let Some(typed)=typed {ws.send(typed).await?}
            }
        }
    }
    Ok(())
}

// Unit tests hand out the results here and never reach the network.
#[cfg(test)]
thread_local! {
    pub static FAKE: std::cell::RefCell<Vec<std::result::Result<tokio::io::DuplexStream, &'static str>>> = Default::default();
}
#[cfg(test)]
pub async fn connect(_: &Site, _: Option<&Path>) -> Result<tokio::io::DuplexStream> {
    let next = FAKE.with_borrow_mut(|fake| (!fake.is_empty()).then(|| fake.remove(0)));
    match next {
        Some(result) => Ok(result?),
        None => std::future::pending().await,
    }
}

#[cfg(not(test))]
pub async fn connect(site: &Site, ca: Option<&Path>) -> Result<tokio::io::DuplexStream> {
    #[cfg(windows)]
    let chosen = if std::env::var_os("MUD_PICK_PASSKEY_BROWSER").is_some() {
        // Signing in again in the same window uses the same browser.
        static CHOSEN: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
        if CHOSEN.get().is_none() {
            let _ = CHOSEN.set(crate::browser::choose().ok_or(failure::PICK)?);
        }
        CHOSEN.get().cloned()
    } else {
        None
    };
    let login = async {
        let (host, port) = site.address();
        let name = ServerName::try_from(host).map_err(|_| failure::TLS)?.to_owned();
        let tcp = TcpStream::connect((host, port)).await.map_err(|_| failure::NETWORK)?;
        let tls = crate::transport::tls_connector(ca)
            .map_err(|_| failure::TLS)?
            .connect(name, tcp)
            .await
            .map_err(|_| failure::TLS)?;
        let config = tokio_tungstenite::tungstenite::protocol::WebSocketConfig::default()
            .max_message_size(Some(2 * 1024 * 1024))
            .max_frame_size(Some(2 * 1024 * 1024));
        let (mut ws, _) = tokio_tungstenite::client_async_with_config(site.socket(), tls, Some(config))
            .await
            .map_err(|_| failure::SOCKET)?;
        let gmcp = authenticate(&mut ws, site, move |url| {
            #[cfg(windows)]
            if let Some(path) = &chosen {
                return crate::browser::launch_selected(path, url).is_ok();
            }
            crate::bridge::open_browser(url)
        })
        .await?;
        Ok::<_, &'static str>((ws, gmcp))
    };
    let (ws, gmcp) = timeout(Duration::from_secs(100), login)
        .await
        .map_err(|_| failure::EXPIRED)??;
    let (client, pipe) = tokio::io::duplex(256 * 1024);
    tokio::spawn(async move {
        let _ = relay(ws, pipe, gmcp).await;
    });
    Ok(client)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio_tungstenite::tungstenite::protocol::Role;
    #[test]
    fn filters_sensitive_payloads_before_dispatch() {
        assert!(public_gmcp(r#"room {"short":"The secret garden"}"#));
        assert!(!public_gmcp(r#"Char.Login {}"#));
        assert!(!public_gmcp(
            r#"Char.Status {"info":[{"access\u0054oken":"x"}],"info":1}"#
        ));
        assert!(!public_gmcp("room {"));
    }

    #[test]
    fn only_verified_preset_is_eligible() {
        let valid = ["tsunami.thebigwave.net", "8023", "--tls", "--tsunami-passkey"];
        let options = |args: &[&str]| crate::parse(args.iter().map(std::ffi::OsString::from));
        assert!(options(&valid).unwrap().unwrap().passkey.is_some());
        assert!(options(&valid[..3]).unwrap().unwrap().passkey.is_none());
        for args in [
            &["other.invalid", "8023", "--tls", "--tsunami-passkey"][..],
            &["tsunami.thebigwave.net", "4000", "--tls", "--tsunami-passkey"],
            &["tsunami.thebigwave.net", "8023", "--tsunami-passkey"],
            &[
                "tsunami.thebigwave.net",
                "8023",
                "--tls",
                "--tsunami-passkey",
                "--tls-ca",
                "custom.pem",
            ],
            &[
                "tsunami.thebigwave.net",
                "8023",
                "--tls",
                "--tsunami-passkey",
                "--encoding",
                "latin1",
            ],
        ] {
            assert!(options(args).is_err())
        }
    }

    #[test]
    fn callback_binds_host_state_and_code() {
        let code = "f".repeat(64);
        let original = format!("GET /callback?state=abc&code={code} HTTP/1.1\r\nHost: 127.0.0.1:4567\r\n\r\n");
        let preset = Site::tsunami();
        assert_eq!(callback_code(&original, 4567, "abc", &preset), Some(Ok(code.as_str())));
        let chosen = Site::parse("https://sign.example/")
            .unwrap()
            .for_game("game.example", 4000);
        let named = |site: &str| original.replace(" HTTP", &format!("&site=https%3A%2F%2F{site}%2F HTTP"));
        assert_eq!(
            callback_code(&named("sign.example"), 4567, "abc", &chosen),
            Some(Ok(code.as_str()))
        );
        for other in [&original, &named("other.example")] {
            assert_eq!(callback_code(other, 4567, "abc", &chosen), Some(Err(failure::SITE)));
        }
        // Without the right state it is not an answer at all.
        assert_eq!(callback_code(&named("other.example"), 4567, "abd", &chosen), None);
        for bad in [
            original.replace("abc", "def"),
            original.replace("abc", "abc&state=abc"),
            original.replace("abc", "abc&code=0"),
            original.replace("4567", "4568"),
            original.replace("/callback", "/wrong"),
            original.replace("Host:", "Host: ignored\r\nHost:"),
            original.replace(&code, "short"),
            named("sign.example").replace(" HTTP", "&site=x HTTP"),
        ] {
            assert_eq!(callback_code(&bad, 4567, "abc", &chosen), None);
        }
    }

    #[tokio::test]
    async fn reject_before_opening_browser() {
        for invalid in [
            json!({"type":"desktop.pending","id":"1".repeat(64)}),
            json!({"type":"desktop.pending","id":"../url","echo":true}),
            json!({"type":"text","data":"Account password:"}),
            json!({"type":"desktop.accepted"}),
        ] {
            let (a, b) = tokio::io::duplex(16384);
            let mut client = WebSocketStream::from_raw_socket(a, Role::Client, None).await;
            let mut server = WebSocketStream::from_raw_socket(b, Role::Server, None).await;
            server.send(Message::text(invalid.to_string())).await.unwrap();
            assert_eq!(
                authenticate(&mut client, &Site::tsunami(), |_| panic!("unexpected browser launch")).await,
                Err(failure::PENDING)
            );
        }
    }

    #[tokio::test]
    async fn browser_failure_is_distinct_from_refusal_and_never_echoes_id() {
        let (a, b) = tokio::io::duplex(16384);
        let mut client = WebSocketStream::from_raw_socket(a, Role::Client, None).await;
        let mut server = WebSocketStream::from_raw_socket(b, Role::Server, None).await;
        let request = json!({"type":"desktop.pending","id":"7".repeat(64),"echo":true});
        server.send(Message::text(request.to_string())).await.unwrap();
        let reason = authenticate(&mut client, &Site::tsunami(), |_| false)
            .await
            .unwrap_err();
        assert_eq!(reason, failure::OPEN);
        assert!(!reason.contains("7777"));
    }

    #[tokio::test]
    async fn echo_masks_session_and_replay() {
        let (a, b) = tokio::io::duplex(16384);
        let client = WebSocketStream::from_raw_socket(a, Role::Client, None).await;
        let mut server = WebSocketStream::from_raw_socket(b, Role::Server, None).await;
        let (pipe, mut game) = tokio::io::duplex(16384);
        for msg in [
            json!({"type":"desktop.echo","hidden":true}),
            json!({"type":"text","data":"private-marker"}),
            json!({"type":"desktop.echo","hidden":false}),
            json!({"type":"gmcp","raw":r#"Char.Status {"items":[{"accessToken":"private-marker"}]}"#}),
            json!({"type":"gmcp","raw":r#"Char.Login {"name":"private-marker"}"#}),
            json!({"type":"gmcp","raw":r#"Mist.OIDC.Ticket {"value":"private-marker"}"#}),
            json!({"type":"gmcp","raw":r#"Char.Vitals {"hp":42}"#}),
            json!({"type":"text","data":"public"}),
            json!({"type":"disconnect"}),
        ] {
            server.send(Message::text(msg.to_string())).await.unwrap();
        }
        relay(client, pipe, false).await.unwrap();
        let mut data = Vec::new();
        game.read_to_end(&mut data).await.unwrap();
        let mut filter = crate::capture::privacy::Filter::default();
        let mut saved = Vec::new();
        let home = tempfile::tempdir().unwrap();
        let mut session = mud_client::Session::new("local", home.path()).unwrap();
        session.connect("localhost", 23);
        for (i, byte) in data.iter().enumerate() {
            session.receive(&[*byte]).unwrap();
            saved.extend(filter.feed(&[*byte], true));
            if i == 6 {
                assert!(session.remote_echo);
                session
                    .lua
                    .load(r#"tempAlias(".*",function() leaked = true end)"#)
                    .exec()
                    .unwrap();
                session.input("invisible-test").unwrap();
                assert!(!session.lua.load("return leaked == true").eval::<bool>().unwrap());
            }
        }
        assert!(!session.remote_echo);
        assert!(!String::from_utf8_lossy(&saved).contains("private-marker"));
        assert!(saved.ends_with(b"public"));
        session
            .lua
            .load(
                "assert(gmcp.Char.Vitals.hp == 42 and not gmcp.Char.Status and not gmcp.Char.Login and not gmcp.Mist)",
            )
            .exec()
            .unwrap();
    }

    // connect() spawns the relay, but this build replaces connect().
    fn spawnable<F: std::future::Future + Send + 'static>(relay: F) -> F {
        relay
    }

    #[tokio::test]
    async fn gateway_round_trip() {
        timeout(Duration::from_secs(5), async {
            let other = Site::parse("https://sign.example:8443/in").unwrap().for_game("game.example", 4000);
            let from = "&site=https%3A%2F%2Fsign.example%3A8443%2Fin%2F";
            for (accepted, gmcp, site, page, from) in [
                (true, true, Site::tsunami(), "https://client.thebigwave.net/desktop#", ""),
                (true, false, other.clone(), "https://sign.example:8443/in/desktop#", from),
                (false, true, other, "https://sign.example:8443/in/desktop#", from),
            ] {
                let (a, b) = tokio::io::duplex(16384);
                let mut client = WebSocketStream::from_raw_socket(a, Role::Client, None).await;
                let mut server = WebSocketStream::from_raw_socket(b, Role::Server, None).await;
                let id = "4".repeat(64);
                let (tx, rx) = tokio::sync::oneshot::channel();
                let service = async {
                    let begin = event(&mut server).await.unwrap();
                    assert_eq!(begin["type"], "desktop.begin");
                    let challenge = begin["challenge"].as_str().unwrap();
                    server
                        .send(Message::text(json!({"type":"status"}).to_string()))
                        .await
                        .unwrap();
                    server
                        .send(Message::text(
                            json!({"type":"desktop.pending","echo":true,"gmcp":gmcp,"id":id}).to_string(),
                        ))
                        .await
                        .unwrap();
                    assert_eq!(rx.await.unwrap(), format!("{page}{id}"));
                    let code = "5".repeat(64);
                    let port = begin["port"].as_u64().unwrap() as u16;
                    let state = begin["state"].as_str().unwrap();
                    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
                    let request =
                        format!("GET /callback?state={state}&code={code}{from} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n");
                    stream.write_all(request.as_bytes()).await.unwrap();
                    let redeem = event(&mut server).await.unwrap();
                    assert_eq!(redeem["type"], "desktop.redeem");
                    assert_eq!(redeem["code"], code);
                    assert_eq!(
                        challenge,
                        URL_SAFE_NO_PAD.encode(Sha256::digest(redeem["verifier"].as_str().unwrap().as_bytes()))
                    );
                    let reply = if accepted {
                        "desktop.accepted"
                    } else {
                        "desktop.refused"
                    };
                    server
                        .send(Message::text(json!({"type":reply}).to_string()))
                        .await
                        .unwrap();
                };
                // This browser runs until the sign-in has ended.
                let (ended, running) = std::sync::mpsc::channel::<()>();
                let open = move |page: &str| {
                    tx.send(page.to_owned()).unwrap();
                    running.recv_timeout(Duration::from_secs(4)) == Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
                };
                let (result, ()) = tokio::join!(authenticate(&mut client, &site, open), service);
                drop(ended);
                assert_eq!(result.ok(), accepted.then_some(gmcp));
                if !accepted {
                    continue;
                }
                let (pipe, mut game) = tokio::io::duplex(16384);
                let game_io = async {
                    for msg in [
                        json!({"type":"text","data":"Hello"}),
                        json!({"type":"gmcp","raw":"Char.Login private"}),
                        json!({"type":"gmcp","raw":"room {}"}),
                    ] {
                        server.send(Message::text(msg.to_string())).await.unwrap();
                    }
                    let expected = b"\xff\xfb\xc9Hello\xff\xfa\xc9room {}\xff\xf0";
                    let mut bytes = vec![0; expected.len()];
                    game.read_exact(&mut bytes).await.unwrap();
                    assert_eq!(bytes, expected);
                    game.write_all(b"\xff\xfd\xc9look\r\n\xff\xfa\xc9Map.Sync {}\xff\xf0\xff\xfa\xc9Char.Login {}\xff\xf0north\r\n")
                        .await
                        .unwrap();
                    if gmcp {
                        for expected in [
                            json!({"type":"input","data":"look\r\n"}),
                            json!({"type":"gmcp","raw":"Map.Sync {}"}),
                        ] {
                            assert_eq!(event(&mut server).await.unwrap(), expected);
                        }
                    }
                    let typed = if gmcp { "north\r\n" } else { "look\r\nnorth\r\n" };
                    assert_eq!(
                        event(&mut server).await.unwrap(),
                        json!({"type":"input","data":typed})
                    );
                    server.send(Message::text(r#"{"type":"disconnect"}"#)).await.unwrap();
                };
                let (result, ()) = tokio::join!(spawnable(relay(client, pipe, gmcp)), game_io);
                result.unwrap();
            }
        })
        .await
        .unwrap();
    }
}
