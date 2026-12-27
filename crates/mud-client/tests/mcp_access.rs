//! Preferences → AI access, from the web page's request to the assistant's bridge. Each run has its own
//! home, a fake game server and a fake Tailscale. Windows keeps keys in the real user's folder, so not there.
#![cfg(unix)]
use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicU32, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use tempfile::TempDir;

const CLIENT: &str = env!("CARGO_BIN_EXE_mist-client");
const PHONE: &str = "100.64.0.2";
const WAIT: Duration = Duration::from_secs(20);

struct Setup {
    root: TempDir,
    server: TcpListener,
    port: u16,
}

struct Game {
    child: Child,
    socket: TcpStream,
    host: String,
    key: String,
}
impl Drop for Game {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A port for MCP. One that the system picks and we release can go to another test's socket before the game
/// takes it, so this stays below the range the system picks from (32768 on Linux).
fn free_port() -> u16 {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    loop {
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let port = 20000 + ((std::process::id() * 8 + next) % 12000) as u16;
        if TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return port;
        }
    }
}

fn clean(root: &Path) -> Command {
    let mut cmd = Command::new(CLIENT);
    cmd.current_dir(root)
        .env_clear()
        .env("HOME", root.join("home"))
        .env("PATH", root.join("bin"));
    cmd
}

/// The requests of one assistant, sent through the command that Preferences shows.
fn bridge(cmd: &mut Command, requests: &[Value]) -> Vec<Value> {
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    for request in requests {
        writeln!(child.stdin.as_mut().unwrap(), "{request}").unwrap();
    }
    let out = child.wait_with_output().unwrap();
    out.stdout
        .lines()
        .map(|l| serde_json::from_str(&l.unwrap()).unwrap())
        .collect()
}

fn list() -> Value {
    json!({"jsonrpc":"2.0", "id":1, "method":"tools/list"})
}

impl Setup {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        for dir in ["home", "bin", "profile"] {
            fs::create_dir(root.path().join(dir)).unwrap();
        }
        Self {
            server: TcpListener::bind("127.0.0.1:0").unwrap(),
            port: free_port(),
            root,
        }
    }

    fn keys(&self) -> std::path::PathBuf {
        self.root.path().join("home/.mist-mcp")
    }

    /// Starts the game as the desktop launcher does.
    fn open(&self, name: &str, env: &[(&str, &str)]) -> Game {
        let mut child = clean(self.root.path())
            .env("MUD_PROFILE_PIPE", "a".repeat(64))
            .env("MUD_DESKTOP_RESIZE_KEY", "b".repeat(64))
            .envs(env.iter().copied())
            .args(["127.0.0.1", &self.server.local_addr().unwrap().port().to_string()])
            .args(["--web", "--no-browser", "--reconnect", "--profile", name, "--home"])
            .arg(self.root.path().join("profile"))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let (tx, rx) = mpsc::channel();
        let log = BufReader::new(child.stderr.take().unwrap());
        std::thread::spawn(move || {
            for line in log.lines().map_while(Result::ok) {
                if let Some((_, url)) = line.split_once("Console: http://") {
                    let _ = tx.send(url.trim().to_owned());
                }
            }
        });
        let url = rx.recv_timeout(WAIT).unwrap();
        let (host, key) = url.split_once("/#").unwrap();
        Game {
            socket: self.server.accept().unwrap().0,
            host: host.into(),
            key: key.into(),
            child,
        }
    }

    /// The tools that an assistant on this computer sees without being given a key.
    fn tools(&self) -> Option<Vec<String>> {
        let mut cmd = clean(self.root.path());
        let answer = bridge(cmd.args(["--mcp-bridge", "--port", &self.port.to_string()]), &[list()]).remove(0);
        let tools = answer["result"]["tools"].as_array()?;
        Some(tools.iter().map(|t| t["name"].as_str().unwrap().into()).collect())
    }

    fn tailscale(&self) {
        let path = self.root.path().join("bin/tailscale");
        let status = json!({"BackendState":"Running", "TailscaleIPs":["100.64.0.1"],
            "Peer":{"key":{"TailscaleIPs":[PHONE], "DNSName":"laptop.example.ts.net."}}});
        let log = self.root.path().join("nc");
        let script = format!(
            "#!/bin/sh\nif [ \"$1\" = status ]; then echo '{status}'; else echo \"$@\" >> '{}'; read -r x; fi\n",
            log.display()
        );
        write_program(&path, &script);
    }
}

/// Another process writes the script. If this one did, a program started by another test
/// could inherit the open file, and Linux refuses to run a file that is open for writing.
fn write_program(path: &Path, text: &str) {
    let done = Command::new("sh")
        .args(["-c", r#"printf %s "$2" >"$1" && chmod 755 "$1""#, "sh"])
        .arg(path)
        .arg(text)
        .status()
        .unwrap();
    assert!(done.success());
}

impl Game {
    /// Sends what the page sends. None asks for the state.
    fn ask(&self, settings: Option<Value>, confirmation: Option<&str>) -> (u16, String) {
        let body = json!({"generation":0, "settings":settings, "confirmation":confirmation}).to_string();
        let mut socket = TcpStream::connect(&self.host).unwrap();
        socket.set_read_timeout(Some(WAIT)).unwrap();
        write!(
            socket,
            "POST /mcp-settings HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            self.host,
            self.key,
            body.len()
        )
        .unwrap();
        let mut answer = String::new();
        socket.read_to_string(&mut answer).unwrap();
        let (head, body) = answer.split_once("\r\n\r\n").unwrap();
        (head.split(' ').nth(1).unwrap().parse().unwrap(), body.into())
    }

    fn state(&self) -> Value {
        let (code, body) = self.ask(None, None);
        assert_eq!(code, 200, "{body}");
        serde_json::from_str(&body).unwrap()
    }

    fn set(&self, settings: Value) -> Value {
        let (code, body) = self.ask(Some(settings), None);
        assert_eq!(code, 200, "{body}");
        serde_json::from_str(&body).unwrap()
    }
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + WAIT;
    while !done() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn an_ordinary_start_can_give_access_and_remember_it() {
    let setup = Setup::new();
    let game = setup.open("Demo", &[]);
    let state = game.state();
    assert_eq!((&state["supported"], &state["source"]), (&json!(true), &json!("off")));
    assert_eq!(setup.tools(), None);
    assert!(!setup.keys().exists());

    let lua = json!({"enabled":true, "lua":true, "port":setup.port});
    for confirmation in [None, Some("lua")] {
        assert_eq!(game.ask(Some(lua.clone()), confirmation).0, 409);
    }
    assert_eq!(game.ask(Some(json!({"enabled":true, "port":0})), None).0, 409);
    assert_eq!(game.state()["source"], "off");

    let state = game.set(json!({"enabled":true, "port":setup.port, "remember":true}));
    assert_eq!((&state["source"], &state["lua"]), (&json!("local"), &json!(false)));
    let tools = setup.tools().unwrap();
    assert!(tools.contains(&"read_console".into()) && !tools.contains(&"execute_lua".into()));
    let key = fs::read_to_string(setup.keys().join(format!("loopback-{}.key", setup.port))).unwrap();
    assert!(!state.to_string().contains(&key));

    // The same game starts it again. The same profile at another server does not.
    drop(game);
    let game = setup.open("Demo", &[]);
    until("remembered access", || game.state()["source"] == "local");
    assert!(setup.tools().is_some());
    drop(game);
    let other = Setup::new();
    let elsewhere = Setup {
        root: setup.root,
        ..other
    };
    assert_eq!(elsewhere.open("Demo", &[]).state()["source"], "off");
    let setup = Setup {
        root: elsewhere.root,
        server: setup.server,
        port: setup.port,
    };
    assert_eq!(setup.open("Other", &[]).state()["source"], "off");

    // Turning it off is remembered too.
    let game = setup.open("Demo", &[]);
    until("remembered access", || game.state()["source"] == "local");
    assert_eq!(game.set(json!({"enabled":false}))["source"], "off");
    assert_eq!(setup.tools(), None);
    drop(game);
    assert_eq!(setup.open("Demo", &[]).state()["source"], "off");
}

#[test]
fn an_open_bridge_follows_the_key_of_each_start() {
    let setup = Setup::new();
    let game = setup.open("Demo", &[]);
    let read = json!({"enabled":true, "port":setup.port});
    let mut child = clean(setup.root.path())
        .args(["--mcp-bridge", "--port", &setup.port.to_string()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let mut answers = || {
        writeln!(input, "{}", list()).unwrap();
        let mut line = String::new();
        output.read_line(&mut line).unwrap();
        serde_json::from_str::<Value>(&line).unwrap()["result"].is_object()
    };
    let key = || fs::read_to_string(setup.keys().join(format!("loopback-{}.key", setup.port))).unwrap();
    assert!(!answers());
    game.set(read.clone());
    let first = key();
    assert!(answers());
    game.set(read);
    assert_ne!(key(), first);
    assert!(answers());
    game.set(json!({"enabled":false}));
    assert!(!answers());
    drop(input);
    assert!(child.wait().unwrap().success());
}

#[test]
fn preferences_name_the_program_that_updates_leave_in_place() {
    let setup = Setup::new();
    let command = |env: &[(&str, &str)]| setup.open("Demo", env).state()["command"].clone();
    let own = json!({"program":CLIENT, "args":["--mcp-bridge"]});
    assert_eq!(command(&[]), own);
    let pack = setup.root.path().join("it's M*st");
    fs::create_dir_all(pack.join("data")).unwrap();
    let data = pack.join("data").to_str().unwrap().to_owned();
    let home = setup.root.path().join("home").to_str().unwrap().to_owned();
    let portable = [("MUD_PORTABLE_DATA", data.as_str()), ("MIST_USER_HOME", home.as_str())];
    assert_eq!(command(&portable), own);
    fs::write(pack.join("mist"), "").unwrap();
    assert_eq!(
        command(&portable),
        json!({"program":pack.join("mist"), "args":["--terminal", "--mcp-bridge"]})
    );
}

#[test]
fn a_launch_for_another_profile_gives_nothing_but_leaves_preferences_working() {
    let setup = Setup::new();
    let token = "c".repeat(64);
    let port = setup.port.to_string();
    let game = setup.open(
        "Tsunami TLS",
        &[
            ("MUD_MCP_PROFILE", "Tsunami"),
            ("MUD_MCP_TOKEN", &token),
            ("MUD_MCP_PORT", &port),
            ("MUD_MCP_LUA", "1"),
        ],
    );
    let state = game.state();
    assert_eq!(state["launch"], "Tsunami");
    assert_eq!((&state["supported"], &state["source"]), (&json!(true), &json!("off")));
    assert_eq!(state["lua"], false);
    assert!(TcpStream::connect(("127.0.0.1", setup.port)).is_err());

    let state = game.set(json!({"enabled":true, "port":setup.port}));
    assert_eq!((&state["source"], &state["lua"]), (&json!("local"), &json!(false)));
    assert!(!setup.tools().unwrap().contains(&"execute_lua".into()));
    // The launch's own key opens nothing here.
    let mut cmd = clean(setup.root.path());
    cmd.env("MUD_MCP_TOKEN", &token)
        .env("MUD_MCP_PORT", &port)
        .arg("--mcp-bridge");
    assert!(bridge(&mut cmd, &[list()])[0]["error"].is_object());
}

#[test]
fn a_launch_for_this_profile_cannot_be_changed_only_stopped() {
    let setup = Setup::new();
    let token = "c".repeat(64);
    let port = setup.port.to_string();
    let mut game = setup.open(
        "Demo",
        &[
            ("MUD_MCP_PROFILE", "Demo"),
            ("MUD_MCP_TOKEN", &token),
            ("MUD_MCP_PORT", &port),
        ],
    );
    let state = game.state();
    assert_eq!((&state["source"], &state["launch"]), (&json!("cli"), &Value::Null));
    let read = json!({"enabled":true, "port":setup.port});
    let lua = json!({"enabled":true, "lua":true, "port":setup.port});
    assert_eq!(game.ask(Some(lua), Some("LUA")).0, 409);
    assert_eq!(game.state()["lua"], false);
    assert_eq!(game.set(json!({"enabled":false}))["source"], "off");
    // The launch stays stopped when the game connects again.
    game.socket.shutdown(std::net::Shutdown::Both).unwrap();
    game.socket = setup.server.accept().unwrap().0;
    until("reconnected", || game.ask(None, None).0 == 200);
    assert_eq!(game.state()["source"], "off");
    assert_eq!(game.set(read)["source"], "local");
}

#[test]
fn a_paired_device_can_be_chosen_and_an_unknown_one_cannot() {
    let setup = Setup::new();
    let choice = |ip: &str| json!({"enabled":true, "peer":ip, "remember":true});
    let game = setup.open("Demo", &[]);
    assert_eq!(
        game.state()["devices"],
        json!({"installed":false, "running":false, "own":null, "list":[]})
    );
    let refused = game.ask(Some(choice(PHONE)), None);
    assert_eq!(refused, (409, "Tailscale is not installed on this computer.".into()));

    setup.tailscale();
    let refused = game.ask(Some(choice(PHONE)), None);
    assert_eq!(
        refused,
        (409, "This device is not paired, or its key is not private.".into())
    );
    // The pairing command needs a terminal, so write the files it would.
    fs::create_dir_all(setup.keys()).unwrap();
    fs::set_permissions(setup.keys(), fs::Permissions::from_mode(0o700)).unwrap();
    for ip in [PHONE, "192.168.1.2"] {
        let path = setup.keys().join(format!("tailnet-{ip}.key"));
        fs::write(&path, "d".repeat(64)).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
    }
    assert_eq!(
        game.state()["devices"],
        json!({"installed":true, "running":true, "own":"100.64.0.1",
            "list":[{"address":PHONE, "name":"laptop.example.ts.net."}]})
    );
    assert_eq!(game.ask(Some(choice("192.168.1.2")), None).0, 409);
    assert_eq!(game.state()["source"], "off");

    let state = game.set(choice(PHONE));
    assert_eq!((&state["source"], &state["peer"]), (&json!("device"), &json!(PHONE)));
    assert!(!state.to_string().contains(&"d".repeat(64)));
    let log = setup.root.path().join("nc");
    until("connection to the device", || {
        fs::read_to_string(&log).is_ok_and(|l| l.starts_with("nc 100.64.0.2 47652\n"))
    });
    drop(game);
    let game = setup.open("Demo", &[]);
    until("remembered device", || game.state()["source"] == "device");
    assert_eq!(game.set(json!({"enabled":false}))["source"], "off");
    drop(game);
    assert_eq!(setup.open("Demo", &[]).state()["source"], "off");
}

#[test]
fn keys_never_go_into_the_portable_folder() {
    let setup = Setup::new();
    let data = setup.root.path().to_str().unwrap().to_owned();
    let home = setup.root.path().join("home").to_str().unwrap().to_owned();
    let game = setup.open("Demo", &[("MUD_PORTABLE_DATA", &data), ("MIST_USER_HOME", &home)]);
    assert_eq!(game.state()["supported"], false);
    let read = json!({"enabled":true, "port":setup.port});
    assert_eq!(game.ask(Some(read), None).0, 409);
    assert!(!setup.keys().exists());
}
