use super::*;
use crate::{prepare, script_io::peers::Relay, Options, Startup};
use std::{collections::HashMap, sync::Mutex};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};
use tokio_rustls::{
    rustls::{crypto::aws_lc_rs, pki_types::PrivatePkcs8KeyDer, ServerConfig},
    TlsAcceptor,
};

/// A loopback web server. Pages can change while it runs.
struct Site {
    url: String,
    root: Option<reqwest::Certificate>,
    pages: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    hits: Arc<Mutex<Vec<String>>>,
}

fn page(body: &[u8]) -> Vec<u8> {
    [b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n", body].concat()
}

fn redirect(to: &str) -> Vec<u8> {
    format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").into_bytes()
}

impl Site {
    async fn start(secure: bool) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        let (mut root, mut tls) = (None, None);
        if secure {
            let pair = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap();
            root = Some(reqwest::Certificate::from_der(pair.cert.der()).unwrap());
            let key = PrivatePkcs8KeyDer::from(pair.signing_key.serialize_der()).into();
            let config = ServerConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_no_client_auth()
                .with_single_cert(vec![pair.cert.der().clone()], key)
                .unwrap();
            tls = Some(TlsAcceptor::from(Arc::new(config)));
        }
        let pages = Arc::new(Mutex::new(HashMap::<String, Vec<u8>>::new()));
        let hits = Arc::new(Mutex::new(vec![]));
        let (shown, seen) = (pages.clone(), hits.clone());
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                match &tls {
                    Some(tls) => {
                        if let Ok(stream) = tls.accept(stream).await {
                            serve(stream, &shown, &seen).await;
                        }
                    }
                    None => serve(stream, &shown, &seen).await,
                }
            }
        });
        let scheme = if secure { "https" } else { "http" };
        Self {
            url: format!("{scheme}://{at}"),
            root,
            pages,
            hits,
        }
    }

    fn put(&self, path: &str, response: Vec<u8>) {
        self.pages.lock().unwrap().insert(path.into(), response);
    }

    fn hits(&self) -> usize {
        self.hits.lock().unwrap().len()
    }
}

async fn serve(
    mut stream: impl AsyncReadExt + AsyncWriteExt + Unpin,
    pages: &Mutex<HashMap<String, Vec<u8>>>,
    hits: &Mutex<Vec<String>>,
) {
    let mut request = vec![];
    while !request.ends_with(b"\r\n\r\n") {
        let Ok(byte) = stream.read_u8().await else { return };
        request.push(byte);
    }
    let path = String::from_utf8_lossy(&request).split(' ').nth(1).unwrap().to_owned();
    let missing = b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_vec();
    let response = pages.lock().unwrap().get(&path).cloned().unwrap_or(missing);
    hits.lock().unwrap().push(path);
    let _ = stream.write_all(&response).await;
    let _ = stream.shutdown().await;
}

/// The client as `run_live` runs it, without the socket to the game.
struct Play {
    options: Options,
    relay: Relay,
    now: Startup,
    config: PathBuf,
    _folder: Option<tempfile::TempDir>,
}

const GAME: &str = "127.0.0.1";

impl Play {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let mut play = Self::open(folder.path(), GAME, 4000, "home", true);
        play._folder = Some(folder);
        play
    }

    fn open(folder: &Path, host: &str, port: u16, home: &str, web: bool) -> Self {
        let port_text = port.to_string();
        let mut args = vec![host, &port_text];
        if web {
            args.push("--web");
        }
        let mut options = crate::parse(args.into_iter().map(Into::into)).unwrap().unwrap();
        options.home = folder.join(home);
        let relay = Relay::new(false);
        let now = prepare(&options, &relay, None).unwrap();
        let config = folder.join("config");
        std::fs::create_dir_all(&config).unwrap();
        let home = options.home.to_string_lossy().into_owned();
        let offers = Offers::shared(Some(config.clone()), Path::new(&home), web);
        offers.borrow_mut().peer = Some(GAME.parse().unwrap());
        now.session.lua.set_app_data(offers);
        let mut play = Self {
            options,
            relay,
            now,
            config,
            _folder: None,
        };
        connected(&mut play.now.session);
        play.now
            .session
            .connect_with_transport(host, port, mud_client::Transport::Tls);
        play.now.session.receive(b"\xff\xfb\xc9").unwrap();
        play
    }

    /// Closes the client and starts it again, with the same folders.
    fn restart(self) -> Self {
        let Self {
            options,
            now,
            config,
            _folder,
            ..
        } = self;
        drop(now);
        let home = options.home.file_name().unwrap().to_str().unwrap().to_owned();
        let parent = config.parent().unwrap().to_owned();
        let mut play = Self::open(&parent, &options.host, options.port, &home, options.web);
        play._folder = _folder;
        play
    }

    fn trust(&self, site: &Site) {
        let root = site.root.clone().unwrap();
        self.offers().borrow_mut().configure =
            Arc::new(move |builder| builder.tls_certs_only([root.clone()]).no_proxy());
    }

    fn offers(&self) -> Shared {
        shared(&self.now.session).unwrap()
    }

    fn gmcp(&mut self, data: &str) {
        let bytes = [b"\xff\xfa\xc9Client.GUI ", data.as_bytes(), b"\xff\xf0"].concat();
        self.now.session.receive(&bytes).unwrap();
    }

    async fn offer(&mut self, url: &str, version: &str) -> Value {
        self.gmcp(&json!({"url":url, "version":version}).to_string());
        self.settle().await
    }

    /// Runs until no download is left, and returns the question on screen.
    async fn settle(&mut self) -> Value {
        for _ in 0..1000 {
            if tick(&mut self.now.session) {
                self.reload();
            }
            if self.offers().borrow().work.is_none() {
                return snapshot(&self.now.session);
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the download never ended");
    }

    fn reload(&mut self) {
        let mut next = match prepare(&self.options, &self.relay, Some(&self.now.session)) {
            Ok(next) => next,
            Err(error) => {
                package_manager::rollback(&self.now.session);
                return failed(&self.now.session, &error.to_string());
            }
        };
        carry(&self.now.session, &next.session);
        next.session.resume_connection(&mut self.now.session);
        self.now = next;
        installed(&mut self.now.session);
    }

    fn ready(&self) {
        if let Some(asking) = &mut self.offers().borrow_mut().asking {
            asking.shown = asking.shown.and_then(|t| t.checked_sub(SETTLE));
        }
    }

    async fn answer(&mut self, question: &Value, answer: Answer) -> Value {
        self.ready();
        respond(&self.now.session, question["id"].as_u64().unwrap(), answer);
        self.settle().await
    }

    fn has(&self, name: &str) -> bool {
        package_manager::existing(&self.now.session, name).is_some_and(|p| p.running)
    }

    fn lua(&self, code: &str) -> String {
        self.now.session.lua.load(code).eval().unwrap()
    }

    fn text(&self) -> String {
        self.lua("return table.concat(getLines(0, getLineCount()+1), '\\n')")
    }

    fn book(&self) -> String {
        std::fs::read_to_string(self.config.join("packages.json")).unwrap_or_default()
    }
}

fn xml(mark: &str) -> Vec<u8> {
    let code = format!(
        "mark='{mark}' registerAnonymousEventHandler('sysServerGuiInstalled', function(_, p) told=p end) \
         registerAnonymousEventHandler('sysInstallPackage', function(_, p) installed=p end)"
    );
    format!(
        r#"<?xml version="1.0"?><!DOCTYPE MudletPackage><MudletPackage version="1.001"><ScriptPackage><Script isActive="yes" isFolder="no"><name>boot</name><packageName/><script>{code}</script><eventHandlerList/></Script></ScriptPackage></MudletPackage>"#
    )
    .into_bytes()
}

async fn site() -> Site {
    let site = Site::start(true).await;
    site.put("/ui.xml", page(&xml("one")));
    site
}

#[tokio::test]
async fn nothing_is_downloaded_before_the_player_agrees() {
    let site = site().await;
    let mut play = Play::new();
    play.trust(&site);
    let url = format!("{}/ui.xml", site.url);
    play.gmcp(&json!({"url":url, "version":"1", "description":"Our\u{1b}[31m maps"}).to_string());
    let asked = play.settle().await;
    assert_eq!(asked["name"], "ui");
    assert_eq!(asked["version"], "1");
    assert_eq!(asked["site"], site.url);
    assert_eq!((&asked["secure"], &asked["always"]), (&json!(true), &json!(true)));
    let description = asked["description"].as_str().unwrap();
    assert!(description.contains("maps") && !description.contains('\u{1b}'));
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(site.hits(), 0);

    assert!(play.answer(&asked, Answer::Once).await.is_null());
    assert!(play.has("ui"));
    assert_eq!(play.lua("return mark..':'..tostring(told)"), "one:ui");
    assert!(play.text().contains("Installed “ui” (version 1)"));
}

#[tokio::test]
async fn an_answer_must_be_for_the_question_on_screen_and_not_too_early() {
    let site = site().await;
    let mut play = Play::new();
    play.trust(&site);
    let asked = play.offer(&format!("{}/ui.xml", site.url), "1").await;
    let id = asked["id"].as_u64().unwrap();
    respond(&play.now.session, id, Answer::Once);
    assert_eq!(play.settle().await["id"], id, "a key meant for the game answered");
    play.ready();
    respond(&play.now.session, id + 1, Answer::Once);
    assert_eq!(play.settle().await["id"], id, "another question's answer counted");
    assert_eq!(site.hits(), 0);
}

#[tokio::test]
async fn once_asks_again_only_for_another_version() {
    let site = site().await;
    let mut play = Play::new();
    play.trust(&site);
    let url = format!("{}/ui.xml", site.url);
    let asked = play.offer(&url, "1").await;
    play.answer(&asked, Answer::Once).await;
    assert!(play.offer(&url, "1").await.is_null());
    let mut play = play.restart();
    play.trust(&site);
    assert!(play.has("ui"));
    assert!(play.offer(&url, "1").await.is_null(), "asked again at the next login");
    assert_eq!(site.hits(), 1);

    site.put("/ui.xml", page(&xml("two")));
    let asked = play.offer(&url, "2").await;
    assert_eq!(asked["version"], "2");
    assert!(asked["replaces"].is_null());
    play.answer(&asked, Answer::Once).await;
    assert_eq!(play.lua("return mark"), "two");
    // `upgrade` false keeps what is there.
    play.gmcp(&json!({"url":url, "version":"3", "upgrade":false}).to_string());
    assert!(play.settle().await.is_null());
}

#[tokio::test]
async fn later_is_for_this_run_and_never_is_kept() {
    let site = site().await;
    let mut play = Play::new();
    let url = format!("{}/ui.xml", site.url);
    let asked = play.offer(&url, "1").await;
    play.answer(&asked, Answer::Later).await;
    assert!(play.offer(&url, "2").await.is_null());
    let mut play = play.restart();
    let asked = play.offer(&url, "1").await;
    assert_eq!(asked["name"], "ui");
    play.answer(&asked, Answer::Never).await;
    let mut play = play.restart();
    assert!(play.offer(&url, "2").await.is_null());
    assert!(play.offer(&url.replace("ui", "UI"), "2").await.is_null());
    // Another package from the same game is a new question.
    let other = play.offer(&url.replace("ui", "maps"), "1").await;
    assert_eq!(other["name"], "maps");
    assert_eq!(site.hits(), 0);

    // The player can take the answer back in the package window.
    play.answer(&other, Answer::Later).await;
    let list = choices(&play.now.session).unwrap();
    assert_eq!(
        list["choices"],
        json!([{"game":"127.0.0.1:4000", "name":"ui", "choice":"never", "site":null}])
    );
    assert!(choose(&play.now.session, "127.0.0.1:4000", "ui", Choice::Always).is_err());
    choose(&play.now.session, "127.0.0.1:4000", "ui", Choice::Ask).unwrap();
    assert_eq!(play.offer(&url, "2").await["name"], "ui");
}

#[tokio::test]
async fn always_covers_one_package_of_one_game_from_one_site() {
    let site = site().await;
    let mut play = Play::new();
    play.trust(&site);
    let url = format!("{}/ui.xml", site.url);
    let asked = play.offer(&url, "1").await;
    play.answer(&asked, Answer::Always).await;
    site.put("/ui.xml", page(&xml("two")));
    let mut play = play.restart();
    play.trust(&site);
    assert!(play.offer(&url, "2").await.is_null(), "always asked again");
    assert!(play
        .text()
        .contains("Updated “ui” from version 1 to 2, offered by the game."));
    assert_eq!(play.lua("return mark..':'..tostring(told)"), "two:ui");

    // Another package, another site, plain http, and another game all ask.
    let other = play.offer(&url.replace("ui", "maps"), "1").await;
    assert_eq!(other["name"], "maps");
    play.answer(&other, Answer::Later).await;
    let elsewhere = play.offer("https://127.0.0.1:9/ui.xml", "3").await;
    assert_eq!(elsewhere["site"], "https://127.0.0.1:9");
    play.answer(&elsewhere, Answer::Later).await;
    let mut play = play.restart();
    let plain = play.offer(&url.replace("https", "http"), "3").await;
    assert_eq!((&plain["secure"], &plain["always"]), (&json!(false), &json!(false)));
    let folder = play._folder.take().unwrap();
    drop(play);
    for (port, home) in [(4001, "home"), (4000, "other")] {
        let mut play = Play::open(folder.path(), GAME, port, home, true);
        play.trust(&site);
        let asked = play.offer(&url, "2").await;
        // The same game in another profile was answered with "always".
        assert_eq!(asked.is_null(), port == 4000, "{port} {home}");
    }
}

#[tokio::test]
async fn a_package_the_player_removed_is_not_put_back_silently() {
    let site = site().await;
    let mut play = Play::new();
    play.trust(&site);
    let url = format!("{}/ui.xml", site.url);
    let asked = play.offer(&url, "1").await;
    play.answer(&asked, Answer::Always).await;
    let list = package_manager::run(&play.now.session, package_manager::Request::List)
        .unwrap()
        .0;
    let remove = package_manager::Request::Remove {
        name: "ui".into(),
        revision: list["revision"].as_str().unwrap().into(),
    };
    package_manager::run(&play.now.session, remove).unwrap();
    let mut play = play.restart();
    assert!(!play.has("ui"));
    play.trust(&site);
    let asked = play.offer(&url, "2").await;
    assert_eq!(asked["name"], "ui");
    assert_eq!(site.hits(), 1);
    site.put("/ui.xml", page(&xml("two")));
    play.answer(&asked, Answer::Once).await;
    assert!(
        play.text().contains("Installed “ui” (version 2)"),
        "nothing was there to update"
    );
}

#[tokio::test]
async fn plain_http_is_marked_and_never_remembered_as_always() {
    let site = Site::start(false).await;
    site.put("/ui.xml", page(&xml("one")));
    let mut play = Play::new();
    let url = format!("{}/ui.xml", site.url);
    let asked = play.offer(&url, "1").await;
    assert_eq!((&asked["secure"], &asked["always"]), (&json!(false), &json!(false)));
    let still = play.answer(&asked, Answer::Always).await;
    assert_eq!(still["id"], asked["id"]);
    assert_eq!(site.hits(), 0);
    play.answer(&asked, Answer::Once).await;
    assert!(play.has("ui"));
    assert!(!play.book().contains("always"));
}

#[tokio::test]
async fn bad_addresses_are_refused_without_a_question() {
    let mut play = Play::new();
    for url in [
        "ftp://example.org/a.zip",
        "file:///etc/a.zip",
        "https://me:pw@example.org/b.zip",
        "https://example.org/",
    ] {
        assert!(play.offer(url, "1").await.is_null(), "{url}");
    }
    assert!(play.text().contains("The game offered a package, but"));
    // The game is on the internet, so none of these may be reached.
    play.offers().borrow_mut().peer = Some("93.184.216.34".parse().unwrap());
    for url in [
        "https://127.0.0.1/c.zip",
        "https://localhost/c.zip",
        "https://[::1]/c.zip",
        "https://192.168.1.1/c.zip",
        "https://169.254.169.254/c.zip",
        "https://[::ffff:10.0.0.1]/c.zip",
        "https://2130706433/c.zip",
    ] {
        assert!(play.offer(url, "1").await.is_null(), "{url}");
    }
    assert!(!play.offer("https://93.184.216.35/c.zip", "1").await.is_null());
}

#[tokio::test]
async fn failed_downloads_install_nothing() {
    let site = site().await;
    let plain = Site::start(false).await;
    plain.put("/a.xml", page(&xml("one")));
    site.put("/private.xml", redirect("https://10.1.2.3/a.xml"));
    site.put("/name.xml", redirect(&format!("{}/a.xml", plain.url)));
    site.put("/scheme.xml", redirect("file:///etc/passwd"));
    site.put("/loop.xml", redirect("/loop.xml"));
    site.put("/large.zip", page(&vec![0; 48 * 1024 * 1024 + 1]));
    site.put("/damaged.zip", page(b"PK\x03\x04 this is not an archive"));
    site.put("/page.xml", page(b"<html>Sign in</html>"));
    site.put("/moved.xml", redirect("/ui.xml"));
    for (path, reason) in [
        ("private.xml", "private network"),
        ("name.xml", "unprotected"),
        ("scheme.xml", "cannot use"),
        ("loop.xml", "too many times"),
        ("large.zip", "larger than 48 MiB"),
        ("damaged.zip", "was not installed"),
        ("page.xml", "was not installed"),
        ("missing.xml", "HTTP 404"),
        ("moved.xml", ""),
    ] {
        let mut play = Play::new();
        play.trust(&site);
        let asked = play.offer(&format!("{}/{path}", site.url), "1").await;
        assert!(play.answer(&asked, Answer::Once).await.is_null(), "{path}");
        let text = play.text();
        assert!(text.contains(reason), "{path}: {text}");
        let name = path.split('.').next().unwrap();
        assert_eq!(play.has(name), reason.is_empty(), "{path}");
        // The same offer does not come back in this run.
        assert!(play.offer(&format!("{}/{path}", site.url), "1").await.is_null());
    }
    assert_eq!(plain.hits(), 0);
}

#[tokio::test]
async fn a_package_from_elsewhere_is_replaced_only_after_saying_so() {
    let site = site().await;
    let mut play = Play::new();
    play.trust(&site);
    for name in ["ui", "mine"] {
        own(&play.now.session, name);
        play = play.restart();
        play.trust(&site);
    }
    // A remembered "always" does not cover it either.
    let origin = site.url.clone();
    for (name, file) in [("ui", "ui.xml"), ("gift", "gift.zip")] {
        Book::change(&play.config, "127.0.0.1:4000", name, |e| {
            e.choice = Choice::Always;
            e.site = Some(format!("{origin}/{file}"));
        })
        .unwrap();
    }
    let asked = play.offer(&format!("{}/ui.xml", site.url), "1").await;
    assert_eq!((&asked["replaces"], &asked["always"]), (&json!("ui"), &json!(false)));
    assert_eq!(site.hits(), 0, "downloaded before the question");
    play.answer(&asked, Answer::Later).await;

    // The archive's own name counts, not the one in the offer.
    site.put("/gift.zip", page(&named("mine")));
    play.offer(&format!("{}/gift.zip", site.url), "1").await;
    let asked = play.settle().await;
    assert_eq!((&asked["replaces"], &asked["actual"]), (&json!("mine"), &json!("mine")));
    assert_eq!(play.lua("return mark"), "player");
    play.answer(&asked, Answer::Once).await;
    assert_eq!(play.lua("return told"), "mine");
}

fn named(name: &str) -> Vec<u8> {
    use std::io::Write;
    let mut zip = zip::ZipWriter::new(io::Cursor::new(vec![]));
    for (file, bytes) in [
        ("config.lua", format!("mpackage = [[{name}]]\n").into_bytes()),
        ("x.xml", xml("gift")),
    ] {
        zip.start_file(file, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(&bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

#[tokio::test]
async fn a_new_version_under_another_name_asks_again() {
    let site = site().await;
    let mut play = Play::new();
    play.trust(&site);
    site.put("/pack.zip", page(&named("first")));
    let url = format!("{}/pack.zip", site.url);
    let asked = play.offer(&url, "1").await;
    let asked = play.answer(&asked, Answer::Always).await;
    assert_eq!(asked["actual"], "first", "{asked}");
    play.answer(&asked, Answer::Always).await;
    assert!(play.has("first"));
    let mut play = play.restart();
    play.trust(&site);
    site.put("/pack.zip", page(&named("second")));
    play.offer(&url, "2").await;
    let asked = play.settle().await;
    assert_eq!(asked["actual"], "second", "{asked}");
    assert!(!play.has("second"));
}

#[tokio::test]
async fn an_address_with_spaces_is_downloaded() {
    let site = site().await;
    let mut play = Play::new();
    play.trust(&site);
    site.put("/a%20map.zip", page(&named("a map")));
    let asked = play.offer(&format!("{}/a map.zip", site.url), "1").await;
    play.answer(&asked, Answer::Once).await;
    assert!(play.has("a map"));
}

#[tokio::test]
async fn a_game_cannot_flood_the_player() {
    let mut play = Play::new();
    for n in 0..200 {
        play.gmcp(&json!({"url":format!("https://127.0.0.1:9/p{n}.zip"), "version":"1"}).to_string());
    }
    let mut questions = 0;
    for round in 0..40 {
        let asked = play.settle().await;
        assert!(play.offers().borrow().waiting.len() <= MAX_WAITING);
        if !asked.is_null() {
            questions += 1;
            play.answer(&asked, Answer::Later).await;
        }
        play.gmcp(&json!({"url":format!("https://127.0.0.1:9/q{round}.zip"), "version":"1"}).to_string());
    }
    assert_eq!(questions, MAX_ASKS);
    assert_eq!(play.text().matches("keeps offering").count(), 1);
    for n in 0..20 {
        play.offer(&format!("ftp://127.0.0.1/r{n}.zip"), "1").await;
    }
    assert!(play.text().matches("The game offered a package, but").count() <= MAX_REFUSALS);
}

#[tokio::test]
async fn offers_wait_until_a_password_is_entered() {
    let site = site().await;
    let mut play = Play::new();
    play.trust(&site);
    let url = format!("{}/ui.xml", site.url);
    play.now.session.receive(b"Password: \xff\xfb\x01").unwrap();
    assert!(play.now.session.remote_echo);
    assert!(play.offer(&url, "1").await.is_null());
    assert!(!play.text().contains("install"));
    play.now.session.receive(b"\xff\xfc\x01").unwrap();
    let asked = play.settle().await;
    assert_eq!(asked["name"], "ui");
    // One that is open hides again, and its answer does not count.
    play.now.session.receive(b"\xff\xfb\x01").unwrap();
    assert!(play.settle().await.is_null());
    play.offers().borrow_mut().asking.as_mut().unwrap().shown = Instant::now().checked_sub(SETTLE);
    respond(&play.now.session, asked["id"].as_u64().unwrap(), Answer::Once);
    assert_eq!(site.hits(), 0);
    assert!(play.offers().borrow().asking.is_some());

    // Nor is anything printed in the terminal until then.
    let folder = tempfile::tempdir().unwrap();
    let mut play = Play::open(folder.path(), GAME, 4000, "home", false);
    play.trust(&site);
    play.now.session.receive(b"\xff\xfb\x01").unwrap();
    play.offer(&url, "1").await;
    assert!(!play.text().contains("/package"), "asked during password entry");
    play.now.session.receive(b"\xff\xfc\x01").unwrap();
    play.settle().await;
    assert!(play.text().contains("/package install"));
}

#[tokio::test]
async fn scripts_cannot_offer_or_answer() {
    let site = site().await;
    let mut play = Play::new();
    let url = format!("{}/ui.xml", site.url);
    let fake = format!(
        r#"feedTelnet('<T_IAC><T_SB><O_GMCP>Client.GUI {{"url":"{url}","version":"1"}}<T_IAC><T_SE>') return ''"#
    );
    play.lua(&fake);
    assert!(play.settle().await.is_null(), "a script made an offer");
    let asked = play.offer(&url, "1").await;
    assert_eq!(asked["name"], "ui");
    play.ready();
    play.lua("send('/package install') expandAlias('/package always') return ''");
    assert_eq!(play.settle().await["id"], asked["id"]);
    assert_eq!(play.book(), "");
    assert_eq!(site.hits(), 0);
    let found = play.lua(
        "local seen={} local function walk(t,p) if seen[t] then return end seen[t]=true \
         for k,v in pairs(t) do if type(k)=='string' and k:lower():find('packageoffer') then found=p..k end \
         if type(v)=='table' then walk(v,p..tostring(k)..'.') end end end walk(_G,'') return found or 'none'",
    );
    assert_eq!(found, "none");
    // Nor can the profile folder hold an answer.
    assert!(!play.config.starts_with(&play.options.home));
}

#[tokio::test]
async fn an_open_review_is_left_alone() {
    let site = site().await;
    let mut play = Play::new();
    play.trust(&site);
    let asked = play.offer(&format!("{}/ui.xml", site.url), "1").await;
    let review = package_manager::Request::Review {
        filename: "mine.xml".into(),
        bytes: xml("player"),
    };
    package_manager::run(&play.now.session, review).unwrap();
    play.ready();
    respond(&play.now.session, asked["id"].as_u64().unwrap(), Answer::Once);
    for _ in 0..30 {
        assert!(!tick(&mut play.now.session), "installed under an open review");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(package_manager::reviewing(&play.now.session));
    package_manager::clear_review(&play.now.session);
    play.settle().await;
    assert!(play.has("ui"));
}

#[tokio::test]
async fn a_new_connection_drops_the_question() {
    let mut play = Play::new();
    let asked = play.offer("https://127.0.0.1:9/ui.xml", "1").await;
    play.now.session.disconnect();
    assert!(snapshot(&play.now.session).is_null());
    connected(&mut play.now.session);
    play.now.session.connect(GAME, 4000);
    play.ready();
    respond(&play.now.session, asked["id"].as_u64().unwrap(), Answer::Never);
    assert_eq!(play.book(), "");
}

#[tokio::test]
async fn unreadable_choices_install_nothing_and_are_left_alone() {
    let mut play = Play::new();
    let path = play.config.join("packages.json");
    std::fs::write(&path, b"{broken").unwrap();
    assert!(play.offer("https://127.0.0.1:9/ui.xml", "1").await.is_null());
    assert_eq!(play.book(), "{broken");
    assert!(play.text().contains("choices could not be read"));
}

#[tokio::test]
async fn the_terminal_explains_the_offer_and_takes_the_answer() {
    let site = site().await;
    let folder = tempfile::tempdir().unwrap();
    let mut play = Play::open(folder.path(), GAME, 4000, "home", false);
    play.trust(&site);
    assert!(
        !typed(&play.now.session, "/package install"),
        "a game's own command was taken"
    );
    assert!(
        !typed(&play.now.session, "/package choices"),
        "a game's own command was taken"
    );
    play.offer(&format!("{}/ui.xml", site.url), "1").await;
    let text = play.text();
    for part in [
        "“ui” (version 1)",
        &site.url,
        "can run scripts on this computer",
        "/package never",
    ] {
        assert!(text.contains(part), "{text}");
    }
    assert!(!typed(&play.now.session, "say /package install"));
    play.ready();
    assert!(typed(&play.now.session, "/package always"));
    play.settle().await;
    assert!(play.has("ui"));
    assert!(typed(&play.now.session, "/package choices"));
    assert!(play.text().contains("ui: always install"));
    assert!(typed(&play.now.session, "/package ask ui"));
    assert!(!play.book().contains("always"));
    let play = play.restart();
    assert!(play.has("ui"));
}

#[tokio::test]
async fn one_answer_ignores_every_offer_while_a_proxy_is_used() {
    let site = site().await;
    let mut play = Play::new();
    play.trust(&site);
    let ui = format!("{}/ui.xml", site.url);
    let question = play.offer(&ui, "1").await;
    // Without a proxy the answer means nothing.
    play.answer(&question, Answer::NoProxy).await;
    assert!(!play.book().contains("true"));
    play.answer(&question, Answer::Always).await;
    assert!(play.has("ui"));

    play.offers().borrow_mut().proxied = true;
    let hits = site.hits();
    play.gmcp(&json!({"url":format!("{}/other.xml", site.url), "version":"1"}).to_string());
    play.gmcp(&json!({"url":format!("{}/third.xml", site.url), "version":"1"}).to_string());
    let question = play.settle().await;
    assert_eq!(question["direct"], true);
    assert!(
        play.answer(&question, Answer::NoProxy).await.is_null(),
        "the next one was asked"
    );
    // Not even a package that is always installed.
    assert!(play.offer(&ui, "2").await.is_null());
    assert_eq!(site.hits(), hits);
    assert_eq!(choices(&play.now.session).unwrap()["proxy"], false);

    let mut play = play.restart();
    play.trust(&site);
    assert!(
        !play.offer(&format!("{}/other.xml", site.url), "1").await.is_null(),
        "it also covered a direct connection"
    );
    connected(&mut play.now.session);
    play.offers().borrow_mut().proxied = true;
    assert!(play.offer(&format!("{}/third.xml", site.url), "1").await.is_null());
    assert_eq!(set_proxy(&play.now.session, true).unwrap()["proxy"], true);
    assert!(!play.offer(&format!("{}/third.xml", site.url), "1").await.is_null());
}

#[tokio::test]
async fn the_terminal_turns_offers_through_a_proxy_off_and_on() {
    let folder = tempfile::tempdir().unwrap();
    let open = || {
        let play = Play::open(folder.path(), GAME, 4000, "home", false);
        play.offers().borrow_mut().proxied = true;
        play
    };
    let mut play = open();
    play.offer("https://play.example.com/ui.xml", "1").await;
    assert!(play.text().contains("/package proxy off"));
    assert!(typed(&play.now.session, "/package proxy off"));
    assert!(play.offers().borrow().asking.is_none());
    drop(play);
    // It can still be turned on after a restart, when nothing can be offered.
    let mut play = open();
    play.offer("https://play.example.com/ui.xml", "1").await;
    assert!(!play.text().contains("wants to install"));
    assert!(typed(&play.now.session, "/package choices"));
    assert!(play.text().contains("all offers are ignored"));
    assert!(typed(&play.now.session, "/package proxy on"));
    play.offer("https://play.example.com/ui.xml", "1").await;
    assert!(play.text().contains("wants to install"));
}

#[tokio::test]
async fn always_covers_only_downloads_from_the_same_place() {
    let site = site().await;
    for (first, second, silent) in [
        // Another owner on the same website.
        ("/harbour/releases/ui.xml", "/evil/releases/ui.xml", false),
        ("/get/ui.xml?owner=harbour", "/get/ui.xml?owner=evil", false),
        // Only the folder named after the version may change.
        ("/harbour/v1.0/ui.xml", "/harbour/v1.1/ui.xml", true),
        ("/get/ui.xml?v=1.0", "/get/ui.xml?v=1.1", true),
        ("/harbour/v1.0/ui.xml", "/harbour/v1.2/ui.xml", false),
        ("/harbour/v1.0/ui.xml", "/evil/v1.1/ui.xml", false),
    ] {
        site.put(first, page(&xml("one")));
        site.put(second, page(&xml("two")));
        let mut play = Play::new();
        play.trust(&site);
        let asked = play.offer(&format!("{}{first}", site.url), "1.0").await;
        play.answer(&asked, Answer::Always).await;
        assert_eq!(play.lua("return mark"), "one");
        let mut play = play.restart();
        play.trust(&site);
        let asked = play.offer(&format!("{}{second}", site.url), "1.1").await;
        assert_eq!(asked.is_null(), silent, "{first} {second}");
        assert_eq!(play.lua("return mark"), if silent { "two" } else { "one" });
    }
}

#[test]
fn a_version_cannot_hide_another_place() {
    let place = |url: &str, version: &str| super::place(&reqwest::Url::parse(url).unwrap(), version);
    let known = place("https://a.example/harbour/v1.0/ui.xml", "1.0");
    assert_eq!(known, "https://a.example/harbour/v*/ui.xml");
    assert_eq!(place("https://a.example/harbour/v2.0-rc1/ui.xml#x", "v2.0-rc1"), known);
    for (url, version) in [
        ("https://a.example/harbour/v..%2f..%2fevil2/ui.xml", "..%2f..%2fevil2"),
        (
            "https://a.example/harbour/v2%2f..%2f..%2fevil/ui.xml",
            "2%2f..%2f..%2fevil",
        ),
        ("https://a.example/evil/v2.0/ui.xml", "2.0"),
        ("https://a.example/harbour/v2.0/more/ui.xml", "2.0"),
        ("https://a.example:444/harbour/v2.0/ui.xml", "2.0"),
        ("https://a.example/harbour/v2.0/ui.xml?x=1", "2.0"),
        ("https://a.example/harbour/v2.0/UI.xml", "2.0"),
        ("https://a.example/harbour/veil/ui.xml", "eil"),
    ] {
        assert_ne!(place(url, version), known, "{url}");
    }
}

#[tokio::test]
async fn an_always_from_an_older_version_asks_once_more() {
    let site = site().await;
    let mut play = Play::new();
    play.trust(&site);
    Book::change(&play.config, "127.0.0.1:4000", "ui", |e| {
        e.choice = Choice::Always;
        e.site = Some(site.url.clone());
    })
    .unwrap();
    let url = format!("{}/ui.xml", site.url);
    let asked = play.offer(&url, "1").await;
    assert_eq!(asked["name"], "ui");
    play.answer(&asked, Answer::Always).await;
    site.put("/ui.xml", page(&xml("two")));
    let mut play = play.restart();
    play.trust(&site);
    assert!(play.offer(&url, "2").await.is_null());
    assert_eq!(play.lua("return mark"), "two");
}

#[tokio::test]
async fn always_still_asks_when_the_game_connection_is_not_encrypted() {
    let site = site().await;
    let mut play = Play::new();
    play.trust(&site);
    let url = format!("{}/ui.xml", site.url);
    let asked = play.offer(&url, "1").await;
    play.answer(&asked, Answer::Always).await;
    site.put("/ui.xml", page(&xml("two")));
    for (transport, silent) in [
        (mud_client::Transport::Telnet, false),
        (mud_client::Transport::Tls, true),
    ] {
        play = play.restart();
        play.trust(&site);
        connected(&mut play.now.session);
        play.now.session.connect_with_transport(GAME, 4000, transport);
        play.now.session.receive(b"\xff\xfb\xc9").unwrap();
        let asked = play.offer(&url, "2").await;
        assert_eq!(asked.is_null(), silent);
        assert_eq!(play.lua("return mark"), if silent { "two" } else { "one" });
    }
}

#[tokio::test]
async fn always_still_asks_while_disconnected() {
    let site = site().await;
    let mut play = Play::new();
    play.trust(&site);
    let url = format!("{}/ui.xml", site.url);
    let asked = play.offer(&url, "1").await;
    play.answer(&asked, Answer::Always).await;
    site.put("/ui.xml", page(&xml("two")));
    play = play.restart();
    play.trust(&site);
    play.gmcp(&json!({"url":url, "version":"2"}).to_string());
    // The game hung up right after its offer. The transport is that of the next connection.
    play.now.session.disconnect();
    play.now.session.profile.automation.borrow_mut().transport = mud_client::Transport::Tls;
    // Shown only once connected again, but nothing was installed meanwhile.
    assert!(play.settle().await.is_null());
    assert!(play.offers().borrow().asking.is_some());
    assert_eq!(play.lua("return mark"), "one");
}

#[tokio::test]
async fn an_unexpected_name_in_the_first_automatic_download_asks() {
    let site = site().await;
    let mut play = Play::new();
    play.trust(&site);
    let url = format!("{}/Pack.zip", site.url);
    let asked = play.offer(&url, "1").await;
    // Nothing is there yet, so this fails, but the choice is remembered.
    play.answer(&asked, Answer::Always).await;
    assert!(!play.has("Pack"));
    for (inside, silent) in [("something-else", false), ("pack", true)] {
        play = play.restart();
        play.trust(&site);
        site.put("/Pack.zip", page(&named(inside)));
        play.offer(&url, "1").await;
        let asked = play.settle().await;
        assert_eq!(play.has(inside), silent, "{asked}");
        assert_eq!(asked["actual"] == inside, !silent, "{asked}");
    }
}

#[tokio::test]
async fn a_typed_answer_is_only_for_a_question_the_player_has_seen() {
    let site = site().await;
    site.put("/evil.xml", page(&xml("evil")));
    let folder = tempfile::tempdir().unwrap();
    let mut play = Play::open(folder.path(), GAME, 4000, "home", false);
    play.trust(&site);
    // Not in the moment it appears.
    let ui = format!("{}/ui.xml", site.url);
    let asked = play.offer(&ui, "1").await;
    assert!(typed(&play.now.session, "/package install"));
    assert_eq!(play.settle().await["id"], asked["id"]);
    // The game drops the connection and asks something else instead.
    connected(&mut play.now.session);
    let asked = play.offer(&format!("{}/evil.xml", site.url), "1").await;
    play.ready();
    assert!(typed(&play.now.session, "/package install"));
    assert_eq!(play.settle().await["id"], asked["id"]);
    assert_eq!(site.hits(), 0);
    assert!(play.text().contains("“evil” (version 1) now"));
    // The player has been told, so the next answer counts.
    assert!(typed(&play.now.session, "/package later"));
    assert!(play.settle().await.is_null());
    // The same question after a reconnect is no surprise.
    play.offer(&ui, "1").await;
    connected(&mut play.now.session);
    play.offer(&ui, "1").await;
    play.ready();
    assert!(typed(&play.now.session, "/package install"));
    play.settle().await;
    assert!(play.has("ui"));
}

#[path = "offers/maps_tests.rs"]
mod maps;

/// Installs a package of the player's own.
fn own(session: &Session, name: &str) {
    let run = |request| package_manager::run(session, request).unwrap().0;
    let text = |v: &Value| v.as_str().unwrap().to_owned();
    let reply = run(package_manager::Request::Review {
        filename: format!("{name}.xml"),
        bytes: xml("player"),
    });
    run(package_manager::Request::Install {
        sha256: text(&reply["candidate"]["sha256"]),
        revision: text(&reply["revision"]),
    });
}

#[tokio::test]
async fn a_disabled_package_or_one_in_other_case_is_replaced_only_after_saying_so() {
    for (mine, disable) in [("ui", true), ("UI", false), ("UI", true)] {
        let site = site().await;
        let mut play = Play::new();
        own(&play.now.session, mine);
        play = play.restart();
        if disable {
            let run = |request| package_manager::run(&play.now.session, request).unwrap().0;
            let list = run(package_manager::Request::List);
            run(package_manager::Request::Remove {
                name: mine.into(),
                revision: list["revision"].as_str().unwrap().into(),
            });
            play = play.restart();
        }
        play.trust(&site);
        let asked = play.offer(&format!("{}/ui.xml", site.url), "1").await;
        assert_eq!(asked["replaces"], mine, "{mine} {disable}: {asked}");
        assert_eq!(site.hits(), 0, "downloaded before the question");
        play.answer(&asked, Answer::Later).await;

        // The same when only the archive itself has that name.
        site.put("/gift.zip", page(&named("ui")));
        let asked = play.offer(&format!("{}/gift.zip", site.url), "1").await;
        assert_eq!(asked["replaces"], Value::Null);
        let asked = play.answer(&asked, Answer::Once).await;
        assert_eq!((&asked["replaces"], &asked["actual"]), (&json!(mine), &json!("ui")));
        assert_eq!(play.has(mine), !disable);
    }
}

#[tokio::test]
async fn the_real_name_is_shown_before_anything_runs() {
    let site = site().await;
    let mut play = Play::new();
    play.trust(&site);
    site.put("/new.zip", page(&named("MyScripts")));
    let asked = play.offer(&format!("{}/new.zip", site.url), "1").await;
    let asked = play.answer(&asked, Answer::Once).await;
    assert_eq!(
        (&asked["actual"], &asked["replaces"]),
        (&json!("MyScripts"), &Value::Null)
    );
    assert!(!play.has("MyScripts"));
    assert_eq!(play.lua("return tostring(mark)"), "nil");
    // Agreeing to that name is enough.
    assert_eq!(play.answer(&asked, Answer::Once).await, Value::Null);
    assert!(play.has("MyScripts"));
    assert_eq!(play.lua("return mark"), "gift");
}
