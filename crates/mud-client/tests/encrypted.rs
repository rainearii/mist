//! Exercise the compiled client against disposable loopback TLS and SSH servers.
use std::fs;
use std::process::{Command, Output};
use std::sync::Arc;
use std::time::Duration;

use russh::keys::{ssh_key::private::Ed25519Keypair, PrivateKey};
use russh::{server, Channel, ChannelId};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::time::timeout;
use tokio_rustls::{
    rustls::{crypto::aws_lc_rs, pki_types::PrivatePkcs8KeyDer, ServerConfig},
    TlsAcceptor,
};

const STARTUP: Duration = Duration::from_secs(30);

const SCRIPT: &str = r#"
registerAnonymousEventHandler("sysConnectionEvent", function()
    local transport, secure, channel = getConnectionTransport()
    assert(secure)
    send(transport .. "-" .. channel, false)
end)
registerAnonymousEventHandler("sysDisconnectionEvent", function()
    local transport, secure = getConnectionTransport()
    assert(transport == "none" and not secure)
    echo("closed\n")
end)
"#;

async fn launch(
    listener: &TcpListener,
    home: &TempDir,
    args: &[&str],
) -> (tokio::net::TcpStream, tokio::task::JoinHandle<Output>) {
    fs::write(home.path().join("init.lua"), SCRIPT).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_mist-client"));
    command
        .current_dir(home.path())
        .env("MIST_SSH_CONFIG_DIR", home.path().join("config"))
        .env("SSH_AUTH_SOCK", home.path().join("agent.sock"))
        .arg("127.0.0.1")
        .arg(listener.local_addr().unwrap().port().to_string())
        .args(["--home", "profile", "--script", "init.lua"])
        .args(args);
    let child = tokio::task::spawn_blocking(move || command.output().unwrap());
    let (socket, _) = timeout(STARTUP, listener.accept()).await.unwrap().unwrap();
    (socket, child)
}

#[tokio::test]
async fn tls_checks_trust_and_name_before_running_scripts() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let home = TempDir::new().unwrap();
    fs::create_dir(home.path().join("profile")).unwrap();
    for (name, trust, success) in [
        ("127.0.0.1", true, true),
        ("localhost", true, false),
        ("127.0.0.1", false, false),
    ] {
        let pair = rcgen::generate_simple_self_signed(vec![name.into()]).unwrap();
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
        let acceptor = TlsAcceptor::from(Arc::new(config));
        let args: &[&str] = if trust {
            &["--tls", "--tls-ca", "ca.pem"]
        } else {
            &["--tls"]
        };
        let (socket, child) = launch(&listener, &home, args).await;
        let handshake = timeout(Duration::from_secs(5), acceptor.accept(socket)).await.unwrap();
        if success {
            let mut tls = handshake.unwrap();
            let mut line = [0; 6];
            tls.read_exact(&mut line).await.unwrap();
            assert_eq!(&line, b"tls-\r\n");
            tls.write_all(b"encrypted\r\n").await.unwrap();
            tls.shutdown().await.unwrap();
        } else {
            assert!(handshake.is_err());
        }
        let result = child.await.unwrap();
        assert_eq!(result.status.success(), success, "{result:?}");
        if success {
            assert_eq!(result.stdout, b"encrypted\nclosed\n");
        } else {
            assert!(result.stdout.is_empty());
        }
    }
}

// Deterministic test keys for this fixture only.
fn key(n: u8) -> PrivateKey {
    Ed25519Keypair::from_seed(&[n; 32]).into()
}

struct Gateway;

impl server::Handler for Gateway {
    type Error = russh::Error;
    async fn auth_publickey(
        &mut self,
        user: &str,
        verified: server::VerifiedPublicKey<'_>,
    ) -> Result<server::Auth, Self::Error> {
        assert_eq!(user, "guest");
        assert_eq!(verified.public_key.key_data(), key(1).public_key().key_data());
        Ok(server::Auth::Accept)
    }
    async fn channel_open_session(
        &mut self,
        _: Channel<server::Msg>,
        reply: server::ChannelOpenHandle,
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }
    async fn shell_request(&mut self, id: ChannelId, session: &mut server::Session) -> Result<(), Self::Error> {
        session.channel_success(id)
    }
    async fn subsystem_request(
        &mut self,
        id: ChannelId,
        name: &str,
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        if name == "telnet@thebigwave.net" {
            session.channel_success(id)
        } else {
            session.channel_failure(id)?;
            session.eof(id)?;
            session.close(id)
        }
    }
    async fn data(&mut self, id: ChannelId, bytes: &[u8], session: &mut server::Session) -> Result<(), Self::Error> {
        session.data(id, bytes.to_vec())?;
        session.eof(id)?;
        session.close(id)
    }
}

#[tokio::test]
async fn ssh_rejects_unknown_and_changed_keys_and_reports_the_actual_channel() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let home = TempDir::new().unwrap();
    fs::create_dir(home.path().join("profile")).unwrap();
    fs::write(
        home.path().join("identity"),
        key(1).to_openssh(Default::default()).unwrap().as_bytes(),
    )
    .unwrap();
    for (host, extra, expected) in [
        (2, &[][..], "unknown SSH host"),
        (2, &["--accept-new"][..], "ssh-shell"),
        (2, &["--subsystem", "telnet@thebigwave.net"][..], "ssh-subsystem"),
        (2, &["--subsystem", "refused"][..], "ssh-shell"),
        (3, &["--accept-new"][..], "SSH host key changed"),
        (2, &[][..], "ssh-shell"),
    ] {
        let config = server::Config {
            keys: vec![key(host)],
            ..Default::default()
        };
        let mut args = vec!["--ssh", "guest", "--identity", "identity"];
        args.extend_from_slice(extra);
        let (socket, child) = launch(&listener, &home, &args).await;
        let task = tokio::spawn(async move {
            if let Ok(session) = server::run_stream(Arc::new(config), socket, Gateway).await {
                let _ = session.await;
            }
        });
        let result = timeout(STARTUP, child).await.unwrap().unwrap();
        task.abort();
        if expected.starts_with("ssh-") {
            assert!(result.status.success(), "{result:?}");
            let shown = String::from_utf8_lossy(&result.stdout);
            if extra.contains(&"refused") {
                assert!(
                    shown.contains("The game refused the SSH subsystem refused."),
                    "{result:?}"
                );
                assert!(shown.ends_with(&format!("{expected}\nclosed\n")), "{result:?}");
            } else {
                assert_eq!(shown, format!("{expected}\nclosed\n"), "{result:?}");
            }
        } else {
            assert!(!result.status.success() && result.stdout.is_empty(), "{result:?}");
            assert!(String::from_utf8_lossy(&result.stderr).contains(expected), "{result:?}");
        }
    }
}

#[cfg(unix)]
#[tokio::test]
async fn ssh_authenticates_with_a_disposable_agent() {
    use futures_util::{stream::poll_fn, FutureExt};
    use russh::keys::agent::{client::AgentClient, server::serve};
    use tokio::net::UnixListener;

    let home = TempDir::new().unwrap();
    fs::create_dir(home.path().join("profile")).unwrap();
    let path = home.path().join("agent.sock");
    let local = UnixListener::bind(&path).unwrap();
    let sockets = poll_fn(move |cx| local.poll_accept(cx).map(|next| Some(next.map(|(stream, _)| stream))));
    let agent = tokio::spawn(serve(sockets, ()).map(|result| result.unwrap()));
    AgentClient::connect_uds(path)
        .await
        .unwrap()
        .add_identity(&key(1), &[])
        .await
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (socket, child) = launch(&listener, &home, &["--ssh", "guest", "--accept-new"]).await;
    let config = server::Config {
        keys: vec![key(2)],
        ..Default::default()
    };
    let ssh = server::run_stream(Arc::new(config), socket, Gateway).await.unwrap();
    let result = timeout(STARTUP, child).await.unwrap().unwrap();
    assert!(result.status.success(), "{result:?}");
    assert_eq!(result.stdout, b"ssh-shell\nclosed\n");
    drop(ssh);
    agent.abort();
}

#[tokio::test]
async fn desktop_ssh_prompts_verify_host_before_unlocking_identity() {
    use russh::keys::ssh_key::{Cipher, HashAlg, Kdf};
    use std::process::Stdio;
    use tokio::io::{AsyncBufReadExt, BufReader};
    let home = TempDir::new().unwrap();
    fs::create_dir(home.path().join("profile")).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let phrase = "test only unlock";
    let encrypted = key(1)
        .encrypt_with(
            Cipher::Aes256Ctr,
            Kdf::Bcrypt {
                salt: vec![1; 16],
                rounds: 2,
            },
            123,
            phrase,
        )
        .unwrap();
    fs::write(
        home.path().join("identity"),
        encrypted.to_openssh(Default::default()).unwrap().as_bytes(),
    )
    .unwrap();
    fs::write(
        home.path().join("started.lua"),
        r#"assert(io.open("started","w")):close()"#,
    )
    .unwrap();
    let prefix = "a".repeat(64);
    let window = "b".repeat(64);
    for (host, trust) in [(2, false), (2, true), (3, false)] {
        let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_mist-client"))
            .current_dir(home.path())
            .env("MIST_SSH_CONFIG_DIR", home.path().join("config"))
            .env("MUD_PROFILE_PIPE", &prefix)
            .env("MUD_DESKTOP_RESIZE_KEY", &window)
            .arg("127.0.0.1")
            .arg(listener.local_addr().unwrap().port().to_string())
            .args([
                "--web",
                "--home",
                "profile",
                "--ssh",
                "guest",
                "--identity",
                "identity",
                "--script",
                "started.lua",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let (socket, _) = timeout(Duration::from_secs(15), listener.accept())
            .await
            .unwrap()
            .unwrap();
        let config = server::Config {
            keys: vec![key(host)],
            ..Default::default()
        };
        let task = tokio::spawn(async move {
            if let Ok(session) = server::run_stream(Arc::new(config), socket, Gateway).await {
                let _ = session.await;
            }
        });
        let mut output = BufReader::new(child.stdout.take().unwrap()).lines();
        if host == 2 {
            for answer in [if trust { Some("trust") } else { None }, Some(phrase)] {
                let line = timeout(Duration::from_secs(15), async {
                    loop {
                        let line = output.next_line().await.unwrap().unwrap();
                        if let Some(payload) = line.strip_prefix(&prefix) {
                            break serde_json::from_str::<serde_json::Value>(payload).unwrap();
                        }
                    }
                })
                .await
                .unwrap();
                assert!(!home.path().join("started").exists());
                let request = &line["Ssh"];
                if answer == Some(phrase) {
                    assert!(request["fingerprint"].is_null());
                } else {
                    assert_eq!(
                        request["fingerprint"],
                        key(host).public_key().fingerprint(HashAlg::Sha256).to_string()
                    );
                }
                let reply = serde_json::json!({"id":request["id"],"answer":answer});
                child
                    .stdin
                    .as_mut()
                    .unwrap()
                    .write_all(format!("{reply}\n").as_bytes())
                    .await
                    .unwrap();
                if !trust {
                    break;
                }
            }
        }
        let mut diagnostics = BufReader::new(child.stderr.take().unwrap()).lines();
        let mut ready = false;
        let status = timeout(Duration::from_secs(15), async {
            while let Some(line) = diagnostics.next_line().await.unwrap() {
                assert!(!line.contains(phrase));
                ready |= line == format!("MudReady: {window}");
                if line.contains(if trust {
                    "Console: "
                } else if host == 3 {
                    "SSH host key changed"
                } else {
                    "SSH connection cancelled"
                }) {
                    return line;
                }
            }
            panic!("Missing expected SSH status");
        })
        .await
        .unwrap();
        assert_eq!(
            home.path().join("config/mist/ssh/known_hosts").exists(),
            trust || host == 3
        );
        assert_eq!(home.path().join("started").exists(), trust);
        assert_eq!(
            ready, trust,
            "the window may open only after sign-in, before the console"
        );
        if trust {
            // The server ends the session. The window stays and can redial
            // without a second passphrase question.
            let url = status.strip_prefix("Console: ").unwrap();
            let (base, token) = url.split_once('#').unwrap();
            let client = reqwest::Client::builder().no_proxy().build().unwrap();
            post_input(&client, base, token, r#"{"type":"send","text":"bye","secret":false}"#).await;
            timeout(STARTUP, wait_for_idle(&client, base, token, 0)).await.unwrap();
            assert!(child.try_wait().unwrap().is_none());
            post_input(
                &client,
                base,
                token,
                r#"{"type":"send","text":"/reconnect","secret":false}"#,
            )
            .await;
            let (socket, _) = timeout(STARTUP, listener.accept()).await.unwrap().unwrap();
            let config = server::Config {
                keys: vec![key(host)],
                ..Default::default()
            };
            let again = tokio::spawn(async move {
                if let Ok(session) = server::run_stream(Arc::new(config), socket, Gateway).await {
                    let _ = session.await;
                }
            });
            timeout(STARTUP, async {
                while state(&client, base, token).await["connected"] != true {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            })
            .await
            .unwrap();
            post_input(&client, base, token, r#"{"type":"quit"}"#).await;
            assert!(timeout(STARTUP, child.wait()).await.unwrap().unwrap().success());
            while let Some(line) = output.next_line().await.unwrap() {
                assert!(!line.contains("\"Ssh\":"), "asked again: {line}");
            }
            again.abort();
            fs::remove_file(home.path().join("started")).unwrap();
        }
        let _ = child.kill().await;
        task.abort();
    }
}

fn handshake_child(listener: &TcpListener, home: &TempDir, args: &[&str]) -> tokio::process::Child {
    use std::process::Stdio;
    tokio::process::Command::new(env!("CARGO_BIN_EXE_mist-client"))
        .current_dir(home.path())
        .env("MIST_SSH_CONFIG_DIR", home.path().join("config"))
        .env("SSH_AUTH_SOCK", home.path().join("agent.sock"))
        .env_remove("MUD_PROFILE_PIPE")
        .arg("127.0.0.1")
        .arg(listener.local_addr().unwrap().port().to_string())
        .arg("--home")
        .arg(home.path().join("profile"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap()
}

async fn client_hello(listener: &TcpListener) -> tokio::net::TcpStream {
    let (mut socket, _) = listener.accept().await.unwrap();
    let mut header = [0; 5];
    socket.read_exact(&mut header).await.unwrap();
    assert_eq!(header[0], 22);
    let mut body = vec![0; u16::from_be_bytes([header[3], header[4]]) as usize];
    socket.read_exact(&mut body).await.unwrap();
    assert_eq!(body.first(), Some(&1));
    socket
}

async fn state(client: &reqwest::Client, base: &str, token: &str) -> serde_json::Value {
    let response = client
        .get(format!("{base}state"))
        .bearer_auth(token)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    serde_json::from_str(&response.text().await.unwrap()).unwrap()
}

async fn post_input(client: &reqwest::Client, base: &str, token: &str, body: &str) {
    let reply = client
        .post(format!("{base}input"))
        .bearer_auth(token)
        .header("content-type", "application/json")
        .body(body.to_owned())
        .send()
        .await
        .unwrap();
    assert_eq!(reply.status(), 204);
}

async fn wait_for_idle(client: &reqwest::Client, base: &str, token: &str, failures: usize) {
    loop {
        let state = state(client, base, token).await;
        let lines = state["lines"].to_string();
        if state["startupIdle"]["canDial"] == true && lines.matches("TLS handshake failed").count() == failures {
            assert_eq!(state["connected"], false);
            assert!(!lines.contains("UNTRUSTED"));
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn a_window_keeps_the_last_text_when_the_server_ends_the_session() {
    use tokio::io::{AsyncBufReadExt, BufReader};

    // A clean close and a lost connection.
    for reset in [false, true] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let home = TempDir::new().unwrap();
        fs::create_dir(home.path().join("profile")).unwrap();
        fs::write(
            home.path().join("exit.lua"),
            r#"registerAnonymousEventHandler("sysExitEvent", function()
                assert(io.open(getMudletHomeDir().."/saved", "w")):close()
            end)"#,
        )
        .unwrap();
        let mut child = handshake_child(&listener, &home, &["--web", "--no-browser", "--script", "exit.lua"]);
        timeout(STARTUP, async {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut stderr = BufReader::new(child.stderr.take().unwrap()).lines();
            let url = loop {
                let line = stderr.next_line().await.unwrap().expect("console did not start");
                if let Some(url) = line.strip_prefix("Console: ") {
                    break url.to_owned();
                }
            };
            let (base, token) = url.split_once('#').unwrap();
            let client = reqwest::Client::builder().no_proxy().build().unwrap();
            socket.write_all(b"The gate is closed to you.\r\n").await.unwrap();
            while !state(&client, base, token).await["lines"]
                .to_string()
                .contains("The gate")
            {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            if reset {
                socket.set_zero_linger().unwrap();
            }
            drop(socket);
            wait_for_idle(&client, base, token, 0).await;
            let lines = state(&client, base, token).await["lines"].to_string();
            assert!(lines.contains("The gate is closed to you."));
            assert!(
                lines.contains("Disconnected. Type /reconnect or press Alt+R to try again."),
                "{lines}"
            );
            assert_eq!(lines.contains("Connection lost: "), reset, "{lines}");
            assert!(child.try_wait().unwrap().is_none());
            post_input(
                &client,
                base,
                token,
                r#"{"type":"send","text":"/reconnect","secret":false}"#,
            )
            .await;
            let _again = listener.accept().await.unwrap();
            post_input(&client, base, token, r#"{"type":"quit"}"#).await;
            assert!(child.wait().await.unwrap().success());
            assert!(home.path().join("profile/saved").exists());
        })
        .await
        .unwrap();
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ending {
    /// The player sends a line, and the game closes the connection.
    Quit,
    /// The game closes it on its own, as for a restart.
    Restart,
    /// It does so just after a line that has nothing to do with it.
    Crash,
    /// The network fails. A plain connection had just sent a line.
    Broken,
    /// A quit without the keyboard, by one of `CONTROLS`.
    QuitBy(&'static str),
    /// The game refuses a quit. Then one of `CONTROLS` sends another command, and the game closes the connection.
    PlaysOnBy(&'static str),
}

const CONTROLS: [&str; 5] = ["key", "button", "activate", "link", "click"];

/// Every one of `CONTROLS` sends WORD. The game learns their numbers.
const CONTROLS_LUA: &str = r#"
    local function go() send("WORD", false) end
    local key = tempKey(16777264, go)
    tempButtonToolbar("Bar", 0, 0)
    local button = tempButton("Bar", "Go", 0)
    registerAnonymousEventHandler("sysButtonClicked", go)
    local command = addCommand{name="Go", surfaces="menu"}
    registerAnonymousEventHandler("sysCommandClicked", go)
    createLabel("spot", 0, 0, 50, 50, 1)
    setLabelClickCallback("spot", go)
    echoLink("Go", go, "Go", true)
    registerAnonymousEventHandler("sysConnectionEvent", function()
        send(table.concat({"numbers", key, button, command, "end"}, " "), false)
    end)
"#;

/// What the page posts when the player uses `control`.
async fn pressed(control: &str, socket: &mut tokio::net::TcpStream, state: &serde_json::Value) -> String {
    let mut seen = Vec::new();
    while !seen.ends_with(b" end\r\n") {
        assert_ne!(socket.read_buf(&mut seen).await.unwrap(), 0);
    }
    let seen = String::from_utf8_lossy(&seen);
    let numbers: Vec<i32> = seen.split(' ').filter_map(|number| number.parse().ok()).collect();
    let [key, button, command] = numbers[..] else {
        panic!("{seen}")
    };
    match control {
        "key" => serde_json::json!({"type":"key","id":key,"code":16777264,"modifiers":0}),
        "button" => serde_json::json!({"type":"button","id":button}),
        "activate" => serde_json::json!({"type":"activate","id":command}),
        "click" => serde_json::json!({"type":"click","name":"spot","x":5,"y":5}),
        _ => {
            let lines = state["lines"].as_array().unwrap();
            let mut spans = lines.iter().flat_map(|line| line.as_array().unwrap());
            let id = spans.find_map(|span| span["link"]["id"].as_str()).expect("no link");
            serde_json::json!({"type":"link","id":id,"choice":0})
        }
    }
    .to_string()
}

/// Opens a window with `--reconnect`, ends its first connection and tells
/// whether it came back, with the text it showed.
async fn comes_back(ssh: bool, ending: Ending) -> (bool, String) {
    use tokio::io::{AsyncBufReadExt, BufReader};

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let home = TempDir::new().unwrap();
    fs::create_dir(home.path().join("profile")).unwrap();
    let identity = key(1).to_openssh(Default::default()).unwrap();
    fs::write(home.path().join("identity"), identity.as_bytes()).unwrap();
    let mut args = vec!["--web", "--no-browser", "--reconnect"];
    if ssh {
        // Gateway refuses this and ends that channel, which is not the game's.
        args.extend(["--ssh", "guest", "--accept-new", "--identity", "identity"]);
        args.extend(["--subsystem", "refused"]);
    }
    if let Ending::QuitBy(_) | Ending::PlaysOnBy(_) = ending {
        let word = if matches!(ending, Ending::QuitBy(_)) {
            "quit"
        } else {
            "kill orc"
        };
        fs::write(home.path().join("controls.lua"), CONTROLS_LUA.replace("WORD", word)).unwrap();
        args.extend(["--script", "controls.lua"]);
    }
    let mut child = handshake_child(&listener, &home, &args);
    let mut stderr = BufReader::new(child.stderr.take().unwrap()).lines();
    timeout(STARTUP, async {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut plain = None;
        let mut cable = None;
        if ssh {
            let config = server::Config {
                keys: vec![key(2)],
                ..Default::default()
            };
            let socket = socket.into_std().unwrap();
            cable = Some(socket.try_clone().unwrap());
            let socket = tokio::net::TcpStream::from_std(socket).unwrap();
            tokio::spawn(async move {
                let _ = server::run_stream(Arc::new(config), socket, Gateway)
                    .await
                    .unwrap()
                    .await;
            });
        } else {
            socket.write_all(b"Welcome.\r\n").await.unwrap();
            plain = Some(socket);
        }
        let url = loop {
            let line = stderr.next_line().await.unwrap().expect("console did not start");
            if let Some(url) = line.strip_prefix("Console: ") {
                break url.to_owned();
            }
        };
        let (base, token) = url.split_once('#').unwrap();
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        while state(&client, base, token).await["connected"] != true {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let (command, quit) = if ending == Ending::Crash {
            ("kill orc", r#"{"type":"send","text":"kill orc","secret":false}"#)
        } else {
            ("quit", r#"{"type":"send","text":"quit","secret":false}"#)
        };
        if let Some(mut socket) = plain {
            if let Ending::QuitBy(control) | Ending::PlaysOnBy(control) = ending {
                let press = pressed(control, &mut socket, &state(&client, base, token).await).await;
                let mut seen = Vec::new();
                if matches!(ending, Ending::PlaysOnBy(_)) {
                    post_input(&client, base, token, quit).await;
                    while !seen.ends_with(b"quit\r\n") {
                        assert_ne!(socket.read_buf(&mut seen).await.unwrap(), 0);
                    }
                    seen.clear();
                }
                post_input(&client, base, token, &press).await;
                while !seen.ends_with(b"quit\r\n") && !seen.ends_with(b"kill orc\r\n") {
                    assert_ne!(socket.read_buf(&mut seen).await.unwrap(), 0);
                }
            } else if ending != Ending::Restart {
                post_input(&client, base, token, quit).await;
                let mut seen = Vec::new();
                while !seen.ends_with(format!("{command}\r\n").as_bytes()) {
                    assert_ne!(socket.read_buf(&mut seen).await.unwrap(), 0);
                }
            }
            if ending == Ending::Broken {
                socket.set_zero_linger().unwrap();
            }
        } else if matches!(ending, Ending::Quit | Ending::Crash) {
            // Gateway ends the channel after the first line.
            post_input(&client, base, token, quit).await;
        } else {
            cable.unwrap().shutdown(std::net::Shutdown::Both).unwrap();
        }
        // The first new try comes after five seconds.
        let early = timeout(Duration::from_secs(4), listener.accept()).await.is_ok();
        assert!(!early, "back too soon");
        // Kept open until the text is read: closing it would add a lost connection there.
        let again = timeout(Duration::from_secs(4), listener.accept()).await;
        let lines = state(&client, base, token).await["lines"].to_string();
        post_input(&client, base, token, r#"{"type":"quit"}"#).await;
        (again.is_ok(), lines)
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn a_window_stays_out_only_after_the_player_quits() {
    let mut endings = vec![
        (false, Ending::Quit),
        (false, Ending::Restart),
        (false, Ending::Crash),
        (false, Ending::Broken),
        (true, Ending::Quit),
        (true, Ending::Crash),
        (true, Ending::Broken),
    ];
    for control in CONTROLS {
        endings.extend([(false, Ending::QuitBy(control)), (false, Ending::PlaysOnBy(control))]);
    }
    let runs = endings.into_iter().map(|(ssh, ending)| async move {
        let (back, lines) = comes_back(ssh, ending).await;
        let quit = matches!(ending, Ending::Quit | Ending::QuitBy(_));
        assert_eq!(back, !quit, "ssh {ssh}, {ending:?}: {lines}");
        let lost = lines.contains("Connection lost: ");
        assert_eq!(lost, ending == Ending::Broken, "ssh {ssh}, {ending:?}: {lines}");
        let idle = lines.contains("Disconnected. Type /reconnect");
        assert_eq!(idle, quit, "ssh {ssh}, {ending:?}: {lines}");
    });
    futures_util::future::join_all(runs).await;
}

/// Damaged compression and an endless line used to end the whole client.
#[tokio::test]
async fn unreadable_game_data_only_ends_that_connection() {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};

    // Compression is announced, then the bytes are not a zlib stream.
    let damaged = [&[255, 250, 86, 255, 240][..], &[7; 64]].concat();
    let endless = vec![b'x'; 1024 * 1024 + 4096];
    for (bad, reconnect) in [(&damaged, false), (&damaged, true), (&endless, true)] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let home = TempDir::new().unwrap();
        fs::create_dir(home.path().join("profile")).unwrap();
        fs::write(
            home.path().join("count.lua"),
            r#"visits = 0
            registerAnonymousEventHandler("sysConnectionEvent", function()
                visits = visits + 1
                send("visit " .. visits, false)
            end)"#,
        )
        .unwrap();
        let mut args = vec!["--web", "--no-browser", "--script", "count.lua"];
        args.extend(reconnect.then_some("--reconnect"));
        let mut child = handshake_child(&listener, &home, &args);
        timeout(STARTUP, async {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut stderr = BufReader::new(child.stderr.take().unwrap()).lines();
            let url = loop {
                let line = stderr.next_line().await.unwrap().expect("console did not start");
                if let Some(url) = line.strip_prefix("Console: ") {
                    break url.to_owned();
                }
            };
            let (base, token) = url.split_once('#').unwrap();
            let client = reqwest::Client::builder().no_proxy().build().unwrap();
            socket.write_all(b"The gate opens.\r\n\xff\xfb\x56").await.unwrap();
            // Wait until the client has accepted compression.
            let mut seen = Vec::new();
            while !seen.windows(3).any(|w| w == [255, 253, 86]) {
                assert_ne!(socket.read_buf(&mut seen).await.unwrap(), 0);
            }
            assert!(String::from_utf8_lossy(&seen).contains("visit 1"));
            // The client can hang up before it has taken all of an endless line.
            let _ = socket.write_all(bad).await;
            if !reconnect {
                wait_for_idle(&client, base, token, 0).await;
                post_input(
                    &client,
                    base,
                    token,
                    r#"{"type":"send","text":"/reconnect","secret":false}"#,
                )
                .await;
            }
            // Scripts keep their state, and the new connection starts uncompressed.
            let (mut again, _) = listener.accept().await.unwrap();
            again.write_all(b"Welcome back.\r\n").await.unwrap();
            let mut seen = Vec::new();
            while !String::from_utf8_lossy(&seen).contains("visit 2") {
                assert_ne!(again.read_buf(&mut seen).await.unwrap(), 0);
            }
            let lines = loop {
                let lines = state(&client, base, token).await["lines"].to_string();
                if lines.contains("Welcome back.") {
                    break lines;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            };
            assert!(lines.contains("Connection lost: the game sent data that could not be read"));
            assert!(bad.len() > 1000 || lines.contains("The gate opens."));
            assert_eq!(lines.contains("Reconnecting in 5s."), reconnect);
            post_input(&client, base, token, r#"{"type":"quit"}"#).await;
            assert!(child.wait().await.unwrap().success());
        })
        .await
        .unwrap();
    }
}

#[tokio::test]
async fn typed_reconnect_after_startup_cancellation_returns_to_idle_on_bad_tls() {
    use tokio::io::{AsyncBufReadExt, BufReader};

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let home = TempDir::new().unwrap();
    fs::create_dir(home.path().join("profile")).unwrap();
    fs::write(
        home.path().join("idle.lua"),
        r#"
        local function finish()
            local f = io.open(getMudletHomeDir().."/idle-confirmed", "r")
            if not f then tempTimer(0.05, finish); return end
            f:close()
            assert(io.open(getMudletHomeDir().."/timer-fired", "w")):close()
            closeProfile()
        end
        registerAnonymousEventHandler("sysConnectionEvent", function()
            assert(io.open(getMudletHomeDir().."/connected", "w")):close()
        end)
        registerAnonymousEventHandler("sysLoadEvent", function()
            disconnect()
            tempTimer(0.05, finish)
        end)
        "#,
    )
    .unwrap();
    let mut child = handshake_child(
        &listener,
        &home,
        &["--reconnect", "--tls", "--web", "--no-browser", "--script", "idle.lua"],
    );
    timeout(STARTUP, async {
        let mut stderr = BufReader::new(child.stderr.take().unwrap()).lines();
        let url = loop {
            let line = stderr.next_line().await.unwrap().expect("console did not start");
            if let Some(url) = line.strip_prefix("Console: ") {
                break url.to_owned();
            }
        };
        let (base, token) = url.split_once('#').unwrap();
        let port = base
            .strip_prefix("http://127.0.0.1:")
            .unwrap()
            .strip_suffix('/')
            .unwrap();
        assert!(port.parse::<u16>().is_ok());
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        tokio::select! {
            biased;
            _ = listener.accept() => panic!("cancelled startup dialled the game"),
            _ = wait_for_idle(&client, base, token, 0) => {}
        }
        post_input(
            &client,
            base,
            token,
            r#"{"type":"send","text":"/reconnect","secret":false}"#,
        )
        .await;
        let mut socket = client_hello(&listener).await;
        socket.write_all(b"UNTRUSTED plain text\r\n").await.unwrap();
        // Keep the socket open so the peer sees a malformed record, not EOF.
        tokio::select! {
            biased;
            _ = listener.accept() => panic!("malformed TLS was retried"),
            _ = async {
                wait_for_idle(&client, base, token, 1).await;
                fs::write(home.path().join("profile/idle-confirmed"), b"").unwrap();
                assert!(child.wait().await.unwrap().success());
            } => {}
        }
        assert!(home.path().join("profile/timer-fired").exists());
        assert!(!home.path().join("profile/connected").exists());
    })
    .await
    .expect("web console did not return to idle and process its close timer");
}

#[tokio::test]
async fn unattended_tls_retries_a_dropped_handshake_but_stops_on_certificate_failure() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let home = TempDir::new().unwrap();
    fs::create_dir(home.path().join("profile")).unwrap();
    let acceptor = |name: &str| {
        let pair = rcgen::generate_simple_self_signed(vec![name.into()]).unwrap();
        let config = ServerConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![pair.cert.der().clone()],
                PrivatePkcs8KeyDer::from(pair.signing_key.serialize_der()).into(),
            )
            .unwrap();
        (TlsAcceptor::from(Arc::new(config)), pair.cert.pem())
    };
    let (good, good_pem) = acceptor("127.0.0.1");
    // Trusted issuer, wrong subject for 127.0.0.1.
    let (wrong, wrong_pem) = acceptor("localhost");
    fs::write(home.path().join("ca.pem"), good_pem + &wrong_pem).unwrap();
    for web in [false, true] {
        let mut args = vec!["--reconnect", "--tls", "--tls-ca", "ca.pem"];
        if web {
            args.extend(["--web", "--no-browser"]);
        }
        let mut child = handshake_child(&listener, &home, &args);
        // Keep stdin open across wait so EOF cannot cancel the retry.
        let _stdin = child.stdin.take().unwrap();
        timeout(STARTUP, async {
            if web {
                // A window only retries a game that it has reached.
                let (socket, _) = listener.accept().await.unwrap();
                good.accept(socket).await.unwrap().shutdown().await.unwrap();
            }
            drop(client_hello(&listener).await);
            let socket = tokio::select! {
                status = child.wait() => panic!("no retry after TLS EOF: {status:?}"),
                result = listener.accept() => result.unwrap().0,
            };
            assert!(wrong.accept(socket).await.is_err());
            tokio::select! {
                biased;
                _ = listener.accept() => panic!("certificate failure was retried"),
                // The next wait would be four seconds. A window stays open.
                _ = tokio::time::sleep(Duration::from_secs(5)), if web => {}
                result = child.wait() => assert!(!result.unwrap().success()),
            }
        })
        .await
        .unwrap();
    }
}

#[tokio::test]
async fn unattended_ssh_never_retries_a_changed_host_key() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let home = TempDir::new().unwrap();
    fs::create_dir(home.path().join("profile")).unwrap();
    fs::create_dir_all(home.path().join("config/mist/ssh")).unwrap();
    let pins = home.path().join("config/mist/ssh/known_hosts");
    let original = format!(
        "[127.0.0.1]:{} {}\n",
        listener.local_addr().unwrap().port(),
        key(2).public_key().to_openssh().unwrap()
    );
    fs::write(&pins, &original).unwrap();
    let mut child = handshake_child(
        &listener,
        &home,
        &["--reconnect", "--ssh", "guest", "--accept-new", "--identity", "unused"],
    );
    let _stdin = child.stdin.take().unwrap();
    timeout(STARTUP, async {
        let (socket, _) = listener.accept().await.unwrap();
        let config = server::Config {
            keys: vec![key(3)],
            ..Default::default()
        };
        let peer = tokio::spawn(async move {
            if let Ok(session) = server::run_stream(Arc::new(config), socket, Gateway).await {
                let _ = session.await;
            }
        });
        tokio::select! {
            biased;
            _ = listener.accept() => panic!("SSH host key mismatch was retried"),
            result = child.wait_with_output() => {
                let output = result.unwrap();
                assert!(!output.status.success());
                assert!(String::from_utf8_lossy(&output.stderr).contains("SSH host key changed"));
            }
        }
        peer.abort();
        assert_eq!(fs::read_to_string(pins).unwrap(), original);
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn handshake_timer_cancels_before_login_without_raising_failure() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let home = TempDir::new().unwrap();
    fs::create_dir(home.path().join("profile")).unwrap();
    fs::write(
        home.path().join("stop.lua"),
        r#"
        registerAnonymousEventHandler("sysConnectionEvent",function() io.open("login","w"):close() end)
        registerAnonymousEventHandler("sysDisconnectionEvent",function() io.open("failed","w"):close() end)
        local function stop()
            local file=io.open("hello","r")
            if not file then tempTimer(0.03,stop);return end
            file:close()
            io.open("cancelled","w"):close()
            disconnect()
        end
        tempTimer(0.03,stop)
    "#,
    )
    .unwrap();
    let mut child = handshake_child(&listener, &home, &["--reconnect", "--tls", "--script", "stop.lua"]);
    let _stdin = child.stdin.take();
    let mut socket = timeout(STARTUP, client_hello(&listener)).await.unwrap();
    fs::write(home.path().join("hello"), b"").unwrap();
    timeout(Duration::from_secs(6), async {
        assert!(child.wait().await.unwrap().success());
        assert_eq!(socket.read(&mut [0; 1]).await.unwrap(), 0);
    })
    .await
    .unwrap();
    assert!(home.path().join("cancelled").exists());
    assert!(!home.path().join("login").exists() && !home.path().join("failed").exists());
}

#[tokio::test]
async fn interrupted_handshake_handler_can_cancel_automatic_retries() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let home = TempDir::new().unwrap();
    fs::create_dir(home.path().join("profile")).unwrap();
    fs::write(
        home.path().join("interrupt.lua"),
        r#"
        registerAnonymousEventHandler("sysDisconnectionEvent",function()
            local f=assert(io.open("events","a")); f:write("once"); f:close()
            disconnect()
        end)
    "#,
    )
    .unwrap();
    let mut child = handshake_child(&listener, &home, &["--reconnect", "--tls", "--script", "interrupt.lua"]);
    let _stdin = child.stdin.take();
    timeout(STARTUP, async {
        drop(client_hello(&listener).await);
        tokio::select! {
            biased;
            _=listener.accept()=>panic!("disconnect did not stop the retry"),
            status=child.wait()=>assert!(!status.unwrap().success()),
        }
    })
    .await
    .unwrap();
    assert_eq!(fs::read_to_string(home.path().join("events")).unwrap(), "once");
}

#[tokio::test]
async fn rejected_handshake_reports_once_and_refuses_script_redial() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let home = TempDir::new().unwrap();
    fs::create_dir(home.path().join("profile")).unwrap();
    fs::write(
        home.path().join("fail.lua"),
        r#"
        registerAnonymousEventHandler("sysDisconnectionEvent",function()
            assert(not select(3,getConnectionInfo()))
            local ok,why=reconnect()
            assert(not ok and why:find("handshake"))
            assert(not connectToServer("127.0.0.1",1))
            local f=assert(io.open("events","a")); f:write("once"); f:close()
        end)
    "#,
    )
    .unwrap();
    let mut child = handshake_child(&listener, &home, &["--reconnect", "--tls", "--script", "fail.lua"]);
    let _stdin = child.stdin.take();
    timeout(STARTUP, async {
        let mut socket = client_hello(&listener).await;
        socket.write_all(b"not TLS\r\n").await.unwrap();
        tokio::select! {
            biased;
            _=listener.accept()=>panic!("invalid TLS triggered redial"),
            status=child.wait()=>assert!(!status.unwrap().success()),
        }
    })
    .await
    .unwrap();
    assert_eq!(fs::read_to_string(home.path().join("events")).unwrap(), "once");
}

#[tokio::test]
async fn cancelling_ssh_during_key_exchange_closes_the_socket_while_idle() {
    use tokio::io::{AsyncBufReadExt, BufReader};
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let home = TempDir::new().unwrap();
    fs::create_dir(home.path().join("profile")).unwrap();
    fs::write(
        home.path().join("cancel.lua"),
        r#"
        local function poll()
            local f=io.open("stop","r")
            if not f then tempTimer(0.05,poll); return end
            f:close()
            disconnect()
            local function finish()
                local g=io.open("finish","r")
                if not g then tempTimer(0.05,finish);return end
                g:close()
                closeProfile()
            end
            tempTimer(0.05,finish)
        end
        tempTimer(0.05,poll)
    "#,
    )
    .unwrap();
    let mut child = handshake_child(
        &listener,
        &home,
        &[
            "--reconnect",
            "--ssh",
            "guest",
            "--identity",
            "unused",
            "--web",
            "--no-browser",
            "--script",
            "cancel.lua",
        ],
    );
    let _stdin = child.stdin.take();
    timeout(STARTUP, async {
        let mut peer = BufReader::new(listener.accept().await.unwrap().0);
        let mut line = String::new();
        peer.read_line(&mut line).await.unwrap();
        assert!(line.starts_with("SSH-2.0-"));
        peer.get_mut().write_all(b"SSH-2.0-loopback\r\n").await.unwrap();
        let mut header = [0; 6];
        peer.read_exact(&mut header).await.unwrap();
        assert_eq!(header[5], 20);
        fs::write(home.path().join("stop"), b"").unwrap();
        let mut rest = Vec::new();
        timeout(Duration::from_secs(5), peer.read_to_end(&mut rest))
            .await
            .expect("SSH socket remained open")
            .unwrap();
        assert!(child.try_wait().unwrap().is_none());
        fs::write(home.path().join("finish"), b"").unwrap();
        assert!(child.wait().await.unwrap().success());
    })
    .await
    .unwrap();
}
