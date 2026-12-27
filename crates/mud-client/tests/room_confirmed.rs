//! A saved map opens at an old room. It counts as current only once the game
//! or a script says so on this connection.
use mud_client::{Session, Transport};

fn session(dir: &std::path::Path) -> Session {
    let session = Session::new("Harbour", dir).unwrap();
    session
        .lua
        .load("local a=addAreaName('Coast'); for id=1,2 do addRoom(id,a) end; centerview(1)")
        .exec()
        .unwrap();
    session
}

fn confirmed(session: &Session) -> bool {
    session.profile.map.borrow().player_room_confirmed
}

fn centre(session: &Session, room: i32) {
    session.lua.load(format!("centerview({room})")).exec().unwrap();
}

#[test]
fn a_room_is_confirmed_by_a_script_or_the_game_on_each_connection() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = session(dir.path());
    s.connect("game.test", 23);
    assert!(!confirmed(&s), "a script placed it before the connection");
    centre(&s, 1);
    assert!(confirmed(&s), "the same room counts too");
    s.disconnect();
    assert!(!confirmed(&s));
    s.connect_with_transport("game.test", 23, Transport::Telnet);
    assert!(!confirmed(&s));
    s.lua.load("setConfig('enableGMCP',false)").exec().unwrap();
    s.receive(b"\xff\xfb\xc8\xff\xfa\xc8Room.Num 2\xff\xf0").unwrap();
    assert_eq!(s.profile.map.borrow().player_room, Some(2));
    assert!(confirmed(&s), "the game named the room");
    s.disconnect();
    assert!(!confirmed(&s));
}

#[test]
fn a_saved_map_is_unconfirmed() {
    let dir = tempfile::tempdir().unwrap();
    let s = session(dir.path());
    let file = dir.path().join("coast.json");
    s.lua.globals().set("file", file.to_str().unwrap()).unwrap();
    s.lua
        .load("assert(saveJsonMap(file)); assert(loadJsonMap(file)); assert(getPlayerRoom()==1)")
        .exec()
        .unwrap();
    assert!(!confirmed(&s));
}

#[test]
fn a_reload_keeps_the_answer_only_for_the_same_room() {
    let dir = tempfile::tempdir().unwrap();
    for (room, kept) in [(1, true), (2, false)] {
        let mut old = session(dir.path());
        old.connect("game.test", 23);
        centre(&old, room);
        let mut fresh = session(dir.path());
        fresh.profile.map.borrow_mut().player_room_confirmed = false;
        fresh.resume_connection(&mut old);
        assert_eq!(confirmed(&fresh), kept);
    }
}
