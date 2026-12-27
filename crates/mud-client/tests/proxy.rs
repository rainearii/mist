//! Game connections through loopback SOCKS5 and HTTP proxies. The game's name
//! ends in `.invalid`, so any lookup or direct connection here would fail.
use std::fs;
use std::process::Output;
use std::sync::Arc;
use std::time::Duration;

use russh::keys::{ssh_key::private::Ed25519Keypair, PrivateKey};
use russh::{server, Channel, ChannelId};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;
use tokio_rustls::{
    rustls::{crypto::aws_lc_rs, pki_types::PrivatePkcs8KeyDer, ServerConfig},
    TlsAcceptor,
};

const LIMIT: Duration = Duration::from_secs(30);

fn play(
    home: &TempDir,
    proxy: String,
    game: (&str, u16),
    script: &str,
    args: &[&str],
) -> tokio::task::JoinHandle<Output> {
    fs::write(home.path().join("init.lua"), script).unwrap();
    let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_mist-client"));
    command
        .current_dir(home.path())
        .env("MIST_SSH_CONFIG_DIR", home.path().join("config"))
        .env_remove("SSH_AUTH_SOCK")
        .args([game.0, &game.1.to_string(), "--home", "profile", "--script", "init.lua"])
        .args(["--proxy", &proxy])
        .args(args)
        .kill_on_drop(true);
    tokio::spawn(async move { timeout(LIMIT, command.output()).await.unwrap().unwrap() })
}

/// Plays the proxy's part and returns the requested address and the tunnel.
async fn tunnel(listener: &TcpListener, kind: &str) -> (String, TcpStream) {
    let (mut socket, _) = timeout(LIMIT, listener.accept()).await.unwrap().unwrap();
    if kind == "http" {
        let mut request = vec![];
        while !request.ends_with(b"\r\n\r\n") {
            request.push(socket.read_u8().await.unwrap());
        }
        let request = String::from_utf8(request).unwrap();
        let target = request.strip_prefix("CONNECT ").unwrap().split(' ').next().unwrap();
        socket.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await.unwrap();
        return (target.to_owned(), socket);
    }
    let mut hello = [0; 3];
    socket.read_exact(&mut hello).await.unwrap();
    assert_eq!(hello, [5, 1, 0]);
    socket.write_all(&[5, 0]).await.unwrap();
    let mut request = [0; 5];
    socket.read_exact(&mut request).await.unwrap();
    assert_eq!(request[..4], [5, 1, 0, 3], "the proxy must be given the name");
    let mut name = vec![0; request[4].into()];
    socket.read_exact(&mut name).await.unwrap();
    let port = socket.read_u16().await.unwrap();
    socket.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await.unwrap();
    (format!("{}:{port}", String::from_utf8(name).unwrap()), socket)
}

fn key(n: u8) -> PrivateKey {
    Ed25519Keypair::from_seed(&[n; 32]).into()
}

struct Gateway;

impl server::Handler for Gateway {
    type Error = russh::Error;
    async fn auth_publickey(&mut self, _: &str, _: server::VerifiedPublicKey<'_>) -> Result<server::Auth, Self::Error> {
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
        session.channel_success(id)?;
        session.data(id, b"from the game\r\n".to_vec())?;
        session.close(id)
    }
}

#[tokio::test]
async fn telnet_tls_and_ssh_go_through_both_kinds_of_proxy() {
    let home = TempDir::new().unwrap();
    fs::create_dir(home.path().join("profile")).unwrap();
    let pair = rcgen::generate_simple_self_signed(vec!["game.invalid".into()]).unwrap();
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
    let identity = home.path().join("identity");
    fs::write(&identity, key(1).to_openssh(Default::default()).unwrap().as_bytes()).unwrap();
    #[cfg(unix)]
    fs::set_permissions(&identity, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    let known = home.path().join("config/mist/ssh");
    fs::create_dir_all(&known).unwrap();
    let host_key = key(2).public_key().to_openssh().unwrap();
    fs::write(known.join("known_hosts"), format!("[game.invalid]:4000 {host_key}\n")).unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    for kind in ["socks5", "http"] {
        let proxy = format!("{kind}://{}", listener.local_addr().unwrap());
        for (transport, args) in [
            ("telnet", vec![]),
            ("tls", vec!["--tls", "--tls-ca", "ca.pem"]),
            ("ssh", vec!["--ssh", "guest", "--identity", "identity"]),
        ] {
            let child = play(&home, proxy.clone(), ("game.invalid", 4000), "", &args);
            let (target, socket) = tunnel(&listener, kind).await;
            assert_eq!(target, "game.invalid:4000");
            match transport {
                "telnet" => {
                    let mut socket = socket;
                    socket.write_all(b"from the game\r\n").await.unwrap();
                }
                "tls" => {
                    let mut tls = acceptor.accept(socket).await.unwrap();
                    tls.write_all(b"from the game\r\n").await.unwrap();
                    tls.shutdown().await.unwrap();
                }
                _ => {
                    let config = server::Config {
                        keys: vec![key(2)],
                        ..Default::default()
                    };
                    let session = server::run_stream(Arc::new(config), socket, Gateway).await.unwrap();
                    let _ = session.await;
                }
            }
            let result = child.await.unwrap();
            assert!(
                String::from_utf8_lossy(&result.stdout).contains("from the game"),
                "{kind} {transport}: {result:?}"
            );
        }
    }
}

#[tokio::test]
async fn a_move_to_another_server_and_a_reconnect_use_the_proxy() {
    let home = TempDir::new().unwrap();
    fs::create_dir(home.path().join("profile")).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let script = r#"
        tempTimer(0, function() end)
        local step = 0
        registerAnonymousEventHandler("sysConnectionEvent", function()
            step = step + 1
            if step == 1 then connectToServer("second.invalid", 5000)
            elseif step == 2 then reconnect() end
        end)
    "#;
    let child = play(
        &home,
        format!("socks5://{}", listener.local_addr().unwrap()),
        ("first.invalid", 4000),
        script,
        &["--web"],
    );
    let mut open = vec![];
    for expected in ["first.invalid:4000", "second.invalid:5000", "second.invalid:5000"] {
        let (target, socket) = tunnel(&listener, "socks5").await;
        assert_eq!(target, expected);
        open.push(socket);
    }
    child.abort();
}

#[tokio::test]
async fn a_failed_proxy_never_leads_to_a_direct_connection() {
    let home = TempDir::new().unwrap();
    fs::create_dir(home.path().join("profile")).unwrap();
    let game = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = game.local_addr().unwrap().port();
    let gone = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let closed = gone.local_addr().unwrap();
    drop(gone);
    let busy = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let refusing = busy.local_addr().unwrap();
    let refusal = tokio::spawn(async move {
        let (mut socket, _) = busy.accept().await.unwrap();
        let _ = socket.read(&mut [0; 256]).await;
        socket.write_all(b"HTTP/1.1 403 Forbidden\r\n\r\n").await.unwrap();
    });
    for (proxy, message) in [
        (format!("socks5://{closed}"), "Could not reach the proxy"),
        (format!("http://{refusing}"), "did not connect to the game"),
    ] {
        let result = play(&home, proxy, ("127.0.0.1", port), "", &[]).await.unwrap();
        assert!(!result.status.success());
        let error = String::from_utf8_lossy(&result.stderr);
        assert!(error.contains(message), "{error}");
        let direct = timeout(Duration::from_millis(300), game.accept()).await;
        assert!(direct.is_err(), "connected to the game without the proxy");
    }
    refusal.await.unwrap();
}
