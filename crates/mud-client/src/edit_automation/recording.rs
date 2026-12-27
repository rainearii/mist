//! Try a draft trigger on one of the player's own recordings. The recording
//! plays into a session of its own, off the game thread, where the trigger has
//! no actions and a probe takes the place of its script.
use crate::{replay::Recording, Session};
use mud_lua::{automation::Probe, config::TextSettings};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Matches shown. The rest are only counted.
const SHOWN: usize = 100;
/// The game waits this long before it stops waiting for the rest of a wrapped line.
const WRAP_WAIT_MS: u64 = 300;

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Request {
    List,
    Test { name: String, trigger: Draft },
}

/// What decides whether a trigger matches. Its actions stay in the editor.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Draft {
    patterns: Vec<Value>,
    options: Option<Options>,
    /// The trigger is inside a folder or another trigger.
    nested: bool,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Options {
    match_all: bool,
    sequence: Option<bool>,
    delta: u32,
}

/// Everything the scan needs, taken on the game thread.
pub(super) struct Job {
    folder: PathBuf,
    request: Request,
    settings: TextSettings,
}

/// Recordings Mist made in the profile folder, newest first. Never follows a link.
fn list(folder: &Path) -> Result<Vec<(String, u64)>, String> {
    let recorded = |name: &str| {
        let (time, id) = name.strip_prefix("replay-")?.strip_suffix(".dat")?.split_once('-')?;
        (id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| time.parse::<u64>().ok())
            .flatten()
    };
    let mut found = Vec::new();
    for item in fs::read_dir(folder).map_err(|e| format!("Could not list your recordings. {e}"))? {
        let Ok(item) = item else { continue };
        let Ok(name) = item.file_name().into_string() else {
            continue;
        };
        let Some(time) = recorded(&name) else { continue };
        if let Some(meta) = item.metadata().ok().filter(|meta| meta.is_file()) {
            found.push((time, name, meta.len()));
        }
    }
    found.sort_by(|a, b| b.cmp(a));
    Ok(found.into_iter().map(|(_, name, bytes)| (name, bytes)).collect())
}

impl Job {
    pub(super) fn new(request: Request, session: &Session) -> Option<Self> {
        Some(Self {
            folder: session.profile.map.borrow().profile_dir.clone()?,
            request,
            settings: session.profile.config.borrow().text_settings(),
        })
    }

    /// `cancelled` is asked between packets and before every match.
    pub(super) fn run(self, cancelled: impl Fn() -> bool + Clone + 'static) -> Result<Value, String> {
        let names = list(&self.folder)?;
        match self.request {
            Request::List => Ok(names
                .into_iter()
                .map(|(name, bytes)| json!({"name":name, "bytes":bytes}))
                .collect()),
            Request::Test { name, trigger } => {
                if !names.iter().any(|(known, _)| *known == name) {
                    return Err("This recording is no longer there. Choose another.".into());
                }
                let (rules, notes) = trigger.rules()?;
                let recording = Recording::open(&self.folder.join(name))
                    .map_err(|e| format!("This recording cannot be read. {e}"))?;
                scan(&recording, &rules, self.settings, cancelled)
                    .map_err(|e| e.to_string())
                    .map(|mut result| {
                        result["notes"] = json!(notes);
                        result
                    })
            }
        }
    }
}

impl Draft {
    /// A rules file with only this trigger, and what the player must know about the result.
    fn rules(self) -> Result<(Vec<u8>, Vec<&'static str>), String> {
        let is = |pattern: &Value, key: &str| pattern.get(key).is_some();
        let testable = |pattern: &Value| {
            !is(pattern, "lua_condition")
                && !is(pattern, "spacer")
                && !["substring", "begin", "exact", "regex"]
                    .iter()
                    .any(|key| pattern.get(key).and_then(Value::as_str) == Some(""))
        };
        if !self.patterns.iter().any(testable) {
            return Err(
                "Add a text, prompt or color pattern first. Lua conditions and line spacers cannot be tested alone."
                    .into(),
            );
        }
        // Without a choice, a rule outside a folder needs all its patterns.
        let chosen = self.options.as_ref().and_then(|options| options.sequence);
        let all = self.patterns.len() > 1 && chosen.unwrap_or(!self.nested);
        let mut notes = Vec::new();
        if self.patterns.iter().any(|p| is(p, "lua_condition")) {
            notes.push(if all {
                "Lua conditions are not run here and count as true, so the live trigger may match less often."
            } else {
                "Lua conditions are not run here and are left out, so the live trigger may match more often."
            });
        }
        if self.nested {
            notes
                .push("The folder or trigger around this one is not tested, so the live trigger may match less often.");
        }
        let entry = |name, parent: Option<usize>, data: &[Value]| json!({"name":name, "parent":parent, "enabled":true, "source":"", "data":data});
        let mut draft = entry("Draft", self.nested.then_some(0), &self.patterns);
        if let Some(options) = self.options {
            draft["options"] = json!(options);
        }
        let triggers = if self.nested {
            vec![entry("Folder", None, &[]), draft]
        } else {
            vec![draft]
        };
        let rules = json!({"version":1, "triggers":triggers, "aliases":[], "timers":[]});
        Ok((rules.to_string().into_bytes(), notes))
    }
}

fn scan(
    recording: &Recording,
    rules: &[u8],
    settings: TextSettings,
    cancelled: impl Fn() -> bool + Clone + 'static,
) -> crate::Result<Value> {
    let home = tempfile::tempdir()?;
    let mut session = Session::new("Recording", home.path())?;
    let automation = session.profile.automation.clone();
    session.profile.config.borrow_mut().use_text_settings(settings);
    session
        .profile
        .windows
        .borrow_mut()
        .main
        .buffer
        .set_buffer_size(1000, 200);
    automation.borrow_mut().import_named(&session.lua, rules)?;
    automation.borrow_mut().probe = Some(Probe::new(SHOWN, cancelled.clone()));
    // When each kept match happened.
    let mut times = Vec::new();
    let mut before = 0;
    for (at, bytes) in recording.packets() {
        if cancelled() {
            return Err("The test was cancelled.".into());
        }
        if at - before >= WRAP_WAIT_MS {
            session.flush_server_wrap();
            stamp(&session, &mut times, before);
        }
        before = at;
        session.replay_packet(bytes)?;
        stamp(&session, &mut times, at);
        discard(&mut session);
    }
    session.flush_server_wrap();
    stamp(&session, &mut times, before);
    let probe = automation.borrow_mut().probe.take().ok_or("The test ended early.")?;
    if probe.cancelled() {
        return Err("The test was cancelled.".into());
    }
    let shown: Vec<_> = probe
        .found
        .iter()
        .zip(times)
        .map(|(found, at)| {
            let rows: Vec<Vec<_>> = found
                .rows
                .iter()
                .map(|row| row.iter().map(|g| json!({"name":g.name, "text":g.text})).collect())
                .collect();
            json!({"at":at, "line":found.line, "rows":rows, "more":found.more})
        })
        .collect();
    Ok(json!({"count":probe.count, "shown":shown}))
}

fn stamp(session: &Session, times: &mut Vec<u64>, at: u64) {
    let automation = session.profile.automation.borrow();
    times.resize(automation.probe.as_ref().map_or(0, |probe| probe.found.len()), at);
}

/// Nothing here has a reader, so a long recording must not pile it up.
fn discard(session: &mut Session) {
    session.take_output();
    session.take_display();
    session.package_offers.clear();
    session.map_offer = None;
    let mut windows = session.profile.windows.borrow_mut();
    windows.terminal_echo = Some(String::new());
    windows.announcements.clear();
    drop(windows);
    let mut automation = session.profile.automation.borrow_mut();
    automation.errors.clear();
    automation.outbox.clear();
    automation.command_echoes.clear();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, rc::Rc};

    const NAME: &str = "replay-1700000000-00112233445566ff.dat";

    fn write(folder: &Path, name: &str, packets: &[(i32, &[u8])]) {
        let mut raw = Vec::new();
        for (delay, bytes) in packets {
            raw.extend(delay.to_be_bytes());
            raw.extend((bytes.len() as u32).to_be_bytes());
            raw.extend(*bytes);
        }
        fs::write(folder.join(name), raw).unwrap();
    }

    fn job(folder: &Path, request: Value) -> Job {
        let home = tempfile::tempdir().unwrap();
        let session = Session::new("Live", home.path()).unwrap();
        let settings = session.profile.config.borrow().text_settings();
        Job {
            folder: folder.to_owned(),
            request: serde_json::from_value(request).unwrap(),
            settings,
        }
    }

    fn try_draft(packets: &[(i32, &[u8])], trigger: Value) -> Result<Value, String> {
        let folder = tempfile::tempdir().unwrap();
        write(folder.path(), NAME, packets);
        job(folder.path(), json!({"test":{"name":NAME, "trigger":trigger}})).run(|| false)
    }

    /// The matching lines, for a trigger outside any folder.
    fn lines(text: &str, patterns: Value, options: Value) -> Vec<String> {
        let found = try_draft(
            &[(0, text.as_bytes())],
            json!({"patterns":patterns, "options":options, "nested":false}),
        )
        .unwrap();
        let shown: Vec<_> = found["shown"]
            .as_array()
            .unwrap()
            .iter()
            .map(|found| found["line"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(found["count"], shown.len());
        shown
    }

    #[test]
    fn every_pattern_type_uses_the_live_matcher() {
        let text = "a wolf bites\r\nwolf\r\n\x1b[31mred wolf\x1b[0m\r\n";
        let one = |pattern: Value| lines(text, json!([pattern]), Value::Null);
        assert_eq!(one(json!({"begin":"wolf"})), ["wolf"]);
        assert_eq!(one(json!({"exact":"wolf"})), ["wolf"]);
        assert_eq!(one(json!({"regex":"^a (\\w+)"})), ["a wolf bites"]);
        assert_eq!(one(json!({"color":[1,-1]})), ["red wolf"]);
        assert!(one(json!({"substring":"bear"})).is_empty());
        let prompt = try_draft(
            &[(0, b"a wolf bites\r\nHP 10>\xff\xf9")],
            json!({"patterns":["prompt"], "nested":false}),
        )
        .unwrap();
        assert_eq!(
            (&prompt["count"], &prompt["shown"][0]["line"]),
            (&json!(1), &json!("HP 10>"))
        );
    }

    #[test]
    fn several_patterns_follow_the_draft_options() {
        let text = "start\r\nmiddle\r\nend\r\nstart end\r\n";
        let both = json!([{"substring":"start"}, {"substring":"end"}]);
        let options =
            |sequence: Option<bool>, delta: u32| json!({"match_all":false, "sequence":sequence, "delta":delta});
        assert_eq!(
            lines(text, both.clone(), options(Some(false), 0)),
            ["start", "end", "start end"]
        );
        assert_eq!(lines(text, both.clone(), options(Some(true), 0)), ["start end"]);
        assert_eq!(lines(text, both.clone(), options(Some(true), 2))[0], "end");
        let spaced = json!([{"substring":"start"}, {"spacer":2}, {"substring":"end"}]);
        assert_eq!(lines(text, spaced, options(Some(true), 5)), ["end"]);
        // Without options a trigger outside a folder needs every pattern.
        let nested = |nested| {
            try_draft(&[(0, text.as_bytes())], json!({"patterns":both, "nested":nested})).unwrap()["count"].clone()
        };
        assert_eq!(nested(true), 3);
        assert_eq!(nested(false), lines(text, both.clone(), Value::Null).len());
    }

    #[test]
    fn captures_keep_their_names_times_and_gaps() {
        let found = try_draft(
            &[(50, b"nothing\r\n"), (1200, b"rat 12\r\n")],
            json!({"patterns":[{"regex":"(?<who>\\w+) (\\d+)(x)?"}], "nested":false}),
        )
        .unwrap();
        assert_eq!(
            found["shown"],
            json!([{"at":1250, "line":"rat 12", "more":false, "rows":[[
                {"name":null, "text":"rat 12"}, {"name":"who", "text":"rat"}, {"name":null, "text":"12"}
            ]]}])
        );
        let all = try_draft(
            &[(0, b"1 2 3\r\n")],
            json!({"patterns":[{"regex":"\\d"}], "options":{"match_all":true,"sequence":null,"delta":0}, "nested":false}),
        )
        .unwrap();
        let texts = all["shown"][0]["rows"].to_string();
        assert!(
            all["count"] == 1 && ["\"1\"", "\"2\"", "\"3\""].iter().all(|n| texts.contains(n)),
            "{all}"
        );
    }

    #[test]
    fn only_the_first_matches_are_shown_and_long_text_is_cut() {
        let text = format!("hit {}\r\n", "é".repeat(3000)).repeat(SHOWN + 30);
        let found = try_draft(
            &[(0, text.as_bytes())],
            json!({"patterns":[{"regex":"hit .*"}], "nested":false}),
        )
        .unwrap();
        assert_eq!(found["count"], SHOWN + 30);
        assert_eq!(found["shown"].as_array().unwrap().len(), SHOWN);
        let first = &found["shown"][0];
        assert_eq!(first["line"].as_str().unwrap().chars().count(), 501);
        assert_eq!(first["rows"][0][0]["text"].as_str().unwrap().chars().count(), 201);
        let many = try_draft(
            &[(0, b"xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx\r\n")],
            json!({"patterns":[{"regex":"(x)".repeat(60)}], "nested":false}),
        )
        .unwrap();
        assert_eq!(many["shown"][0]["more"], true);
        assert_eq!(many["shown"][0]["rows"][0].as_array().unwrap().len(), 40);
    }

    #[test]
    fn lua_never_runs() {
        let count = |sequence: bool| {
            let found = try_draft(
                &[(0, b"wolf\r\nbear\r\n")],
                json!({"patterns":[{"substring":"wolf"}, {"lua_condition":"error('ran') return false"}],
                    "options":{"match_all":false,"sequence":sequence,"delta":0}, "nested":false}),
            )
            .unwrap();
            assert!(found["notes"][0].as_str().unwrap().contains("not run"), "{found}");
            found["count"].clone()
        };
        // One counts it as true with the wolf, the other leaves it out.
        assert_eq!((count(true), count(false)), (json!(1), json!(1)));
    }

    #[test]
    fn drafts_without_a_testable_pattern_are_refused() {
        for patterns in [
            json!([]),
            json!([{"substring":""}]),
            json!([{"lua_condition":"return true"}, {"spacer":1}]),
        ] {
            let error = try_draft(&[(0, b"x\r\n")], json!({"patterns":patterns, "nested":false})).unwrap_err();
            assert!(error.contains("Add a text"), "{error}");
        }
        assert!(try_draft(&[(0, b"x\r\n")], json!({"patterns":[{"regex":"("}], "nested":false})).is_err());
        let script = json!({"test":{"name":NAME, "trigger":{"patterns":[], "nested":false, "source":"send('x')"}}});
        assert!(serde_json::from_value::<Request>(script).is_err());
    }

    #[test]
    fn only_listed_recordings_open() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        let old = "replay-1600000000-00112233445566ff.dat";
        write(root, old, &[(0, b"x\r\n")]);
        write(root, NAME, &[(0, b"x\r\n")]);
        for name in [
            "other.dat",
            "replay-1-xyz.dat",
            "replay-x-00112233445566ff.dat",
            "automation.json",
        ] {
            write(root, name, &[(0, b"x\r\n")]);
        }
        fs::create_dir(root.join("replay-1700000001-00112233445566ff.dat")).unwrap();
        let linked = "replay-1700000002-00112233445566ff.dat";
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join(NAME), root.join(linked)).unwrap();
        let listed = job(root, json!("list")).run(|| false).unwrap();
        assert_eq!(listed, json!([{"name":NAME,"bytes":11}, {"name":old,"bytes":11}]));
        let path = format!("../{}/{NAME}", root.file_name().unwrap().to_str().unwrap());
        for name in ["other.dat", linked, &path, root.join(NAME).to_str().unwrap()] {
            let trigger = json!({"patterns":[{"substring":"x"}], "nested":false});
            let error = job(root, json!({"test":{"name":name, "trigger":trigger}}))
                .run(|| false)
                .unwrap_err();
            assert!(error.contains("no longer there"), "{name}: {error}");
        }
    }

    #[test]
    fn a_cancelled_test_stops_and_frees_its_session() {
        let folder = tempfile::tempdir().unwrap();
        // One packet with many lines, so that only the check inside it can stop.
        write(folder.path(), NAME, &[(0, "wolf\r\n".repeat(5000).as_bytes())]);
        let recording = Recording::open(&folder.path().join(NAME)).unwrap();
        let trigger: Draft =
            serde_json::from_value(json!({"patterns":[{"substring":"wolf"}], "nested":false})).unwrap();
        let rules = trigger.rules().unwrap().0;
        for stop_at in [0, 20, usize::MAX] {
            let asked = Rc::new(Cell::new(0));
            let live = Rc::downgrade(&asked);
            let settings = job(folder.path(), json!("list")).settings;
            let result = scan(&recording, &rules, settings, {
                let asked = asked.clone();
                move || {
                    asked.set(asked.get() + 1);
                    asked.get() > stop_at
                }
            });
            assert_eq!(result.is_ok(), stop_at == usize::MAX);
            match stop_at {
                // It ends before the first packet is read.
                0 => assert_eq!(asked.get(), 1),
                20 => assert!(asked.get() < 5100, "{}", asked.get()),
                _ => {}
            }
            drop(asked);
            assert!(live.upgrade().is_none(), "the test's session was not freed");
        }
    }

    #[test]
    fn hidden_login_text_is_not_searched() {
        let found = try_draft(
            &[
                (0, b"Password: \xff\xfb\x01"),
                (10, b"hunter2\r\n"),
                (10, b"\xff\xfc\x01welcome\r\n"),
            ],
            json!({"patterns":[{"regex":"hunter2|welcome"}], "nested":false}),
        )
        .unwrap();
        assert!(!found.to_string().contains("hunter2"), "{found}");
        assert_eq!(found["count"], 1);
    }
}
