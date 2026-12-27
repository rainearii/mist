//! Transport for manifest-pinned package downloads. The caller verifies the digest.
use std::io::{self, Error, ErrorKind};
#[cfg(not(target_os = "emscripten"))]
use std::net::SocketAddr;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Duration;

#[cfg(target_os = "emscripten")]
use crate::web::reqwest;
use reqwest::{redirect::Policy, Client, ClientBuilder, StatusCode};

const MAX_ARCHIVE: usize = 32 * 1024 * 1024;

/// Starts every web client, so that all of them can check certificates on this system.
pub fn client() -> ClientBuilder {
    let builder = Client::builder();
    #[cfg(target_os = "android")]
    let builder = crate::transport::bundled_roots(builder);
    builder
}

pub fn builder() -> ClientBuilder {
    client()
        .https_only(true)
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(90))
}

fn network_error(error: reqwest::Error) -> Error {
    let kind = if error.is_timeout() {
        ErrorKind::TimedOut
    } else {
        ErrorKind::Other
    };
    Error::new(kind, error.without_url())
}

pub async fn download(url: &str, bytes: usize) -> io::Result<Vec<u8>> {
    if !(1..=MAX_ARCHIVE).contains(&bytes) {
        return Err(Error::new(ErrorKind::InvalidInput, "invalid asset archive size"));
    }
    let client = builder().build().map_err(network_error)?;
    get(&client, url, bytes).await
}

pub async fn package(url: reqwest::Url) -> io::Result<Vec<u8>> {
    let mut response = builder()
        .build()
        .map_err(network_error)?
        .get(url)
        .send()
        .await
        .map_err(network_error)?;
    if response.status() != StatusCode::OK {
        return Err(Error::other(format!("HTTP {}", response.status())));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(network_error)? {
        if chunk.len() > mud_package::MAX_ARCHIVE as usize - bytes.len() {
            return Err(Error::other("Archive exceeds 48 MiB."));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

/// Address blocks that are not on the public internet, with their prefix length.
const NOT_PUBLIC: &[(IpAddr, u32)] = &{
    const fn v4(a: u8, b: u8, c: u8, bits: u32) -> (IpAddr, u32) {
        (IpAddr::V4(Ipv4Addr::new(a, b, c, 0)), bits)
    }
    const fn v6(a: u16, b: u16, bits: u32) -> (IpAddr, u32) {
        (IpAddr::V6(Ipv6Addr::new(a, b, 0, 0, 0, 0, 0, 0)), bits)
    }
    [
        v4(0, 0, 0, 8),
        v4(10, 0, 0, 8),
        v4(100, 64, 0, 10),
        v4(127, 0, 0, 8),
        v4(169, 254, 0, 16),
        v4(172, 16, 0, 12),
        v4(192, 0, 0, 24),
        v4(192, 0, 2, 24),
        v4(192, 168, 0, 16),
        v4(198, 18, 0, 15),
        v4(198, 51, 100, 24),
        v4(203, 0, 113, 24),
        v4(224, 0, 0, 3),
        v6(0xfc00, 0, 7),
        v6(0xfe80, 0, 10),
        v6(0xfec0, 0, 10),
        v6(0xff00, 0, 8),
        v6(0x2001, 0xdb8, 32),
        v6(0x2001, 0, 23),
        v6(0, 0, 8),
    ]
};

/// The IPv4 address inside an IPv6 one, so that no spelling avoids the table.
fn plain_address(ip: IpAddr) -> IpAddr {
    let IpAddr::V6(v6) = ip else { return ip };
    if v6.is_loopback() {
        return Ipv4Addr::LOCALHOST.into();
    }
    let s = v6.segments();
    let pair = |a: u16, b: u16| IpAddr::V4(Ipv4Addr::from((u32::from(a) << 16) | u32::from(b)));
    match s {
        [0, 0, 0, 0, 0, 0xffff, a, b] | [0x64, 0xff9b, 0, 0, 0, 0, a, b] => pair(a, b),
        [0x2002, a, b, ..] => pair(a, b),
        _ => ip,
    }
}

fn private_block(ip: IpAddr) -> Option<usize> {
    let ip = plain_address(ip);
    NOT_PUBLIC.iter().position(|&(base, bits)| match (ip, base) {
        (IpAddr::V4(ip), IpAddr::V4(base)) => (u32::from(ip) ^ u32::from(base)) >> (32 - bits) == 0,
        (IpAddr::V6(ip), IpAddr::V6(base)) => (u128::from(ip) ^ u128::from(base)) >> (128 - bits) == 0,
        _ => false,
    })
}

/// True unless `ip` is on a private network that the game itself is not on.
pub fn reachable(ip: IpAddr, game: Option<IpAddr>) -> bool {
    private_block(ip).is_none_or(|block| game.and_then(private_block) == Some(block))
}

/// Downloads a file of up to `limit` bytes that the game offered and the player accepted. The game
/// chose the address, so each hop's scheme and network are checked, and the
/// connection goes to the very address that was checked.
#[cfg(not(target_os = "emscripten"))]
pub async fn offered(
    url: reqwest::Url,
    limit: usize,
    game: Option<IpAddr>,
    configure: impl Fn(ClientBuilder) -> ClientBuilder,
) -> io::Result<Vec<u8>> {
    let work = async {
        let mut url = url;
        for _ in 0..6 {
            let mut response = offered_hop(&url, game, &configure).await?;
            if response.status().is_redirection() {
                let next = response
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| url.join(v).ok())
                    .and_then(|v| crate::sharing::destination(v.as_str()))
                    .and_then(|v| reqwest::Url::parse(&v).ok())
                    .ok_or_else(|| Error::other("The download site sent an address M*st cannot use."))?;
                if url.scheme() == "https" && next.scheme() != "https" {
                    return Err(Error::other("The download site switched to an unprotected connection."));
                }
                url = next;
                continue;
            }
            if response.status() != StatusCode::OK {
                return Err(Error::other(format!(
                    "The download site answered HTTP {}.",
                    response.status().as_u16()
                )));
            }
            let mut bytes = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(network_error)? {
                if chunk.len() > limit - bytes.len() {
                    return Err(Error::other(format!("The file is larger than {} MiB.", limit >> 20)));
                }
                bytes.extend_from_slice(&chunk);
            }
            return Ok(bytes);
        }
        Err(Error::other("The download site redirected too many times."))
    };
    tokio::time::timeout(Duration::from_secs(180), work)
        .await
        .unwrap_or_else(|_| Err(Error::new(ErrorKind::TimedOut, "The download took too long.")))
}

#[cfg(not(target_os = "emscripten"))]
async fn offered_hop(
    url: &reqwest::Url,
    game: Option<IpAddr>,
    configure: impl Fn(ClientBuilder) -> ClientBuilder,
) -> io::Result<reqwest::Response> {
    let host = url.host_str().unwrap_or_default();
    let port = url.port_or_known_default().unwrap_or(443);
    let literal = host.trim_start_matches('[').trim_end_matches(']').parse::<IpAddr>();
    let addresses: Vec<SocketAddr> = match literal {
        Ok(ip) => vec![(ip, port).into()],
        Err(_) => tokio::net::lookup_host((host, port))
            .await
            .map_err(|_| Error::other("The download site could not be found."))?
            .collect(),
    };
    if addresses.is_empty() {
        return Err(Error::other("The download site could not be found."));
    }
    if !addresses.iter().all(|a| reachable(a.ip(), game)) {
        return Err(Error::new(
            ErrorKind::PermissionDenied,
            "The download address is on a private network.",
        ));
    }
    let mut builder = configure(builder()).https_only(url.scheme() == "https").no_proxy();
    if literal.is_err() {
        builder = builder.resolve_to_addrs(host, &addresses);
    }
    let client = builder.build().map_err(network_error)?;
    client.get(url.clone()).send().await.map_err(network_error)
}

async fn get(client: &Client, url: &str, bytes: usize) -> io::Result<Vec<u8>> {
    let mut response = client.get(url).send().await.map_err(network_error)?;
    if response.status() != StatusCode::OK {
        return Err(Error::other(format!(
            "asset download returned HTTP {}",
            response.status()
        )));
    }
    let mismatch = || Error::new(ErrorKind::InvalidData, "asset size differs from manifest");
    if response.content_length().is_some_and(|n| n != bytes as u64) {
        return Err(mismatch());
    }
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(network_error)? {
        if chunk.len() > bytes - data.len() {
            return Err(mismatch());
        }
        data.extend_from_slice(&chunk);
    }
    if data.len() != bytes {
        return Err(mismatch());
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio_rustls::{
        rustls::{crypto::aws_lc_rs, pki_types::PrivatePkcs8KeyDer, ServerConfig},
        TlsAcceptor,
    };

    #[tokio::test]
    async fn rejects_cleartext_and_invalid_sizes_before_connecting() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/asset", listener.local_addr().unwrap());
        for size in [0, MAX_ARCHIVE + 1] {
            assert_eq!(download(&url, size).await.unwrap_err().kind(), ErrorKind::InvalidInput);
        }
        assert!(tokio::time::timeout(Duration::from_secs(5), download(&url, 1))
            .await
            .unwrap()
            .is_err());
        assert!(tokio::time::timeout(Duration::from_millis(20), listener.accept())
            .await
            .is_err());
    }

    /// reqwest reports a TLS configuration it does not recognise only at build().
    #[test]
    fn bundled_roots_are_accepted_by_reqwest() {
        crate::transport::bundled_roots(Client::builder()).build().unwrap();
    }

    async fn receive(response: &'static [u8], expected: usize) -> io::Result<Vec<u8>> {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("https://{}/asset", listener.local_addr().unwrap());
        let pair = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap();
        let root = reqwest::Certificate::from_der(pair.cert.der()).unwrap();
        let config = ServerConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![pair.cert.der().clone()],
                PrivatePkcs8KeyDer::from(pair.signing_key.serialize_der()).into(),
            )
            .unwrap();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = TlsAcceptor::from(Arc::new(config)).accept(stream).await.unwrap();
            let mut request = vec![];
            while !request.ends_with(b"\r\n\r\n") {
                request.push(socket.read_u8().await.unwrap());
            }
            socket.write_all(response).await.unwrap();
            socket.shutdown().await.unwrap();
        });
        let client = builder()
            .tls_certs_only([root])
            .no_proxy()
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap();
        let result = get(&client, &url, expected).await;
        tokio::time::timeout(Duration::from_secs(3), server)
            .await
            .unwrap()
            .unwrap();
        result
    }

    #[tokio::test]
    async fn checks_declared_and_streamed_lengths() {
        let chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nab\r\n1\r\nc\r\n0\r\n\r\n";
        assert_eq!(receive(chunked, 3).await.unwrap(), b"abc");
        for size in [2, 4] {
            assert_eq!(receive(chunked, size).await.unwrap_err().kind(), ErrorKind::InvalidData);
        }
        let header = b"HTTP/1.1 200 OK\r\nContent-Length: 15000\r\n\r\n";
        assert_eq!(receive(header, 3).await.unwrap_err().kind(), ErrorKind::InvalidData);
    }

    #[tokio::test]
    async fn rejects_redirects_and_error_pages() {
        let redirect = b"HTTP/1.1 302 Found\r\nLocation: /other\r\nContent-Length: 1\r\n\r\nx";
        assert!(receive(redirect, 1).await.unwrap_err().to_string().contains("302"));
        let missing = b"HTTP/1.1 404 Not Found\r\nContent-Length: 1\r\n\r\nx";
        assert!(receive(missing, 1).await.unwrap_err().to_string().contains("404"));
    }
}
