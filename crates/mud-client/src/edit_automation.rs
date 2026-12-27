//! Live and offline named automation editor. Compilation validates the original file
//! without running its callbacks or advancing saved stopwatch timestamps.
use crate::{assets::digest, backups::Backups, storage::Storage, Result};
use mud_lua::automation::Automation;
use serde::Serialize;
use serde_json::Value;
use std::{ffi::OsString, io::Read, path::Path, rc::Rc, time::Duration};

mod preview;
mod recording;

const LIMIT: u64 = 8 * 1024 * 1024;
pub(crate) const EMPTY: &[u8] = br#"{"version":1,"triggers":[],"aliases":[],"timers":[]}"#;

#[derive(Serialize)]
pub struct View {
    #[serde(skip_serializing_if = "Option::is_none")]
    warning: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    targets: Vec<crate::screen::ErrorTarget>,
    revision: String,
    data: Value,
}

// JS may silently round a stopwatch's elapsed_ms or saved_at_ms before a
// different field is edited. Every numeric field in v1 is an integer.
fn safe_numbers(value: &Value) -> bool {
    match value {
        Value::Number(n) => n.as_i64().is_some_and(|v| v.unsigned_abs() < (1 << 53)),
        Value::Array(a) => a.iter().all(safe_numbers),
        Value::Object(m) => m.values().all(safe_numbers),
        _ => true,
    }
}

fn validate(bytes: &[u8]) -> Result<Value> {
    Automation::new().import_named(&mud_lua::script_lua(false)?, bytes)?;
    let value = serde_json::from_slice(bytes)?;
    if !safe_numbers(&value) {
        return Err("automation contains numbers outside the editor's safe integer range".into());
    }
    Ok(value)
}

fn edit(path: &Path, expected: Option<&str>, input: impl Read) -> Result<View> {
    let named = |e: &dyn std::fmt::Display| format!("cannot read {}: {e}", path.display());
    let mut store = Storage::open(path).map_err(|e| named(&e))?;
    let revision = store.contents().map(digest).unwrap_or_else(|| "new".into());
    if expected.is_some_and(|rev| rev != revision) {
        return Err("automation changed on disk. Reopen the file before saving".into());
    }
    // Never replace an unrecognized file, even with a matching digest.
    let data = validate(store.contents().unwrap_or(EMPTY)).map_err(|e| named(&e))?;
    if expected.is_none() {
        return Ok(View {
            warning: None,
            targets: vec![],
            revision,
            data,
        });
    }
    drop(data);
    let mut bytes = Vec::new();
    input.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err("automation exceeds 8 MiB".into());
    }
    let data = validate(&bytes)?;
    let warning = Backups::rules(store.path()).save(&mut store, &bytes)?;
    Ok(View {
        warning,
        targets: vec![],
        revision: digest(&bytes),
        data,
    })
}

// The v1 importer compiles both rule bodies and Lua conditions as unwrapped
// text chunks. Use a fixed chunk name so rule names cannot affect line parsing.
fn check_lua(source: &str) -> Result<Value> {
    if source.len() > 256 * 1024 {
        return Err("Draft exceeds 256 KiB".into());
    }
    let lua = mud_lua::script_lua(false)?;
    match lua
        .load(source)
        .set_name("=draft")
        .set_mode(mlua::chunk::ChunkMode::Text)
        .into_function()
    {
        Ok(_) => Ok(Value::Null),
        Err(mlua::Error::SyntaxError { message, .. }) => {
            let (line, reason) = message
                .strip_prefix("draft:")
                .and_then(|s| s.split_once(':'))
                .and_then(|(n, reason)| Some((n.parse::<usize>().ok()?, reason.trim())))
                .unwrap_or((1, &message));
            Ok(serde_json::json!({"line":line,"reason":reason.chars().take(300).collect::<String>()}))
        }
        Err(error) => Err(error.into()),
    }
}

/// The command line used by the launcher: checks Lua, or shows or saves a file at a revision.
pub fn manage(args: &[OsString]) -> Result<()> {
    if matches!(args, [flag] if flag=="--check-lua") {
        let source: String = serde_json::from_reader(std::io::stdin().lock().take(LIMIT + 1))?;
        serde_json::to_writer(std::io::stdout().lock(), &check_lua(&source)?)?;
        return Ok(());
    }
    let (path, expected) = match args {
        [path] => (path, None),
        [path, flag, revision] if flag == "--save" => (path, Some(revision.to_str().ok_or("invalid revision")?)),
        _ => return Err("expected --edit-automation PATH [--save REVISION]".into()),
    };
    let view = edit(Path::new(path), expected, std::io::stdin().lock())?;
    serde_json::to_writer(std::io::stdout().lock(), &view)?;
    Ok(())
}

pub const FILE: &str = "mist-automation.json";
pub struct DefaultFile;

/// The reply to a page whose rules are used already, but not yet on the disk.
pub(super) struct Answer {
    reply: tokio::sync::oneshot::Sender<std::result::Result<View, String>>,
    view: View,
}

impl Answer {
    pub fn saved(self) {
        let _ = self.reply.send(Ok(self.view));
    }

    pub fn not_saved(mut self, reason: &str) {
        self.view.warning = Some(format!(
            "The rules work in this session, but they could not be saved. M*st keeps trying. {reason}"
        ));
        self.saved();
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Backup {
    List,
    Restore(String),
}

/// One request from the live rule editor or the backups window.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    generation: u64,
    draft: Option<String>,
    inspect: Option<String>,
    preview: Option<preview::Preview>,
    recording: Option<recording::Request>,
    revision: Option<String>,
    data: Option<Value>,
    backup: Option<Backup>,
}

// Stopwatch timestamps move even when no rules have changed. Keep them out
// of the renderer and the edit revision, merging current values on save.
fn current(session: &crate::Session) -> Result<(View, Option<Value>)> {
    let mut data: Value = serde_json::from_slice(&session.profile.automation.borrow().export_named()?)?;
    let watches = data.as_object_mut().unwrap().remove("stopwatches");
    let revision = digest(&serde_json::to_vec(&data)?);
    Ok((
        View {
            warning: None,
            targets: vec![],
            revision,
            data,
        },
        watches,
    ))
}

/// The permanent rules and their revision, for making a package.
pub fn rules(session: &crate::Session) -> Result<(String, Value)> {
    let (view, _) = current(session)?;
    Ok((view.revision, view.data))
}

// A one-shot can finish while an unrelated edit is open. Reconstruct the
// original snapshot by restoring only its enabled flags, then verify the
// full revision. Any other concurrent change or timer edit still conflicts.
// The caller discards the snapshot after this check.
fn preserve_disarmed(revision: &str, live: &mut Value, draft: &mut Value) -> Result<bool> {
    let (Some(current), Some(submitted)) = (
        live.get_mut("timers").and_then(Value::as_array_mut),
        draft.get_mut("timers").and_then(Value::as_array_mut),
    ) else {
        return Ok(false);
    };
    if current.len() != submitted.len() {
        return Ok(false);
    }
    let mut changed = false;
    for (timer, edit) in current.iter_mut().zip(submitted) {
        if timer == edit {
            continue;
        }
        let data = &timer["data"];
        let one_shot = data["once"].is_u64() || (data["at"].is_u64() && data["onceAt"] == true);
        if !one_shot || timer["enabled"] != false || edit["enabled"] != true {
            return Ok(false);
        }
        timer["enabled"] = Value::Bool(true);
        if timer != edit {
            return Ok(false);
        }
        edit["enabled"] = Value::Bool(false);
        changed = true;
    }
    Ok(changed && digest(&serde_json::to_vec(live)?) == revision)
}

// Only generated, saved initializers authorize a lookup. Never ask Lua to
// stringify a value or follow __index on either table.
fn inspect(lua: &mlua::Lua, data: &Value, name: &str) -> Result<Value> {
    let valid = (1..=64).contains(&name.len())
        && !name.as_bytes()[0].is_ascii_digit()
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    if !valid {
        return Err("Invalid variable name.".into());
    }
    let prefix = format!("-- M*st variable\nMistVars = MistVars or {{}}\nMistVars[\"{name}\"] = ");
    let declared = data["scripts"].as_array().is_some_and(|scripts| {
        scripts.iter().any(|script| {
            let Some(value) = script["source"].as_str().and_then(|s| s.strip_prefix(&prefix)) else {
                return false;
            };
            matches!(
                serde_json::from_str::<Value>(value),
                Ok(Value::Number(_) | Value::Bool(_) | Value::String(_))
            )
        })
    });
    if !declared {
        return Err("Save the generated variable before inspecting it.".into());
    }
    let value = match lua.globals().raw_get::<mlua::Value>("MistVars")? {
        mlua::Value::Table(vars) => vars.raw_get::<mlua::Value>(name)?,
        _ => mlua::Value::Nil,
    };
    let mut truncated = false;
    let (kind, text) = match value {
        mlua::Value::Nil => ("nil", String::new()),
        mlua::Value::Boolean(b) => ("boolean", b.to_string()),
        mlua::Value::Integer(i) => ("number", i.to_string()),
        mlua::Value::Number(n) => ("number", n.to_string()),
        mlua::Value::String(s) => {
            let bytes = s.as_bytes();
            let end = bytes.len().min(2048);
            let preview = String::from_utf8_lossy(&bytes[..end]);
            let text: String = preview.chars().take(512).collect();
            truncated = end < bytes.len() || text.len() < preview.len();
            ("string", text)
        }
        _ => ("unsupported", String::new()),
    };
    Ok(serde_json::json!({"kind":kind,"value":text,"truncated":truncated}))
}

impl Request {
    /// How long the page waits. A long recording takes minutes.
    pub fn patience(&self) -> Duration {
        Duration::from_secs(if self.tests_recording() { 600 } else { 30 })
    }

    /// Whether this request writes the rules file. It has to wait for a save that runs.
    pub fn saves(&self) -> bool {
        self.data.is_some() || matches!(self.backup, Some(Backup::Restore(_)))
    }

    fn tests_recording(&self) -> bool {
        matches!(self.recording, Some(recording::Request::Test { .. }))
    }

    /// Pattern tests run off the session thread, one at a time.
    pub fn dispatch(
        self,
        session: &crate::Session,
        generation: u64,
        file: Option<&mut Storage>,
        reply: tokio::sync::oneshot::Sender<std::result::Result<View, String>>,
    ) {
        if self.preview.is_none() && self.recording.is_none() {
            let saves = self.saves();
            let mut file = file;
            let result = self.apply(session, generation, file.as_deref_mut());
            match (result, file) {
                // It gets the answer when the save is done.
                (Ok(view), Some(file)) if saves && file.saving() => file.page = Some(Answer { reply, view }),
                (result, _) => drop(reply.send(result.map_err(|e| e.to_string()))),
            }
            return;
        }
        if !self.allowed(session, generation)
            || self.data.is_some()
            || self.revision.is_some()
            || self.inspect.is_some()
            || self.draft.is_some()
            || self.backup.is_some()
            || (self.preview.is_some() && self.recording.is_some())
        {
            let _ = reply.send(Err("Preview unavailable. Reopen the editor after login.".into()));
            return;
        }
        static SLOT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
        let permit = SLOT.try_acquire();
        if permit.is_err() && (self.preview.is_some() || self.tests_recording()) {
            let _ = reply.send(Err("Another test is still running. Try again in a moment.".into()));
            return;
        }
        let testing = self.recording.is_some();
        // A replay or snapshot has no rules file.
        let job = self
            .recording
            .filter(|_| file.is_some())
            .and_then(|request| recording::Job::new(request, session));
        if testing && job.is_none() {
            let _ = reply.send(Err("Recordings cannot be tested in this session.".into()));
            return;
        }
        let preview = self.preview;
        crate::blocking(move || {
            // The page closes its end to cancel.
            let reply = Rc::new(reply);
            let waiting = Rc::downgrade(&reply);
            let gone = move || waiting.upgrade().is_none_or(|reply| reply.is_closed());
            if gone() {
                return;
            }
            let result = match (job, preview) {
                (Some(job), _) => job.run(gone),
                (None, Some(preview)) => preview.run(),
                (None, None) => return,
            };
            drop(permit);
            if let Some(reply) = Rc::into_inner(reply) {
                let _ = reply.send(result.map(|data| View {
                    data,
                    revision: String::new(),
                    warning: None,
                    targets: vec![],
                }));
            }
        });
    }

    fn allowed(&self, session: &crate::Session, generation: u64) -> bool {
        self.generation == generation && !session.remote_echo && session.profile.automation.borrow().connected
    }

    /// Refused after a connection change or during a password prompt.
    pub fn apply(mut self, session: &crate::Session, generation: u64, file: Option<&mut Storage>) -> Result<View> {
        if !self.allowed(session, generation) || self.preview.is_some() || self.recording.is_some() {
            return Err("The connection changed or is requesting a password. Reopen the editor after login.".into());
        }
        if self.backup.is_some()
            && (self.draft.is_some() || self.data.is_some() || self.revision.is_some() || self.inspect.is_some())
        {
            return Err("A backup request cannot save other changes.".into());
        }
        if let Some(source) = self.draft {
            if self.data.is_some() || self.revision.is_some() || self.inspect.is_some() {
                return Err("A draft check cannot save changes.".into());
            }
            return Ok(View {
                warning: None,
                targets: vec![],
                revision: String::new(),
                data: check_lua(&source)?,
            });
        }
        let file = file.ok_or("Rules cannot be changed in this session. Either it runs a snapshot, or your rules file could not be used or saved. An earlier message in the game says why.")?;
        let (mut view, watches) = current(session)?;
        if let Some(name) = self.inspect {
            if self.data.is_some() || self.revision.as_ref() != Some(&view.revision) {
                return Err("Save or reopen the editor before inspecting variables.".into());
            }
            return Ok(View {
                data: inspect(&session.lua, &view.data, &name)?,
                ..view
            });
        }
        let backups = Backups::rules(file.path());
        let mut restored = None;
        match self.backup {
            Some(Backup::List) => {
                return Ok(View {
                    warning: None,
                    targets: vec![],
                    revision: String::new(),
                    data: serde_json::to_value(backups.list()?)?,
                })
            }
            // From here a restored copy is an ordinary edit. Stopwatches keep running.
            Some(Backup::Restore(name)) => {
                let mut data: Value = serde_json::from_slice(&backups.read(&name)?)
                    .map_err(|e| format!("This backup cannot be read. Nothing was changed. {e}"))?;
                data.as_object_mut()
                    .ok_or("This backup cannot be read. Nothing was changed.")?
                    .remove("stopwatches");
                let present = session.profile.automation.borrow().export_named()?;
                self.revision = Some(view.revision.clone());
                self.data = Some(data);
                restored = Some((name, present));
            }
            None => (),
        }
        let (revision, mut data) = match (self.revision, self.data) {
            (None, None) => {
                return Ok(View {
                    targets: crate::screen::error_targets(session),
                    ..view
                })
            }
            (Some(revision), Some(data)) => (revision, data),
            _ => return Err("Incomplete automation edit.".into()),
        };
        if revision != view.revision && !preserve_disarmed(&revision, &mut view.data, &mut data)? {
            return Err("Rules have changed. Reopen the editor before saving.".into());
        }
        if data.get("stopwatches").is_some() || !safe_numbers(&data) {
            return Err("Invalid automation definitions.".into());
        }
        // The editor sends every list. Leave out the empty ones that an older
        // Mist does not know, as `export_named` does.
        if let Some(lists) = data.as_object_mut() {
            for name in ["keys", "scripts", "buttons"] {
                if lists.get(name).and_then(Value::as_array).is_some_and(Vec::is_empty) {
                    lists.remove(name);
                }
            }
        }
        let rules = serde_json::to_vec(&data)?;
        // Compile without running callbacks. Disk conflicts must be reported
        // before any new script can run or an old rule can be removed.
        if let Some(watches) = watches {
            data["stopwatches"] = watches;
        }
        let bytes = serde_json::to_vec(&data)?;
        let errors = session.profile.automation.borrow().errors.len();
        let result = mud_lua::automation::replace_named(&session.lua, &session.profile.automation, &rules, || {
            let copy = match &restored {
                Some((name, present)) => backups.copy(present, Some(name)).map_err(|e| {
                    mlua::Error::runtime(format!(
                        "Could not back up your present rules. Nothing was changed. {e}"
                    ))
                })?,
                None => None,
            };
            let bytes = mud_lua::automation::normal_form(&bytes)?;
            backups.save_later(file, &bytes, copy).map_err(mlua::Error::external)
        });
        result?;
        let mut updated = current(session)?.0;
        if let Some(error) = session.profile.automation.borrow().errors.get(errors) {
            updated.warning = Some(format!(
                "Saved. Lua reported an error when applying changes. {}",
                error.chars().take(512).collect::<String>()
            ));
        }
        Ok(updated)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tests that need the one place for a running test take turns.
    static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    #[tokio::test(flavor = "current_thread")]
    async fn preview_is_read_only_and_rejects_stale_and_private_requests() {
        let _turn = TURN.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let mut session = crate::Session::new("Test", dir.path()).unwrap();
        session.connect("localhost", 23);
        let submit = |session: &crate::Session, generation: u64, data: Option<Value>| {
            let request: Request = serde_json::from_value(serde_json::json!({
                "generation": generation, "data": data,
                "preview": {"sample":"look", "pattern":{"regex":"^look$"}, "all":false}
            }))
            .unwrap();
            let (tx, rx) = tokio::sync::oneshot::channel();
            request.dispatch(session, 1, None, tx);
            rx
        };
        let reply = submit(&session, 1, None).await.unwrap().unwrap();
        assert_eq!(reply.data["matches"][0][0]["text"], "look");
        assert!(submit(&session, 2, None).await.unwrap().is_err());
        assert!(submit(&session, 1, Some(serde_json::json!({}))).await.unwrap().is_err());
        session.mark_remote_echo(true);
        assert!(submit(&session, 1, None).await.unwrap().is_err());
        assert!(!dir.path().join(FILE).exists());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_recording_is_tested_without_touching_the_game() {
        let _turn = TURN.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let mut session = crate::Session::new("Test", dir.path()).unwrap();
        session.connect("localhost", 23);
        session.lua.load("tempTrigger('caf', [[ran = true]])").exec().unwrap();
        session.profile.automation.borrow_mut().set_encoding("ISO 8859-1");
        let name = "replay-1700000000-00112233445566ff.dat";
        std::fs::write(dir.path().join(name), b"\0\0\0\0\0\0\0\x06caf\xe9\r\n").unwrap();
        // The rules file may be kept elsewhere. Recordings are in the profile.
        let elsewhere = tempfile::tempdir().unwrap();
        let mut file = Storage::open(&elsewhere.path().join(FILE)).unwrap();
        let test = serde_json::json!({"test":{"name":name, "trigger":{"patterns":[{"exact":"café"}], "nested":false}}});
        let submit = |session: &crate::Session, file: Option<&mut Storage>, generation: u64, extra: Value| {
            let mut request = serde_json::json!({"generation":generation, "recording":test});
            request
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            let request: Request = serde_json::from_value(request).unwrap();
            let (tx, rx) = tokio::sync::oneshot::channel();
            request.dispatch(session, 1, file, tx);
            rx
        };
        let none = || serde_json::json!({});
        session.take_output();
        let lines = session.profile.windows.borrow().main.buffer.lines.len();
        let found = submit(&session, Some(&mut file), 1, none())
            .await
            .unwrap()
            .unwrap()
            .data;
        assert_eq!(
            (&found["count"], &found["shown"][0]["line"]),
            (&1.into(), &"café".into())
        );
        assert_eq!(session.profile.windows.borrow().main.buffer.lines.len(), lines);
        assert!(session.take_output().is_empty());
        assert!(session.lua.globals().get::<Option<bool>>("ran").unwrap().is_none());
        assert!(session.profile.automation.borrow().probe.is_none());
        assert!(!elsewhere.path().join(FILE).exists());

        let preview = serde_json::json!({"preview":{"sample":"x", "pattern":{"regex":"x"}, "all":false}});
        for (generation, extra) in [
            (2, none()),
            (1, preview),
            (1, serde_json::json!({"data":{}})),
            (1, serde_json::json!({"draft":"x"})),
            (1, serde_json::json!({"backup":"list"})),
        ] {
            let refused = submit(&session, Some(&mut file), generation, extra.clone())
                .await
                .unwrap();
            assert!(
                refused.is_err_and(|e| e.starts_with("Preview unavailable")),
                "{generation} {extra}"
            );
        }
        let direct: Request = serde_json::from_value(serde_json::json!({"generation":1, "recording":test})).unwrap();
        assert!(direct.apply(&session, 1, Some(&mut file)).is_err());
        // A replay or snapshot has no file.
        assert!(submit(&session, None, 1, none())
            .await
            .unwrap()
            .is_err_and(|e| e.contains("in this session")));
        // Only one test runs at a time. The page closing its end stops it.
        let first = submit(&session, Some(&mut file), 1, none());
        assert!(submit(&session, Some(&mut file), 1, none())
            .await
            .unwrap()
            .is_err_and(|e| e.contains("still running")));
        drop(first);
        while submit(&session, Some(&mut file), 1, none())
            .await
            .unwrap()
            .is_err_and(|e| e.contains("still running"))
        {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        session.mark_remote_echo(true);
        assert!(submit(&session, Some(&mut file), 1, none()).await.unwrap().is_err());
    }

    #[test]
    fn inspect_saved_variable_without_lua_callbacks_or_disk_changes() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = crate::Session::new("Test", dir.path()).unwrap();
        session.connect("localhost", 23);
        let mut file = Storage::open(&dir.path().join(FILE)).unwrap();
        let mut view = current(&session).unwrap().0;
        view.data["scripts"] = serde_json::json!([{
            "name":"Variable - score",
            "source":"-- M*st variable\nMistVars = MistVars or {}\nMistVars[\"score\"] = 10",
            "enabled":true,"parent":null,"data":null
        }]);
        let saved = Request {
            generation: 1,
            preview: None,
            recording: None,
            backup: None,
            draft: None,
            revision: Some(view.revision),
            data: Some(view.data),
            inspect: None,
        }
        .apply(&session, 1, Some(&mut file))
        .unwrap();
        let original = file.contents().unwrap().to_vec();
        let request = || Request {
            generation: 1,
            preview: None,
            recording: None,
            backup: None,
            draft: None,
            revision: Some(saved.revision.clone()),
            data: None,
            inspect: Some("score".into()),
        };
        let mut read = |s: &crate::Session, r: Request| r.apply(s, 1, Some(&mut file)).map(|v| v.data);
        assert_eq!(read(&session, request()).unwrap()["value"], "10");
        session
            .lua
            .load(
                r#"
            local function trap() called = true; return "unexpected" end
            MistVars = setmetatable({private=42},{__index=trap})
            MistVars.score = setmetatable({}, {__tostring=trap})
        "#,
            )
            .exec()
            .unwrap();
        assert_eq!(read(&session, request()).unwrap()["kind"], "unsupported");
        session.lua.load("MistVars.score = nil").exec().unwrap();
        assert_eq!(read(&session, request()).unwrap()["kind"], "nil");
        assert!(!session.lua.globals().raw_get::<bool>("called").unwrap());
        session
            .lua
            .load("MistVars.score = string.rep('台',600)")
            .exec()
            .unwrap();
        let value = read(&session, request()).unwrap();
        assert_eq!(value["truncated"], true);
        assert_eq!(value["value"], "台".repeat(512));
        for name in ["private", "score.x", "", "MistVars"] {
            assert!(read(
                &session,
                Request {
                    inspect: Some(name.into()),
                    ..request()
                }
            )
            .is_err());
        }
        assert!(read(
            &session,
            Request {
                revision: None,
                ..request()
            }
        )
        .is_err());
        assert!(read(
            &session,
            Request {
                data: Some(saved.data),
                ..request()
            }
        )
        .is_err());
        assert!(read(
            &session,
            Request {
                generation: 2,
                ..request()
            }
        )
        .is_err());
        session.mark_remote_echo(true);
        assert!(read(&session, request()).is_err());
        assert_eq!(file.contents().unwrap(), original);
    }

    #[test]
    fn check_drafts_without_running_or_saving_them() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = crate::Session::new("Test", dir.path()).unwrap();
        session.connect("localhost", 23);
        let request = || Request {
            generation: 1,
            preview: None,
            recording: None,
            backup: None,
            inspect: None,
            draft: Some("error('should never run')".into()),
            revision: None,
            data: None,
        };
        assert!(request().apply(&session, 1, None).unwrap().data.is_null());
        assert!(request().apply(&session, 2, None).is_err());
        session.mark_remote_echo(true);
        assert!(request().apply(&session, 1, None).is_err());
        session.mark_remote_echo(false);
        let invalid = check_lua("-- comment\nlocal qty = )").unwrap();
        assert_eq!(invalid["line"], 2);
        assert!(invalid["reason"].as_str().unwrap().contains(')'));
        assert!(check_lua(&" ".repeat(256 * 1024 + 1)).is_err());
        assert!(Request {
            revision: Some("new".into()),
            ..request()
        }
        .apply(&session, 1, None)
        .is_err());
        assert!(!dir.path().join(FILE).exists());
    }

    #[test]
    fn stale_save_only_merges_unchanged_one_shots_that_switched_off() {
        let original = serde_json::json!({
            "timers":[{"data":{"once":10},"enabled":true},{"data":30,"enabled":true},
                {"data":{"at":0,"onceAt":true},"enabled":true},
                {"data":{"at":1,"onceAt":false},"enabled":true}],
            "aliases":[]
        });
        let revision = digest(&serde_json::to_vec(&original).unwrap());
        let mut live = original.clone();
        live["timers"][0]["enabled"] = false.into();
        live["timers"][2]["enabled"] = false.into();
        let check = |mut current: Value, mut draft: Value| {
            preserve_disarmed(&revision, &mut current, &mut draft)
                .unwrap()
                .then_some(draft)
        };
        let mut draft = original.clone();
        draft["aliases"] = serde_json::json!([{"name":"new"}]);
        let merged = check(live.clone(), draft.clone()).unwrap();
        assert_eq!(merged["timers"], live["timers"]);
        assert_eq!(merged["aliases"], draft["aliases"]);
        let mut changed = draft.clone();
        changed["timers"][0]["data"]["once"] = 50.into();
        assert!(check(live.clone(), changed).is_none());
        let mut other = live.clone();
        other["timers"][1]["enabled"] = false.into();
        assert!(check(other, draft.clone()).is_none());
        let mut other = live.clone();
        other["timers"][3]["enabled"] = false.into();
        assert!(check(other, draft.clone()).is_none());
        let mut edited = draft.clone();
        edited["timers"][2]["data"]["at"] = 1.into();
        assert!(check(live.clone(), edited).is_none());
        live["aliases"] = serde_json::json!([{"name":"external"}]);
        assert!(check(live, draft).is_none());
    }

    #[test]
    fn live_edits_guard_login_generation_and_disk_then_report_script_errors() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = crate::Session::new("Test", dir.path()).unwrap();
        session.connect("localhost", 23);
        let path = dir.path().join(FILE);
        let mut storage = Storage::open(&path).unwrap();
        let request = || Request {
            generation: 1,
            preview: None,
            recording: None,
            backup: None,
            inspect: None,
            draft: None,
            revision: None,
            data: None,
        };
        assert!(request().apply(&session, 2, Some(&mut storage)).is_err());
        session.mark_remote_echo(true);
        assert!(request().apply(&session, 1, Some(&mut storage)).is_err());
        session.mark_remote_echo(false);
        let mut view = request().apply(&session, 1, Some(&mut storage)).unwrap();
        assert!(!path.exists());
        view.data["scripts"] = serde_json::json!([{
            "name":"Test","source":"ran = true; error('test warning')",
            "enabled":true,"parent":null,"data":null
        }]);
        let save = || Request {
            revision: Some(view.revision.clone()),
            data: Some(view.data.clone()),
            ..request()
        };
        std::fs::write(&path, EMPTY).unwrap();
        assert!(save().apply(&session, 1, Some(&mut storage)).is_err());
        assert!(!session.lua.globals().get::<bool>("ran").unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), EMPTY);
        let mut reopened = Storage::open(&path).unwrap();
        let result = save().apply(&session, 1, Some(&mut reopened)).unwrap();
        assert!(result.warning.unwrap().contains("test warning"));
        assert!(session.lua.globals().get::<bool>("ran").unwrap());
    }

    fn backup(session: &crate::Session, file: &mut Storage, what: Value) -> Result<Value> {
        let request: Request = serde_json::from_value(serde_json::json!({"generation":1,"backup":what}))?;
        let data = request.apply(session, 1, Some(file))?.data;
        file.settle();
        Ok(data)
    }

    fn scripts(session: &crate::Session, file: &mut Storage, sources: &[&str]) {
        let mut view = current(session).unwrap().0;
        view.data["scripts"] = sources
            .iter()
            .map(|source| serde_json::json!({"name":source,"source":source,"enabled":true,"parent":null,"data":null}))
            .collect();
        let request: Request =
            serde_json::from_value(serde_json::json!({"generation":1,"revision":view.revision,"data":view.data}))
                .unwrap();
        request.apply(session, 1, Some(file)).unwrap();
        file.settle();
    }

    #[test]
    fn a_save_leaves_out_empty_lists_that_an_older_mist_refuses() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = crate::Session::new("Test", dir.path()).unwrap();
        session.connect("localhost", 23);
        let mut file = Storage::open(&dir.path().join(FILE)).unwrap();
        let mut view = current(&session).unwrap().0;
        for name in ["keys", "scripts", "buttons"] {
            view.data[name] = serde_json::json!([]);
        }
        view.data["aliases"] =
            serde_json::json!([{"name":"Go","source":"","enabled":true,"parent":null,"data":"^go$"}]);
        let request: Request =
            serde_json::from_value(serde_json::json!({"generation":1,"revision":view.revision,"data":view.data}))
                .unwrap();
        request.apply(&session, 1, Some(&mut file)).unwrap();
        file.settle();
        // The same rules that a later automatic save writes.
        let saved: Value = serde_json::from_slice(&std::fs::read(dir.path().join(FILE)).unwrap()).unwrap();
        let export: Value =
            serde_json::from_slice(&session.profile.automation.borrow().export_named().unwrap()).unwrap();
        assert_eq!(saved, export);
        assert!(saved.get("buttons").is_none());
    }

    #[test]
    fn a_restored_backup_applies_at_once_and_can_be_undone() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = crate::Session::new("Test", dir.path()).unwrap();
        session.connect("localhost", 23);
        let mut file = Storage::open(&dir.path().join(FILE)).unwrap();
        session
            .lua
            .load("runs = 0; setStopWatchPersistence(createStopWatch('kept'), true)")
            .exec()
            .unwrap();
        scripts(&session, &mut file, &["one = true"]);
        assert_eq!(
            backup(&session, &mut file, "list".into()).unwrap(),
            serde_json::json!([])
        );
        scripts(&session, &mut file, &["two = true"]);
        // Not saved yet: a restore keeps what is live, not what the file holds.
        session
            .lua
            .load("permAlias('live', '', '^live$', 'runs = runs + 1')")
            .exec()
            .unwrap();
        let list = backup(&session, &mut file, "list".into()).unwrap();
        assert_eq!(list.as_array().unwrap().len(), 1);
        session.lua.load("one = nil").exec().unwrap();
        let restore = |name: &Value| serde_json::json!({"restore":name});
        let after = backup(&session, &mut file, restore(&list[0]["name"])).unwrap();
        assert_eq!(after["scripts"][0]["source"], "one = true");
        assert_eq!(after["aliases"], serde_json::json!([]));
        assert!(session.lua.globals().get::<bool>("one").unwrap());
        let saved = String::from_utf8(std::fs::read(dir.path().join(FILE)).unwrap()).unwrap();
        assert!(saved.contains("one = true") && saved.contains("kept"));

        let list = backup(&session, &mut file, "list".into()).unwrap();
        assert_eq!(list.as_array().unwrap().len(), 2);
        let undone = backup(&session, &mut file, restore(&list[0]["name"])).unwrap();
        assert_eq!(undone["scripts"][0]["source"], "two = true");
        assert_eq!(undone["aliases"][0]["name"], "live");
        // The list that was replaced equals the first backup.
        let list = backup(&session, &mut file, "list".into()).unwrap();
        assert_eq!(list.as_array().unwrap().len(), 2);

        session.profile.automation.borrow_mut().safe = true;
        session.lua.load("one = nil").exec().unwrap();
        backup(&session, &mut file, restore(&list[1]["name"])).unwrap();
        assert!(!session.lua.globals().get::<bool>("one").unwrap());
    }

    #[test]
    fn a_restore_that_cannot_be_undone_or_read_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = crate::Session::new("Test", dir.path()).unwrap();
        session.connect("localhost", 23);
        let path = dir.path().join(FILE);
        let mut file = Storage::open(&path).unwrap();
        scripts(&session, &mut file, &["one = true"]);
        let folder = dir.path().join(".mist-backups");
        std::fs::create_dir(&folder).unwrap();
        let before = std::fs::read(&path).unwrap();
        let try_restore = |file: &mut Storage, text: &str| {
            let name = "rules-mist-automation-2020-01-01-000000000.json";
            std::fs::write(folder.join(name), text).unwrap();
            let error = backup(&session, file, serde_json::json!({"restore":name})).unwrap_err();
            assert_eq!(std::fs::read(&path).unwrap(), before);
            assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
            error.to_string()
        };
        assert!(try_restore(&mut file, "{").contains("Nothing was changed"));
        assert!(try_restore(&mut file, "[]").contains("Nothing was changed"));
        try_restore(&mut file, r#"{"version":9,"triggers":[],"aliases":[],"timers":[]}"#);
        try_restore(
            &mut file,
            r#"{"version":1,"triggers":[],"aliases":[],"timers":[],"scripts":[{"name":"a","source":"one = (","enabled":true,"parent":null,"data":null}]}"#,
        );
        for extra in [serde_json::json!({"draft":"x"}), serde_json::json!({"revision":"x"})] {
            let mut value = serde_json::json!({"generation":1,"backup":"list"});
            value
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            let request: Request = serde_json::from_value(value).unwrap();
            assert!(request.apply(&session, 1, Some(&mut file)).is_err());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |mode| std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode)).unwrap();
            std::fs::write(folder.join("rules-mist-automation-2020-01-01-000000000.json"), EMPTY).unwrap();
            mode(0o500);
            let restore = serde_json::json!({"restore":"rules-mist-automation-2020-01-01-000000000.json"});
            let result = backup(&session, &mut file, restore);
            mode(0o700);
            assert!(result
                .unwrap_err()
                .to_string()
                .contains("Could not back up your present rules"));
            assert_eq!(std::fs::read(&path).unwrap(), before);
        }
        // A session without a rules file cannot restore one.
        let request: Request = serde_json::from_value(serde_json::json!({"generation":1,"backup":"list"})).unwrap();
        assert!(request.apply(&session, 1, None).is_err());
    }

    #[test]
    fn an_offline_edit_makes_a_backup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        std::fs::write(&path, EMPTY).unwrap();
        let next = br#"{"version":1,"triggers":[],"aliases":[],"timers":[],"scripts":[]}"#;
        let view = edit(&path, Some(&digest(EMPTY)), &next[..]).unwrap();
        assert!(view.warning.is_none());
        assert_eq!(Backups::rules(&path).list().unwrap().len(), 1);
        std::fs::remove_dir_all(dir.path().join(".mist-backups")).unwrap();
        std::fs::write(dir.path().join(".mist-backups"), "").unwrap();
        let view = edit(&path, Some(&digest(next)), EMPTY).unwrap();
        assert!(view.warning.unwrap().contains("Could not make a backup"));
        assert_eq!(std::fs::read(&path).unwrap(), EMPTY);
    }
}
