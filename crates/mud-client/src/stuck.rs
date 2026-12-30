//! Tells the page which script keeps Mist busy. The page asks to stop it by the
//! number of its call, past the session, which is stuck in that script.
use axum::http::HeaderValue;
use mud_lua::interrupt::Running;

pub(crate) fn json(running: &Running) -> serde_json::Value {
    serde_json::json!({
        "call": running.call, "kind": running.kind, "name": running.name,
        "package": running.package, "place": running.place,
    })
}

/// "1", or the running script as JSON in ASCII, which a header can always carry.
/// `unstoppable` is the call that only the end of the process can end.
pub(crate) fn header(running: Option<&Running>, unstoppable: Option<u64>) -> HeaderValue {
    use std::fmt::Write;
    let mut value = running.map_or_else(|| serde_json::json!({}), json);
    if let Some(call) = unstoppable {
        value["unstoppable"] = call.into();
    }
    let known = running.is_some() || unstoppable.is_some();
    let mut text = String::new();
    for unit in if known { value.to_string() } else { "1".into() }.encode_utf16() {
        match u8::try_from(unit) {
            Ok(byte @ b' '..=b'~') => text.push(byte.into()),
            _ => write!(text, "\\u{unit:04x}").unwrap(),
        }
    }
    HeaderValue::try_from(text).unwrap_or(HeaderValue::from_static("1"))
}

#[cfg(test)]
mod tests {
    use crate::{
        art::Art,
        bridge::{bind, BUSY},
    };
    use axum::http::header;
    use mud_lua::interrupt::{Interrupt, Running, STOPPED_ONE};
    use std::time::Duration;

    #[test]
    fn the_header_names_what_is_known() {
        let json = |running: Option<&Running>, unstoppable| {
            let header = super::header(running, unstoppable);
            serde_json::from_str::<serde_json::Value>(header.to_str().unwrap()).unwrap()
        };
        let running = Running {
            call: 4,
            kind: "alias",
            ..Running::default()
        };
        assert_eq!(json(None, None), 1);
        assert_eq!(json(None, Some(3)), serde_json::json!({ "unstoppable": 3 }));
        assert_eq!(json(Some(&running), None).get("unstoppable"), None);
        let both = json(Some(&running), Some(3));
        assert_eq!((&both["call"], &both["unstoppable"]), (&4.into(), &3.into()));
    }

    /// `bind` runs on the session's runtime, which a stuck script never leaves.
    #[tokio::test]
    async fn one_script_is_named_and_stopped_while_it_holds_the_session() {
        let home = tempfile::tempdir().unwrap();
        let mut session = mud_client::Session::new("test", home.path()).unwrap();
        let interrupt = Interrupt::default();
        session.watch(&interrupt).unwrap();
        session.connect("example.invalid", 4000);
        let name = "<b>\\\"Drehwurm\" 旋é😀";
        session.lua.globals().set("name", name).unwrap();
        session
            .lua
            .load("permSubstringTrigger(name,'',{'hit'},'while true do end')")
            .exec()
            .unwrap();
        let (bridge, url) = bind(Art::new(home.path()), home.path().into(), interrupt.clone())
            .await
            .unwrap();
        let press = std::thread::spawn({
            let interrupt = interrupt.clone();
            move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap();
                runtime.block_on(async move {
                    let (base, token) = url.split_once('#').unwrap();
                    let client = reqwest::Client::builder()
                        .no_proxy()
                        .timeout(Duration::from_secs(5))
                        .build()
                        .unwrap();
                    let stop = |call: u64| {
                        client
                            .post(format!("{base}input"))
                            .header(header::CONTENT_TYPE, "application/json")
                            .body(format!(r#"{{"type":"stopscript","call":{call}}}"#))
                    };
                    let state = || client.get(format!("{base}state")).bearer_auth(token);
                    let checked = async {
                        while interrupt.busy_for() < BUSY {
                            tokio::time::sleep(Duration::from_millis(50)).await;
                        }
                        let busy = state().send().await?;
                        let tag = busy.headers()[header::ETAG].clone();
                        let unchanged = state().header(header::IF_NONE_MATCH, tag).send().await?;
                        assert_eq!(unchanged.status(), 304);
                        assert_eq!(unchanged.headers()["x-scripts-busy"], busy.headers()["x-scripts-busy"]);
                        // A page that rests hears of it as soon.
                        let began = std::time::Instant::now();
                        let tag = busy.headers()[header::ETAG].clone();
                        let resting = state().header(header::IF_NONE_MATCH, tag).header("x-rest", "");
                        assert!(resting.send().await?.headers().contains_key("x-scripts-busy"));
                        assert!(began.elapsed() < Duration::from_secs(1));
                        let text = busy.headers()["x-scripts-busy"].to_str().unwrap();
                        let running: serde_json::Value = serde_json::from_str(text).unwrap();
                        assert_eq!((&running["kind"], &running["name"]), (&"trigger".into(), &name.into()));
                        let call = running["call"].as_u64().unwrap();
                        // The same checks as for every other request.
                        assert_eq!(stop(call).send().await?.status(), 401);
                        assert_eq!(stop(call).bearer_auth("0".repeat(64)).send().await?.status(), 401);
                        let foreign = stop(call)
                            .bearer_auth(token)
                            .header(header::ORIGIN, "http://example.com");
                        assert_eq!(foreign.send().await?.status(), 403);
                        let renamed = stop(call).bearer_auth(token).header(header::HOST, "example.com");
                        assert_eq!(renamed.send().await?.status(), 403);
                        for other in [0, call - 1, call + 1] {
                            assert_eq!(stop(other).bearer_auth(token).send().await?.status(), 409);
                        }
                        tokio::time::sleep(Duration::from_millis(200)).await;
                        assert!(interrupt.running().is_some_and(|running| running.call == call));
                        // Room in the queue is not needed either.
                        for _ in 0..200 {
                            let queued = client
                                .post(format!("{base}input"))
                                .bearer_auth(token)
                                .header(header::CONTENT_TYPE, "application/json")
                                .body(r#"{"type":"stopretry"}"#);
                            if queued.send().await?.status() != 204 {
                                break;
                            }
                        }
                        assert_eq!(stop(call).bearer_auth(token).send().await?.status(), 204);
                        Ok::<_, reqwest::Error>(())
                    };
                    checked.await.map_err(|error| error.to_string())
                })
            }
        });
        // Give up instead of hanging if the stop never comes.
        std::thread::spawn({
            let interrupt = interrupt.clone();
            move || {
                std::thread::sleep(Duration::from_secs(15));
                interrupt.raise();
            }
        });
        session.receive(b"hit\r\n").unwrap();
        press.join().expect("the requests").expect("the server answers");
        assert!(!session.take_stop());
        let state = session.profile.automation.borrow();
        assert!(state.errors.iter().any(|error| error.contains(STOPPED_ONE)));
        let [held] = &state.held_items()[..] else {
            panic!("one item is off")
        };
        drop(state);
        // No script starts while the game hides what is typed.
        session.remote_echo = true;
        assert!(!crate::switch_on(&session, held.call));
        session.remote_echo = false;
        assert!(crate::switch_on(&session, held.call));
        drop(bridge);
    }
}
