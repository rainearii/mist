//! The map a game offers, downloaded from a loopback web server.
use super::super::maps::{available, open, respond, snapshot, Answer};
use super::*;

const MAP: &str = r#"<?xml version="1.0"?><map><areas><area id="1" name="Harbour"/></areas><rooms><room id="7" area="1" title="Quay"><coord x="0" y="0" z="0"/><exit direction="north" target="8"/></room><room id="8" area="1" title="Gate"><coord x="0" y="1" z="0"/></room></rooms></map>"#;

impl Play {
    fn announce(&mut self, url: &str) {
        let bytes = [
            b"\xff\xfa\xc9Client.Map ",
            json!({ "url": url }).to_string().as_bytes(),
            b"\xff\xf0",
        ]
        .concat();
        self.now.session.receive(&bytes).unwrap();
    }

    async fn map(&mut self) -> Value {
        for _ in 0..1000 {
            tick(&mut self.now.session);
            if self.offers().borrow().maps.work.is_none() {
                return snapshot(&self.now.session);
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the download never ended");
    }

    async fn announced(&mut self, url: &str) -> Value {
        self.announce(url);
        self.map().await
    }

    async fn reply(&mut self, question: &Value, answer: Answer) -> Value {
        self.offers().borrow_mut().maps.settle();
        respond(&self.now.session, question["id"].as_u64().unwrap(), answer);
        self.map().await
    }

    fn folder(&self) -> PathBuf {
        self.now
            .session
            .profile
            .map
            .borrow()
            .profile_dir
            .as_ref()
            .unwrap()
            .join("map")
    }

    fn rooms(&self) -> usize {
        self.now.session.profile.map.borrow().rooms.room_count()
    }

    fn own_map(&self) {
        self.now
            .session
            .lua
            .load("addAreaName('Mine') addRoom(99) setRoomArea(99,1) setRoomName(99,'My room')")
            .exec()
            .unwrap();
        assert_eq!(self.rooms(), 1);
    }

    fn own_map_is_untouched(&self) {
        assert_eq!(self.lua("return getRoomName(99)"), "My room");
        assert_eq!(self.rooms(), 1);
    }
}

async fn map_site() -> (Site, String) {
    let site = Site::start(true).await;
    site.put("/map.xml", page(MAP.as_bytes()));
    let url = format!("{}/map.xml", site.url);
    (site, url)
}

#[tokio::test]
async fn an_offered_map_waits_for_a_yes_and_scripts_hear_of_it() {
    let (site, url) = map_site().await;
    let mut play = Play::new();
    play.trust(&site);
    play.now
        .session
        .lua
        .load(
            "heard={} for _,e in ipairs{'sysMapLoaded','sysMapDownloadEvent','sysMapDownloaded'} do \
             registerAnonymousEventHandler(e, function(...) heard[#heard+1]=table.concat({...},',')..getRoomName(7) end) end",
        )
        .exec()
        .unwrap();
    let asked = play.announced(&url).await;
    assert_eq!(
        (&asked["site"], &asked["secure"], &asked["rooms"]),
        (&json!(site.url), &json!(true), &json!(0))
    );
    assert_eq!(available(&play.now.session), Some(site.url.clone()));
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(site.hits(), 0, "downloaded without asking");

    let id = asked["id"].as_u64().unwrap();
    respond(&play.now.session, id, Answer::Download);
    assert_eq!(play.map().await["id"], id, "a key meant for the game answered");
    play.offers().borrow_mut().maps.settle();
    respond(&play.now.session, id + 1, Answer::Download);
    assert_eq!(play.map().await["id"], id, "another question's answer counted");
    assert_eq!(site.hits(), 0);

    assert!(play.reply(&asked, Answer::Download).await.is_null());
    assert_eq!((site.hits(), play.rooms()), (1, 2));
    assert_eq!(
        play.lua("return table.concat(heard,' ')"),
        "sysMapLoadedQuay sysMapDownloadEventQuay sysMapDownloadedQuay"
    );
    assert!(play.text().contains("Rooms: 2."));

    assert!(play.announced(&url).await.is_null(), "the same address is no news");
}

#[tokio::test]
async fn an_existing_map_is_named_backed_up_and_only_then_replaced() {
    let (site, url) = map_site().await;
    let mut play = Play::new();
    play.trust(&site);
    play.own_map();
    let asked = play.announced(&url).await;
    assert_eq!(asked["rooms"], 1);
    play.reply(&asked, Answer::Download).await;
    assert_eq!(play.rooms(), 2);
    let backup = play.folder().join("map-before-download-1.dat");
    let mut old = mud_core::map::Map::new();
    mud_core::map::file::load(&mut old, &std::fs::read(&backup).unwrap()).unwrap();
    assert_eq!(old.rooms.room_count(), 1);
    assert!(old.rooms.room(99).is_some());
    assert!(play.text().contains("map/map-before-download-1.dat"));

    // Without a backup there is no replacement.
    let mut play = Play::new();
    play.trust(&site);
    play.own_map();
    let folder = play.folder();
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::write(&folder, "not a folder").unwrap();
    let asked = play.announced(&url).await;
    play.reply(&asked, Answer::Download).await;
    play.own_map_is_untouched();
    assert!(play.text().contains("could not be backed up"));
}

#[tokio::test]
async fn a_map_drawn_during_the_download_is_asked_about() {
    let (site, url) = map_site().await;
    let mut play = Play::new();
    play.trust(&site);
    let asked = play.announced(&url).await;
    play.offers().borrow_mut().maps.settle();
    respond(&play.now.session, asked["id"].as_u64().unwrap(), Answer::Download);
    play.own_map();
    let again = play.map().await;
    assert_eq!(again["rooms"], 1, "the map was replaced without a word");
    play.own_map_is_untouched();
    play.reply(&again, Answer::Download).await;
    assert_eq!((site.hits(), play.rooms()), (1, 2));
    assert!(play.folder().join("map-before-download-1.dat").exists());
}

#[tokio::test]
async fn a_bad_download_leaves_the_map_alone() {
    let site = Site::start(true).await;
    let huge = [b"<map>".as_slice(), &vec![b' '; 33 << 20]].concat();
    let cut = b"HTTP/1.1 200 OK\r\nContent-Length: 5000\r\nConnection: close\r\n\r\n<map><rooms>".to_vec();
    let doctype = br#"<!DOCTYPE map [<!ENTITY a "b">]><map/>"#;
    let no_rooms = mud_core::map::file::save(&mud_core::map::Map::new(), 0).unwrap();
    for (path, response, reason) in [
        ("/broken.xml", page(&MAP.as_bytes()[..200]), ""),
        ("/doctype.xml", page(doctype), ""),
        ("/empty.xml", page(b"<map></map>"), "no valid rooms"),
        ("/page.html", page(b"<html>Not found</html>"), ""),
        ("/empty.dat", page(&no_rooms), "holds no rooms"),
        ("/junk.dat", page(b"\x00\x00\x00\x14nonsense"), ""),
        ("/cut.xml", cut, ""),
        ("/huge.xml", page(&huge), "larger than 32 MiB"),
        (
            "/private.xml",
            redirect("https://10.0.0.1/map.xml"),
            "is on a private network",
        ),
        (
            "/file.xml",
            redirect("file:///etc/passwd"),
            "an address M*st cannot use",
        ),
        (
            "/plain.xml",
            redirect("http://maps.example/map.xml"),
            "unprotected connection",
        ),
    ] {
        let mut play = Play::new();
        play.trust(&site);
        play.own_map();
        site.put(path, response);
        let asked = play.announced(&format!("{}{path}", site.url)).await;
        let hits = site.hits();
        assert!(play.reply(&asked, Answer::Download).await.is_null());
        assert_eq!(site.hits(), hits + 1, "{path}");
        play.own_map_is_untouched();
        let text = play.text().split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(text.contains("your own map is unchanged"), "{path}: {text}");
        assert!(text.contains(reason), "{path}: {text}");
        assert!(!play.folder().join("map-before-download-1.dat").exists(), "{path}");
        assert!(
            !play.config.join("maps.json").exists(),
            "{path} was remembered as loaded"
        );
    }
}

#[tokio::test]
async fn addresses_must_be_public_web_addresses() {
    let mut play = Play::new();
    for url in [
        "file:///etc/passwd",
        "ftp://a.example/map.xml",
        "javascript:alert(1)",
        "http://",
        "map.xml",
        "http://10.0.0.1/map.xml",
        "http://192.168.1.1/map.xml",
        "http://169.254.169.254/map.xml",
        "https://[fd00::1]/map.xml",
    ] {
        assert!(play.announced(url).await.is_null(), "{url}");
        assert_eq!(available(&play.now.session), None, "{url}");
        open(&play.now.session);
        assert!(play.map().await.is_null(), "{url}");
    }
    assert_eq!(play.text().matches("The game offered a map, but").count(), 3);
    // Through a proxy the game's own address says nothing about the network.
    play.offers().borrow_mut().peer = None;
    assert!(play.announced("http://127.0.0.1/map.xml").await.is_null());
    let asked = play.announced("http://maps.example/the map.xml").await;
    assert_eq!(
        (&asked["site"], &asked["secure"]),
        (&json!("http://maps.example"), &json!(false))
    );
}

#[tokio::test]
async fn a_refusal_is_kept_but_the_menu_still_works() {
    let (site, url) = map_site().await;
    let mut play = Play::new();
    play.trust(&site);
    let asked = play.announced(&url).await;
    assert!(play.reply(&asked, Answer::Later).await.is_null());
    let other = format!("{url}?2");
    assert!(
        play.announced(&other).await.is_null(),
        "asked again after “not this time”"
    );
    let mut play = play.restart();
    play.trust(&site);
    let asked = play.announced(&url).await;
    assert!(play.reply(&asked, Answer::Never).await.is_null());
    let mut play = play.restart();
    play.trust(&site);
    assert!(play.announced(&url).await.is_null(), "“never” was forgotten");
    assert_eq!(site.hits(), 0);

    open(&play.now.session);
    let asked = play.map().await;
    assert_eq!(asked["site"], site.url);
    assert_eq!(site.hits(), 0, "the menu downloaded without the question");
    play.reply(&asked, Answer::Download).await;
    assert_eq!(play.rooms(), 2);
    let book = std::fs::read_to_string(play.config.join("maps.json")).unwrap();
    assert!(book.contains(r#""never": false"#) && book.contains(&url), "{book}");

    // The map that was taken is not offered again while the player has it.
    let mut play = play.restart();
    if play.rooms() == 0 {
        play.own_map();
    }
    assert!(play.announced(&url).await.is_null());
    assert_eq!(play.announced(&other).await["site"], site.url);
}

#[tokio::test]
async fn unreadable_choices_are_not_taken_as_a_yes() {
    let mut play = Play::new();
    std::fs::write(play.config.join("maps.json"), "{").unwrap();
    assert!(play.announced("https://maps.example/map.xml").await.is_null());
    assert!(play.text().contains("could not be read"));
    open(&play.now.session);
    assert!(play.map().await.is_object());
}

#[tokio::test]
async fn offers_are_limited_and_cannot_swap_the_address() {
    let mut play = Play::new();
    let first = play.announced("https://one.example/map.xml").await;
    let second = play.announced("https://two.example/map.xml").await;
    assert_eq!(
        (&second["id"], &second["site"]),
        (&first["id"], &json!("https://one.example"))
    );
    // Each new connection may ask, but not without end.
    let mut asked = 1;
    for n in 0..20 {
        connected(&mut play.now.session);
        asked += usize::from(
            play.announced(&format!("https://n{n}.example/map.xml"))
                .await
                .is_object(),
        );
    }
    assert_eq!(asked, MAX_ASKS);
    connected(&mut play.now.session);
    assert_eq!(available(&play.now.session), None, "the last game's address was kept");
}

#[tokio::test]
async fn a_password_prompt_hides_the_question_and_takes_no_answer() {
    let (site, url) = map_site().await;
    let mut play = Play::new();
    play.trust(&site);
    let asked = play.announced(&url).await;
    play.now.session.receive(b"\xff\xfb\x01").unwrap();
    assert!(play.now.session.remote_echo);
    play.offers().borrow_mut().maps.settle();
    assert!(snapshot(&play.now.session).is_null());
    assert_eq!(available(&play.now.session), None);
    respond(&play.now.session, asked["id"].as_u64().unwrap(), Answer::Download);
    assert!(play.map().await.is_null());
    assert_eq!(site.hits(), 0);
    play.now.session.receive(b"\xff\xfc\x01").unwrap();
    assert_eq!(play.map().await["id"], asked["id"]);
    // It counts as new again.
    respond(&play.now.session, asked["id"].as_u64().unwrap(), Answer::Download);
    assert_eq!(play.map().await["id"], asked["id"]);
}

#[tokio::test]
async fn a_package_is_asked_about_first() {
    let mut play = Play::new();
    play.gmcp(r#"{"url":"https://maps.example/ui.xml","version":"1"}"#);
    assert!(play.announced("https://maps.example/map.xml").await.is_null());
    let package = super::super::snapshot(&play.now.session);
    assert_eq!(package["name"], "ui");
    play.answer(&package, super::super::Answer::Later).await;
    assert!(play.map().await.is_object());
}

#[tokio::test]
async fn a_script_can_hide_the_menu_action() {
    let mut play = Play::new();
    let asked = play.announced("https://maps.example/map.xml").await;
    play.reply(&asked, Answer::Later).await;
    assert!(available(&play.now.session).is_some());
    play.now
        .session
        .profile
        .map
        .borrow_mut()
        .menu
        .hidden
        .insert("downloadMap".into());
    assert_eq!(available(&play.now.session), None);
}

#[tokio::test]
async fn the_terminal_asks_and_answers_in_text() {
    let (site, url) = map_site().await;
    let folder = tempfile::tempdir().unwrap();
    let mut play = Play::open(folder.path(), GAME, 4000, "home", false);
    play.trust(&site);
    assert!(!typed(&play.now.session, "/map download"), "a game command was taken");
    play.own_map();
    play.announced(&url).await;
    let text = play.text();
    for part in ["The game offers a map", &site.url, "(rooms: 1)", "/map never"] {
        assert!(text.contains(part), "{part}: {text}");
    }
    assert!(typed(&play.now.session, "/map download"));
    play.map().await;
    assert_eq!(site.hits(), 0, "an early line answered");
    play.offers().borrow_mut().maps.settle();
    assert!(typed(&play.now.session, "/map later"));
    assert!(!typed(&play.now.session, "/map"));
    assert!(typed(&play.now.session, "/map download"));
    play.map().await;
    play.offers().borrow_mut().maps.settle();
    assert!(typed(&play.now.session, "/map download"));
    play.map().await;
    assert_eq!(play.rooms(), 2);
    assert!(play.folder().join("map-before-download-1.dat").exists());
}
