//! Trusted offline package check. Session::connect only advances the
//! session state. No transport, credentials or login commands are involved.
use super::*;
use std::{env, ffi::OsString};

fn packet(session: &mut Session, body: &str) {
    session
        .receive(&[&b"\xff\xfa\xc9"[..], body.as_bytes(), b"\xff\xf0"].concat())
        .unwrap();
}

async fn wait_for(game: &mut crate::Startup, check: &str) {
    let deadline = Instant::now() + Duration::from_secs(15);
    let ready = game.session.lua.load(check).into_function().unwrap();
    loop {
        game.session.tick();
        game.session.take_output();
        {
            let state = game.session.profile.automation.borrow();
            assert!(state.errors.is_empty(), "{:?}", state.errors);
        }
        if ready.call::<bool>(()).unwrap() {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {check}");
        if let Ok(Some(response)) = tokio::time::timeout(Duration::from_millis(20), game.downloads.recv()).await {
            response.deliver(&game.session).unwrap();
        }
    }
}

fn begin_session(session: &mut Session, vitals: &str) {
    session.connect("fixture.invalid", 23);
    session.receive(b"\xff\xfb\xc9").unwrap();
    packet(session, r#"char.status {"name":"Example"}"#);
    packet(session, vitals);
}

#[tokio::test]
#[ignore = "runs trusted TsunamiUI from TSUNAMI_PACKAGE_DIR with TSUNAMI_PRELOGIN"]
async fn tsunami_ui_offline() {
    let recording = Recording::open(Path::new(&env::var_os("TSUNAMI_PRELOGIN").unwrap())).unwrap();
    check_ui(Some(&recording)).await;
}

#[tokio::test]
#[ignore = "runs trusted TsunamiUI from TSUNAMI_PACKAGE_DIR without a recording"]
async fn tsunami_ui_widget_model() {
    check_ui(None).await;
}

async fn check_ui(recording: Option<&Recording>) {
    let home = tempfile::tempdir().unwrap();
    let mut opts = crate::parse(["fixture.invalid", "23", "--web"].map(OsString::from).into_iter())
        .unwrap()
        .unwrap();
    opts.home = home.path().to_owned();
    opts.packages
        .push(PathBuf::from(env::var_os("TSUNAMI_PACKAGE_DIR").unwrap()).join("TsunamiUI.mpackage"));
    let relay = script_io::peers::Relay::new(false);
    let mut game = crate::prepare(&opts, &relay, None).unwrap();
    screen::resize(&mut game.session, 120, 45, 1360, 900, Default::default()).unwrap();
    if let Some(data) = recording {
        for frame in &data.frames {
            game.session.replay_packet(&data.bytes[frame.start..frame.end]).unwrap();
        }
        game.session.flush_server_wrap();
        assert!(game.session.take_display().contains("Account Name"));
    }
    let loaded =
        "return TsunamiUI and TsunamiUI.loaded and TacticalUI and TacticalUI.enabled and TacticalUI.player ~= nil";
    wait_for(&mut game, loaded).await;
    wait_for(&mut game, "return math.abs(TacticalUI.player:get_width()-290)<=1").await;
    screen::resize(&mut game.session, 100, 40, 1120, 800, Default::default()).unwrap();
    wait_for(&mut game, "return math.abs(TacticalUI.player:get_width()-217)<=1").await;

    begin_session(
        &mut game.session,
        r#"char.vitals {"hp":45,"max_hp":60,"sp":50,"max_sp":100}"#,
    );
    wait_for(
        &mut game,
        "return TacticalUI.hp.value == 75 and TacticalUI.sp.value == 50",
    )
    .await;
    packet(
        &mut game.session,
        r#"communication {"type":"tell","speaker":"Fixture","message":"offline probe"}"#,
    );
    wait_for(
        &mut game,
        r#"
        local function contains(tab)
            local name = ChatDock.consoles[tab].name
            return table.concat(getLines(name,0,getLastLineNumber(name)+1)):find("offline probe",1,true) ~= nil
        end
        return contains("tells") and contains("all") and not contains("say")
    "#,
    )
    .await;
    game.session
        .lua
        .load(
            r#"
        ChatDock.selectTab("tells")
        assert(ChatDock.activeTab == "tells")
        ChatDock.selectTab("all")
        assert(ChatDock.activeTab == "all")
    "#,
        )
        .exec()
        .unwrap();
    game.session.disconnect();
    wait_for(&mut game, "return TacticalUI.disconnected").await;
    begin_session(
        &mut game.session,
        r#"char.vitals {"hp":15,"max_hp":60,"sp":80,"max_sp":100}"#,
    );
    wait_for(
        &mut game,
        "return not TacticalUI.disconnected and TacticalUI.hp.value == 25 and TacticalUI.sp.value == 80",
    )
    .await;
    game.session
        .lua
        .load(r#"assert(TacticalUI.freeLayout.setRect("player",{x=42,y=82,w=270,h=155}))"#)
        .exec()
        .unwrap();
    let moved = "return math.abs(TacticalUI.player:get_x()-42)<1 and math.abs(TacticalUI.player:get_y()-82)<1 and math.abs(TacticalUI.player:get_width()-270)<1";
    wait_for(&mut game, moved).await;
    game.session.disconnect();
    drop(game);
    let mut game = crate::prepare(&opts, &relay, None).unwrap();
    screen::resize(&mut game.session, 100, 40, 1120, 800, Default::default()).unwrap();
    wait_for(&mut game, loaded).await;
    wait_for(&mut game, moved).await;
}
