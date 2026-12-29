//! The proxy between this computer and the game: a SOCKS5 (RFC 1928, 1929) or
//! HTTP CONNECT handshake on the socket that then carries the game. The proxy
//! looks up the game's name. A failure ends the attempt, never bypasses it.
use crate::saved_login::{self, Login};
use base64::prelude::{Engine as _, BASE64_STANDARD};
use std::io::{self, ErrorKind};
use std::net::IpAddr;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use zeroize::Zeroizing;

/// The most an HTTP proxy may say before the game's own data starts.
const REPLY_LIMIT: usize = 8 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    Socks5,
    Http,
}

pub(crate) struct Proxy {
    pub kind: Kind,
    pub host: String,
    pub port: u16,
    pub sign_in: SignIn,
    /// Never shown, logged or taken from the command line.
    pub login: Option<Login>,
}

/// Where the user name and password come from.
pub(crate) enum SignIn {
    None,
    /// Saved by the connection manager for this profile and proxy.
    Saved,
    /// This name, with the password typed in the terminal.
    Ask(String),
}

impl Kind {
    /// SOCKS5 counts each part in one byte. HTTP splits the pair at the first colon.
    fn accepts(self, login: &Login) -> bool {
        let parts = [login.name.as_str(), login.password.as_str()];
        parts.iter().all(|part| saved_login::valid(part) && part.len() <= 255)
            && (self == Self::Socks5 || !login.name.contains(':'))
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Socks5 => "socks5",
            Self::Http => "http",
        }
    }
}

/// Also keeps line breaks out of the HTTP request.
fn valid_host(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 255
        && !host.contains(|c: char| c.is_whitespace() || c.is_control() || "[]/?#@\\".contains(c))
}

impl Proxy {
    /// `socks5://HOST:PORT` or `http://HOST:PORT`. The error never repeats
    /// the value, which could hold a password.
    pub fn parse(text: &str) -> Result<Self, &'static str> {
        const FORM: &str = "expected a proxy as socks5://HOST:PORT or http://HOST:PORT";
        let (kind, address) = text.split_once("://").ok_or(FORM)?;
        let kind = match kind {
            "socks5" => Kind::Socks5,
            "http" => Kind::Http,
            _ => return Err(FORM),
        };
        if address.contains('@') {
            return Err("keep the proxy login out of the address. Use --proxy-user NAME");
        }
        let (host, port) = address.rsplit_once(':').ok_or(FORM)?;
        let bare = host.strip_prefix('[').and_then(|h| h.strip_suffix(']'));
        if bare.is_none() && host.contains(':') {
            return Err(FORM);
        }
        let host = bare.unwrap_or(host);
        let port = port.parse().ok().filter(|&port| port != 0).ok_or(FORM)?;
        if !valid_host(host) {
            return Err(FORM);
        }
        Ok(Self {
            kind,
            host: host.to_owned(),
            port,
            sign_in: SignIn::None,
            login: None,
        })
    }

    /// Reads the login before any script runs.
    #[cfg(not(target_os = "emscripten"))]
    pub fn load_login(&mut self, profile: &str) -> Result<(), String> {
        let login = match &self.sign_in {
            SignIn::None => return Ok(()),
            SignIn::Ask(name) => Login {
                name: name.clone(),
                password: rpassword::prompt_password("Proxy password: ")
                    .map(Zeroizing::new)
                    .map_err(|e| format!("Could not read the proxy password: {e}"))?,
            },
            SignIn::Saved => {
                let target = saved_login::proxy_target(profile, self.kind.name(), &self.host, self.port);
                saved_login::read(&target)
                    .map_err(|error| saved_login::failed("The saved proxy password could not be read.", &error))?
                    .ok_or("No proxy password is saved for this profile and proxy.")?
            }
        };
        if !self.kind.accepts(&login) {
            return Err("The proxy user name or password cannot be used with this kind of proxy.".into());
        }
        self.login = Some(login);
        Ok(())
    }

    /// Asks the proxy to connect to the game. Reads nothing past its reply.
    pub async fn open(
        &self,
        socket: &mut (impl AsyncRead + AsyncWrite + Unpin),
        host: &str,
        port: u16,
    ) -> io::Result<()> {
        if !valid_host(host) {
            return Err(io::Error::new(ErrorKind::InvalidInput, "invalid game address"));
        }
        let done = match self.kind {
            Kind::Socks5 => self.socks5(socket, host, port).await,
            Kind::Http => self.http(socket, host, port).await,
        };
        done.map_err(|error| match error.kind() {
            ErrorKind::UnexpectedEof => io::Error::new(error.kind(), "it closed the connection"),
            _ => error,
        })
    }

    async fn socks5(
        &self,
        socket: &mut (impl AsyncRead + AsyncWrite + Unpin),
        host: &str,
        port: u16,
    ) -> io::Result<()> {
        const NO_LOGIN: u8 = 0;
        const LOGIN: u8 = 2;
        let hello: &[u8] = match self.login {
            Some(_) => &[5, 2, NO_LOGIN, LOGIN],
            None => &[5, 1, NO_LOGIN],
        };
        socket.write_all(hello).await?;
        let mut choice = [0; 2];
        socket.read_exact(&mut choice).await?;
        match (choice, &self.login) {
            ([5, NO_LOGIN], _) => {}
            ([5, LOGIN], Some(login)) => {
                let mut request = Zeroizing::new(Vec::with_capacity(513));
                request.push(1);
                for part in [login.name.as_str(), login.password.as_str()] {
                    let length = u8::try_from(part.len()).ok().filter(|&n| n > 0).ok_or_else(|| {
                        io::Error::new(
                            ErrorKind::InvalidInput,
                            "its user name or password is empty or too long",
                        )
                    })?;
                    request.push(length);
                    request.extend_from_slice(part.as_bytes());
                }
                socket.write_all(&request).await?;
                let mut reply = [0; 2];
                socket.read_exact(&mut reply).await?;
                if reply[1] != 0 {
                    return Err(wrong_login());
                }
            }
            ([5, 0xff], None) => return Err(needs_login()),
            ([5, 0xff], Some(_)) => return Err(wrong_login()),
            _ => return Err(not_a_proxy("SOCKS5")),
        }
        let mut request = vec![5, 1, 0];
        match host.parse() {
            Ok(IpAddr::V4(ip)) => {
                request.push(1);
                request.extend_from_slice(&ip.octets());
            }
            Ok(IpAddr::V6(ip)) => {
                request.push(4);
                request.extend_from_slice(&ip.octets());
            }
            Err(_) => {
                request.push(3);
                request.push(u8::try_from(host.len()).map_err(|_| io::Error::other("the game address is too long"))?);
                request.extend_from_slice(host.as_bytes());
            }
        }
        request.extend_from_slice(&port.to_be_bytes());
        socket.write_all(&request).await?;
        let mut reply = [0; 4];
        socket.read_exact(&mut reply).await?;
        if reply[0] != 5 {
            return Err(not_a_proxy("SOCKS5"));
        }
        if reply[1] != 0 {
            return Err(refused(match reply[1] {
                2 => "it does not allow connections to this game",
                3 | 4 => "it could not find or reach the game",
                5 => "the game refused the connection",
                6 => "the game did not answer in time",
                _ => "it could not connect to the game",
            }));
        }
        // The proxy's own address, which has no use here.
        let rest = match reply[3] {
            1 => 4,
            4 => 16,
            3 => usize::from(socket.read_u8().await?),
            _ => return Err(not_a_proxy("SOCKS5")),
        };
        let mut unused = [0; 255 + 2];
        socket.read_exact(&mut unused[..rest + 2]).await?;
        Ok(())
    }

    async fn http(&self, socket: &mut (impl AsyncRead + AsyncWrite + Unpin), host: &str, port: u16) -> io::Result<()> {
        let target = if host.contains(':') {
            format!("[{host}]:{port}")
        } else {
            format!("{host}:{port}")
        };
        let mut request = Zeroizing::new(format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n"));
        if let Some(login) = &self.login {
            let pair = Zeroizing::new(format!("{}:{}", login.name, login.password.as_str()));
            let coded = Zeroizing::new(BASE64_STANDARD.encode(pair.as_bytes()));
            // One allocation, so no copy of the login is left behind.
            let mut full = Zeroizing::new(String::with_capacity(request.len() + coded.len() + 40));
            for part in [request.as_str(), "Proxy-Authorization: Basic ", coded.as_str(), "\r\n"] {
                full.push_str(part);
            }
            request = full;
        }
        request.push_str("\r\n");
        socket.write_all(request.as_bytes()).await?;
        // Byte by byte: whatever follows the blank line belongs to the game.
        let mut reply = Vec::new();
        while !reply.ends_with(b"\r\n\r\n") {
            if reply.len() == REPLY_LIMIT {
                return Err(io::Error::new(ErrorKind::InvalidData, "its reply is too long"));
            }
            reply.push(socket.read_u8().await?);
            if reply.len() == 5 && reply != b"HTTP/" {
                return Err(not_a_proxy("HTTP"));
            }
        }
        // "HTTP/1.1 200 ..."
        let status = reply
            .get(8..12)
            .filter(|s| s[0] == b' ' && reply.starts_with(b"HTTP/1."))
            .and_then(|s| std::str::from_utf8(&s[1..]).ok()?.parse::<u16>().ok())
            .ok_or_else(|| not_a_proxy("HTTP"))?;
        match status {
            200..=299 => Ok(()),
            407 if self.login.is_some() => Err(wrong_login()),
            407 => Err(needs_login()),
            403 | 405 => Err(refused("it does not allow connections to this game")),
            502..=504 => Err(refused("it could not find or reach the game")),
            _ => Err(refused(&format!("it answered with HTTP error {status}"))),
        }
    }
}

fn refused(reason: &str) -> io::Error {
    io::Error::new(ErrorKind::ConnectionRefused, reason)
}

fn wrong_login() -> io::Error {
    io::Error::new(
        ErrorKind::PermissionDenied,
        "it did not accept the user name and password",
    )
}

fn needs_login() -> io::Error {
    io::Error::new(ErrorKind::PermissionDenied, "it needs a user name and password")
}

fn not_a_proxy(kind: &str) -> io::Error {
    io::Error::new(
        ErrorKind::InvalidData,
        format!(
            "its answer is not from {} {kind} proxy",
            if kind == "HTTP" { "an" } else { "a" }
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_address_and_never_repeats_a_login() {
        let proxy = Proxy::parse("socks5://proxy.example:1080").unwrap();
        assert_eq!(
            (proxy.kind, proxy.host.as_str(), proxy.port),
            (Kind::Socks5, "proxy.example", 1080)
        );
        let proxy = Proxy::parse("http://[::1]:3128").unwrap();
        assert_eq!((proxy.kind, proxy.host.as_str(), proxy.port), (Kind::Http, "::1", 3128));
        for bad in [
            "proxy.example:1080",
            "https://proxy.example:1080",
            "socks5://proxy.example",
            "socks5://proxy.example:0",
            "socks5://:1080",
            "socks5://::1:1080",
            "http://a b:1",
            "http://host/path:1",
            "socks5://pilot:hunter2@proxy.example:1080",
        ] {
            let error = Proxy::parse(bad).err().expect(bad);
            assert!(!error.contains("hunter2"));
        }
    }

    /// Returns what the proxy was sent, the result, and what the game then reads.
    async fn talk(proxy: &Proxy, host: &str, replies: &[u8]) -> (Vec<u8>, io::Result<()>, Vec<u8>) {
        let (mut near, mut far) = tokio::io::duplex(64 * 1024);
        far.write_all(replies).await.unwrap();
        far.shutdown().await.unwrap();
        let result = proxy.open(&mut near, host, 4000).await;
        let mut rest = Vec::new();
        near.read_to_end(&mut rest).await.unwrap();
        drop(near);
        let mut sent = Vec::new();
        far.read_to_end(&mut sent).await.unwrap();
        (sent, result, rest)
    }

    fn proxy(kind: Kind, login: bool) -> Proxy {
        Proxy {
            kind,
            host: "proxy.example".into(),
            port: 1080,
            sign_in: SignIn::None,
            login: login.then(|| Login {
                name: "pilot".into(),
                password: "hunter2".to_owned().into(),
            }),
        }
    }

    #[tokio::test]
    async fn socks5_sends_the_name_and_leaves_the_games_first_bytes() {
        let reply = b"\x05\x02\x01\x00\x05\x00\x00\x03\x03abc\x00\x01Welcome";
        let (sent, result, rest) = talk(&proxy(Kind::Socks5, true), "game.example", reply).await;
        result.unwrap();
        assert_eq!(rest, b"Welcome");
        assert_eq!(
            sent,
            b"\x05\x02\x00\x02\x01\x05pilot\x07hunter2\x05\x01\x00\x03\x0cgame.example\x0f\xa0"
        );
        let reply = b"\x05\x00\x05\x00\x00\x01\x7f\0\0\x01\x00\x01Hi";
        let (sent, result, rest) = talk(&proxy(Kind::Socks5, false), "::1", reply).await;
        result.unwrap();
        assert_eq!(rest, b"Hi");
        assert!(sent.starts_with(b"\x05\x01\x00\x05\x01\x00\x04\0\0"), "{sent:?}");
    }

    #[tokio::test]
    async fn http_sends_the_name_and_leaves_the_games_first_bytes() {
        let reply = b"HTTP/1.1 200 OK\r\nContent-Length: 7\r\n\r\nWelcome";
        let (sent, result, rest) = talk(&proxy(Kind::Http, true), "game.example", reply).await;
        result.unwrap();
        assert_eq!(rest, b"Welcome");
        assert_eq!(
            String::from_utf8(sent).unwrap(),
            "CONNECT game.example:4000 HTTP/1.1\r\nHost: game.example:4000\r\n\
             Proxy-Authorization: Basic cGlsb3Q6aHVudGVyMg==\r\n\r\n"
        );
    }

    #[tokio::test]
    async fn refusals_are_plain_and_hold_no_login() {
        let cases: &[(Kind, bool, &[u8], &str)] = &[
            (Kind::Socks5, true, b"\x05\x02\x01\x01", "did not accept"),
            (Kind::Socks5, false, b"\x05\xff", "needs a user name"),
            (Kind::Socks5, false, b"\x05\x02", "not from a SOCKS5"),
            (Kind::Socks5, false, b"HTTP/1.1 400", "not from a SOCKS5"),
            (
                Kind::Socks5,
                false,
                b"\x05\x00\x05\x04\x00\x01",
                "could not find or reach",
            ),
            (Kind::Socks5, false, b"\x05", "closed the connection"),
            (Kind::Http, true, b"HTTP/1.1 407 No\r\n\r\n", "did not accept"),
            (Kind::Http, false, b"HTTP/1.1 407 No\r\n\r\n", "needs a user name"),
            (Kind::Http, false, b"HTTP/1.1 502 No\r\n\r\n", "could not find or reach"),
            (Kind::Http, false, b"SSH-2.0-x\r\n\r\n", "not from an HTTP"),
            (Kind::Http, false, b"HTTP/1.1 200 OK\r\n", "closed the connection"),
        ];
        for (kind, login, reply, expected) in cases {
            let (_, result, _) = talk(&proxy(*kind, *login), "game.example", reply).await;
            let error = result.unwrap_err().to_string();
            assert!(error.contains(expected), "{expected}: {error}");
            assert!(!error.contains("hunter2") && !error.contains("pilot"));
        }
    }

    #[tokio::test]
    async fn an_endless_http_reply_is_cut_off() {
        let mut reply = b"HTTP/1.1 200 OK\r\nX: ".to_vec();
        reply.resize(40 * 1024, b'a');
        reply.extend_from_slice(b"\r\n\r\n");
        let (_, result, rest) = talk(&proxy(Kind::Http, false), "game.example", &reply).await;
        assert!(result.unwrap_err().to_string().contains("too long"));
        assert_eq!(rest.len(), reply.len() - REPLY_LIMIT);
    }

    #[tokio::test]
    async fn a_game_name_cannot_add_lines_to_the_request() {
        for host in ["game\r\nX: y", "game example", "user@game", ""] {
            for kind in [Kind::Http, Kind::Socks5] {
                let (sent, result, _) = talk(&proxy(kind, false), host, b"").await;
                assert_eq!(result.unwrap_err().kind(), ErrorKind::InvalidInput);
                assert!(sent.is_empty());
            }
        }
    }
}
