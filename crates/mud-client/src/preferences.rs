//! Per-game preferences. Saving commands is an explicit host choice.
//! The browser's ordinary in-memory history stays local to that view.
use crate::{bridge::HistoryTarget, storage::Storage, Options, Session};
use mlua::{Lua, Value};
use mud_lua::{ret, warn, Args, Registrar, Ret};
use serde::{Deserialize, Serialize};
use std::{cell::RefCell, io, path::PathBuf, rc::Rc};

pub mod named;
mod saving;
mod spell;
pub use saving::{flush, tick};
use std::collections::BTreeMap;

const MAX_LINES: usize = 100;
const MAX_BYTES: usize = 64 * 1024;

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
struct Identity {
    profile: String,
    host: String,
    port: u16,
    character: String,
    ssh_user: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    command_line: Option<String>,
}

fn default_limit() -> usize {
    MAX_LINES
}

fn is_default_limit(limit: &usize) -> bool {
    *limit == MAX_LINES
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct History {
    // Commit the policy and any required pruning in a single guarded file write.
    #[serde(default = "default_limit", skip_serializing_if = "is_default_limit")]
    limit: usize,
    identity: Identity,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    main_disabled: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    named: BTreeMap<String, bool>,
    lines: Vec<String>,
}

impl History {
    fn valid(line: &str) -> bool {
        !line.is_empty() && line.len() <= 8192 && !line.contains(['\r', '\n', '\0'])
    }

    fn load(file: &Storage, identity: Identity) -> io::Result<Self> {
        let Some(data) = file.contents() else {
            return Ok(Self {
                identity,
                lines: vec![],
                main_disabled: false,
                named: BTreeMap::new(),
                limit: MAX_LINES,
            });
        };
        let mut saved: Self = serde_json::from_slice(data)?;
        if saved.identity != identity {
            return Err(io::Error::other(
                "command history belongs to another profile, character or server",
            ));
        }
        if !named::valid(&saved)
            || saved.limit > MAX_LINES
            || saved.lines.len() > saved.limit
            || !saved.lines.iter().all(|s| Self::valid(s))
            || saved.lines.iter().map(String::len).sum::<usize>() > MAX_BYTES
        {
            return Err(io::Error::other("invalid or oversized command history"));
        }
        // Older clients may have recorded commands now treated as credentials.
        // Filter before exposing recall. Only a normal history save changes disk.
        saved.lines.retain(|line| !mud_client::auth::credential_command(line));
        Ok(saved)
    }

    fn add(&mut self, line: &str, requested: usize) -> bool {
        let limit = self.limit.min(requested);
        if limit == 0 || !Self::valid(line) || self.lines.last().is_some_and(|last| last == line) {
            return false;
        }
        self.lines.push(line.to_owned());
        let mut bytes = 0;
        let keep = self
            .lines
            .iter()
            .rev()
            .take(limit)
            .take_while(|s| {
                bytes += s.len();
                bytes <= MAX_BYTES
            })
            .count();
        self.lines.drain(..self.lines.len() - keep);
        true
    }
}

pub(crate) fn profile_base<'a>(home: &'a std::path::Path, current: &str) -> Option<&'a std::path::Path> {
    home.parent().filter(|p| {
        p.ends_with("profiles")
            && home.file_name() == Some(current.as_ref())
            && p.symlink_metadata().is_ok_and(|m| m.is_dir())
    })
}

// Resolve names against real directory entries. Never join a script-supplied
// path or traverse a profile symlink.
pub(crate) fn sibling(home: &std::path::Path, current: &str, requested: &str) -> Option<PathBuf> {
    let base = profile_base(home, current)?;
    let key = requested.to_lowercase();
    if key.starts_with('.') || key.chars().any(char::is_control) {
        return None;
    }
    base.read_dir()
        .ok()?
        .flatten()
        .find(|e| {
            e.file_name().to_str().is_some_and(|name| name.to_lowercase() == key)
                && e.file_type().is_ok_and(|t| t.is_dir())
        })
        .map(|e| e.path())
}

pub(crate) fn description(home: &std::path::Path) -> String {
    use std::io::Read;
    let read = || -> Option<String> {
        if !home.symlink_metadata().ok()?.is_dir() {
            return None;
        }
        let file = crate::storage::regular(&home.join("description.txt"), false).ok()?;
        let mut data = Vec::new();
        file.take(MAX_BYTES as u64 + 1).read_to_end(&mut data).ok()?;
        if data.is_empty() || data.len() > MAX_BYTES {
            return None;
        }
        Some(String::from_utf8_lossy(&data).into_owned())
    };
    read().unwrap_or_default()
}

struct Preferences {
    profile: String,
    character: String,
    description: PathBuf,
    icon: PathBuf,
    windows: std::rc::Weak<RefCell<mud_lua::console::Windows>>,
    config: std::rc::Weak<RefCell<mud_lua::config::Config>>,
    history: Option<(Storage, History)>,
    named: named::Files,
    saves: saving::Saves,
    revision: u64,
}
type Shared = Rc<RefCell<Preferences>>;

fn information(lua: &Lua, p: &mut Preferences, a: &Args) -> Ret {
    let Some(current) = p.description.parent() else {
        return warn(lua, "profile directory unavailable");
    };
    let writing = a.func() == "setProfileInformation";
    let explicit = a.len() > usize::from(writing);
    if explicit {
        let name = a.string(1, "profile name")?;
        let reading = a.func() == "getProfileInformation";
        if reading && name.is_empty() {
            return warn(lua, "getProfileInformation: profile name cannot be empty");
        }
        // Readers may also look up a sibling profile. Writers stay scoped to
        // the current profile.
        if name.to_lowercase() != p.profile.to_lowercase() {
            if reading {
                if let Some(home) = sibling(current, &p.profile, &name) {
                    return ret(lua, description(&home));
                }
            }
            let prefix = if reading { "getProfileInformation: " } else { "" };
            return warn(lua, format!("{prefix}profile '{name}' does not exist"));
        }
    }
    if a.func() == "getProfileInformation" {
        return ret(lua, description(current));
    }
    let mut file = match Storage::open(&p.description) {
        Ok(f) => f,
        Err(e) => return warn(lua, e.to_string()),
    };
    let text = if writing {
        a.string(1 + usize::from(explicit), "text")?
    } else {
        String::new()
    };
    if text.len() > MAX_BYTES {
        return warn(lua, "profile description exceeds 64 KiB");
    }
    match file.save(text.as_bytes()) {
        Ok(()) => ret(lua, true),
        Err(e) => warn(lua, e.to_string()),
    }
}

fn profile_icon(lua: &Lua, p: &mut Preferences, a: &Args) -> Ret {
    let mut icon = match Storage::open(&p.icon) {
        Ok(file) => file,
        Err(e) => return warn(lua, e.to_string()),
    };
    let result = if a.func() == "resetProfileIcon" {
        icon.remove()
    } else {
        let path = a.string(1, "icon file path")?;
        if path.trim().is_empty() {
            return warn(lua, "a blank string is not a valid icon file path");
        }
        let source = match Storage::open(path.as_ref()) {
            Ok(file) => file,
            Err(e) => return warn(lua, e.to_string()),
        };
        let Some(bytes) = source.contents() else {
            return warn(lua, "icon file doesn't exist");
        };
        if !mud_core::map::valid_icon_png(bytes) {
            return warn(lua, "expected a static PNG up to 512 by 512 pixels and 2 MiB");
        }
        icon.save(bytes)
    };
    match result {
        Ok(()) => ret(lua, true),
        Err(e) => warn(lua, e.to_string()),
    }
}

fn history_api(lua: &Lua, p: &mut Preferences, a: &Args) -> Ret {
    let get = a.func() == "getSaveCommandHistory";
    // An explicit zero limit takes precedence over setter argument errors.
    // Without a history file, still validate calls before declining persistence.
    let requested_limit = p.config.upgrade().map_or(0, |c| c.borrow().command_history_size);
    let limit = p.history.as_ref().map(|(_, h)| h.limit.min(requested_limit));
    let disabled = |message: &'static str| {
        if get {
            ret(lua, (false, message))
        } else {
            warn(lua, message)
        }
    };
    if requested_limit == 0 || limit == Some(0) {
        return disabled("disabled by profile global preference");
    }
    let named = matches!(a.get(1), Some(Value::String(_)));
    let requested = if get {
        false
    } else {
        if !named && !matches!(a.get(1), None | Some(Value::Boolean(_))) {
            return Err(a.type_error(1, "command line name", "string or save history as boolean", true));
        }
        let pos = 1 + usize::from(named);
        a.len() < pos || a.boolean(pos, "save command history")?
    };
    let mut key = None;
    if named || (get && !a.is_empty()) {
        let name = a.string(1, "command line")?;
        if !matches!(name.as_str(), "" | "main") {
            let Some(windows) = p.windows.upgrade() else {
                return warn(lua, "profile is closed");
            };
            let w = windows
                .try_borrow()
                .map_err(|_| mlua::Error::runtime("windows are in use"))?;
            if !w.widgets.command_lines.contains_key(&name) {
                return warn(lua, format!("command line \"{name}\" not found"));
            }
            key = Some(crate::assets::digest(name.as_bytes()));
        }
    }
    let Some(limit) = limit else {
        return disabled("no command history file configured");
    };
    let enabled = match p.history_setting(key.as_deref(), (!get).then_some(requested)) {
        Ok(enabled) => enabled,
        Err(e) => return warn(lua, format!("cannot access command history: {e}")),
    };
    if get {
        let message = if enabled {
            format!("enabled ({limit} lines will be saved)")
        } else {
            "disabled".into()
        };
        return ret(lua, (enabled, message));
    }
    ret(lua, true)
}

pub fn register(session: &Session, options: &Options) -> crate::Result<()> {
    let history = options
        .history
        .as_ref()
        .map(|path| -> io::Result<_> {
            let file = Storage::open(path)?;
            let history = History::load(
                &file,
                Identity {
                    profile: options.name.clone(),
                    host: options.host.clone(),
                    port: options.port,
                    character: options.character.clone(),
                    ssh_user: options.ssh.clone(),
                    command_line: None,
                },
            )?;
            Ok((file, history))
        })
        .transpose()?;
    let prefs = Rc::new(RefCell::new(Preferences {
        profile: options.name.clone(),
        character: options.character.clone(),
        description: std::path::absolute(options.home.join("description.txt"))?,
        icon: std::path::absolute(options.home.join("icon.png"))?,
        windows: Rc::downgrade(&session.profile.windows),
        config: Rc::downgrade(&session.profile.config),
        named: BTreeMap::new(),
        saves: Default::default(),
        revision: 0,
        history,
    }));
    let lua = &session.lua;
    let r = Registrar::new(lua)?;
    r.add("getCharacterName", &prefs, |lua, p, _| {
        if p.character.is_empty() {
            warn(lua, "no character name set")
        } else {
            ret(lua, p.character.as_str())
        }
    })?;
    for name in [
        "getProfileInformation",
        "setProfileInformation",
        "clearProfileInformation",
    ] {
        r.add(name, &prefs, information)?;
    }
    for name in ["setProfileIcon", "resetProfileIcon"] {
        r.add(name, &prefs, profile_icon)?;
    }
    for name in ["getSaveCommandHistory", "setSaveCommandHistory"] {
        r.add(name, &prefs, history_api)?;
    }
    spell::register(lua, std::path::absolute(&options.home)?)?;
    lua.set_app_data(prefs);
    Ok(())
}

// A new endpoint must not read or append to another game's saved commands.
pub fn detach_history(session: &Session) {
    if let Some(shared) = session.lua.app_data_ref::<Shared>() {
        let mut prefs = shared.borrow_mut();
        prefs.advance(true);
        prefs.named.clear();
        prefs.history = None;
    }
}

/// None during a password prompt or while disconnected.
pub fn snapshot(session: &Session) -> Option<Vec<String>> {
    if session.remote_echo || !session.profile.automation.borrow().connected {
        return None;
    }
    let shared = session.lua.app_data_ref::<Shared>()?;
    let p = shared.borrow();
    let history = &p.history.as_ref()?.1;
    (!history.main_disabled).then(|| history.lines.clone())
}

pub fn revision(session: &Session) -> Option<u64> {
    let shared = session.lua.app_data_ref::<Shared>()?;
    let p = shared.borrow();
    (p.history.is_some() && !session.remote_echo && session.profile.automation.borrow().connected).then_some(p.revision)
}

pub fn limit(session: &Session) -> Option<usize> {
    revision(session)?;
    let shared = session.lua.app_data_ref::<Shared>()?;
    let p = shared.borrow();
    Some(p.history.as_ref()?.1.limit)
}

/// Edit a copy first. Storage also checks for writes by another process.
pub fn edit_history(session: &Session, expected: u64, target: HistoryTarget) -> bool {
    if revision(session) != Some(expected) {
        return false;
    }
    let Some(shared) = session.lua.app_data_ref::<Shared>() else {
        return false;
    };
    let mut p = shared.borrow_mut();
    p.advance(true);
    let Some((file, history)) = &mut p.history else {
        return false;
    };
    let mut updated = history.clone();
    match target {
        HistoryTarget::Limit(n) if n <= MAX_LINES && n != updated.limit => {
            updated.limit = n;
            updated.lines.drain(..updated.lines.len().saturating_sub(n));
        }
        HistoryTarget::Index(i) if i < updated.lines.len() => {
            updated.lines.remove(i);
        }
        HistoryTarget::All if !updated.lines.is_empty() => updated.lines.clear(),
        _ => return false,
    }
    let Ok(data) = serde_json::to_vec(&updated) else {
        return false;
    };
    if file
        .save_after(&data, |main| named::prune(main, history, updated.limit))
        .is_err()
    {
        return false;
    }
    *history = updated;
    p.named.clear();
    p.revision += 1;
    true
}

/// Never records hidden input or credential commands. Stops for the session if the file cannot be saved.
pub fn record(session: &Session, line: &str) {
    if session.remote_echo || mud_client::auth::credential_command(line) {
        return;
    }
    let Some(shared) = session.lua.app_data_ref::<Shared>() else {
        return;
    };
    let mut p = shared.borrow_mut();
    let Some((_, history)) = &mut p.history else {
        return;
    };
    if history.main_disabled {
        return;
    }
    if history.add(line, session.profile.config.borrow().command_history_size) {
        p.revision += 1;
        p.save(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::time::{Duration, Instant};

    fn record(session: &Session, line: &str) {
        super::record(session, line);
        flush(session);
    }

    fn record_in(session: &Session, name: &str, line: &str) {
        named::record(session, name, line);
        flush(session);
    }

    fn forget(session: &Session, expected: u64, index: Option<usize>) -> bool {
        edit_history(
            session,
            expected,
            index.map_or(HistoryTarget::All, HistoryTarget::Index),
        )
    }

    fn start(home: &Path, character: &str, save: bool) -> crate::Result<Session> {
        let mut args = vec![
            "localhost".into(),
            "5000".into(),
            "--web".into(),
            "--character".into(),
            character.into(),
            "--home".into(),
            home.as_os_str().to_owned(),
        ];
        if save {
            args.extend(["--history".into(), home.join("history.json").into_os_string()]);
        }
        let opts = crate::parse(args.into_iter())?.unwrap();
        let mut session = Session::new(&opts.name, home)?;
        register(&session, &opts)?;
        session.connect("localhost", 5000);
        Ok(session)
    }

    #[test]
    fn script_history_size_cannot_expand_or_enable_host_persistence() {
        let dir = tempfile::tempdir().unwrap();
        let s = start(dir.path(), "Pilot", true).unwrap();
        s.lua
            .load("assert(setConfig('commandLineHistorySaveSize', 1))")
            .exec()
            .unwrap();
        record(&s, "north");
        record(&s, "east");
        assert_eq!(snapshot(&s).unwrap(), ["east"]);
        s.lua
            .load("assert(setConfig('commandLineHistorySaveSize', 0)); assert(not getSaveCommandHistory())")
            .exec()
            .unwrap();
        record(&s, "west");
        assert_eq!(snapshot(&s).unwrap(), ["east"]);
        s.lua
            .load("assert(setConfig('commandLineHistorySaveSize', 1000000))")
            .exec()
            .unwrap();
        assert_eq!(limit(&s), Some(MAX_LINES));
        let offline = start(dir.path(), "Pilot", false).unwrap();
        offline
            .lua
            .load("assert(setConfig('commandLineHistorySaveSize', 1000000)); assert(not getSaveCommandHistory())")
            .exec()
            .unwrap();
        assert!(snapshot(&offline).is_none());
    }

    #[test]
    fn legacy_credentials_do_not_return_to_recall_or_the_next_save() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let file = home.join("history.json");
        let s = start(home, "Pilot", true).unwrap();
        record(&s, "look");
        let mut old: History = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        old.lines.push("look;@PiN Private123".into());
        old.lines.push("connect user Private456".into());
        old.lines.push("pinpoint east".into());
        std::fs::write(&file, serde_json::to_vec(&old).unwrap()).unwrap();
        let next = start(home, "Pilot", true).unwrap();
        assert_eq!(snapshot(&next).unwrap(), ["look", "pinpoint east"]);
        record(&next, "west");
        let saved: History = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        assert_eq!(saved.lines, ["look", "pinpoint east", "west"]);
    }

    #[test]
    fn forget_history_requires_current_revision_and_visible_input() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = start(dir.path(), "Pilot", true).unwrap();
        record(&s, "left");
        record(&s, "right");
        assert!(!forget(&s, 1, None));
        assert!(!forget(&s, 2, Some(2)));
        assert!(forget(&s, 2, Some(0)));
        assert_eq!(snapshot(&s).unwrap(), ["right"]);
        assert!(!forget(&s, 2, None));
        s.mark_remote_echo(true);
        assert!(!forget(&s, 3, None));
        s.mark_remote_echo(false);
        let other = start(dir.path(), "Pilot", true).unwrap();
        assert_eq!(snapshot(&other).unwrap(), ["right"]);
        assert!(forget(&other, 0, None));
        assert!(!forget(&s, 3, None));
        assert_eq!(snapshot(&s).unwrap(), ["right"]);
        assert_eq!(snapshot(&start(dir.path(), "Pilot", true).unwrap()).unwrap().len(), 0);
    }

    #[test]
    fn history_arguments_are_checked_without_enabling_persistence() {
        let home = tempfile::tempdir().unwrap();
        let session = start(home.path(), "Pilot", false).unwrap();
        session
            .lua
            .load(
                r#"
            local ok, err = pcall(setSaveCommandHistory, 5)
            assert(not ok and err:find("setSaveCommandHistory: bad argument #1 type", 1, true))
            ok, err = pcall(setSaveCommandHistory, "absent", "yes")
            assert(not ok and err:find("bad argument #2 type", 1, true))
            createLabel("badge", 0, 0, 100, 24, 1)
            createMiniConsole("chat", 0, 0, 100, 24)
            for _, name in ipairs({"absent", "badge", "chat"}) do
                local saving, reason = getSaveCommandHistory(name)
                assert(saving == nil and reason == 'command line "' .. name .. '" not found')
                local result, problem = setSaveCommandHistory(name, true)
                assert(result == nil and problem == reason)
            end
            local saving, reason = getSaveCommandHistory()
            assert(saving == false and reason == "no command history file configured")
            assert(not setSaveCommandHistory(true) and getSaveCommandHistory() == false)
            assert(setConfig("commandLineHistorySaveSize", 0))
            saving, reason = getSaveCommandHistory("absent")
            assert(saving == false and reason == "disabled by profile global preference")
            local result, problem = setSaveCommandHistory("absent", "bad")
            assert(result == nil and problem == reason)
        "#,
            )
            .exec()
            .unwrap();
    }

    #[test]
    fn history_checks_command_line_names_when_the_profile_allows_saving() {
        let home = tempfile::tempdir().unwrap();
        let session = start(home.path(), "Pilot", true).unwrap();
        session
            .lua
            .load(
                r#"
            for _, f in ipairs({getSaveCommandHistory, setSaveCommandHistory}) do
                local value, message = f("absent")
                assert(value == nil and message == 'command line "absent" not found')
                createCommandLine("other", 1, 2, 100, 24)
                value, message = f("other")
                if f == getSaveCommandHistory then
                    assert(value == false and message == "disabled")
                else
                    assert(value == true and getSaveCommandHistory("other"))
                end
                deleteCommandLine("other")
            end
        "#,
            )
            .exec()
            .unwrap();
    }

    #[test]
    fn named_history_requires_opt_in_filters_credentials_and_survives_restart() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let mut s = start(home, "Pilot", true).unwrap();
        let name = "../outside";
        let create = "assert(createCommandLine('../outside', 1, 2, 100, 24))";
        s.lua.load(create).exec().unwrap();
        let saved = |s: &Session| {
            let mut available = MAX_BYTES;
            named::snapshot(s, name, &mut available)
        };
        record_in(&s, name, "before");
        assert!(saved(&s).is_none());
        s.lua
            .load("assert(setSaveCommandHistory('../outside', true))")
            .exec()
            .unwrap();
        crate::screen::submit_widget(&mut s, name, "north").unwrap();
        record_in(&s, name, "north");
        record_in(&s, name, "login pilot hidden");
        record_in(&s, name, " private");
        s.mark_remote_echo(true);
        record_in(&s, name, "password");
        assert!(saved(&s).is_none());
        s.mark_remote_echo(false);
        assert_eq!(saved(&s).unwrap(), ["north"]);
        assert!(snapshot(&s).unwrap().is_empty());
        let key = crate::assets::digest(name.as_bytes());
        let path = home.join(format!("history.json.line-{key}"));
        let bytes = std::fs::read(&path).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(path.metadata().unwrap().permissions().mode() & 0o077, 0);
        }
        let other = start(home, "Pilot", true).unwrap();
        other.lua.load(create).exec().unwrap();
        assert_eq!(saved(&other).unwrap(), ["north"]);
        other
            .lua
            .load("assert(setSaveCommandHistory('../outside',false)); assert(getSaveCommandHistory())")
            .exec()
            .unwrap();
        record_in(&other, name, "disabled");
        record_in(&s, name, "stale");
        assert_eq!(std::fs::read(path).unwrap(), bytes);
        let fresh = start(home, "Pilot", true).unwrap();
        fresh.lua.load(create).exec().unwrap();
        fresh
            .lua
            .load("assert(not getSaveCommandHistory('../outside')); assert(setSaveCommandHistory('../outside'))")
            .exec()
            .unwrap();
        assert_eq!(saved(&fresh).unwrap(), ["north"]);
        record_in(&fresh, name, "east");
        assert!(edit_history(&fresh, revision(&fresh).unwrap(), HistoryTarget::Limit(1)));
        fresh
            .lua
            .load("assert(setConfig('commandLineHistorySaveSize', 1000000))")
            .exec()
            .unwrap();
        assert_eq!(saved(&fresh).unwrap(), ["east"]);
        record_in(&fresh, name, "west");
        assert_eq!(saved(&fresh).unwrap(), ["west"]);
        assert!(edit_history(&fresh, revision(&fresh).unwrap(), HistoryTarget::Limit(0)));
        assert!(saved(&fresh).is_none());
        assert!(edit_history(&fresh, revision(&fresh).unwrap(), HistoryTarget::Limit(2)));
        assert!(saved(&fresh).unwrap().is_empty());
        detach_history(&fresh);
        assert!(saved(&fresh).is_none());
    }

    #[test]
    fn saved_limit_prunes_immediately_and_zero_survives_restart_and_lua() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let mut s = start(home, "Pilot", true).unwrap();
        for cmd in ["old", "next", "last"] {
            record(&s, cmd);
        }
        assert_eq!(limit(&s), Some(100));
        assert!(!edit_history(&s, 3, HistoryTarget::Limit(101)));
        assert!(!edit_history(&s, 2, HistoryTarget::Limit(0)));
        s.mark_remote_echo(true);
        assert_eq!(limit(&s), None);
        assert!(!edit_history(&s, 3, HistoryTarget::Limit(0)));
        s.mark_remote_echo(false);
        assert!(edit_history(&s, 3, HistoryTarget::Limit(2)));
        assert_eq!(snapshot(&s).unwrap(), ["next", "last"]);
        let other = start(home, "Pilot", true).unwrap();
        assert_eq!(limit(&other), Some(2));
        record(&other, "new");
        assert_eq!(snapshot(&other).unwrap(), ["last", "new"]);
        assert!(!edit_history(&s, 4, HistoryTarget::Limit(0)));
        assert_eq!(limit(&s), Some(2));
        assert!(edit_history(&other, 1, HistoryTarget::Limit(0)));
        let fresh = start(home, "Pilot", true).unwrap();
        assert_eq!(limit(&fresh), Some(0));
        fresh
            .lua
            .load(
                r#"
                local saving, reason = getSaveCommandHistory("absent")
                assert(saving == false and reason == "disabled by profile global preference")
                for _, arguments in ipairs({{true}, {5}, {"main", "yes"}, {"absent", true}}) do
                    local value, message = setSaveCommandHistory(unpack(arguments))
                    assert(value == nil and message == reason)
                end
            "#,
            )
            .exec()
            .unwrap();
        record(&fresh, "never persist");
        assert!(snapshot(&fresh).unwrap().is_empty());
        assert!(snapshot(&start(home, "Pilot", true).unwrap()).unwrap().is_empty());
        assert!(edit_history(&fresh, 0, HistoryTarget::Limit(1)));
        record(&fresh, "ok");
        assert_eq!(snapshot(&fresh).unwrap(), ["ok"]);
        assert!(!edit_history(
            &start(home, "Pilot", false).unwrap(),
            0,
            HistoryTarget::Limit(1)
        ));
    }

    #[test]
    fn profile_icon_persists_only_valid_images_and_resets() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("input.png");
        let saved = temp.path().join("icon.png");
        let png = include_bytes!("../../../desktop/icons/icon.png");
        std::fs::write(&source, png).unwrap();
        let s = start(temp.path(), "Voyager", false).unwrap();
        s.lua.globals().set("path", source.to_str().unwrap()).unwrap();
        s.lua.load("assert(setProfileIcon(path))").exec().unwrap();
        std::fs::write(&source, &png[..png.len() / 2]).unwrap();
        s.lua
            .load("assert(not setProfileIcon(path) and not setProfileIcon(''))")
            .exec()
            .unwrap();
        std::fs::remove_file(&source).unwrap();
        s.lua.load("assert(not setProfileIcon(path))").exec().unwrap();
        drop(s);
        assert_eq!(std::fs::read(&saved).unwrap(), png);
        let s = start(temp.path(), "Voyager", false).unwrap();
        s.lua
            .load("assert(resetProfileIcon() and resetProfileIcon())")
            .exec()
            .unwrap();
        assert!(!saved.exists());
    }

    #[test]
    fn description_writes_are_local_and_missing_profiles_are_reported() {
        let temp = tempfile::tempdir().unwrap();
        let s = start(temp.path(), "Voyager", false).unwrap();
        s.lua
            .load(
                r#"
            assert(setProfileInformation("DEFAULT", "text"))
            assert(getProfileInformation("Default") == "text")
            local result, err = getProfileInformation("")
            assert(result == nil and err == "getProfileInformation: profile name cannot be empty")
            result, err = getProfileInformation("other")
            assert(result == nil and err == "getProfileInformation: profile 'other' does not exist")
            for _, f in ipairs({setProfileInformation, clearProfileInformation}) do
                result, err = f("other", "oops")
                assert(result == nil and err == "profile 'other' does not exist")
            end
            assert(getProfileInformation() == "text")
            assert(clearProfileInformation("dEfAult"))
            assert(getProfileInformation() == "")
        "#,
            )
            .exec()
            .unwrap();
    }

    #[test]
    fn descriptions_and_history_respect_profile_and_echo_mode() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let mut s = start(home, "Voyager", true).unwrap();
        s.lua
            .load(
                r#"
            assert(getCharacterName()=="Voyager")
            assert(setProfileInformation("My notes"))
            assert(not setProfileInformation("../other","bad"))
            assert(not getProfileInformation("other"))
            assert(getSaveCommandHistory())
            assert(setSaveCommandHistory(false))
        "#,
            )
            .exec()
            .unwrap();
        record(&s, "disabled");
        s.lua.load("assert(setSaveCommandHistory('main'))").exec().unwrap();
        record(&s, "look");
        record(&s, "look");
        s.receive(b"\xff\xfb\x01").unwrap();
        record(&s, "secret");
        assert!(snapshot(&s).is_none());
        let other = start(home, "Voyager", true).unwrap();
        assert_eq!(snapshot(&other).unwrap(), ["look"]);
        other.lua.load("assert(getProfileInformation('default')=='My notes' and clearProfileInformation() and getProfileInformation()=='')").exec().unwrap();
        assert!(start(home, "Stranger", true).is_err());
        let fresh = start(home, "Stranger", false).unwrap();
        fresh
            .lua
            .load("assert(not getSaveCommandHistory() and not setSaveCommandHistory(true))")
            .exec()
            .unwrap();
    }

    #[test]
    fn script_can_reduce_saved_history_and_suspend_writes() {
        let temp = tempfile::tempdir().unwrap();
        let s = start(temp.path(), "Voyager", true).unwrap();
        s.lua
            .load("assert(setConfig('commandLineHistorySaveSize', 1))")
            .exec()
            .unwrap();
        record(&s, "first");
        record(&s, "second");
        assert_eq!(snapshot(&s).unwrap(), ["second"]);
        s.lua
            .load("assert(setConfig('commandLineHistorySaveSize', 0)); assert(not getSaveCommandHistory())")
            .exec()
            .unwrap();
        record(&s, "third");
        let reopened = start(temp.path(), "Voyager", true).unwrap();
        assert_eq!(snapshot(&reopened).unwrap(), ["second"]);
    }

    #[test]
    fn saves_bound_line_count_and_total_bytes() {
        let temp = tempfile::tempdir().unwrap();
        let s = start(temp.path(), "Voyager", true).unwrap();
        for n in 0..105 {
            record(&s, &n.to_string());
        }
        let lines = snapshot(&s).unwrap();
        assert_eq!(lines.len(), 100);
        assert_eq!(lines[0], "5");
        for n in 0..10 {
            record(&s, &format!("{n}{}", "x".repeat(8191)));
        }
        assert_eq!(snapshot(&s).unwrap().len(), 8);
    }

    #[test]
    fn a_slow_disk_holds_up_no_typed_line_and_loses_none() {
        let dir = tempfile::tempdir().unwrap();
        let s = start(dir.path(), "Pilot", true).unwrap();
        s.lua
            .load("createCommandLine('other', 1, 2, 100, 24); assert(setSaveCommandHistory('other', true))")
            .exec()
            .unwrap();
        slow(Duration::from_millis(400));
        let begin = Instant::now();
        for line in ["north", "east", "south"] {
            super::record(&s, line);
            named::record(&s, "other", line);
            assert!(tick(&s));
        }
        assert!(begin.elapsed() < Duration::from_millis(1200), "{:?}", begin.elapsed());
        flush(&s);
        assert!(!tick(&s));
        slow(Duration::ZERO);
        let next = start(dir.path(), "Pilot", true).unwrap();
        next.lua
            .load("createCommandLine('other', 1, 2, 100, 24)")
            .exec()
            .unwrap();
        assert_eq!(snapshot(&next).unwrap(), ["north", "east", "south"]);
        let mut room = MAX_BYTES;
        assert_eq!(
            named::snapshot(&next, "other", &mut room).unwrap(),
            ["north", "east", "south"]
        );
    }

    #[test]
    fn a_line_that_the_disk_refused_is_not_shown_as_saved() {
        let dir = tempfile::tempdir().unwrap();
        let s = start(dir.path(), "Pilot", true).unwrap();
        s.lua
            .load("createCommandLine('other', 1, 2, 100, 24); assert(setSaveCommandHistory('other', true))")
            .exec()
            .unwrap();
        record(&s, "north");
        record_in(&s, "other", "north");
        crate::storage::DISK.set(crate::storage::Disk {
            broken: true,
            ..Default::default()
        });
        record_in(&s, "other", "east");
        let mut room = MAX_BYTES;
        assert_eq!(named::snapshot(&s, "other", &mut room).unwrap(), ["north"]);
        assert_eq!(snapshot(&s).unwrap(), ["north"]);
        record(&s, "east");
        crate::storage::DISK.set(Default::default());
        assert!(snapshot(&s).is_none() && !tick(&s));
        let next = start(dir.path(), "Pilot", true).unwrap();
        assert_eq!(snapshot(&next).unwrap(), ["north"]);
    }

    fn slow(time: Duration) {
        crate::storage::DISK.set(crate::storage::Disk {
            slow: time,
            ..Default::default()
        });
    }
}
