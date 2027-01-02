//! `--oidc FILE`: signs in with OpenID Connect on the game connection that the session then uses.
//! The session starts afterwards, so scripts, the console and recordings never see a sign-in message.
#[path = "oidc_error.rs"]
mod failure;
use crate::{transport, Options, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use jsonwebtoken::{
    jwk::{AlgorithmParameters, EllipticCurve, Jwk, PublicKeyUse},
    Algorithm as Alg, DecodingKey, Validation,
};
use reqwest::{header, StatusCode};
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::Value;
use sha2::{Digest, Sha256, Sha384, Sha512};
use std::{
    collections::{HashMap, VecDeque},
    future::Future,
    io::{Cursor, Read},
    path::Path,
    time::Duration,
};
use subtle::ConstantTimeEq;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::TcpListener,
    time::timeout,
};
use url::Url;
use zeroize::Zeroizing;

type Step<T> = std::result::Result<T, &'static str>;

const MAX_CONFIG: u64 = 16 * 1024;
const MAX_REPLY: usize = 256 * 1024;
/// What the game may send before the session starts.
const MAX_KEPT: usize = 256 * 1024;
/// Browsers send their cookies for 127.0.0.1 along.
const MAX_CALLBACK: usize = 32 * 1024;
const GAME_WAIT: Duration = Duration::from_secs(15);
const WEB_WAIT: Duration = Duration::from_secs(15);
const WHOLE_ATTEMPT: Duration = Duration::from_secs(100);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Config {
    host: String,
    port: u16,
    issuer: String,
    client_id: String,
    scopes: Vec<String>,
    resource: Option<String>,
    exchange: String,
}

impl Config {
    pub fn load(path: &Path, host: &str, port: u16) -> Step<Self> {
        let mut text = Vec::new();
        std::fs::File::open(path)
            .and_then(|file| file.take(MAX_CONFIG + 1).read_to_end(&mut text))
            .map_err(|_| failure::READ)?;
        if text.len() as u64 > MAX_CONFIG {
            return Err(failure::READ);
        }
        let mut config: Self = object(&text).ok_or(failure::CONFIG)?;
        if !config.host.eq_ignore_ascii_case(host) || config.port != port {
            return Err(failure::OTHER_GAME);
        }
        // RFC 6749, appendix A.
        let visible = |text: &str| !text.is_empty() && text.len() <= 256 && text.bytes().all(|b| b.is_ascii_graphic());
        let urls = [Some(&config.issuer), Some(&config.exchange), config.resource.as_ref()];
        if !urls.into_iter().flatten().all(|url| secure(url))
            || !visible(&config.client_id)
            || config.scopes.len() > 32
            || !config
                .scopes
                .iter()
                .all(|scope| visible(scope) && !scope.contains(['"', '\\']) && scope != "offline_access")
        {
            return Err(failure::CONFIG);
        }
        // `sign_in` always asks for this one.
        config.scopes.retain(|scope| scope != "openid");
        Ok(config)
    }
}

fn secure(text: &str) -> bool {
    text.len() <= 512
        && text.starts_with("https://")
        && text.bytes().all(|b| b.is_ascii_graphic() && b != b'\\')
        && Url::parse(text).is_ok_and(|url| {
            url.username().is_empty() && url.password().is_none() && url.query().is_none() && url.fragment().is_none()
        })
}

/// Serde would also read a struct from a JSON list.
fn object<T: DeserializeOwned>(json: &[u8]) -> Option<T> {
    json.trim_ascii_start().starts_with(b"{").then_some(())?;
    serde_json::from_slice(json).ok()
}

fn hex_id(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The same names that sessions keep from scripts.
fn reserved(payload: &[u8]) -> bool {
    let payload = payload.trim_ascii_start();
    let payload = payload
        .strip_prefix(b"\xef\xbb\xbf")
        .unwrap_or(payload)
        .trim_ascii_start();
    let name = payload.split(|b| b.is_ascii_whitespace() || *b == 0).next();
    let mut parts = name.unwrap_or_default().split(|&b| b == b'.');
    parts.next().is_some_and(|p| p.eq_ignore_ascii_case(b"Mist"))
        && parts.next().is_some_and(|p| p.eq_ignore_ascii_case(b"OIDC"))
}

#[derive(Debug, PartialEq)]
enum Login {
    Challenge(String),
    Accepted,
    Refused,
}

impl Login {
    fn parse(message: &[u8]) -> Option<Self> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Challenge {
            version: u32,
            challenge: String,
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Empty {}
        let message = message.strip_prefix(b"Mist.OIDC.")?;
        let space = message.iter().position(|&b| b == b' ')?;
        match message.split_at(space) {
            (b"Challenge", body) => object::<Challenge>(body)
                .filter(|c| c.version == 1 && hex_id(&c.challenge))
                .map(|c| Self::Challenge(c.challenge)),
            (b"Accepted", body) => object::<Empty>(body).map(|_| Self::Accepted),
            (b"Refused", body) => object::<Empty>(body).map(|_| Self::Refused),
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
enum Telnet {
    Text,
    Command,
    Option(u8),
    FrameOption,
    Frame(u8),
    FrameCommand(u8),
}

const IAC: u8 = 255;
const SB: u8 = 250;
const SE: u8 = 240;
const WILL: u8 = 251;
const GMCP: u8 = 201;

/// The game connection during sign-in. Takes the login messages out and keeps every other byte.
struct Game<S> {
    stream: S,
    unread: VecDeque<u8>,
    kept: Vec<u8>,
    state: Telnet,
    /// Where the current subnegotiation starts in `kept`, and its data.
    start: usize,
    payload: Vec<u8>,
    offered: bool,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Game<S> {
    fn new(stream: S) -> Self {
        Self {
            stream,
            unread: VecDeque::new(),
            kept: Vec::new(),
            state: Telnet::Text,
            start: 0,
            payload: Vec::new(),
            offered: false,
        }
    }

    /// Reads on to the next login message. Once the game has offered GMCP this can be cancelled
    /// at any point without losing a byte.
    async fn login(&mut self) -> Step<Login> {
        loop {
            while let Some(byte) = self.unread.pop_front() {
                let offer = matches!(self.state, Telnet::Option(WILL)) && byte == GMCP;
                if let Some(message) = self.byte(byte)? {
                    // A game must offer GMCP before it uses it.
                    return Login::parse(&message).filter(|_| self.offered).ok_or(failure::GAME);
                }
                if offer && !self.offered {
                    self.offered = true;
                    self.send(b"\xff\xfd\xc9").await?;
                }
            }
            let mut chunk = [0; 4096];
            match self.stream.read(&mut chunk).await {
                Ok(n) if n > 0 => self.unread.extend(&chunk[..n]),
                _ => return Err(failure::CLOSED),
            }
        }
    }

    /// Follows Telnet as `mud_net::telnet` does, and returns a finished login message.
    fn byte(&mut self, byte: u8) -> Step<Option<Vec<u8>>> {
        if self.kept.len() >= MAX_KEPT {
            return Err(failure::GAME);
        }
        self.kept.push(byte);
        self.state = match (self.state, byte) {
            (Telnet::Text, IAC) => {
                self.start = self.kept.len() - 1;
                Telnet::Command
            }
            (Telnet::Text, _) | (Telnet::Option(_), _) => Telnet::Text,
            (Telnet::Command, SB) => Telnet::FrameOption,
            (Telnet::Command, 251..=254) => Telnet::Option(byte),
            (Telnet::Command, _) => Telnet::Text,
            (Telnet::FrameOption, _) => {
                self.payload.clear();
                Telnet::Frame(byte)
            }
            (Telnet::Frame(option), IAC) => Telnet::FrameCommand(option),
            (Telnet::Frame(option), _) | (Telnet::FrameCommand(option), IAC) => {
                self.payload.push(byte);
                Telnet::Frame(option)
            }
            (Telnet::FrameCommand(option), _) => {
                self.state = Telnet::Text;
                if option == GMCP && reserved(&self.payload) {
                    if byte != SE {
                        return Err(failure::GAME);
                    }
                    self.kept.truncate(self.start);
                    return Ok(Some(std::mem::take(&mut self.payload)));
                }
                if byte != SE {
                    // The frame was broken off by another command.
                    self.kept.pop();
                    self.start = self.kept.len() - 1;
                    self.state = Telnet::Command;
                    return self.byte(byte);
                }
                Telnet::Text
            }
        };
        Ok(None)
    }

    async fn send(&mut self, bytes: &[u8]) -> Step<()> {
        self.stream.write_all(bytes).await.map_err(|_| failure::CLOSED)?;
        self.stream.flush().await.map_err(|_| failure::CLOSED)
    }

    /// The connection as the session should see it: first everything that arrived during sign-in.
    fn into_stream(mut self) -> impl AsyncRead + AsyncWrite + Unpin {
        self.kept.extend(self.unread);
        let (read, write) = tokio::io::split(self.stream);
        tokio::io::join(AsyncReadExt::chain(Cursor::new(self.kept), read), write)
    }
}

/// `sign_in` turns the game's challenge into its ticket.
async fn log_in<S, F>(stream: S, sign_in: impl FnOnce(String) -> F) -> Step<Game<S>>
where
    S: AsyncRead + AsyncWrite + Unpin,
    F: Future<Output = Step<Zeroizing<String>>>,
{
    let mut game = Game::new(stream);
    let first = timeout(GAME_WAIT, game.login());
    let Login::Challenge(challenge) = first.await.map_err(|_| failure::NOT_OFFERED)?? else {
        return Err(failure::GAME);
    };
    let ticket = tokio::select! {
        ticket = sign_in(challenge) => ticket?,
        early = game.login() => return Err(match early? {
            Login::Refused => failure::REFUSED,
            _ => failure::GAME,
        }),
    };
    let answer = async {
        let ticket = Zeroizing::new(format!(r#"Mist.OIDC.Ticket {{"ticket":"{}"}}"#, *ticket));
        game.send(b"\xff\xfa\xc9").await?;
        game.send(ticket.as_bytes()).await?;
        game.send(b"\xff\xf0").await?;
        game.login().await
    };
    match timeout(GAME_WAIT, answer).await.map_err(|_| failure::EXPIRED)?? {
        Login::Accepted => Ok(game),
        Login::Refused => Err(failure::REFUSED),
        Login::Challenge(_) => Err(failure::GAME),
    }
}

/// The part of the provider's settings that a sign-in needs (OpenID Connect Discovery, 3).
#[derive(Deserialize)]
struct Provider {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    jwks_uri: String,
    id_token_signing_alg_values_supported: Vec<String>,
}

/// An address that the provider named. Unlike those in the file it may have a query.
fn endpoint(text: &str) -> Step<Url> {
    Url::parse(text)
        .ok()
        .filter(|url| url.scheme() == "https" && url.fragment().is_none())
        .ok_or(failure::PROVIDER)
}

fn web_client(ca: Option<&Path>) -> Step<reqwest::Client> {
    let mut builder = crate::fetch::client();
    if ca.is_some() {
        builder = builder.tls_backend_preconfigured(transport::tls_config(ca).map_err(|_| failure::LOCAL)?);
    }
    builder
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .referer(false)
        .timeout(WEB_WAIT)
        .build()
        .map_err(|_| failure::LOCAL)
}

async fn fetch(request: reqwest::RequestBuilder) -> Option<(StatusCode, Zeroizing<Vec<u8>>)> {
    let mut response = request.send().await.ok()?;
    let mut body = Zeroizing::new(Vec::new());
    while let Some(chunk) = response.chunk().await.ok()? {
        if chunk.len() > MAX_REPLY - body.len() {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    Some((response.status(), body))
}

/// A JSON object that came with status 200.
async fn read<T: DeserializeOwned>(request: reqwest::RequestBuilder) -> Option<T> {
    let (status, body) = fetch(request).await?;
    object(&body).filter(|_| status == StatusCode::OK)
}

fn random() -> Step<Zeroizing<String>> {
    let mut bytes = Zeroizing::new([0; 32]);
    getrandom::fill(&mut *bytes).map_err(|_| failure::LOCAL)?;
    Ok(Zeroizing::new(URL_SAFE_NO_PAD.encode(*bytes)))
}

/// Authorization code flow with PKCE (RFC 8252), then the game's ticket for the access token.
async fn sign_in(
    config: &Config,
    web: &reqwest::Client,
    challenge: &str,
    open: impl FnOnce(&str) -> bool + Send + 'static,
) -> Step<Zeroizing<String>> {
    #[derive(Deserialize)]
    struct Keys {
        keys: Vec<Value>,
    }
    let base = config.issuer.strip_suffix('/').unwrap_or(&config.issuer);
    let provider: Provider = read(web.get(format!("{base}/.well-known/openid-configuration")))
        .await
        .filter(|provider: &Provider| provider.issuer == config.issuer)
        .ok_or(failure::PROVIDER)?;
    let mut address = endpoint(&provider.authorization_endpoint)?;
    let token_endpoint = endpoint(&provider.token_endpoint)?;
    let keys = endpoint(&provider.jwks_uri)?;

    let listener = TcpListener::bind(("127.0.0.1", 0)).await.map_err(|_| failure::LOCAL)?;
    let port = listener.local_addr().map_err(|_| failure::LOCAL)?.port();
    let redirect = format!("http://127.0.0.1:{port}/callback");
    let (state, nonce, verifier) = (random()?, random()?, random()?);
    address
        .query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", &config.client_id)
        .append_pair("redirect_uri", &redirect)
        .append_pair(
            "scope",
            &[&["openid".to_owned()], &config.scopes[..]].concat().join(" "),
        )
        .append_pair("state", &state)
        .append_pair("nonce", &nonce)
        .append_pair("code_challenge", &URL_SAFE_NO_PAD.encode(Sha256::digest(&*verifier)))
        .append_pair("code_challenge_method", "S256")
        .extend_pairs(config.resource.iter().map(|resource| ("resource", resource)));
    let expected = Expected {
        port,
        state: &state,
        issuer: &config.issuer,
    };
    let answer = crate::bridge::browse(move || open(address.as_str()), callback(listener, &expected)).await;
    let code = Zeroizing::new(answer.ok_or(failure::BROWSER)??);

    let form = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("grant_type", "authorization_code")
        .append_pair("code", &code)
        .append_pair("redirect_uri", &redirect)
        .append_pair("client_id", &config.client_id)
        .append_pair("code_verifier", &verifier)
        .extend_pairs(config.resource.iter().map(|resource| ("resource", resource)))
        .finish();
    let request = web
        .post(token_endpoint)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header(header::ACCEPT, "application/json")
        .body(form);
    let access = async {
        #[derive(Deserialize)]
        struct Tokens {
            access_token: String,
            token_type: String,
            id_token: String,
        }
        let tokens: Tokens = read(request).await?;
        let (access, id) = (Zeroizing::new(tokens.access_token), Zeroizing::new(tokens.id_token));
        // Not before the browser: the provider may change its keys while the player signs in.
        let keys: Keys = read(web.get(keys)).await?;
        let offered = &provider.id_token_signing_alg_values_supported;
        check_id_token(config, &id, &keys.keys, offered, &nonce, &access)
            .filter(|_| tokens.token_type.eq_ignore_ascii_case("bearer"))?;
        Some(access)
    };
    let access = access.await.ok_or(failure::PROVIDER)?;
    exchange(config, web, &access, challenge).await.ok_or(failure::EXCHANGE)
}

/// The one key that can have made this signature. Two that fit are refused (OpenID Connect Core, 10.1).
fn signing_key(keys: &[Value], alg: Alg, kid: Option<&str>) -> Option<DecodingKey> {
    // Keys of a kind that we do not know are no reason to refuse the others.
    let mut fitting = keys
        .iter()
        .filter_map(|key| serde_json::from_value::<Jwk>(key.clone()).ok())
        .filter(|key| {
            let kind = match (&key.algorithm, alg) {
                (AlgorithmParameters::EllipticCurve(key), Alg::ES256) => key.curve == EllipticCurve::P256,
                (AlgorithmParameters::EllipticCurve(key), Alg::ES384) => key.curve == EllipticCurve::P384,
                (AlgorithmParameters::OctetKeyPair(key), Alg::EdDSA) => key.curve == EllipticCurve::Ed25519,
                (AlgorithmParameters::RSA(_), alg) => {
                    use Alg::*;
                    matches!(alg, RS256 | RS384 | RS512 | PS256 | PS384 | PS512)
                }
                // Public key signatures only, so never HS256.
                _ => false,
            };
            let common = &key.common;
            kind && kid.is_none_or(|kid| common.key_id.as_deref() == Some(kid))
                && common
                    .public_key_use
                    .as_ref()
                    .is_none_or(|used| *used == PublicKeyUse::Signature)
                && common
                    .key_algorithm
                    .is_none_or(|own| Alg::try_from(own).is_ok_and(|own| own == alg))
        });
    let key = fitting.next()?;
    fitting.next().is_none().then(|| DecodingKey::from_jwk(&key).ok())?
}

/// OpenID Connect Core, 3.1.3.7 and 3.1.3.8.
fn check_id_token(
    config: &Config,
    token: &str,
    keys: &[Value],
    offered: &[String],
    nonce: &str,
    access: &str,
) -> Option<()> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Audience {
        One(String),
        List(Vec<String>),
    }
    #[derive(Deserialize)]
    #[allow(dead_code)] // `sub` and `iat` must be there, and `decode` checks `exp`.
    struct Claims {
        iss: String,
        aud: Audience,
        sub: String,
        exp: f64,
        iat: f64,
        nonce: String,
        azp: Option<String>,
        at_hash: Option<String>,
    }
    let header = jsonwebtoken::decode_header(token).ok()?;
    let alg = header.alg;
    let listed = offered
        .iter()
        .any(|name| name.parse::<Alg>().is_ok_and(|name| name == alg));
    if !listed {
        return None;
    }
    let mut rules = Validation::new(alg);
    rules.leeway = 0;
    rules.reject_tokens_expiring_in_less_than = 1; // `exp` itself is too late.
                                                   // `decode` would accept a token that names us among others, so that is compared below.
    rules.validate_aud = false;
    let key = signing_key(keys, alg, header.kid.as_deref())?;
    let claims = jsonwebtoken::decode::<Claims>(token, &key, &rules).ok()?.claims;
    let ours = match &claims.aud {
        Audience::One(name) => *name == config.client_id,
        Audience::List(names) => *names == [config.client_id.as_str()],
    };
    let hash = match alg {
        Alg::RS256 | Alg::PS256 | Alg::ES256 => Sha256::digest(access).to_vec(),
        Alg::RS384 | Alg::PS384 | Alg::ES384 => Sha384::digest(access).to_vec(),
        // Ed25519 uses SHA-512.
        _ => Sha512::digest(access).to_vec(),
    };
    let hash = URL_SAFE_NO_PAD.encode(&hash[..hash.len() / 2]);
    (ours
        && claims.iss == config.issuer
        && claims.nonce == nonce
        && claims.azp.is_none_or(|party| party == config.client_id)
        && claims.at_hash.is_none_or(|given| given == hash))
    .then_some(())
}

async fn exchange(config: &Config, web: &reqwest::Client, access: &str, challenge: &str) -> Option<Zeroizing<String>> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Ticket {
        ticket: String,
    }
    let bearer = Zeroizing::new(format!("Bearer {access}"));
    let mut bearer = header::HeaderValue::from_str(&bearer).ok()?;
    bearer.set_sensitive(true);
    let request = web
        .post(&config.exchange)
        .header(header::AUTHORIZATION, bearer)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ACCEPT, "application/json")
        .body(serde_json::json!({ "challenge": challenge }).to_string());
    let ticket = Zeroizing::new(read::<Ticket>(request).await?.ticket);
    hex_id(&ticket).then_some(ticket)
}

struct Expected<'a> {
    port: u16,
    state: &'a str,
    issuer: &'a str,
}

/// The provider's answer, or None for a request that is not one.
fn callback_code(request: &str, expected: &Expected) -> Option<Step<String>> {
    let mut lines = request.strip_suffix("\r\n\r\n")?.split("\r\n");
    let query = lines
        .next()?
        .strip_prefix("GET /callback?")?
        .strip_suffix(" HTTP/1.1")?;
    let mut hosts = 0;
    for line in lines {
        let (name, value) = line.split_once(':')?;
        if name.trim() != name {
            return None;
        }
        if name.eq_ignore_ascii_case("host") {
            hosts += 1;
            if value.trim() != format!("127.0.0.1:{}", expected.port) {
                return None;
            }
        }
    }
    // Parameters must not repeat, and unknown ones are ignored (RFC 6749, 3.1 and 4.1.2).
    let mut fields = HashMap::new();
    for (name, value) in url::form_urlencoded::parse(query.as_bytes()) {
        if fields.insert(name, value).is_some() {
            return None;
        }
    }
    let state = fields.get("state")?;
    if hosts != 1 || !bool::from(state.as_bytes().ct_eq(expected.state.as_bytes())) {
        return None;
    }
    let code = match (fields.get("code"), fields.contains_key("error")) {
        (Some(code), false) if !code.is_empty() && code.bytes().all(|b| matches!(b, b' '..=b'~')) => Some(code),
        (None, true) => None,
        _ => return None,
    };
    // RFC 9207. A hostile provider can send the player on to another one, whose answer then arrives
    // here. So the provider must always name itself, also when it does not promise to.
    if fields.get("iss").is_none_or(|iss| iss != expected.issuer) {
        return Some(Err(failure::PROVIDER));
    }
    // RFC 6749, 4.1.2.1 and RFC 8707, 2. The service's own words stay out of the game window.
    Some(
        code.map(|code| code.to_string())
            .ok_or_else(|| match fields["error"].as_ref() {
                "invalid_scope" => failure::SCOPE,
                "invalid_target" => failure::RESOURCE,
                "invalid_request" | "unauthorized_client" | "unsupported_response_type" => failure::CLIENT,
                "server_error" | "temporarily_unavailable" => failure::SERVICE_DOWN,
                _ => failure::DENIED,
            }),
    )
}

async fn callback(listener: TcpListener, expected: &Expected<'_>) -> Step<String> {
    loop {
        let (mut stream, _) = listener.accept().await.map_err(|_| failure::LOCAL)?;
        let read = async {
            let mut request = Vec::new();
            while request.len() < MAX_CALLBACK {
                if stream.read_buf(&mut request).await.ok()? == 0 {
                    return None;
                }
                if request.ends_with(b"\r\n\r\n") {
                    return callback_code(std::str::from_utf8(&request).ok()?, expected);
                }
            }
            None
        };
        if let Ok(Some(answer)) = timeout(Duration::from_secs(2), read).await {
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Type: text/plain\r\n\r\nReturn to M*st to finish signing in. You may close this tab.").await;
            return answer;
        }
    }
}

// Unit tests hand out the results here and never reach the network.
#[cfg(test)]
thread_local! {
    pub static FAKE: std::cell::RefCell<Vec<Step<tokio::io::DuplexStream>>> = Default::default();
}

async fn whole<T>(attempt: impl Future<Output = Step<T>>) -> Step<T> {
    timeout(WHOLE_ATTEMPT, attempt).await.map_err(|_| failure::EXPIRED)?
}

pub(crate) async fn connect(options: &Options) -> Result<transport::Connection> {
    #[cfg(test)]
    match FAKE.with_borrow_mut(|fake| (!fake.is_empty()).then(|| fake.remove(0))) {
        Some(next) => return Ok((Box::new(next?), mud_client::Transport::Tls)),
        None => std::future::pending::<()>().await,
    }
    let config = options.oidc.as_ref().ok_or(failure::CONFIG)?;
    if !config.host.eq_ignore_ascii_case(&options.host) || config.port != options.port {
        return Err(failure::OTHER_GAME.into());
    }
    let attempt = async {
        let web = web_client(options.tls_ca())?;
        let tcp = transport::dial(options).await.map_err(|_| failure::NETWORK)?;
        let name = options.host.clone().try_into().map_err(|_| failure::TLS)?;
        let game = transport::tls_connector(options.tls_ca())
            .map_err(|_| failure::TLS)?
            .connect(name, tcp)
            .await
            .map_err(|_| failure::TLS)?;
        let web = &web;
        log_in(game, |challenge| async move {
            sign_in(config, web, &challenge, crate::bridge::open_browser).await
        })
        .await
    };
    let game = whole(attempt).await?;
    Ok((Box::new(game.into_stream()), mud_client::Transport::Tls))
}

#[cfg(test)]
#[path = "oidc_tests.rs"]
mod tests;
