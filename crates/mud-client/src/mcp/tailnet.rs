//! Reverse transport. The player grants one Tailscale device access to one
//! profile for this launch. Tailscale encrypts the link. Each request also requires a paired key.
//! Only the assistant machine listens, and only on its Tailscale IPv4.
use super::*;
use std::{
    ffi::OsString,
    path::PathBuf,
    process::{Command, Stdio},
};
use tokio::io::{AsyncRead, AsyncWrite};

const PORT: u16 = 47652;

fn address(s: &str) -> Result<Ipv4Addr> {
    let ip = s.parse::<Ipv4Addr>()?;
    let [a, b, _, _] = ip.octets();
    if a != 100 || !(64..=127).contains(&b) {
        return Err("Expected a Tailscale IPv4 address".into());
    }
    Ok(ip)
}
fn cli() -> Result<PathBuf> {
    #[cfg(windows)]
    {
        let path = PathBuf::from(env::var_os("ProgramFiles").ok_or("missing ProgramFiles")?)
            .join("Tailscale")
            .join("tailscale.exe");
        if !path.is_file() {
            return Err("Install Tailscale for Windows first".into());
        }
        Ok(path)
    }
    #[cfg(not(windows))]
    env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .map(|dir| dir.join("tailscale"))
        .find(|path| path.is_file())
        .ok_or_else(|| "Install Tailscale first".into())
}

/// Whether the Tailscale program is there at all. It may still be signed out.
pub(super) fn installed() -> bool {
    cli().is_ok()
}

fn own(status: &Value) -> Option<Ipv4Addr> {
    let ips = status["TailscaleIPs"].as_array()?;
    ips.iter().find_map(|v| address(v.as_str()?).ok())
}

fn device(status: &Value, peer: Ipv4Addr) -> Option<String> {
    let ip = peer.to_string();
    let found = status["Peer"].as_object()?.values().find(|n| {
        n["TailscaleIPs"]
            .as_array()
            .is_some_and(|ips| ips.iter().any(|v| v == &ip))
    })?;
    Some(found["DNSName"].as_str()?.escape_default().to_string())
}

/// What Preferences offers: the paired devices, with their names if Tailscale answers soon.
pub async fn devices() -> Value {
    let peers = pairing::peers().unwrap_or_default();
    let status = async {
        let mut cmd = tokio::process::Command::new(cli().ok()?);
        cmd.args(["status", "--json"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(0x08000000);
        let output = timeout(Duration::from_secs(2), cmd.output()).await.ok()?.ok()?;
        let status: Value = serde_json::from_slice(&output.stdout).ok()?;
        (output.status.success() && status["BackendState"] == "Running").then_some(status)
    }
    .await;
    let list: Vec<_> = peers
        .into_iter()
        .filter(|ip| address(&ip.to_string()).is_ok())
        .map(|ip| json!({"address":ip, "name":status.as_ref().and_then(|s| device(s, ip))}))
        .collect();
    json!({"installed":installed(), "running":status.is_some(), "own":status.as_ref().and_then(own), "list":list})
}

fn identity(peer: Ipv4Addr) -> Result<(Ipv4Addr, String)> {
    let status = Command::new(cli()?).args(["status", "--json"]).output()?;
    if !status.status.success() {
        return Err("Cannot query Tailscale status".into());
    }
    let info: Value = serde_json::from_slice(&status.stdout)?;
    let own = own(&info).ok_or("No Tailscale IPv4")?;
    let name = device(&info, peer).ok_or("Unknown Tailscale peer")?;
    Ok((own, name))
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Access {
    Read,
    Lua,
}

impl Access {
    fn parse(value: &str) -> Option<Self> {
        match value.to_ascii_lowercase().as_str() {
            "read" | "read-only" => Some(Self::Read),
            "lua" => Some(Self::Lua),
            _ => None,
        }
    }
}

fn profile_name(value: &str) -> Result<String> {
    if value.is_empty()
        || value.len() > 120
        || value.trim() != value
        || value.starts_with("--")
        || matches!(value, "." | "..")
        || value.chars().any(char::is_control)
        || value.contains(['/', '\\', ':'])
    {
        return Err("Expected an exact saved connection name for --profile".into());
    }
    #[cfg(windows)]
    if !crate::windows_profile::valid(value) {
        return Err("Invalid Windows profile name".into());
    }
    Ok(value.to_owned())
}

struct Launch {
    peer: Ipv4Addr,
    profile: Option<String>,
    access: Option<Access>,
}

impl Launch {
    fn parse(args: &[OsString]) -> Result<Self> {
        let (peer, flags) = args
            .split_first()
            .ok_or("Expected --mcp-launch ASSISTANT_IP [--profile NAME] [--mcp-mode READ|LUA]")?;
        let peer = address(peer.to_str().ok_or("Invalid peer")?)?;
        let mut options = Self {
            peer,
            profile: None,
            access: None,
        };
        for pair in flags.chunks(2) {
            let flag = pair[0].to_str().ok_or("Invalid MCP option")?;
            let value = pair
                .get(1)
                .and_then(|v| v.to_str())
                .ok_or_else(|| format!("Missing or invalid value for {flag}"))?;
            match flag {
                "--profile" if options.profile.is_none() => options.profile = Some(profile_name(value)?),
                "--mcp-mode" if options.access.is_none() => {
                    options.access =
                        Some(Access::parse(value).ok_or("Expected READ, read-only or LUA for --mcp-mode")?);
                }
                "--profile" | "--mcp-mode" => return Err(format!("Duplicate MCP option {flag}").into()),
                _ => return Err(format!("Unknown MCP option {flag}").into()),
            }
        }
        Ok(options)
    }

    fn complete(self, mut input: impl BufRead, mut prompts: impl Write) -> Result<Option<(String, Access)>> {
        let profile = match self.profile {
            Some(name) => name,
            None => {
                writeln!(
                    prompts,
                    "Enter the exact saved connection name, or leave blank to cancel:"
                )?;
                let mut name = String::new();
                input.read_line(&mut name)?;
                if name.trim().is_empty() {
                    return Ok(None);
                }
                profile_name(name.trim())?
            }
        };
        let access = match self.access {
            Some(access) => access,
            None => {
                writeln!(prompts,"Type READ for inspection, or LUA to also grant code execution with your account privileges. Anything else cancels:")?;
                let mut value = String::new();
                input.read_line(&mut value)?;
                let Some(access) = Access::parse(value.trim()) else {
                    return Ok(None);
                };
                access
            }
        };
        Ok(Some((profile, access)))
    }
}

/// Starts the launcher with access to one profile, asking for what the arguments leave out.
/// The peer must be paired already.
pub fn launch(args: &[OsString]) -> Result<()> {
    let options = Launch::parse(args)?;
    let peer = options.peer;
    load(&peer.to_string()).map_err(|_| "Check --mcp-pair for this assistant first")?;
    let (_, name) = identity(peer)?;
    let data = PathBuf::from(env::var_os("MUD_PORTABLE_DATA").ok_or("Run mist --terminal --mcp-launch PEER")?);
    let launcher = data
        .parent()
        .ok_or("missing portable root")?
        .join(format!("mist{}", env::consts::EXE_SUFFIX));
    if !launcher.is_file() {
        return Err("Portable launcher missing".into());
    }
    eprintln!("MCP access for {name} ({peer}). Anyone with the pairing key on that device can read private console and profile data while connected.");
    let Some((profile, access)) = options.complete(io::stdin().lock(), io::stderr().lock())? else {
        return Ok(());
    };
    match access {
        Access::Read => eprintln!("MCP read-only access enabled."),
        Access::Lua => eprintln!("MCP Lua enabled. The trusted device can execute code with your account privileges."),
    }
    eprintln!("The new launcher opens {profile}. Close the game and launcher to stop access.");
    let result = Command::new(launcher)
        .env("MUD_MCP_PROFILE", profile)
        .env("MUD_MCP_TAILNET", peer.to_string())
        .env_remove("MUD_MCP_TOKEN")
        .env("MUD_MCP_LUA", if access == Access::Lua { "1" } else { "0" })
        .status()?;
    if !result.success() {
        return Err("Launcher failed".into());
    }
    Ok(())
}

pub(super) fn load(peer: &str) -> Result<Config> {
    let peer = address(peer)?;
    let token = pairing::read(&pairing::path(peer)?)?;
    Ok(Config {
        addr: SocketAddrV4::new(peer, PORT),
        token,
    })
}

pub fn pair(args: &[OsString]) -> Result<()> {
    use std::io::IsTerminal;
    let [ip, action] = args else {
        return Err("Expected --mcp-pair PEER_IP generate|import|forget".into());
    };
    let peer = address(ip.to_str().ok_or("Invalid peer")?)?;
    let path = pairing::path(peer)?;
    match action.to_str() {
        Some("generate") => {
            if !io::stderr().is_terminal() {
                return Err("Generate in a private terminal".into());
            }
            let config = Config::fresh(PORT)?;
            pairing::save(&path, &config.token)?;
            eprintln!("Transfer this key privately to {peer}: {}", config.token.as_str());
        }
        Some("import") => {
            let token = zeroize::Zeroizing::new(rpassword::prompt_password("Private pairing key: ")?);
            pairing::save(&path, &token)?;
        }
        Some("forget") => std::fs::remove_file(path)?,
        _ => return Err("Expected generate, import or forget".into()),
    }
    Ok(())
}

// Separate MAC roles from loopback. Repeat both challenges even when
// reusing a connection. Allow an idle bridge between requests.
const GAME: u8 = 3;
const REQUEST: u8 = 4;
const REPLY: u8 = 5;
async fn connected(
    mut reader: impl AsyncRead + Unpin,
    mut writer: impl AsyncWrite + Unpin,
    tx: &mpsc::Sender<Job>,
    key: &Config,
) -> Result<()> {
    loop {
        let mut client = [0; 32];
        reader.read_exact(&mut client).await?;
        let mut server = [0; 32];
        getrandom::fill(&mut server).map_err(|e| e.to_string())?;
        let (proof, bytes) = timeout(WAIT, async {
            writer.write_all(&server).await?;
            writer
                .write_all(&key.mac(GAME, &client, &server, &[]).finalize().into_bytes())
                .await?;
            writer.flush().await?;
            receive(&mut reader, LIMIT).await
        })
        .await??;
        key.mac(REQUEST, &client, &server, &bytes).verify_slice(&proof)?;
        let request = serde_json::from_slice(&bytes)?;
        let (reply, rx) = oneshot::channel();
        tx.try_send(Job { request, reply }).map_err(|_| "session busy")?;
        let response = serde_json::to_vec(&timeout(WAIT, rx).await??)?;
        timeout(
            WAIT,
            send(&mut writer, key.mac(REPLY, &client, &server, &response), &response),
        )
        .await??;
        writer.flush().await?;
    }
}

pub(super) async fn run(key: Arc<Config>, tx: mpsc::Sender<Job>) {
    let ip = *key.addr.ip();
    let Ok(path) = cli() else {
        eprintln!("MCP disabled: Tailscale unavailable");
        return;
    };
    eprintln!("MCP waiting for bridge on Tailscale peer {ip}");
    loop {
        let mut cmd = tokio::process::Command::new(&path);
        cmd.args(["nc", &ip.to_string(), &PORT.to_string()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(0x08000000);
        let Ok(mut child) = cmd.spawn() else {
            eprintln!("MCP disabled: cannot start Tailscale");
            return;
        };
        let _ended_with_us = crate::end::Child::new(&child);
        let _ = connected(child.stdout.take().unwrap(), child.stdin.take().unwrap(), &tx, &key).await;
        let _ = child.kill().await;
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

/// The assistant's side. It listens on its own Tailscale address and ignores every other peer.
pub struct Reverse {
    listener: TcpListener,
    peer: Ipv4Addr,
    socket: Option<TcpStream>,
    key: Config,
}
impl Reverse {
    pub async fn bind(peer: &str) -> Result<Self> {
        let key = load(peer)?;
        let peer = *key.addr.ip();
        let (own, _) = identity(peer)?;
        let listener = TcpListener::bind((own, PORT)).await?;
        Ok(Self {
            listener,
            peer,
            key,
            socket: None,
        })
    }
    /// Reuses the open connection or waits for the game to connect. Both sides prove the key on every request.
    pub async fn request(&mut self, data: &[u8]) -> Result<Value> {
        let mut stream = match self.socket.take() {
            Some(s) => s,
            None => loop {
                let (s, from) = self.listener.accept().await?;
                if from.ip() == self.peer {
                    break s;
                }
            },
        };
        let mut client = [0; 32];
        getrandom::fill(&mut client).map_err(|e| e.to_string())?;
        stream.write_all(&client).await?;
        let mut server = [0; 32];
        let mut proof = [0; 32];
        stream.read_exact(&mut server).await?;
        stream.read_exact(&mut proof).await?;
        self.key.mac(GAME, &client, &server, &[]).verify_slice(&proof)?;
        send(&mut stream, self.key.mac(REQUEST, &client, &server, data), data).await?;
        let (proof, bytes) = receive(&mut stream, LIMIT * 8).await?;
        self.key.mac(REPLY, &client, &server, &bytes).verify_slice(&proof)?;
        let response = serde_json::from_slice(&bytes)?;
        self.socket = Some(stream);
        Ok(response)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_key(n: u8) -> Config {
        Config {
            addr: SocketAddrV4::new(Ipv4Addr::LOCALHOST, PORT),
            token: zeroize::Zeroizing::new(format!("{n:064x}")),
        }
    }

    async fn pair() -> (Reverse, TcpStream) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let stream = TcpStream::connect(listener.local_addr().unwrap()).await.unwrap();
        (
            Reverse {
                listener,
                peer: Ipv4Addr::LOCALHOST,
                socket: None,
                key: test_key(1),
            },
            stream,
        )
    }

    #[tokio::test]
    async fn wrong_secret_stops_before_dispatch() {
        let (mut bridge, game) = pair().await;
        let (r, w) = game.into_split();
        let (tx, mut rx) = mpsc::channel(2);
        let task = tokio::spawn(async move {
            let _ = connected(r, w, &tx, &test_key(2)).await;
        });
        let answer = tokio::select! {
            result=bridge.request(b"{}")=>result,
            Some(_)=rx.recv()=>panic!("dispatched despite wrong secret"),
        };
        assert!(answer.is_err());
        task.await.unwrap();
        assert!(rx.try_recv().is_err());
    }

    async fn rejected(input: Vec<u8>) {
        let (tx, mut rx) = mpsc::channel(1);
        let key = test_key(1);
        tokio::select! {
            biased;
            Some(_)=rx.recv()=>panic!("unverified request dispatched"),
            result=connected(input.as_slice(),tokio::io::sink(),&tx,&key)=>assert!(result.is_err()),
        }
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn impersonating_listener_cannot_submit_plain_json() {
        rejected(b"\x00\x00\x00\x02{}".to_vec()).await;
    }

    #[tokio::test]
    async fn replayed_frame_cannot_dispatch_again() {
        let (mut bridge, mut wire) = pair().await;
        let (mut to_game, game) = tokio::io::duplex(4096);
        let (r, w) = tokio::io::split(game);
        let (tx, mut rx) = mpsc::channel(1);
        let task = tokio::spawn(async move {
            let _ = connected(r, w, &tx, &test_key(1)).await;
        });
        let mut captured = Vec::new();
        {
            let (mut input, mut output) = wire.split();
            let (mut writer_reader, mut writer) = tokio::io::split(&mut to_game);
            let relay = async {
                let mut buf = [0; 1024];
                loop {
                    let n = input.read(&mut buf).await.unwrap();
                    assert_ne!(n, 0);
                    captured.extend_from_slice(&buf[..n]);
                    writer.write_all(&buf[..n]).await.unwrap();
                }
            };
            let call = async {
                let (answer, ()) = tokio::join!(bridge.request(b"{}"), async {
                    let job = rx.recv().await.unwrap();
                    job.reply.send(job.request).unwrap();
                });
                assert_eq!(answer.unwrap(), json!({}));
            };
            tokio::select! {
                _=call=>(),
                _=relay=>panic!(),
                _=tokio::io::copy(&mut writer_reader,&mut output)=>panic!(),
            }
        }
        task.abort();
        rejected(captured).await;
    }

    fn launch_args(flags: &[&str]) -> Result<Launch> {
        let mut args = vec![OsString::from("100.80.1.2")];
        args.extend(flags.iter().map(OsString::from));
        Launch::parse(&args)
    }

    #[test]
    fn explicit_launch_needs_no_input() {
        for (mode, expected) in [
            ("LUA", Access::Lua),
            ("read-only", Access::Read),
            ("Read", Access::Read),
        ] {
            let options = launch_args(&["--mcp-mode", mode, "--profile", "Tsunami É"]).unwrap();
            let mut prompts = Vec::new();
            assert_eq!(
                options.complete(io::empty(), &mut prompts).unwrap(),
                Some(("Tsunami É".into(), expected))
            );
            assert!(prompts.is_empty());
        }
    }

    #[test]
    fn prompt_only_for_missing_values_and_allow_cancellation() {
        for (flags, input) in [
            (&["--profile", "Tsunami"][..], "LUA\r\n"),
            (&["--mcp-mode", "lua"][..], "Tsunami\n"),
            (&[][..], "Tsunami\nLUA\n"),
        ] {
            let mut prompts = Vec::new();
            let result = launch_args(flags)
                .unwrap()
                .complete(input.as_bytes(), &mut prompts)
                .unwrap();
            assert_eq!(result, Some(("Tsunami".into(), Access::Lua)));
            let prompts = String::from_utf8(prompts).unwrap();
            assert_eq!(prompts.contains("connection name"), !flags.contains(&"--profile"));
            assert_eq!(prompts.contains("Type READ"), !flags.contains(&"--mcp-mode"));
        }
        for input in ["", "\n", "Tsunami\n", "Tsunami\nno\n"] {
            assert!(launch_args(&[])
                .unwrap()
                .complete(input.as_bytes(), io::sink())
                .unwrap()
                .is_none());
        }
    }

    #[test]
    fn reject_ambiguous_or_invalid_launches() {
        assert!(Launch::parse(&[]).is_err());
        for flags in [
            &["--profile"][..],
            &["--mcp-mode"],
            &["--profile", ""],
            &["--profile", "../other"],
            &["--mcp-mode", "yes"],
            &["--mode", "lua"],
            &["--profile", "--mcp-mode"],
            &["--profile", "a", "--profile", "b"],
            &["--mcp-mode", "READ", "--mcp-mode", "LUA"],
        ] {
            assert!(launch_args(flags).is_err(), "{flags:?}");
        }
    }

    #[tokio::test]
    async fn altered_reply_is_rejected() {
        let (mut bridge, mut socket) = pair().await;
        let (answer, ()) = tokio::join!(bridge.request(b"{}"), async {
            let key = test_key(1);
            let mut client = [0; 32];
            socket.read_exact(&mut client).await.unwrap();
            let server = [7; 32];
            socket.write_all(&server).await.unwrap();
            socket
                .write_all(&key.mac(GAME, &client, &server, &[]).finalize().into_bytes())
                .await
                .unwrap();
            receive(&mut socket, LIMIT).await.unwrap();
            send(&mut socket, key.mac(REPLY, &client, &server, b"{}"), b"[]")
                .await
                .unwrap();
        });
        assert!(answer.is_err());
        assert!(bridge.socket.is_none());
    }

    #[tokio::test]
    async fn reverse_session_round_trip_and_address_checks() {
        for bad in ["100.128.0.1", "100.63.1.1", "192.168.1.1", "127.0.0.1", "::", "host"] {
            assert!(address(bad).is_err());
        }
        assert!(address("100.99.88.77").is_ok());
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let stream = TcpStream::connect(listener.local_addr().unwrap()).await.unwrap();
        let mut reverse = Reverse {
            listener,
            peer: Ipv4Addr::LOCALHOST,
            key: test_key(1),
            socket: None,
        };
        let (tx, mut rx) = mpsc::channel(1);
        let (r, w) = stream.into_split();
        let task = tokio::spawn(async move { connected(r, w, &tx, &test_key(1)).await.unwrap() });
        for i in 0..3 {
            let data = json!({"id":i});
            let bytes = serde_json::to_vec(&data).unwrap();
            let (got, ()) = tokio::join!(reverse.request(&bytes), async {
                let job = rx.recv().await.unwrap();
                job.reply.send(job.request).unwrap();
            });
            assert_eq!(got.unwrap(), data);
        }
        task.abort();
    }
}
