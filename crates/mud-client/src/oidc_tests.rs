use super::*;
use jsonwebtoken::EncodingKey;
use rcgen::{KeyPair, PublicKeyData, SigningKey};
use serde_json::json;
use std::sync::{Arc, Mutex};
use tokio::{io::DuplexStream, net::TcpStream};
use tokio_rustls::rustls::pki_types::PrivatePkcs8KeyDer;

const DO: &[u8] = b"\xff\xfd\xc9";
const OFFER: &[u8] = b"\xff\xfb\xc9";

fn frame(text: &str) -> Vec<u8> {
    [b"\xff\xfa\xc9", text.as_bytes(), b"\xff\xf0"].concat()
}
fn challenge() -> Vec<u8> {
    frame(&format!(
        r#"Mist.OIDC.Challenge {{"version":1,"challenge":"{}"}}"#,
        "a".repeat(64)
    ))
}
fn ticket() -> Zeroizing<String> {
    Zeroizing::new("b".repeat(64))
}
fn ticket_frame() -> Vec<u8> {
    frame(&format!(r#"Mist.OIDC.Ticket {{"ticket":"{}"}}"#, *ticket()))
}

fn config(port: u16) -> Value {
    json!({
        "host": "game.example", "port": 4000, "issuer": format!("https://127.0.0.1:{port}/id"), "client_id": "mist",
        "scopes": ["game.login", "openid"], "resource": "https://game.example/",
        "exchange": format!("https://127.0.0.1:{port}/exchange"),
    })
}

fn load(text: &[u8]) -> Step<Config> {
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), text).unwrap();
    Config::load(file.path(), "Game.Example", 4000)
}

#[test]
fn config_is_strict() {
    let good = load(config(443).to_string().as_bytes()).ok().unwrap();
    assert_eq!(good.scopes, ["game.login"]);
    let mut short = config(443);
    short.as_object_mut().unwrap().remove("resource");
    assert!(load(short.to_string().as_bytes()).is_ok());

    for (field, value, reason) in [
        ("host", json!("other.example"), failure::OTHER_GAME),
        ("port", json!(4001), failure::OTHER_GAME),
        ("port", json!("4000"), failure::CONFIG),
        ("secret", json!("x"), failure::CONFIG),
        ("issuer", json!("http://id.example"), failure::CONFIG),
        ("issuer", json!("HTTPS://id.example"), failure::CONFIG),
        ("issuer", json!("https://id.example?a=b"), failure::CONFIG),
        ("issuer", json!("https://id.example#a"), failure::CONFIG),
        ("issuer", json!("https://me@id.example"), failure::CONFIG),
        ("issuer", json!("https://:pw@id.example"), failure::CONFIG),
        ("issuer", json!("https://id.example/a b"), failure::CONFIG),
        ("issuer", json!("https://id.example\\a"), failure::CONFIG),
        ("issuer", json!("https://"), failure::CONFIG),
        (
            "issuer",
            json!(format!("https://id.example/{}", "a".repeat(512))),
            failure::CONFIG,
        ),
        ("exchange", json!("http://game.example/"), failure::CONFIG),
        ("resource", json!("http://game.example/"), failure::CONFIG),
        ("client_id", json!(""), failure::CONFIG),
        ("client_id", json!("a\nb"), failure::CONFIG),
        ("client_id", Value::Null, failure::CONFIG),
        ("scopes", json!(["offline_access"]), failure::CONFIG),
        ("scopes", json!(["a b"]), failure::CONFIG),
        ("scopes", json!(["a\"b"]), failure::CONFIG),
        ("scopes", json!([""]), failure::CONFIG),
        ("scopes", json!(vec!["a"; 33]), failure::CONFIG),
    ] {
        let mut bad = config(443);
        bad[field] = value.clone();
        assert_eq!(load(bad.to_string().as_bytes()).err(), Some(reason), "{field} {value}");
    }
    let list = r#"["game.example",4000,"https://id.example","mist",[],null,"https://game.example/"]"#;
    assert_eq!(load(list.as_bytes()).err(), Some(failure::CONFIG));
    let padded = |size: usize| format!("{:size$}", config(443).to_string()).into_bytes();
    assert!(load(&padded(16 * 1024)).is_ok());
    assert_eq!(load(&padded(16 * 1024 + 1)).err(), Some(failure::READ));
    assert_eq!(
        Config::load(Path::new("/nonexistent"), "", 1).err(),
        Some(failure::READ)
    );
}

#[test]
fn flag_needs_a_plain_tls_connection() {
    let home = tempfile::tempdir().unwrap();
    let file = home.path().join("oidc.json");
    std::fs::write(&file, config(443).to_string()).unwrap();
    let parse = |host: &str, more: &[&str]| {
        let args = [host, "4000", "--oidc", file.to_str().unwrap()];
        crate::parse(args.iter().chain(more).map(std::ffi::OsString::from))
            .map(|options| options.unwrap())
            .map_err(|error| error.to_string())
    };
    let options = parse("game.example", &["--tls", "--reconnect"]).ok().unwrap();
    assert!(options.oidc.is_some());
    // Neither scripts nor --reconnect may open the browser.
    assert!(crate::startup_idle::Redial::of(&options) == crate::startup_idle::Redial::Player);
    assert_eq!(
        parse("other.example", &["--tls"]).err().as_deref(),
        Some(failure::OTHER_GAME)
    );
    for more in [
        &[][..],
        &["--ssh", "me"],
        &["--tls", "--proxy", "socks5://127.0.0.1:1080"],
        &["--tls", "--passkey", "https://sign.example/"],
    ] {
        let error = parse("game.example", more).err();
        assert!(
            error.as_deref().is_some_and(|e| e.starts_with("--oidc")),
            "{more:?} {error:?}"
        );
    }
    let replay = ["--replay", "game.rec", "--oidc", file.to_str().unwrap()];
    assert!(crate::parse(replay.iter().map(std::ffi::OsString::from)).is_err());
    let passkey = [
        "tsunami.thebigwave.net",
        "8023",
        "--tls",
        "--tsunami-passkey",
        "--oidc",
        "x",
    ];
    let error = crate::parse(passkey.iter().map(std::ffi::OsString::from))
        .err()
        .unwrap();
    assert!(error.to_string().starts_with("--oidc"), "{error}");
    // Refused on other systems too, for another reason.
    assert!(parse("game.example", &["--tls", "--saved-login"]).is_err());
}

#[test]
fn reserves_the_names_that_sessions_hide() {
    for name in [
        "Mist.OIDC",
        "mist.oidc.Accepted {}",
        " \u{feff} Mist.OIDC.X",
        "Mist.OIDC\0.x",
    ] {
        assert!(reserved(name.as_bytes()), "{name}");
        assert!(!mud_client::auth::public_gmcp(name), "{name}");
    }
    for name in ["Mist.OIDCX {}", "Mist {}", "Room.Mist.OIDC {}", ""] {
        assert!(!reserved(name.as_bytes()), "{name}");
    }
}

#[test]
fn login_messages_are_exact() {
    let hex = "a".repeat(64);
    let good = format!(r#"Mist.OIDC.Challenge {{"version":1,"challenge":"{hex}"}}"#);
    assert_eq!(Login::parse(good.as_bytes()), Some(Login::Challenge(hex.clone())));
    assert_eq!(Login::parse(b"Mist.OIDC.Accepted {}"), Some(Login::Accepted));
    assert_eq!(Login::parse(b"Mist.OIDC.Refused {}"), Some(Login::Refused));
    for bad in [
        good.replace(":1", ":2"),
        good.replace(":1", ":\"1\""),
        good.replace(&hex, &hex[1..]),
        good.replace(&hex, &hex.to_uppercase()),
        good.replace(&hex, &"g".repeat(64)),
        good.replace("}", r#","more":1}"#),
        good.replace(r#""version":1,"#, ""),
        good.replace("Mist", "mist"),
        good.clone() + "x",
        format!(r#"Mist.OIDC.Challenge [1,"{hex}"]"#),
        "Mist.OIDC.Accepted".into(),
        "Mist.OIDC.Accepted []".into(),
        r#"Mist.OIDC.Accepted {"name":"x"}"#.into(),
        "Mist.OIDC.Refused null".into(),
        "Mist.OIDC.Ticket {}".into(),
    ] {
        assert_eq!(Login::parse(bad.as_bytes()), None, "{bad}");
    }
}

/// Plays a game that sends `before`, waits for the ticket, and then sends `after`, each in two
/// writes. Returns what the session reads, or why there is none.
async fn play(before: &[u8], at: usize, after: &[u8], then: usize) -> Step<Vec<u8>> {
    let (client, mut server) = tokio::io::duplex(1 << 20);
    let login = async {
        let game = log_in(client, |id| async move {
            assert_eq!(id, "a".repeat(64));
            // The game's next bytes arrive while the browser is open.
            tokio::task::yield_now().await;
            tokio::task::yield_now().await;
            Ok(ticket())
        })
        .await?;
        let mut stream = game.into_stream();
        stream.write_all(b"look\r\n").await.unwrap();
        let mut seen = Vec::new();
        stream.read_to_end(&mut seen).await.unwrap();
        Ok(seen)
    };
    let game = async move {
        server.write_all(&before[..at]).await.unwrap();
        tokio::task::yield_now().await;
        let _ = server.write_all(&before[at..]).await;
        let expected = [DO, &ticket_frame()].concat();
        let mut sent = vec![0; expected.len()];
        if server.read_exact(&mut sent).await.is_err() {
            return;
        }
        assert_eq!(sent, expected);
        let _ = server.write_all(&after[..then]).await;
        tokio::task::yield_now().await;
        if server.write_all(&after[then..]).await.is_ok() {
            let mut typed = [0; 6];
            if server.read_exact(&mut typed).await.is_ok() {
                assert_eq!(&typed, b"look\r\n");
            }
        }
    };
    let (seen, ()) = tokio::join!(login, game);
    seen
}

#[tokio::test]
async fn replays_everything_but_the_login_at_every_split() {
    let vitals = frame(r#"Char.Vitals {"hp":37}"#);
    // An escaped 0xff before "WILL GMCP" as text, and a frame that another command breaks off.
    let start = [b"Hi \xff\xff\xfb\xc9 \xff\xfb\x01", OFFER, b"\xff\xf9"].concat();
    let middle = [&vitals, &b"\xff\xfa\x18\x01\xff\xff\xff\xfb\x19 wait"[..], OFFER].concat();
    let before = [&start[..], &challenge(), &middle].concat();
    let first = [&b"\xff\xfa\xc9Broken \xff"[..], &vitals[1..], b"soon"].concat();
    // Raw again right after the login, so the session gets the end of a split command too.
    let rest = [b"Welcome\r\n".as_slice(), &vitals, b"\xff"].concat();
    let after = [&first[..], &frame("Mist.OIDC.Accepted {}"), &rest].concat();
    let expected = [start, middle, first, rest].concat();
    for at in 0..=before.len() {
        assert_eq!(play(&before, at, &after, 0).await.unwrap(), expected, "{at}");
    }
    for then in 0..=after.len() {
        assert_eq!(play(&before, 0, &after, then).await.unwrap(), expected, "{then}");
    }
}

#[tokio::test]
async fn anything_unexpected_from_the_game_ends_it() {
    let start = [OFFER, &challenge()].concat();
    let accepted = frame("Mist.OIDC.Accepted {}");
    let mut broken = challenge();
    *broken.last_mut().unwrap() = 0xf9;
    for (before, after, reason) in [
        (challenge(), vec![], failure::GAME),
        ([OFFER, &accepted].concat(), vec![], failure::GAME),
        (
            [OFFER, &frame("Mist.OIDC.Challenge {}")].concat(),
            vec![],
            failure::GAME,
        ),
        ([OFFER, &broken].concat(), vec![], failure::GAME),
        // An escaped 0xff makes this text, not an offer.
        ([b"\xff\xff\xfb\xc9", &challenge()[..]].concat(), vec![], failure::GAME),
        ([&start[..], &challenge()].concat(), vec![], failure::GAME),
        ([&start[..], &accepted].concat(), vec![], failure::GAME),
        (
            [&start[..], &frame("Mist.OIDC.Refused {}")].concat(),
            vec![],
            failure::REFUSED,
        ),
        (start.clone(), challenge(), failure::GAME),
        (start.clone(), frame("Mist.OIDC.Accepted"), failure::GAME),
        (start.clone(), frame("Mist.OIDC.Other {}"), failure::GAME),
        (start.clone(), frame("Mist.OIDC.Refused {}"), failure::REFUSED),
        (start.clone(), vec![], failure::CLOSED),
        (start.clone(), vec![b'x'; MAX_KEPT + 1], failure::GAME),
        (OFFER.to_vec(), vec![], failure::CLOSED),
    ] {
        let mut wire = before.clone();
        if !after.is_empty() {
            assert_eq!(play(&before, 0, &after, 0).await, Err(reason));
            continue;
        }
        // The browser is still open here, so only the game can end the attempt.
        let (client, mut server) = tokio::io::duplex(1 << 20);
        server.write_all(&wire).await.unwrap();
        wire.clear();
        if reason == failure::CLOSED {
            server.shutdown().await.unwrap();
        }
        let waiting = |_| std::future::pending();
        let result = timeout(Duration::from_secs(5), log_in(client, waiting)).await;
        assert_eq!(result.expect("still waiting").err(), Some(reason), "{before:?}");
    }
}

fn silent(bytes: &[u8]) -> (DuplexStream, impl Future<Output = DuplexStream> + '_) {
    let (client, mut server) = tokio::io::duplex(4096);
    (client, async move {
        server.write_all(bytes).await.unwrap();
        server
    })
}

#[tokio::test(start_paused = true)]
async fn each_wait_has_its_own_end() {
    let start = [OFFER, &challenge()].concat();
    for (bytes, reason) in [
        (&b"By what name?"[..], failure::NOT_OFFERED),
        (&start, failure::EXPIRED),
    ] {
        let (client, server) = silent(bytes);
        let _server = server.await;
        let began = tokio::time::Instant::now();
        let result = log_in(client, |_| async { Ok(ticket()) }).await;
        assert_eq!(result.err(), Some(reason));
        assert_eq!(began.elapsed().as_secs(), 15);
    }
    let (client, server) = silent(&start);
    let _server = server.await;
    let began = tokio::time::Instant::now();
    let result = whole(log_in(client, |_| std::future::pending())).await;
    assert_eq!(result.err(), Some(failure::EXPIRED));
    assert_eq!(began.elapsed().as_secs(), 100);
}

/// Later login messages are the session's to hide, also from the recording.
#[tokio::test]
async fn session_and_recording_see_no_login() {
    let before = [OFFER, &challenge(), b"Hello\r\n"].concat();
    let after = [
        &frame("Mist.OIDC.Accepted {}")[..],
        &frame(r#"Mist.OIDC.Ticket {"ticket":"private-marker"}"#),
        &frame(r#"Char.Vitals {"hp":37}"#),
        b"Ready\r\n",
    ]
    .concat();
    let data = play(&before, 0, &after, 0).await.unwrap();
    let home = tempfile::tempdir().unwrap();
    let mut session = mud_client::Session::new("local", home.path()).unwrap();
    session.connect_with_transport("game.example", 4000, mud_client::Transport::Tls);
    session
        .lua
        .load(
            r#"for _,name in ipairs{"gmcp.Mist","gmcp.Mist.OIDC","gmcp.Mist.OIDC.Ticket"} do
                registerAnonymousEventHandler(name,function() leaked=true end)
            end"#,
        )
        .exec()
        .unwrap();
    session.receive(&data).unwrap();
    session
        .lua
        .load("assert(gmcp.Char.Vitals.hp==37 and not gmcp.Mist and not leaked)")
        .exec()
        .unwrap();
    let shown = session.take_display();
    assert!(shown.contains("Hello") && shown.contains("Ready"), "{shown}");
    let saved = crate::capture::privacy::Filter::default().feed(&data, true);
    let saved = String::from_utf8_lossy(&saved);
    assert!(
        saved.contains("Char.Vitals") && !saved.contains("private-marker"),
        "{saved}"
    );
}

#[test]
fn callback_takes_one_exact_answer() {
    let expected = Expected {
        port: 4567,
        state: "abc",
        issuer: "https://id.example",
    };
    let request =
        |query: &str| format!("GET /callback?{query} HTTP/1.1\r\nHost: 127.0.0.1:4567\r\nCookie: a=b\r\n\r\n");
    let parse = |query: &str| callback_code(&request(&format!("{query}&iss=https://id.example")), &expected);
    for good in [
        "state=abc&code=x%2Fy",
        "code=x/y&state=abc",
        "code=x/y&state=abc&session_state=1&scope=a+b",
    ] {
        assert_eq!(parse(good), Some(Ok("x/y".into())), "{good}");
    }
    for (error, said) in [
        ("access_denied", failure::DENIED),
        ("something_else", failure::DENIED),
        ("invalid_scope", failure::SCOPE),
        ("invalid_target", failure::RESOURCE),
        ("unauthorized_client", failure::CLIENT),
        ("server_error", failure::SERVICE_DOWN),
    ] {
        assert_eq!(
            parse(&format!("state=abc&error={error}&error_description=x")),
            Some(Err(said)),
            "{error}"
        );
    }
    let encoded = request("state=abc&code=x&iss=https%3A%2F%2Fid.example");
    assert_eq!(callback_code(&encoded, &expected), Some(Ok("x".into())));
    // Another provider, or one that does not name itself.
    for answer in ["code=x", "error=access_denied"] {
        for iss in ["", "&iss=", "&iss=https://other.example", "&iss=https://id.example/"] {
            assert_eq!(
                callback_code(&request(&format!("state=abc&{answer}{iss}")), &expected),
                Some(Err(failure::PROVIDER)),
                "{answer}{iss}"
            );
        }
    }
    for bad in [
        "",
        "code=x",
        "state=abc",
        "state=abd&code=x",
        "state=&code=x",
        "state=abd&error=access_denied",
        "error=access_denied",
        "state=abc&code=",
        "state=abc&code=x%0A",
        "state=abc&code=x&code=y",
        "state=abc&state=abc&code=x",
        "state=abc&code=x&error=y",
        "state=abc&code=x&iss=https://id.example",
        "state=abc&code=x&other=1&other=1",
    ] {
        assert_eq!(parse(bad), None, "{bad}");
    }
    let good = request("state=abc&code=x&iss=https://id.example");
    for bad in [
        good.replace("GET", "POST"),
        good.replace("/callback", "/other"),
        good.replace("HTTP/1.1", "HTTP/1.0"),
        good.replace("4567", "4568"),
        good.replace("127.0.0.1", "localhost"),
        good.replace("Host: 127.0.0.1:4567\r\n", ""),
        good.replace("Cookie: a=b", "Host: 127.0.0.1:4567"),
        good.replace("Cookie:", "Cookie :"),
        good.replace("Cookie: a=b", "nonsense"),
        good.trim_end().into(),
    ] {
        assert_eq!(callback_code(&bad, &expected), None, "{bad}");
    }
}

/// A provider and game website on one loopback port. A test changes what they answer.
struct Site {
    port: u16,
    key: KeyPair,
    /// Signs instead of `key`.
    signer: Option<KeyPair>,
    /// The published keys, instead of `key`.
    keys: Option<Value>,
    /// Laid over the good answers. Null takes a field away.
    metadata: Value,
    claims: Value,
    header: Value,
    tokens: Value,
    exchange: (u16, String),
    redirect: &'static str,
    callback: &'static str,
    /// How the provider names itself in the callback.
    iss: Option<&'static str>,
    browser: bool,
    nonce: String,
    pkce: String,
    requests: Vec<String>,
}

fn key() -> KeyPair {
    KeyPair::generate_for(&rcgen::PKCS_ED25519).unwrap()
}

fn jwk(key: &KeyPair) -> Value {
    json!({ "kty": "OKP", "crv": "Ed25519", "x": URL_SAFE_NO_PAD.encode(key.der_bytes()) })
}

fn with(mut good: Value, changes: &Value) -> Value {
    for (name, value) in changes.as_object().into_iter().flatten() {
        good[name] = value.clone();
    }
    good.as_object_mut().unwrap().retain(|_, value| !value.is_null());
    good
}

impl Site {
    fn answer(&mut self, request: &str) -> (u16, String) {
        self.requests.push(request.to_owned());
        let origin = format!("https://127.0.0.1:{}", self.port);
        let path = request.split(' ').nth(1).unwrap();
        if path == self.redirect {
            return (302, String::new());
        }
        let ok = |value: Value| (200, value.to_string());
        match path {
            "/id/.well-known/openid-configuration" => ok(with(
                json!({
                    "issuer": format!("{origin}/id"), "authorization_endpoint": format!("{origin}/authorize"),
                    "token_endpoint": format!("{origin}/token"), "jwks_uri": format!("{origin}/jwks"),
                    "response_types_supported": ["code"], "subject_types_supported": ["public"],
                    "id_token_signing_alg_values_supported": ["RS256", "EdDSA", "HS256", "none"],
                }),
                &self.metadata,
            )),
            "/jwks" => ok(json!({ "keys": self.keys.clone().unwrap_or(json!([jwk(&self.key)])) })),
            "/token" => {
                let form: HashMap<_, _> =
                    url::form_urlencoded::parse(request.split("\r\n\r\n").nth(1).unwrap().as_bytes())
                        .into_owned()
                        .collect();
                assert_eq!(form["code"], "the/code");
                assert_eq!(form["client_id"], "mist");
                assert_eq!(form["resource"], "https://game.example/");
                assert_eq!(
                    URL_SAFE_NO_PAD.encode(Sha256::digest(&form["code_verifier"])),
                    self.pkce
                );
                let now = std::time::SystemTime::UNIX_EPOCH.elapsed().unwrap().as_secs();
                let claims = with(
                    json!({"iss": format!("{origin}/id"), "aud": "mist", "sub": "player", "iat": now, "exp": now + 60,
                        "nonce": self.nonce}),
                    &self.claims,
                );
                let part = |value: Value| URL_SAFE_NO_PAD.encode(value.to_string());
                let body = format!("{}.{}", part(with(json!({"alg": "EdDSA"}), &self.header)), part(claims));
                let signature = self.signer.as_ref().unwrap_or(&self.key).sign(body.as_bytes()).unwrap();
                let token = format!("{body}.{}", URL_SAFE_NO_PAD.encode(signature));
                ok(with(
                    json!({"access_token": "private-marker", "token_type": "Bearer", "id_token": token}),
                    &self.tokens,
                ))
            }
            "/exchange" => {
                assert!(request.starts_with("POST "));
                let head = request.to_ascii_lowercase();
                assert!(head.contains("\r\nauthorization: bearer private-marker\r\n"));
                assert!(head.contains("\r\ncontent-type: application/json\r\n"));
                assert!(request.ends_with(&json!({ "challenge": "a".repeat(64) }).to_string()));
                self.exchange.clone()
            }
            _ => (404, String::new()),
        }
    }
}

/// Runs a whole sign-in against a changed site.
async fn visit(change: impl FnOnce(&mut Site)) -> (Step<Zeroizing<String>>, Vec<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let pair = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap();
    let ca = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(ca.path(), pair.cert.pem()).unwrap();
    let tls = tokio_rustls::rustls::ServerConfig::builder_with_provider(Arc::new(
        tokio_rustls::rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(
        vec![pair.cert.der().clone()],
        PrivatePkcs8KeyDer::from(pair.signing_key.serialize_der()).into(),
    )
    .unwrap();
    let mut site = Site {
        port,
        key: key(),
        signer: None,
        keys: None,
        metadata: Value::Null,
        claims: Value::Null,
        header: Value::Null,
        tokens: Value::Null,
        exchange: (200, json!({ "ticket": *ticket() }).to_string()),
        redirect: "",
        browser: true,
        callback: "code=the%2Fcode&state=STATE",
        iss: Some("https://127.0.0.1:PORT/id"),
        nonce: String::new(),
        pkce: String::new(),
        requests: Vec::new(),
    };
    change(&mut site);
    let mut query = site.callback.to_owned();
    if let Some(iss) = site.iss {
        query += &format!("&iss={}", iss.replace("PORT", &port.to_string()));
    }
    let site = Arc::new(Mutex::new(site));
    let serve = async {
        let tls = tokio_rustls::TlsAcceptor::from(Arc::new(tls));
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let Ok(mut stream) = tls.accept(stream).await else {
                continue;
            };
            let mut request = Vec::new();
            loop {
                let text = String::from_utf8_lossy(&request).to_ascii_lowercase();
                if let Some((head, body)) = text.split_once("\r\n\r\n") {
                    let length = head.split_once("content-length: ").map_or(0, |(_, rest)| {
                        rest.split("\r\n").next().unwrap().parse::<usize>().unwrap()
                    });
                    if body.len() >= length {
                        break;
                    }
                }
                assert!(stream.read_buf(&mut request).await.unwrap() > 0);
            }
            let (status, body) = site.lock().unwrap().answer(std::str::from_utf8(&request).unwrap());
            let head = format!(
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nLocation: /jwks\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(&[head, body].concat().into_bytes()).await;
            let _ = stream.shutdown().await;
        }
    };
    let config = load(config(port).to_string().as_bytes()).ok().unwrap();
    let web = web_client(Some(ca.path())).unwrap();
    let (tx, rx) = tokio::sync::oneshot::channel();
    let id = "a".repeat(64);
    // This browser runs until the sign-in has ended.
    let (ended, running) = std::sync::mpsc::channel::<()>();
    let shared = site.clone();
    let login = sign_in(&config, &web, &id, move |address| {
        // Portable M*st on Windows opens nothing else.
        assert!(crate::browser::valid_target(address), "{address}");
        let address = Url::parse(address).unwrap();
        let fields: HashMap<_, _> = address.query_pairs().into_owned().collect();
        assert_eq!(address.path(), "/authorize");
        assert_eq!(fields["response_type"], "code");
        assert_eq!(fields["client_id"], "mist");
        assert_eq!(fields["scope"], "openid game.login");
        assert_eq!(fields["resource"], "https://game.example/");
        assert_eq!(fields["code_challenge_method"], "S256");
        let mut site = shared.lock().unwrap();
        if !site.browser {
            return false;
        }
        site.nonce = fields["nonce"].clone();
        site.pkce = fields["code_challenge"].clone();
        drop(site);
        tx.send(fields).unwrap();
        running.recv_timeout(Duration::from_secs(10)) == Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
    });
    let browser = async {
        if let Ok(fields) = rx.await {
            let at = fields["redirect_uri"]
                .strip_prefix("http://")
                .unwrap()
                .strip_suffix("/callback")
                .unwrap()
                .to_owned();
            // An unrelated request first, which must not end the attempt.
            for path in ["favicon.ico".to_owned(), format!("callback?{query}")] {
                let mut stream = TcpStream::connect(&at).await.unwrap();
                let path = path.replace("STATE", &fields["state"]);
                let request = format!("GET /{path} HTTP/1.1\r\nHost: {at}\r\n\r\n");
                stream.write_all(request.as_bytes()).await.unwrap();
                let mut page = String::new();
                let _ = stream.read_to_string(&mut page).await;
                assert_eq!(page.contains("Return to M*st"), path.starts_with("callback"));
            }
        }
        std::future::pending::<()>().await
    };
    let result = tokio::select! {
        result = timeout(Duration::from_secs(20), login) => result.unwrap(),
        _ = serve => unreachable!(),
        _ = browser => unreachable!(),
    };
    drop(ended);
    let requests = std::mem::take(&mut site.lock().unwrap().requests);
    (result, requests)
}

#[tokio::test]
async fn signs_in_against_a_provider() {
    let at_hash = URL_SAFE_NO_PAD.encode(&Sha512::digest("private-marker")[..32]);
    for change in [
        (|_| ()) as fn(&mut Site),
        |site| site.claims = json!({"azp": "mist"}),
        |site| site.claims = json!({"aud": ["mist"]}),
        |site| site.tokens = json!({"token_type": "bearer"}),
        // Keys that do not fit are skipped, whatever they are.
        |site| {
            site.header = json!({"kid": "a"});
            site.keys = Some(json!([
                {"kty": "new", "kid": "a"},
                with(jwk(&key()), &json!({"kid": "b"})),
                with(jwk(&key()), &json!({"kid": "a", "use": "enc"})),
                with(jwk(&site.key), &json!({"kid": "a", "use": "sig", "alg": "EdDSA"})),
            ]));
        },
    ] {
        let (result, requests) = visit(change).await;
        assert_eq!(result.as_deref().map(String::as_str), Ok("b".repeat(64).as_str()));
        assert_eq!(requests.len(), 4);
        // The keys as they are after the player's visit, which may have taken a while.
        assert!(requests[2].starts_with("GET /jwks "));
    }
    let (result, _) = visit(|site| site.claims = json!({ "at_hash": at_hash })).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn refuses_what_does_not_check_out() {
    type Case = (&'static str, fn(&mut Site), &'static str, usize);
    let cases: &[Case] = &[
        ("browser", |s| s.browser = false, failure::BROWSER, 1),
        (
            "issuer",
            |s| s.metadata = json!({"issuer": "https://127.0.0.1/id"}),
            failure::PROVIDER,
            1,
        ),
        (
            "plain jwks",
            |s| s.metadata = json!({"jwks_uri": format!("http://127.0.0.1:{}/jwks", s.port)}),
            failure::PROVIDER,
            1,
        ),
        (
            "plain authorize",
            |s| s.metadata = json!({"authorization_endpoint": "http://127.0.0.1/authorize"}),
            failure::PROVIDER,
            1,
        ),
        (
            "plain token",
            |s| s.metadata = json!({"token_endpoint": "http://127.0.0.1/token"}),
            failure::PROVIDER,
            1,
        ),
        (
            "no token endpoint",
            |s| s.metadata = json!({"token_endpoint": null}),
            failure::PROVIDER,
            1,
        ),
        (
            "discovery redirect",
            |s| s.redirect = "/id/.well-known/openid-configuration",
            failure::PROVIDER,
            1,
        ),
        ("jwks redirect", |s| s.redirect = "/jwks", failure::PROVIDER, 3),
        ("token redirect", |s| s.redirect = "/token", failure::PROVIDER, 2),
        ("exchange redirect", |s| s.redirect = "/exchange", failure::EXCHANGE, 4),
        (
            "large reply",
            |s| s.metadata = json!({"x": "x".repeat(MAX_REPLY)}),
            failure::PROVIDER,
            1,
        ),
        (
            "denied",
            |s| s.callback = "error=access_denied&state=STATE",
            failure::DENIED,
            1,
        ),
        (
            "other issuer",
            |s| s.iss = Some("https://other.example"),
            failure::PROVIDER,
            1,
        ),
        ("no issuer", |s| s.iss = None, failure::PROVIDER, 1),
        (
            "token issuer",
            |s| s.claims = json!({"iss": "https://other.example"}),
            failure::PROVIDER,
            3,
        ),
        ("audience", |s| s.claims = json!({"aud": "other"}), failure::PROVIDER, 3),
        (
            "second audience",
            |s| s.claims = json!({"aud": ["mist", "other"]}),
            failure::PROVIDER,
            3,
        ),
        ("azp", |s| s.claims = json!({"azp": "other"}), failure::PROVIDER, 3),
        (
            "expired",
            |s| s.claims = json!({"exp": 1_700_000_000}),
            failure::PROVIDER,
            3,
        ),
        ("no expiry", |s| s.claims = json!({"exp": null}), failure::PROVIDER, 3),
        (
            "just expired",
            |s| s.claims = json!({"exp": jsonwebtoken::get_current_timestamp()}),
            failure::PROVIDER,
            3,
        ),
        (
            "no issue time",
            |s| s.claims = json!({"iat": null}),
            failure::PROVIDER,
            3,
        ),
        ("no subject", |s| s.claims = json!({"sub": null}), failure::PROVIDER, 3),
        (
            "issuer list",
            |s| s.claims = json!({"iss": [format!("https://127.0.0.1:{}/id", s.port)]}),
            failure::PROVIDER,
            3,
        ),
        ("critical", |s| s.header = json!({"crit": ["x"]}), failure::PROVIDER, 3),
        ("key id", |s| s.header = json!({"kid": "a"}), failure::PROVIDER, 3),
        (
            "two keys",
            |s| s.keys = Some(json!([jwk(&s.key), jwk(&key())])),
            failure::PROVIDER,
            3,
        ),
        (
            "key use",
            |s| s.keys = Some(json!([with(jwk(&s.key), &json!({"use": "enc"}))])),
            failure::PROVIDER,
            3,
        ),
        (
            "key algorithm",
            |s| s.keys = Some(json!([with(jwk(&s.key), &json!({"alg": "RS256"}))])),
            failure::PROVIDER,
            3,
        ),
        ("nonce", |s| s.claims = json!({"nonce": "other"}), failure::PROVIDER, 3),
        ("no nonce", |s| s.claims = json!({"nonce": null}), failure::PROVIDER, 3),
        (
            "at_hash",
            |s| s.claims = json!({"at_hash": "AAAA"}),
            failure::PROVIDER,
            3,
        ),
        ("other key", |s| s.signer = Some(key()), failure::PROVIDER, 3),
        ("none", |s| s.header = json!({"alg": "none"}), failure::PROVIDER, 3),
        ("HS256", |s| s.header = json!({"alg": "HS256"}), failure::PROVIDER, 3),
        (
            "unlisted algorithm",
            |s| s.metadata = json!({"id_token_signing_alg_values_supported": ["RS256"]}),
            failure::PROVIDER,
            3,
        ),
        (
            "no id token",
            |s| s.tokens = json!({"id_token": null}),
            failure::PROVIDER,
            2,
        ),
        (
            "token type",
            |s| s.tokens = json!({"token_type": "mac"}),
            failure::PROVIDER,
            3,
        ),
        ("exchange status", |s| s.exchange.0 = 201, failure::EXCHANGE, 4),
        (
            "exchange refused",
            |s| s.exchange = (403, "{}".into()),
            failure::EXCHANGE,
            4,
        ),
        (
            "ticket",
            |s| s.exchange.1 = json!({"ticket": "B".repeat(64)}).to_string(),
            failure::EXCHANGE,
            4,
        ),
        (
            "more than a ticket",
            |s| s.exchange.1 = json!({"ticket": "b".repeat(64), "name": "x"}).to_string(),
            failure::EXCHANGE,
            4,
        ),
    ];
    for (name, change, reason, requests) in cases {
        let (result, seen) = visit(change).await;
        assert_eq!(result.err(), Some(*reason), "{name}");
        assert_eq!(seen.len(), *requests, "{name}");
    }
}

#[tokio::test]
async fn never_asks_without_tls() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let web = web_client(None).unwrap();
    tokio::select! {
        reply = fetch(web.get(url)) => assert!(reply.is_none()),
        _ = listener.accept() => panic!("connected without TLS"),
    }
}

#[test]
fn checks_every_algorithm() {
    let config = load(config(443).to_string().as_bytes()).ok().unwrap();
    let der = |kind| KeyPair::generate_for(kind).unwrap().serialize_der();
    let rsa = EncodingKey::from_rsa_der(&der(&rcgen::PKCS_RSA_SHA256)[26..]); // Without the PKCS #8 header.
    let p256 = EncodingKey::from_ec_der(&der(&rcgen::PKCS_ECDSA_P256_SHA256));
    let p384 = EncodingKey::from_ec_der(&der(&rcgen::PKCS_ECDSA_P384_SHA384));
    let others = [(&p384, Alg::ES384), (&p256, Alg::ES256)].map(|(key, alg)| {
        let jwk = Jwk::from_encoding_key(key, alg).unwrap();
        with(serde_json::to_value(jwk).unwrap(), &json!({"alg": null}))
    });
    let sha256 = &Sha256::digest("access")[..16];
    let sha384 = &Sha384::digest("access")[..24];
    let sha512 = &Sha512::digest("access")[..32];
    for (alg, key, hash) in [
        (Alg::RS256, &rsa, sha256),
        (Alg::RS384, &rsa, sha384),
        (Alg::RS512, &rsa, sha512),
        (Alg::PS256, &rsa, sha256),
        (Alg::PS384, &rsa, sha384),
        (Alg::PS512, &rsa, sha512),
        (Alg::ES256, &p256, sha256),
        (Alg::ES384, &p384, sha384),
    ] {
        let now = jsonwebtoken::get_current_timestamp();
        let claims = |hash| {
            json!({"iss": config.issuer, "aud": "mist", "sub": "player", "iat": now, "exp": now + 60, "nonce": "n",
                "at_hash": URL_SAFE_NO_PAD.encode(hash)})
        };
        let sign = |hash| jsonwebtoken::encode(&jsonwebtoken::Header::new(alg), &claims(hash), key).unwrap();
        let jwk = serde_json::to_value(Jwk::from_encoding_key(key, alg).unwrap()).unwrap();
        let name = format!("{alg:?}");
        let check = |token: &str, jwk: &Value, name: &str| {
            // A key for another algorithm does not get in the way.
            let keys = [jwk.clone(), others[usize::from(alg == Alg::ES384)].clone()];
            check_id_token(&config, token, &keys, &[name.into()], "n", "access").is_some()
        };
        assert!(check(&sign(hash), &jwk, &name), "{name}");
        assert!(!check(&sign(&[0; 16]), &jwk, &name), "{name}: at_hash");
        assert!(!check(&sign(hash), &jwk, "HS256"), "{name}: not offered");
        let mut token = sign(hash);
        let at = token.rfind('.').unwrap() + 8;
        let other = if token.as_bytes()[at] == b'A' { "B" } else { "A" };
        token.replace_range(at..=at, other);
        assert!(!check(&token, &jwk, &name), "{name}: signature");
    }
}
