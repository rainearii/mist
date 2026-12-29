//! Verified TLS and SSH connections for MUD gateways. The game loop receives
//! a byte stream only after the selected transport is ready.
use std::cell::Cell;
use std::error::Error;
use std::io::{self, IsTerminal, Read, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use mud_client::Transport;
use russh::keys::ssh_key::known_hosts::{HostPatterns, KnownHosts};
use russh::keys::{self, HashAlg, PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use russh::{client, ChannelId, ChannelMsg, ChannelStream};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio::time::{timeout, timeout_at};
use tokio_rustls::rustls::{
    crypto::aws_lc_rs,
    pki_types::{pem::PemObject, CertificateDer, ServerName},
    ClientConfig, RootCertStore,
};
use tokio_rustls::TlsConnector;
use zeroize::Zeroizing;

use super::{Options, Result};
use crate::certificates::{self, Fingerprint, Refused, Verifier};
use crate::profile_protocol::{Certificate, Request, SshAnswer, SshPrompt};
use crate::proxy::Proxy;
use std::sync::{mpsc::SyncSender, Mutex, OnceLock};
use tokio::sync::oneshot;

// A game process has exactly one fixed SSH endpoint. Replies arrive on
// its private stdin relay, even while the console and Lua loop are offline.
static PIPE: OnceLock<SyncSender<Vec<u8>>> = OnceLock::new();
type Reply = oneshot::Sender<Option<Zeroizing<String>>>;
static PENDING: Mutex<Option<(String, Reply)>> = Mutex::new(None);

pub(crate) fn enable_prompts(tx: SyncSender<Vec<u8>>) {
    let _ = PIPE.set(tx);
}

/// Ignored unless the id matches the pending question.
pub(crate) fn answer(response: SshAnswer) {
    let mut pending = PENDING.lock().unwrap();
    if pending.as_ref().is_some_and(|(id, _)| *id == response.id) {
        let (_, sender) = pending.take().unwrap();
        let _ = sender.send(response.answer.map(Zeroizing::new));
    }
}

async fn prompt(question: SshPrompt) -> io::Result<Zeroizing<String>> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|e| io::Error::other(e.to_string()))?;
    let id = bytes.iter().map(|n| format!("{n:02x}")).collect::<String>();
    let about_certificate = question.certificate.is_some();
    let packet = serde_json::to_vec(&Request::Ssh(SshPrompt {
        id: id.clone(),
        ..question
    }))?;
    let (tx, rx) = oneshot::channel();
    *PENDING.lock().unwrap() = Some((id, tx));
    PIPE.get()
        .unwrap()
        .try_send(packet)
        .map_err(|_| io::Error::other("Connection prompt unavailable"))?;
    rx.await.ok().flatten().ok_or_else(|| {
        io::Error::other(if about_certificate {
            "Certificate not trusted. Nothing was sent to the game"
        } else {
            "SSH connection cancelled"
        })
    })
}

fn question(address: String) -> SshPrompt {
    SshPrompt {
        id: String::new(),
        address,
        fingerprint: None,
        certificate: None,
        problem: None,
    }
}

#[derive(Default)]
pub(crate) struct DesktopSsh {
    pub connected: Option<Connection>,
    /// How the first TLS attempt ended, made before scripts could run.
    pub early: Option<io::Result<Result<Connection>>>,
    /// The game's own address on the last connection. None through a proxy,
    /// which has another address.
    pub peer: Cell<Option<IpAddr>>,
    unlocked: OnceLock<Arc<keys::PrivateKey>>,
}

/// Settles trust questions before scripts can print, then seals the prompt channel.
pub(crate) async fn prepare(options: &mut Options) -> Result<()> {
    let launcher = PIPE.get().is_some();
    if options.ssh.is_some() && launcher {
        let socket = match dial(options).await {
            Err(error) if options.proxy.is_some() => {
                let mut notice = question(format!("{}:{}", options.host, options.port));
                notice.problem = Some(error.to_string());
                let _ = prompt(notice).await;
                return Err(error.into());
            }
            other => other?,
        };
        options.ssh_session.connected = Some(negotiate(socket, options, Prompts::Launcher).await?);
    } else if options.tls && !options.signs_in_with_browser() && (launcher || attended()) {
        options.ssh_session.early = Some(first_tls(options, launcher).await?);
    } else {
        return Ok(());
    }
    if launcher {
        // Write synchronously, ahead of any script output, to seal the
        // prompt channel for the lifetime of this game process.
        let key = std::env::var("MUD_PROFILE_PIPE")?;
        writeln!(
            io::stdout().lock(),
            "\n{key}{}",
            serde_json::to_string(&Request::SshFinished)?
        )?;
    }
    Ok(())
}

fn attended() -> bool {
    io::stdin().is_terminal() && io::stderr().is_terminal()
}

/// An error means that the player did not trust the certificate. The refused
/// connection is closed before the question and replaced after it.
async fn first_tls(options: &Options, launcher: bool) -> Result<io::Result<Result<Connection>>> {
    let refused = match tls_attempt(options, None).await {
        Ok(Err(error)) => match error.downcast::<Refused>() {
            Ok(refused) if refused.can_be_trusted() => refused,
            Ok(refused) => return Ok(Ok(Err(refused))),
            Err(error) => return Ok(Ok(Err(error))),
        },
        other => return Ok(other),
    };
    if launcher {
        let mut ask = question(refused.address.clone());
        ask.fingerprint = Some(refused.shown_fingerprint());
        ask.certificate = Some(Certificate {
            reasons: refused.reasons.clone(),
            dates: refused.dates.clone(),
        });
        if timeout(Duration::from_secs(600), prompt(ask)).await??.as_str() != "trust" {
            return Err("Certificate not trusted. Nothing was sent to the game".into());
        }
    } else {
        eprint!(
            "{refused}\nCompare the fingerprint with one from the game's website or staff.\n\
             Type yes to trust this certificate for {}, or press Enter to stop: ",
            refused.address
        );
        let mut line = String::new();
        io::stdin().read_line(&mut line)?;
        if !line.trim().eq_ignore_ascii_case("yes") {
            return Err("Certificate not trusted. Nothing was sent to the game".into());
        }
    }
    let result = tls_attempt(options, Some(refused.fingerprint)).await;
    if matches!(result, Ok(Ok(_))) {
        // The server has now proved that it holds this certificate's key.
        certificates::trust(&options.home, &refused.address, &refused.fingerprint)?;
    }
    Ok(result)
}

async fn tls_attempt(options: &Options, approved: Option<Fingerprint>) -> io::Result<Result<Connection>> {
    let socket = dial(options).await?;
    Ok(tls(socket, options, approved).await)
}

async fn tls(socket: TcpStream, options: &Options, approved: Option<Fingerprint>) -> Result<Connection> {
    let place = (options.home.as_path(), options.host.as_str(), options.port);
    let provider = Arc::new(aws_lc_rs::default_provider());
    let verifier = Arc::new(Verifier::new(
        roots(options.tls_ca())?,
        provider.clone(),
        place,
        approved,
    )?);
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .dangerous()
        .with_custom_certificate_verifier(verifier.clone())
        .with_no_client_auth();
    let name = ServerName::try_from(options.host.clone())?;
    let handshake = TlsConnector::from(Arc::new(config)).connect(name, socket);
    match timeout(CONNECT_TIMEOUT, handshake).await? {
        Ok(stream) => Ok((Box::new(stream), Transport::Tls)),
        Err(error) => Err(match verifier.take_refusal() {
            Some(refused) => refused.into(),
            None => error.into(),
        }),
    }
}

pub trait Stream: AsyncRead + AsyncWrite + Unpin {}
impl<T: AsyncRead + AsyncWrite + Unpin> Stream for T {}

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);

/// Opens the TCP connection, through the proxy if there is one. Gives up after 20 seconds.
pub async fn dial(options: &Options) -> io::Result<TcpStream> {
    options.ssh_session.peer.set(None);
    if let Some(proxy) = &options.proxy {
        return dial_proxy(proxy, &options.host, options.port, CONNECT_TIMEOUT).await;
    }
    let connect = TcpStream::connect((options.host.as_str(), options.port));
    let socket = timeout(CONNECT_TIMEOUT, connect)
        .await
        .unwrap_or_else(|late| Err(late.into()))
        .map_err(|error| {
            let reason = format!("Could not reach {}:{}: {error}", options.host, options.port);
            io::Error::new(error.kind(), reason)
        })?;
    socket.set_nodelay(true)?;
    #[cfg(windows)]
    hold_more(&socket);
    options.ssh_session.peer.set(socket.peer_addr().ok().map(|at| at.ip()));
    Ok(socket)
}

/// Windows holds 64 KB of what the game sends, one read of ours. A long burst
/// would wait for the game's computer after each. Linux grows this by itself.
#[cfg(windows)]
fn hold_more(socket: &TcpStream) {
    // It is only slower without.
    let _ = socket2::SockRef::from(socket).set_recv_buffer_size(1024 * 1024);
}

/// Never touches the game's address: only the proxy sees it.
async fn dial_proxy(proxy: &Proxy, host: &str, port: u16, limit: Duration) -> io::Result<TcpStream> {
    let deadline = tokio::time::Instant::now() + limit;
    let connect = TcpStream::connect((proxy.host.as_str(), proxy.port));
    let mut socket = timeout_at(deadline, connect)
        .await
        .unwrap_or_else(|late| Err(late.into()))
        .map_err(|error| {
            let reason = format!("Could not reach the proxy {}:{}: {error}", proxy.host, proxy.port);
            io::Error::new(error.kind(), reason)
        })?;
    socket.set_nodelay(true)?;
    #[cfg(windows)]
    hold_more(&socket);
    timeout_at(deadline, proxy.open(&mut socket, host, port))
        .await
        .unwrap_or_else(|_| Err(io::Error::new(io::ErrorKind::TimedOut, "it took too long to answer")))
        .map_err(|error| {
            let reason = format!(
                "The proxy {}:{} did not connect to the game: {error}",
                proxy.host, proxy.port
            );
            io::Error::new(error.kind(), reason)
        })?;
    Ok(socket)
}

impl Options {
    // A private trust bundle applies only to the original host, across ports.
    pub(crate) fn tls_ca(&self) -> Option<&Path> {
        self.ca
            .as_ref()
            .filter(|(host, _)| host.eq_ignore_ascii_case(&self.host))
            .map(|(_, path)| path.as_path())
    }
}

pub(crate) type Connection = (Box<dyn Stream>, Transport);

/// Failures worth another try. A certificate error is not one.
pub(crate) fn transient_tls(error: &(dyn Error + 'static)) -> bool {
    use io::ErrorKind::*;
    error.is::<tokio::time::error::Elapsed>()
        || error.downcast_ref::<io::Error>().is_some_and(|e| {
            matches!(
                e.kind(),
                TimedOut
                    | ConnectionAborted
                    | ConnectionReset
                    | BrokenPipe
                    | Interrupted
                    | UnexpectedEof
                    | NotConnected
            )
        })
}

/// Who may ask for a passphrase.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Prompts {
    Terminal,
    Launcher,
    Disabled,
}

impl Prompts {
    pub(crate) fn for_session(input_open: bool, automatic: bool) -> Self {
        if input_open || automatic || PIPE.get().is_some() {
            Self::Disabled
        } else {
            Self::Terminal
        }
    }

    fn terminal(self, read: impl FnOnce() -> io::Result<String>) -> Result<String> {
        if self != Self::Terminal {
            return Err("SSH retries require an agent or a key that is already unlocked".into());
        }
        Ok(read()?)
    }
}

/// SSH, TLS or plain, as the options say.
pub async fn negotiate(socket: TcpStream, options: &Options, prompts: Prompts) -> Result<(Box<dyn Stream>, Transport)> {
    if let Some(user) = &options.ssh {
        return ssh(socket, user, options, prompts).await;
    }
    if options.tls {
        return tls(socket, options, None).await;
    }
    Ok((Box::new(socket), Transport::Telnet))
}

pub(crate) fn tls_connector(ca: Option<&Path>) -> Result<TlsConnector> {
    Ok(TlsConnector::from(Arc::new(tls_config(ca)?)))
}

fn roots(ca: Option<&Path>) -> Result<RootCertStore> {
    let mut roots = RootCertStore::empty();
    if let Some(path) = ca {
        for certificate in CertificateDer::pem_file_iter(path)? {
            roots.add(certificate?)?;
        }
        if roots.is_empty() {
            return Err("no certificates in TLS CA file".into());
        }
    } else {
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    }
    Ok(roots)
}

/// Never accepts a certificate that a player trusted for one game.
pub(crate) fn tls_config(ca: Option<&Path>) -> Result<ClientConfig> {
    let config = ClientConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()?
        .with_root_certificates(roots(ca)?)
        .with_no_client_auth();
    Ok(config)
}

/// Android's system verifier is a Java API that this child process cannot call,
/// so web requests there use the same bundled roots as game connections.
#[cfg(any(target_os = "android", test))]
pub(crate) fn bundled_roots(builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    match tls_config(None) {
        Ok(config) => builder.tls_backend_preconfigured(config),
        // An unusable value makes build() fail instead of falling back to the system verifier.
        Err(_) => builder.tls_backend_preconfigured(()),
    }
}

struct HostKeys {
    path: PathBuf,
    address: String,
    accept_new: bool,
    ask: bool,
    /// The channels that the server itself ended.
    ended: Arc<Mutex<Vec<ChannelId>>>,
}

impl HostKeys {
    /// Keep pins separate from the user's OpenSSH files. Lock while comparing
    /// and recording, so simultaneous first connections cannot pin two keys.
    fn verify(&self, key: &keys::PublicKey) -> io::Result<()> {
        let fingerprint = key.fingerprint(HashAlg::Sha256).to_string();
        // regular creates new files with mode 0600. Reading the pinned keys
        // under the lock leaves the cursor at EOF for any subsequent append.
        let mut file = match crate::storage::regular(&self.path, self.accept_new) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Err(self.unknown(&fingerprint)),
            Err(error) => return Err(error),
        };
        if self.accept_new {
            file.try_lock()?;
        } else {
            file.try_lock_shared()?;
        }
        let mut pins = String::new();
        file.read_to_string(&mut pins)?;
        let mut known = false;
        for entry in KnownHosts::new(&pins) {
            let entry = entry.map_err(io::Error::other)?;
            let HostPatterns::Patterns(hosts) = entry.host_patterns() else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "hashed hostnames are unsupported in Mist known_hosts",
                ));
            };
            if entry.marker().is_some() || hosts.iter().any(|host| host.contains(['!', '*', '?'])) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Mist known_hosts requires exact hosts without markers",
                ));
            }
            if hosts.iter().any(|host| host.eq_ignore_ascii_case(&self.address)) {
                if entry.public_key().key_data() != key.key_data() {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        format!("SSH host key changed for {}. Refusing connection", self.address),
                    ));
                }
                known = true;
            }
        }
        if known {
            return Ok(());
        }
        if !self.accept_new {
            return Err(self.unknown(&fingerprint));
        }
        if !pins.is_empty() && !pins.ends_with('\n') {
            writeln!(file)?;
        }
        writeln!(file, "{} {}", self.address, key.to_openssh().map_err(io::Error::other)?)?;
        file.sync_data()?;
        eprintln!("Recorded SSH host key for {} {fingerprint}", self.address);
        Ok(())
    }
    fn unknown(&self, fingerprint: &str) -> io::Error {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!(
                "unknown SSH host {} {fingerprint}. Verify the fingerprint before using --accept-new",
                self.address
            ),
        )
    }
}

impl client::Handler for HostKeys {
    type Error = Box<dyn std::error::Error + Send + Sync>;
    async fn check_server_key(&mut self, key: &PublicKeyOrCertificate) -> std::result::Result<bool, Self::Error> {
        let PublicKeyOrCertificate::PublicKey { key, .. } = key else {
            return Err("SSH host certificates are unsupported".into());
        };
        if let Err(error) = self.verify(key) {
            if !self.ask || error.kind() != io::ErrorKind::NotFound {
                return Err(error.into());
            }
            self.ask = false;
            let mut ask = question(self.address.clone());
            ask.fingerprint = Some(key.fingerprint(HashAlg::Sha256).to_string());
            if prompt(ask).await?.as_str() != "trust" {
                return Err("SSH host key declined".into());
            }
            // Pin the exact key presented in this handshake. Recheck the
            // file under lock in case another process pinned a different key.
            Self {
                path: self.path.clone(),
                address: self.address.clone(),
                accept_new: true,
                ask: false,
                ended: self.ended.clone(),
            }
            .verify(key)?;
        }
        Ok(true)
    }

    async fn channel_eof(&mut self, id: ChannelId, _: &mut client::Session) -> std::result::Result<(), Self::Error> {
        self.ended.lock().unwrap().push(id);
        Ok(())
    }

    async fn channel_close(&mut self, id: ChannelId, _: &mut client::Session) -> std::result::Result<(), Self::Error> {
        self.ended.lock().unwrap().push(id);
        Ok(())
    }
}

/// An SSH channel reads as ended when the network fails, too. This tells that
/// apart from a session that the server ended.
struct SshStream {
    channel: ChannelStream<client::Msg>,
    id: ChannelId,
    ended: Arc<Mutex<Vec<ChannelId>>>,
}

impl AsyncRead for SshStream {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let before = buffer.filled().len();
        let read = Pin::new(&mut self.channel).poll_read(cx, buffer);
        let nothing = buffer.remaining() > 0 && buffer.filled().len() == before;
        if matches!(read, Poll::Ready(Ok(()))) && nothing && !self.ended.lock().unwrap().contains(&self.id) {
            return Poll::Ready(Err(io::Error::new(
                io::ErrorKind::ConnectionReset,
                "the SSH connection broke",
            )));
        }
        read
    }
}

impl AsyncWrite for SshStream {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, bytes: &[u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.channel).poll_write(cx, bytes)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.channel).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.channel).poll_shutdown(cx)
    }
}

#[cfg(unix)]
fn warn_identity_permissions(path: &Path, mut output: impl Write) {
    use std::os::unix::fs::PermissionsExt;

    // Shared filesystems can report synthetic modes. Warn without
    // rejecting the key or printing an untrusted path on the terminal.
    if path.metadata().is_ok_and(|m| m.permissions().mode() & 0o044 != 0) {
        let _ = writeln!(
            output,
            "Warning: SSH private key is readable by group or others. Use mode 0600 where supported."
        );
    }
}

fn unlock(path: &Path, passphrase: &str) -> Result<keys::PrivateKey> {
    keys::load_secret_key(path, Some(passphrase))
        .map_err(|error| format!("Could not unlock the SSH key. Check the passphrase. ({error})").into())
}

async fn authenticate(
    session: &mut client::Handle<HostKeys>,
    user: &str,
    options: &Options,
    prompts: Prompts,
) -> Result<bool> {
    if options.password {
        let password = prompts.terminal(|| rpassword::prompt_password("SSH password: "))?;
        return Ok(session.authenticate_password(user, password).await?.success());
    }
    if let Some(key) = options.ssh_session.unlocked.get() {
        let identity = PrivateKeyWithHashAlg::new(key.clone(), None);
        return Ok(session.authenticate_publickey(user, identity).await?.success());
    }
    if let Some(path) = &options.identity {
        #[cfg(unix)]
        warn_identity_permissions(path, io::stderr().lock());
        let key = match keys::load_secret_key(path, None) {
            Err(keys::Error::KeyIsEncrypted) => {
                let pass = if prompts == Prompts::Launcher {
                    prompt(question(format!("{}:{}", options.host, options.port))).await?
                } else {
                    Zeroizing::new(prompts.terminal(|| rpassword::prompt_password("SSH key passphrase: "))?)
                };
                let key = Arc::new(unlock(path, &pass)?);
                // A window can redial after its prompts are gone.
                if options.reconnect || prompts == Prompts::Launcher {
                    let _ = options.ssh_session.unlocked.set(key.clone());
                }
                key
            }
            result => Arc::new(result.map_err(|error| {
                format!("Could not read the SSH private key. Check its path in the connection settings. ({error})")
            })?),
        };
        let identity = PrivateKeyWithHashAlg::new(key, None);
        return Ok(session.authenticate_publickey(user, identity).await?.success());
    }
    #[cfg(any(unix, windows))]
    {
        use keys::agent::{client::AgentClient, AgentIdentity};
        #[cfg(unix)]
        let mut agent = AgentClient::connect_env().await?;
        #[cfg(windows)]
        let mut agent = AgentClient::connect_named_pipe(r"\\.\pipe\openssh-ssh-agent")
            .await
            .map_err(|e| format!("cannot connect to Windows OpenSSH agent ({e}). Start ssh-agent or use --identity or --ssh-password"))?;
        for identity in agent.request_identities().await? {
            if let AgentIdentity::PublicKey { key, .. } = identity {
                if session
                    .authenticate_publickey_with(user, key, None, &mut agent)
                    .await?
                    .success()
                {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
    #[cfg(not(any(unix, windows)))]
    Err("supply --identity or --ssh-password on this platform".into())
}

fn ssh_config() -> client::Config {
    client::Config {
        keepalive_interval: Some(Duration::from_secs(30)),
        keepalive_max: 3,
        ..Default::default()
    }
}

// russh 0.66 spawns a task before key exchange completes. During key
// exchange it does not poll the handle channel, so dropping the future
// alone can leave the task waiting for a packet from a silent peer.
struct PendingSsh(Option<std::net::TcpStream>);
impl Drop for PendingSsh {
    fn drop(&mut self) {
        if let Some(socket) = self.0.take() {
            let _ = socket.shutdown(std::net::Shutdown::Both);
        }
    }
}

async fn ssh(
    socket: TcpStream,
    user: &str,
    options: &Options,
    prompts: Prompts,
) -> Result<(Box<dyn Stream>, Transport)> {
    let socket = socket.into_std()?;
    let mut pending = PendingSsh(Some(socket.try_clone()?));
    let socket = TcpStream::from_std(socket)?;
    let ended = Arc::<Mutex<Vec<ChannelId>>>::default();
    let keys = HostKeys {
        ended: ended.clone(),
        path: crate::ssh_pins::path(&options.home)?,
        address: if options.port == 22 {
            options.host.to_ascii_lowercase()
        } else {
            format!("[{}]:{}", options.host.to_ascii_lowercase(), options.port)
        },
        accept_new: options.accept_new,
        ask: prompts == Prompts::Launcher && !options.accept_new,
    };
    let session = timeout(
        if keys.ask {
            Duration::from_secs(120)
        } else {
            CONNECT_TIMEOUT
        },
        client::connect_stream(Arc::new(ssh_config()), socket, keys),
    )
    .await?;
    let mut session = session.map_err(|error| io::Error::other(error.to_string()))?;
    if !timeout(
        Duration::from_secs(90),
        authenticate(&mut session, user, options, prompts),
    )
    .await??
    {
        return Err("SSH authentication failed".into());
    }
    let connection: Result<Connection> = timeout(CONNECT_TIMEOUT, async {
        let mut channel = session.channel_open_session().await?;
        if let Some(name) = &options.subsystem {
            channel.request_subsystem(true, name.as_str()).await?;
            match acknowledged(&mut channel).await {
                Some(true) => {
                    let (id, channel) = (channel.id(), channel.into_stream());
                    return Ok((
                        Box::new(SshStream { channel, id, ended }) as Box<dyn Stream>,
                        Transport::SshSubsystem,
                    ));
                }
                Some(false) => {
                    // health::ssh_notice tells the player in the game window.
                    channel.close().await?;
                    channel = session.channel_open_session().await?;
                }
                None => return Err("SSH subsystem did not acknowledge the request".into()),
            }
        }
        channel.request_shell(true).await?;
        if acknowledged(&mut channel).await != Some(true) {
            return Err("SSH shell request refused".into());
        }
        let (id, channel) = (channel.id(), channel.into_stream());
        Ok((
            Box::new(SshStream { channel, id, ended }) as Box<dyn Stream>,
            Transport::SshShell,
        ))
    })
    .await?;
    let connection = connection?;
    pending.0 = None;
    Ok(connection)
}

/// The reply to a channel request. OpenSSH adjusts the window, and may
/// write to stderr, before it answers; neither is the answer.
async fn acknowledged(channel: &mut russh::Channel<client::Msg>) -> Option<bool> {
    loop {
        match channel.wait().await? {
            ChannelMsg::Success => return Some(true),
            ChannelMsg::Failure => return Some(false),
            ChannelMsg::WindowAdjusted { .. } | ChannelMsg::ExtendedData { .. } => {}
            _ => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use russh::{keys::ssh_key::private::Ed25519Keypair, server};
    use tokio::io::AsyncWriteExt;

    #[tokio::test]
    async fn an_unreachable_game_is_named_and_keeps_the_kind_of_error() {
        // Bound but not listening, so nothing else can take the port.
        let socket = tokio::net::TcpSocket::new_v4().unwrap();
        socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let port = socket.local_addr().unwrap().port();
        let options = crate::parse(["127.0.0.1".into(), port.to_string().into()].into_iter())
            .unwrap()
            .unwrap();
        let error = dial(&options).await.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::ConnectionRefused);
        let start = format!("Could not reach 127.0.0.1:{port}: ");
        assert!(error.to_string().starts_with(&start), "{error}");
    }

    #[tokio::test]
    async fn only_a_direct_connection_knows_the_games_address() {
        let game = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = game.local_addr().unwrap().port();
        let args = ["127.0.0.1".into(), port.to_string().into()];
        let mut options = crate::parse(args.into_iter()).unwrap().unwrap();
        let direct = dial(&options).await.unwrap();
        assert_eq!(options.ssh_session.peer.get(), Some("127.0.0.1".parse().unwrap()));

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        options.proxy = Some(Proxy::parse(&address).unwrap());
        let answer = async {
            let (mut socket, _) = listener.accept().await.unwrap();
            socket.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await.unwrap();
            socket
        };
        let (dialed, _socket) = tokio::join!(dial(&options), answer);
        let dialed = dialed.unwrap();
        assert_eq!(options.ssh_session.peer.get(), None);
        #[cfg(windows)]
        for socket in [&direct, &dialed] {
            let room = socket2::SockRef::from(socket).recv_buffer_size().unwrap();
            assert!(room >= 1024 * 1024, "{room}");
        }
        drop((direct, dialed));
    }

    #[tokio::test]
    async fn a_silent_or_dribbling_proxy_runs_out_of_time() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        for (kind, start) in [("socks5", &b"\x05\x00"[..]), ("http", b"HTTP/1.1 200 OK\r\n")] {
            let address = format!("{kind}://{}", listener.local_addr().unwrap());
            let proxy = Proxy::parse(&address).unwrap();
            let limit = Duration::from_millis(300);
            let dribble = async {
                let (mut socket, _) = listener.accept().await.unwrap();
                socket.write_all(start).await.unwrap();
                // Every byte arrives well inside the limit.
                while socket.write_all(b"\x05").await.is_ok() {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    if kind == "socks5" {
                        std::future::pending::<()>().await;
                    }
                }
            };
            let error = tokio::select! {
                result = timeout(Duration::from_secs(5), dial_proxy(&proxy, "game.invalid", 4000, limit)) => {
                    result.expect("the whole exchange has one limit").unwrap_err()
                }
                _ = dribble => unreachable!(),
            };
            assert_eq!(error.kind(), io::ErrorKind::TimedOut);
            assert!(error.to_string().ends_with("it took too long to answer"), "{error}");
        }
    }

    #[test]
    fn a_wrong_key_passphrase_says_so() {
        use keys::ssh_key::{Cipher, Kdf};
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("identity");
        let key: keys::PrivateKey = Ed25519Keypair::from_seed(&[1; 32]).into();
        let kdf = Kdf::Bcrypt {
            salt: vec![1; 16],
            rounds: 2,
        };
        let locked = key
            .encrypt_with(Cipher::Aes256Ctr, kdf, 123, "test only unlock")
            .unwrap();
        std::fs::write(&path, locked.to_openssh(Default::default()).unwrap().as_bytes()).unwrap();
        let error = unlock(&path, "wrong").unwrap_err().to_string();
        assert!(
            error.starts_with("Could not unlock the SSH key. Check the passphrase."),
            "{error}"
        );
        assert_eq!(
            unlock(&path, "test only unlock").unwrap().public_key(),
            key.public_key()
        );
    }

    #[test]
    fn only_transient_tls_errors_can_retry() {
        for kind in [
            io::ErrorKind::TimedOut,
            io::ErrorKind::UnexpectedEof,
            io::ErrorKind::ConnectionReset,
        ] {
            assert!(transient_tls(&io::Error::from(kind)));
        }
        for kind in [
            io::ErrorKind::InvalidData,
            io::ErrorKind::PermissionDenied,
            io::ErrorKind::NotFound,
        ] {
            assert!(!transient_tls(&io::Error::from(kind)));
        }
    }

    #[test]
    fn ssh_retries_never_read_credentials_from_an_active_input_stream() {
        for mode in [
            Prompts::for_session(true, false),
            Prompts::for_session(false, true),
            Prompts::Launcher,
        ] {
            let refusal = mode.terminal(|| panic!("terminal reader collided with SSH"));
            assert!(refusal.is_err());
        }
        assert_eq!(
            Prompts::Terminal.terminal(|| Ok("fixture".to_owned())).unwrap(),
            "fixture"
        );
    }

    #[cfg(unix)]
    #[test]
    fn ssh_identity_warning_is_one_line_and_only_for_readable_keys() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("private\nkey");
        std::fs::write(&path, b"fixture").unwrap();
        for (mode, warnings) in [(0o600, 0), (0o644, 1), (0o640, 1), (0o604, 1), (0o620, 0)] {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
            let mut output = Vec::new();
            warn_identity_permissions(&path, &mut output);
            let text = String::from_utf8(output).unwrap();
            assert_eq!(text.lines().count(), warnings, "mode {mode:o}");
            if warnings > 0 {
                assert!(text.contains("SSH") && text.contains("600"));
            }
        }
    }

    struct Peer;

    impl server::Handler for Peer {
        type Error = russh::Error;

        async fn auth_none(&mut self, _: &str) -> std::result::Result<server::Auth, Self::Error> {
            Ok(server::Auth::Accept)
        }
    }

    impl client::Handler for Peer {
        type Error = russh::Error;

        async fn check_server_key(&mut self, _: &PublicKeyOrCertificate) -> std::result::Result<bool, Self::Error> {
            Ok(true)
        }
    }

    #[tokio::test]
    async fn authenticated_ssh_peer_that_goes_silent_times_out() {
        let mut config = ssh_config();
        assert_eq!(config.keepalive_interval, Some(Duration::from_secs(30)));
        assert_eq!(config.keepalive_max, 3);
        config.keepalive_interval = Some(Duration::from_millis(25));
        let server_config = server::Config {
            keys: vec![Ed25519Keypair::from_seed(&[7; 32]).into()],
            ..Default::default()
        };
        let (socket, mut downstream) = tokio::io::duplex(65536);
        let (mut upstream, server_socket) = tokio::io::duplex(65536);
        let peer = tokio::spawn(async move {
            server::run_stream(Arc::new(server_config), server_socket, Peer)
                .await
                .unwrap()
                .await
        });
        // Stop forwarding bytes after authentication, keeping both halves
        // open so EOF cannot be mistaken for keepalive exhaustion.
        let mut authenticated = None;
        let handshake = async {
            let mut client = client::connect_stream(Arc::new(config), socket, Peer).await.unwrap();
            assert!(client.authenticate_none("test").await.unwrap().success());
            authenticated = Some(client);
        };
        tokio::select! {
            result = timeout(Duration::from_secs(20), handshake) => result.unwrap(),
            _ = tokio::io::copy_bidirectional(&mut downstream, &mut upstream) => panic!("peer closed during handshake"),
        }
        let client = authenticated.unwrap();
        let reason = timeout(Duration::from_secs(10), client).await.unwrap().unwrap_err();
        assert!(matches!(reason, russh::Error::KeepaliveTimeout), "{reason:?}");
        peer.abort();
    }
}
