//! Signs in through a disposable loopback gateway with the compiled client.
//! A stand-in for xdg-open writes down the page instead of opening it.
#![cfg(target_os = "linux")]
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Output, Stdio};
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};
use tokio_rustls::{
    rustls::{crypto::aws_lc_rs, pki_types::PrivatePkcs8KeyDer, ServerConfig},
    server::TlsStream,
    TlsAcceptor,
};
use tokio_tungstenite::{
    tungstenite::{
        handshake::server::{ErrorResponse, Request, Response},
        Message,
    },
    WebSocketStream,
};

struct Gateway {
    home: TempDir,
    listener: TcpListener,
    tls: TlsAcceptor,
}

impl Gateway {
    async fn new() -> Self {
        let home = TempDir::new().unwrap();
        fs::create_dir(home.path().join("profile")).unwrap();
        let open = home.path().join("xdg-open");
        fs::write(&open, "#!/bin/sh\nprintf %s \"$1\" > page.new && mv page.new page\n").unwrap();
        fs::set_permissions(&open, fs::Permissions::from_mode(0o700)).unwrap();
        let pair = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
        fs::write(home.path().join("ca.pem"), pair.cert.pem()).unwrap();
        let config = ServerConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![pair.cert.der().clone()],
                PrivatePkcs8KeyDer::from(pair.signing_key.serialize_der()).into(),
            )
            .unwrap();
        Self {
            home,
            listener: TcpListener::bind("127.0.0.1:0").await.unwrap(),
            tls: TlsAcceptor::from(Arc::new(config)),
        }
    }

    /// The game's own address does not exist, so reaching for it would fail.
    fn client(&self, more: &[&str]) -> JoinHandle<Output> {
        let port = self.listener.local_addr().unwrap().port();
        let mut command = Command::new(env!("CARGO_BIN_EXE_mist-client"));
        command
            .current_dir(self.home.path())
            .env("PATH", format!("{}:/usr/bin:/bin", self.home.path().display()))
            .env_remove("MUD_PORTABLE_DATA")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .args(["game.invalid", "4000", "--tls", "--home", "profile", "--passkey"])
            .arg(format!("https://localhost:{port}/play"))
            .args(more);
        tokio::task::spawn_blocking(move || {
            let mut child = command.spawn().unwrap();
            // Open until the client ends by itself.
            let _typing = child.stdin.take();
            child.wait_with_output().unwrap()
        })
    }

    // The callback's error type is large and not ours.
    #[allow(clippy::result_large_err)]
    async fn accept(&self, refuse: bool) -> Option<WebSocketStream<TlsStream<TcpStream>>> {
        let (socket, _) = self.listener.accept().await.unwrap();
        let tls = self.tls.accept(socket).await.ok()?;
        let port = self.listener.local_addr().unwrap().port();
        let check = |request: &Request, response: Response| {
            assert_eq!(request.uri(), "/play/?host=game.invalid&port=4000");
            assert_eq!(request.headers()["host"], format!("localhost:{port}"));
            assert!(!request.headers().contains_key("origin"));
            if refuse {
                let mut refusal = ErrorResponse::new(Some("private-marker".into()));
                *refusal.status_mut() = tokio_tungstenite::tungstenite::http::StatusCode::FORBIDDEN;
                return Err(refusal);
            }
            Ok(response)
        };
        tokio_tungstenite::accept_hdr_async(tls, check).await.ok()
    }
}

async fn receive(ws: &mut WebSocketStream<TlsStream<TcpStream>>) -> Value {
    let text = ws.next().await.unwrap().unwrap().into_text().unwrap();
    serde_json::from_str(&text).unwrap()
}

async fn send(ws: &mut WebSocketStream<TlsStream<TcpStream>>, value: Value) {
    ws.send(Message::text(value.to_string())).await.unwrap();
}

#[tokio::test]
async fn signs_in_at_the_chosen_site() {
    let gateway = Gateway::new().await;
    let work = async {
        // A dropped game must not open the browser again, even with --reconnect.
        let client = gateway.client(&["--tls-ca", "ca.pem", "--reconnect"]);
        let mut ws = gateway.accept(false).await.unwrap();
        let begin = receive(&mut ws).await;
        assert_eq!(begin["type"], "desktop.begin");
        let id = "4".repeat(64);
        send(
            &mut ws,
            json!({"type":"desktop.pending","id":id,"echo":true,"gmcp":true}),
        )
        .await;
        let page = gateway.home.path().join("page");
        while !page.exists() {
            sleep(Duration::from_millis(20)).await;
        }
        let site = gateway.listener.local_addr().unwrap().port();
        assert_eq!(
            fs::read_to_string(page).unwrap(),
            format!("https://localhost:{site}/play/desktop#{id}")
        );
        let (port, state) = (begin["port"].as_u64().unwrap(), begin["state"].as_str().unwrap());
        let code = "5".repeat(64);
        let mut browser = TcpStream::connect(("127.0.0.1", port as u16)).await.unwrap();
        let request = format!("GET /callback?state={state}&code={code}&site=https%3A%2F%2Flocalhost%3A{site}%2Fplay%2F HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n");
        browser.write_all(request.as_bytes()).await.unwrap();
        let mut answer = String::new();
        browser.read_to_string(&mut answer).await.unwrap();
        assert!(answer.starts_with("HTTP/1.1 200 OK"), "{answer}");
        assert_eq!(receive(&mut ws).await["code"], code);
        send(&mut ws, json!({"type":"desktop.accepted"})).await;
        send(&mut ws, json!({"type":"text","data":"Welcome back.\r\n"})).await;
        send(&mut ws, json!({"type":"disconnect"})).await;
        client.await.unwrap()
    };
    let output = timeout(Duration::from_secs(60), work).await.unwrap();
    let shown = String::from_utf8_lossy(&output.stdout);
    assert!(shown.contains("Welcome back."), "{output:?}");
}

#[tokio::test]
async fn a_failed_sign_in_says_which_step_failed_and_opens_nothing() {
    let gateway = Gateway::new().await;
    let ca = &["--tls-ca", "ca.pem"][..];
    for (args, refuse, reason) in [
        (&[][..], false, "could not be verified"),
        (ca, true, "the site refused the connection"),
        (ca, false, "did not issue a valid sign-in request"),
    ] {
        let work = async {
            let client = gateway.client(args);
            // A gateway that hangs up in place of desktop.pending.
            drop(gateway.accept(refuse).await);
            client.await.unwrap()
        };
        let output = timeout(Duration::from_secs(60), work).await.unwrap();
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success() && errors.contains(reason), "{errors}");
        assert!(
            !errors.contains("localhost") && !errors.contains("private-marker"),
            "{errors}"
        );
    }
    assert!(!gateway.home.path().join("page").exists());
}
