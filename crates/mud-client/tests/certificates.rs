//! Trusting one certificate for one game, against loopback TLS servers.
use std::fs;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use tempfile::TempDir;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::net::TcpListener;
use tokio::process::{Child, ChildStdout, Command};
use tokio::time::timeout;
use tokio_rustls::{
    rustls::{crypto::aws_lc_rs, pki_types::PrivatePkcs8KeyDer, version, ServerConfig, SupportedProtocolVersion},
    TlsAcceptor,
};

const LIMIT: Duration = Duration::from_secs(30);
const PIPE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const SCRIPT: &str = r#"
assert(io.open("started", "w")):close()
registerAnonymousEventHandler("sysConnectionEvent", function() send("my secret login", false) end)
"#;

struct Identity {
    der: Vec<u8>,
    pem: String,
    key: rcgen::KeyPair,
}

fn certificate(name: &str, expired: bool) -> Identity {
    let mut params = rcgen::CertificateParams::new(vec![name.into()]).unwrap();
    if expired {
        params.not_before = rcgen::date_time_ymd(2020, 1, 2);
        params.not_after = rcgen::date_time_ymd(2021, 3, 4);
    }
    let key = rcgen::KeyPair::generate().unwrap();
    let cert = params.self_signed(&key).unwrap();
    Identity {
        der: cert.der().to_vec(),
        pem: cert.pem(),
        key,
    }
}

/// `key` is normally the certificate's own.
fn server(certificate: &Identity, key: &rcgen::KeyPair) -> TlsAcceptor {
    server_with(certificate, key, &version::TLS13)
}

fn server_with(
    certificate: &Identity,
    key: &rcgen::KeyPair,
    version: &'static SupportedProtocolVersion,
) -> TlsAcceptor {
    let provider = aws_lc_rs::default_provider();
    let signer = provider
        .key_provider
        .load_private_key(PrivatePkcs8KeyDer::from(key.serialize_der()).into())
        .unwrap();
    let chain = tokio_rustls::rustls::sign::CertifiedKey::new(vec![certificate.der.clone().into()], signer);
    let config = ServerConfig::builder_with_provider(Arc::new(provider))
        .with_protocol_versions(&[version])
        .unwrap()
        .with_no_client_auth()
        .with_cert_resolver(Arc::new(tokio_rustls::rustls::sign::SingleCertAndKey::from(chain)));
    TlsAcceptor::from(Arc::new(config))
}

struct Game {
    child: Child,
    output: Lines<BufReader<ChildStdout>>,
}

fn open(home: &TempDir, host: &str, listener: &TcpListener, launcher: bool, args: &[&str]) -> Game {
    let _ = fs::remove_file(home.path().join("started"));
    fs::create_dir_all(home.path().join("profile")).unwrap();
    fs::write(home.path().join("init.lua"), SCRIPT).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_mist-client"));
    command
        .current_dir(home.path())
        .env("MIST_SSH_CONFIG_DIR", home.path().join("config"))
        .env_remove("MUD_PROFILE_PIPE")
        .args([host, &listener.local_addr().unwrap().port().to_string()])
        .args(["--tls", "--home", "profile", "--script", "init.lua"])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if launcher {
        let window = "b".repeat(64);
        command
            .arg("--web")
            .env("MUD_PROFILE_PIPE", PIPE)
            .env("MUD_DESKTOP_RESIZE_KEY", window);
    }
    let mut child = command.spawn().unwrap();
    let output = BufReader::new(child.stdout.take().unwrap()).lines();
    Game { child, output }
}

impl Game {
    async fn packet(&mut self) -> serde_json::Value {
        timeout(LIMIT, async {
            loop {
                let line = self.output.next_line().await.unwrap().expect("a request");
                if let Some(packet) = line.strip_prefix(PIPE) {
                    break serde_json::from_str(packet).unwrap();
                }
            }
        })
        .await
        .unwrap()
    }
    async fn answer(&mut self, id: &serde_json::Value, answer: Option<&str>) {
        let reply = serde_json::json!({"id": id, "answer": answer});
        let stdin = self.child.stdin.as_mut().unwrap();
        stdin.write_all(format!("{reply}\n").as_bytes()).await.unwrap();
    }
    /// Waits until the game window shows `text` and returns what it shows.
    async fn window(&mut self, text: &str) -> String {
        let mut lines = BufReader::new(self.child.stderr.take().unwrap()).lines();
        timeout(LIMIT, async {
            let console = loop {
                let line = lines.next_line().await.unwrap().expect("a console");
                if let Some(console) = line.strip_prefix("Console: ") {
                    break console.to_owned();
                }
            };
            let (base, token) = console.split_once('#').unwrap();
            let client = reqwest::Client::builder().no_proxy().build().unwrap();
            loop {
                let state = client.get(format!("{base}state")).bearer_auth(token);
                let state = state.send().await.unwrap().text().await.unwrap();
                if state.contains(text) {
                    break state;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap()
    }
    async fn finish(self) -> (bool, String) {
        let result = timeout(LIMIT, self.child.wait_with_output()).await.unwrap().unwrap();
        (result.status.success(), String::from_utf8(result.stderr).unwrap())
    }
}

/// The handshake must fail, and no application data may arrive.
async fn refused(listener: &TcpListener, server: &TlsAcceptor) {
    let (socket, _) = timeout(LIMIT, listener.accept()).await.unwrap().unwrap();
    if let Ok(mut tls) = timeout(LIMIT, server.accept(socket)).await.unwrap() {
        let mut sent = vec![];
        let closed = timeout(LIMIT / 6, tls.read_to_end(&mut sent)).await;
        assert!(closed.is_ok(), "the client accepted the certificate");
        assert!(sent.is_empty(), "data was sent before trust was settled");
    }
}

async fn accepted(listener: &TcpListener, server: &TlsAcceptor) {
    let (socket, _) = timeout(LIMIT, listener.accept()).await.unwrap().unwrap();
    let mut tls = timeout(LIMIT, server.accept(socket)).await.unwrap().unwrap();
    let mut line = [0; 17];
    timeout(LIMIT, tls.read_exact(&mut line)).await.unwrap().unwrap();
    assert_eq!(&line, b"my secret login\r\n");
    tls.shutdown().await.unwrap();
}

fn list(home: &TempDir) -> std::path::PathBuf {
    home.path().join("config/mist/ssh/trusted_certificates")
}

fn colons(der: &[u8]) -> String {
    use sha2::Digest;
    let pairs: Vec<_> = sha2::Sha256::digest(der).iter().map(|b| format!("{b:02X}")).collect();
    pairs.join(":")
}

async fn trust(home: &TempDir, listener: &TcpListener, server: &TlsAcceptor) {
    let mut game = open(home, "127.0.0.1", listener, true, &[]);
    refused(listener, server).await;
    let ask = game.packet().await;
    game.answer(&ask["Ssh"]["id"], Some("trust")).await;
    accepted(listener, server).await;
    let _ = game.child.kill().await;
}

#[tokio::test]
async fn the_player_sees_why_and_decides_before_anything_is_sent() {
    let home = TempDir::new().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let old = certificate("other.example", true);
    let tls = server(&old, &old.key);
    for answer in [None, Some("yes"), Some("trust")] {
        let mut game = open(&home, "127.0.0.1", &listener, true, &[]);
        refused(&listener, &tls).await;
        let ask = game.packet().await;
        let ask = &ask["Ssh"];
        assert_eq!(ask["address"], format!("127.0.0.1:{port}"));
        assert_eq!(ask["fingerprint"], colons(&old.der));
        assert_eq!(
            ask["certificate"]["dates"],
            serde_json::json!(["2020-01-02", "2021-03-04"])
        );
        let reasons = ask["certificate"]["reasons"].to_string();
        for reason in ["self-signed", "different address", "expired"] {
            assert!(reasons.contains(reason), "{reasons}");
        }
        assert!(!home.path().join("started").exists(), "scripts ran before the answer");
        assert!(!list(&home).exists());
        game.answer(&ask["id"], answer).await;
        if answer == Some("trust") {
            accepted(&listener, &tls).await;
            assert_eq!(game.packet().await, "SshFinished", "scripts must not be able to ask");
            assert!(list(&home).exists());
            let _ = game.child.kill().await;
        } else {
            let (success, error) = game.finish().await;
            assert!(!success && error.contains("Certificate not trusted"), "{error}");
            assert!(!home.path().join("started").exists());
        }
    }
}

#[tokio::test]
async fn an_approval_is_for_the_certificate_that_was_shown() {
    let home = TempDir::new().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let shown = certificate("127.0.0.1", false);
    let other = certificate("127.0.0.1", false);
    let mut game = open(&home, "127.0.0.1", &listener, true, &[]);
    refused(&listener, &server(&shown, &shown.key)).await;
    let ask = game.packet().await;
    game.answer(&ask["Ssh"]["id"], Some("trust")).await;
    refused(&listener, &server(&other, &other.key)).await;
    assert!(game
        .window("could not be confirmed")
        .await
        .contains(&colons(&other.der)));
    assert!(!list(&home).exists());
    let _ = game.child.kill().await;
}

#[tokio::test]
async fn a_trusted_certificate_is_for_that_certificate_and_address_only() {
    let home = TempDir::new().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let first = certificate("127.0.0.1", false);
    let tls = server(&first, &first.key);
    trust(&home, &listener, &tls).await;

    let game = open(&home, "127.0.0.1", &listener, false, &[]);
    accepted(&listener, &tls).await;
    assert!(game.finish().await.0);

    // The certificate is public. Without its key it proves nothing.
    for version in [&version::TLS12, &version::TLS13] {
        let thief = server_with(&first, &rcgen::KeyPair::generate().unwrap(), version);
        let game = open(&home, "127.0.0.1", &listener, false, &[]);
        refused(&listener, &thief).await;
        assert!(!game.finish().await.0);
        let owner = server_with(&first, &first.key, version);
        let game = open(&home, "127.0.0.1", &listener, false, &[]);
        accepted(&listener, &owner).await;
        assert!(game.finish().await.0);
    }

    let elsewhere = TcpListener::bind("127.0.0.1:0").await.unwrap();
    for (host, listener) in [("127.0.0.1", &elsewhere), ("localhost", &listener)] {
        let game = open(&home, host, listener, false, &[]);
        refused(listener, &tls).await;
        let (success, error) = game.finish().await;
        assert!(!success && error.contains("could not be confirmed"), "{error}");
    }

    // A different certificate: no question, a warning, and the old one stays.
    let second = certificate("127.0.0.1", false);
    let changed = server(&second, &second.key);
    let before = fs::read(list(&home)).unwrap();
    let mut game = open(&home, "127.0.0.1", &listener, true, &[]);
    refused(&listener, &changed).await;
    assert_eq!(game.packet().await, "SshFinished");
    let shown = game.window("has changed").await;
    assert!(shown.contains(&colons(&second.der)), "{shown}");
    let _ = game.child.kill().await;
    assert_eq!(fs::read(list(&home)).unwrap(), before);

    // The same certificate from a known issuer is simply accepted.
    fs::write(home.path().join("ca.pem"), &second.pem).unwrap();
    let game = open(&home, "127.0.0.1", &listener, false, &["--tls-ca", "ca.pem"]);
    accepted(&listener, &changed).await;
    assert!(game.finish().await.0);

    let manage = |args: Vec<String>| {
        std::process::Command::new(env!("CARGO_BIN_EXE_mist-client"))
            .env("MIST_SSH_CONFIG_DIR", home.path().join("config"))
            .args(args)
            .output()
            .unwrap()
    };
    let shown = manage(vec!["--trusted-certificates".into()]);
    let expected = format!("127.0.0.1:{port} {}\n", colons(&first.der));
    assert_eq!(String::from_utf8(shown.stdout).unwrap(), expected);
    let forget = vec!["--forget-certificate".into(), "127.0.0.1".into(), port.to_string()];
    assert!(manage(forget.clone()).status.success());
    assert!(!manage(forget).status.success());
    let game = open(&home, "127.0.0.1", &listener, false, &[]);
    refused(&listener, &tls).await;
    assert!(!game.finish().await.0);
}
