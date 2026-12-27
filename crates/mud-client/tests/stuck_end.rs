//! A script that cannot be interrupted: a second stop or Quit ends the process, and nothing less does.
//! Windows keeps keys in the real user's folder, so not there.
#![cfg(unix)]
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    sync::mpsc,
    thread::sleep,
    time::{Duration, Instant},
};

/// PUC Lua runs no hook in the handler of a hook's own error.
const STUCK: &str = "local function spin() while true do end end xpcall(spin, spin)";
/// The desktop launcher kills a game that has not ended by then.
const LAUNCHER_WAITS: Duration = Duration::from_secs(5);

struct Game {
    child: Child,
    socket: TcpStream,
    errors: mpsc::Receiver<String>,
    base: String,
    token: String,
    http: reqwest::Client,
    runtime: tokio::runtime::Runtime,
    home: tempfile::TempDir,
}

impl Drop for Game {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Game {
    /// The game's line GO runs `script`.
    fn start(script: &str) -> Self {
        let home = tempfile::tempdir().unwrap();
        let file = home.path().join("start.lua");
        fs::write(
            &file,
            format!("tempTrigger('GO', function() {script} end) tempTrigger('HI', function() send('ready') end)"),
        )
        .unwrap();
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_mist-client"))
            .arg("127.0.0.1")
            .arg(server.local_addr().unwrap().port().to_string())
            .args(["--web", "--no-browser", "--allow-spawn", "--home"])
            .arg(home.path())
            .arg("--script")
            .arg(&file)
            .env("HOME", home.path())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let (sender, errors) = mpsc::channel();
        let lines = BufReader::new(child.stderr.take().unwrap()).lines();
        std::thread::spawn(move || lines.map_while(Result::ok).try_for_each(|line| sender.send(line)));
        let url = loop {
            let line = errors
                .recv_timeout(Duration::from_secs(20))
                .expect("the console starts");
            if let Some(url) = line.strip_prefix("Console: ") {
                break url.to_owned();
            }
        };
        let (base, token) = url.split_once('#').unwrap();
        let (mut socket, _) = server.accept().unwrap();
        socket.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        socket.write_all(b"HI\r\n").unwrap();
        let mut sent = Vec::<u8>::new();
        while !sent.windows(5).any(|part| part == b"ready") {
            let mut part = [0; 256];
            let size = socket.read(&mut part).unwrap();
            assert_ne!(size, 0);
            sent.extend(&part[..size]);
        }
        Self {
            child,
            socket,
            errors,
            base: base.into(),
            token: token.into(),
            http: reqwest::Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(5))
                .build()
                .unwrap(),
            runtime: tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap(),
            home,
        }
    }

    fn send(&self, body: &str, change: impl FnOnce(reqwest::RequestBuilder) -> reqwest::RequestBuilder) -> u16 {
        let request = self
            .http
            .post(format!("{}input", self.base))
            .header("Content-Type", "application/json")
            .body(body.to_owned());
        self.runtime
            .block_on(async { change(request).send().await })
            .unwrap()
            .status()
            .as_u16()
    }

    fn post(&self, body: &str) -> u16 {
        self.send(body, |request| request.bearer_auth(&self.token))
    }

    fn stop(&self) -> u16 {
        self.post(r#"{"type":"pauseautomation","generation":1,"paused":true}"#)
    }

    /// The busy header, once there is one.
    fn busy(&self) -> Option<serde_json::Value> {
        let request = self.http.get(format!("{}state", self.base)).bearer_auth(&self.token);
        let answer = self.runtime.block_on(async { request.send().await }).unwrap();
        let header = answer.headers().get("x-scripts-busy")?;
        Some(serde_json::from_str(header.to_str().unwrap()).unwrap())
    }

    /// The call that ignored the stop.
    fn unstoppable(&self) -> u64 {
        for _ in 0..200 {
            if let Some(call) = self.busy().and_then(|busy| busy["unstoppable"].as_u64()) {
                return call;
            }
            sleep(Duration::from_millis(50));
        }
        panic!("the page is not told that the script does not stop");
    }

    fn go(&mut self) {
        self.socket.write_all(b"GO\r\n").unwrap();
        sleep(Duration::from_millis(500));
    }

    fn runs(&mut self) -> bool {
        self.child.try_wait().unwrap().is_none()
    }

    fn ended(&mut self, limit: Duration) -> ExitStatus {
        let start = Instant::now();
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status;
            }
            assert!(start.elapsed() < limit, "the game still runs");
            sleep(Duration::from_millis(20));
        }
    }

    fn said_why(&self) -> bool {
        self.errors.iter().any(|line| line.contains("could not be stopped"))
    }
}

fn end(call: u64) -> String {
    format!(r#"{{"type":"endmist","call":{call}}}"#)
}

fn alive(pid: &str) -> bool {
    // A killed child of nobody can stay a zombie for a moment.
    fs::read_to_string(Path::new("/proc").join(pid).join("stat")).is_ok_and(|stat| !stat.contains(") Z "))
}

#[test]
fn a_second_stop_ends_a_script_that_ignored_the_first() {
    let mut game = Game::start(&format!(
        "spawn(print, '/bin/sh', '-c', 'echo $$ > $HOME/child; exec sleep 300') {STUCK}"
    ));
    game.go();
    let pid = fs::read_to_string(game.home.path().join("child")).expect("the child started");
    let pid = pid.trim().to_owned();
    // Not asked to stop yet, so nothing can be ended.
    for call in 0..12 {
        assert_eq!(game.post(&end(call)), 409);
    }
    let asked = Instant::now();
    assert_eq!(game.stop(), 204);
    // A double click and more, in the time the script has to stop.
    while asked.elapsed() < Duration::from_millis(1500) {
        assert_eq!(game.stop(), 204);
        for call in 0..12 {
            assert_eq!(game.post(&end(call)), 409);
        }
        sleep(Duration::from_millis(100));
    }
    let call = game.unstoppable();
    assert!(asked.elapsed() >= Duration::from_secs(2));
    // Stop alone never ends the game, and the page must say which call it means.
    assert_eq!(game.stop(), 204);
    for other in [0, call - 2, call - 1, call + 1, call + 2] {
        assert_eq!(game.post(&end(other)), 409);
    }
    // Nobody but the page can ask.
    assert_eq!(game.send(&end(call), |request| request), 401);
    assert_eq!(
        game.send(&end(call), |request| request.bearer_auth("0".repeat(64))),
        401
    );
    let token = game.token.clone();
    let foreign = |name: &'static str, value: &'static str| {
        let token = token.clone();
        move |request: reqwest::RequestBuilder| request.bearer_auth(token).header(name, value)
    };
    assert_eq!(game.send(&end(call), foreign("Origin", "http://example.com")), 403);
    assert_eq!(game.send(&end(call), foreign("Host", "example.com")), 403);
    sleep(Duration::from_millis(600));
    assert!(game.runs() && alive(&pid));

    assert_eq!(game.post(&end(call)), 204);
    assert!(game.ended(Duration::from_secs(3)).success());
    assert!(game.said_why());
    assert!(!alive(&pid), "its programs end with it");
}

#[test]
fn an_ordinary_loop_stops_at_once_and_nothing_can_end_the_game() {
    let mut game = Game::start("while true do end");
    game.go();
    for _ in 0..5 {
        assert_eq!(game.stop(), 204);
    }
    sleep(Duration::from_millis(2500));
    assert_eq!(game.busy(), None);
    for call in 0..12 {
        assert_eq!(game.post(&end(call)), 409);
    }
    assert!(game.runs());
}

#[test]
fn quit_ends_a_stuck_game_before_the_launcher_kills_it() {
    let mut game = Game::start(STUCK);
    game.go();
    // The session reads no commands, so there may be no room for this one.
    while game.post(r#"{"type":"stopretry"}"#) == 204 {}
    let asked = Instant::now();
    assert_eq!(game.post(r#"{"type":"quit"}"#), 204);
    assert!(game.ended(LAUNCHER_WAITS).success());
    assert!(asked.elapsed() < LAUNCHER_WAITS);
    assert!(game.said_why());
}

#[test]
fn quit_waits_for_a_script_that_ends_by_itself() {
    let mut game = Game::start("local t = os.time() while os.time() < t + 2 do end send('finished')");
    game.go();
    // The session reads no commands, so there may be no room for Quit.
    while game.post(r#"{"type":"stopretry"}"#) == 204 {}
    assert_eq!(game.post(r#"{"type":"quit"}"#), 204);
    assert!(game.ended(LAUNCHER_WAITS).success());
    assert!(!game.said_why());
    let mut rest = String::new();
    let _ = game.socket.read_to_string(&mut rest);
    assert!(rest.contains("finished"), "{rest:?}");
}
