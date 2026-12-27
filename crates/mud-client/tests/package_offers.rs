//! The whole client against a loopback game and web server.
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    process::{Command, Stdio},
    sync::mpsc,
    time::Duration,
};

const XML: &str = r#"<?xml version="1.0"?><!DOCTYPE MudletPackage><MudletPackage version="1.001"><ScriptPackage><Script isActive="yes" isFolder="no"><name>boot</name><packageName/><script>registerAnonymousEventHandler("sysServerGuiInstalled", function(_, p) echo("ready "..p.."\n") end)</script><eventHandlerList/></Script></ScriptPackage></MudletPackage>"#;

#[test]
fn a_typed_answer_installs_the_package() {
    let folder = tempfile::tempdir().unwrap();
    let web = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/panel.xml", web.local_addr().unwrap());
    let (hit, hits) = mpsc::channel();
    std::thread::spawn(move || {
        for stream in web.incoming() {
            let mut stream = stream.unwrap();
            let mut line = String::new();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            while reader.read_line(&mut line).unwrap() > 2 && !line.ends_with("\r\n\r\n") {}
            hit.send(line).unwrap();
            let length = XML.len();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{XML}"
            )
            .unwrap();
        }
    });
    let game = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = game.local_addr().unwrap().port().to_string();
    let mut client = Command::new(env!("CARGO_BIN_EXE_mist-client"))
        .args(["127.0.0.1", &port, "--home"])
        .arg(folder.path().join("home"))
        .env("HOME", folder.path())
        .env("MIST_SSH_CONFIG_DIR", folder.path().join("config"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    let (mut socket, _) = game.accept().unwrap();
    let offer = format!(r#"Client.GUI {{"version":"1","url":"{url}","description":"Shows your health"}}"#);
    socket
        .write_all(&[b"\xff\xfb\xc9\xff\xfa\xc9", offer.as_bytes(), b"\xff\xf0Welcome\r\n"].concat())
        .unwrap();

    let mut output = client.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut chunk = [0; 4096];
        while let Ok(n @ 1..) = output.read(&mut chunk) {
            let _ = tx.send(String::from_utf8_lossy(&chunk[..n]).into_owned());
        }
    });
    let mut text = String::new();
    let mut until = |wanted: &str| {
        while !text.contains(wanted) {
            let more = rx.recv_timeout(Duration::from_secs(20));
            text += &more.unwrap_or_else(|_| panic!("no {wanted:?} in {text}"));
        }
        text.clone()
    };
    let shown = until("/package never");
    assert!(shown.contains("The game says: “Shows your health”"), "{shown}");
    assert!(
        shown.contains("not protected") && !shown.contains("/package always"),
        "{shown}"
    );
    assert!(hits.try_recv().is_err(), "downloaded before the answer");
    // An answer typed as the question appears is not taken.
    std::thread::sleep(Duration::from_millis(700));
    let stdin = client.stdin.as_mut().unwrap();
    writeln!(stdin, "/package install").unwrap();
    until("ready panel");
    assert!(hits.recv().unwrap().starts_with("GET /panel.xml"));
    let choices = fs::read_dir(folder.path().join("config")).unwrap().count();
    assert!(
        choices > 0,
        "the installed version was not remembered outside the profile"
    );
    client.kill().unwrap();
    client.wait().unwrap();
}

#[test]
fn a_recorded_offer_is_ignored() {
    let folder = tempfile::tempdir().unwrap();
    let web = TcpListener::bind("127.0.0.1:0").unwrap();
    web.set_nonblocking(true).unwrap();
    let url = format!("http://{}/panel.xml", web.local_addr().unwrap());
    let data = [
        b"\xff\xfb\xc9\xff\xfa\xc9Client.GUI 1\n",
        url.as_bytes(),
        b"\xff\xf0Welcome\r\n",
    ]
    .concat();
    let mut bytes = 0i32.to_be_bytes().to_vec();
    bytes.extend_from_slice(&(data.len() as i32).to_be_bytes());
    bytes.extend_from_slice(&data);
    fs::write(folder.path().join("game.dat"), bytes).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_mist-client"))
        .args(["--replay", "game.dat", "--home", "home"])
        .current_dir(folder.path())
        .env("HOME", folder.path())
        .env("MIST_SSH_CONFIG_DIR", folder.path().join("config"))
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("Welcome"), "{output:?}");
    assert!(!text.contains("package"), "{text}");
    assert!(web.accept().is_err());
}
