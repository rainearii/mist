//! Inspect a saveProfile file without exposing settings or Lua to the webview.
//! The game checks the revision and performs the full config and Lua import.
use super::{Launcher, Profile, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, fs::OpenOptions, io::Read, path::PathBuf, process::Command};
use tauri::State;

#[path = "../../../crates/mud-client/src/snapshot_review.rs"]
pub(super) mod review;

const LIMIT: u64 = 8 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u32,
    config: BTreeMap<String, Value>,
    console: Option<review::ConsoleSettings>,
    automation: Definitions,
}

// Compare saved definitions in order without evaluating scripts. Type-specific
// data, Lua compilation and regex validation remain the client's job.
#[derive(Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Entry {
    name: String,
    source: String,
    enabled: bool,
    parent: Option<usize>,
    data: Value,
    options: Option<Value>,
}

#[derive(Deserialize, PartialEq)]
struct Stopwatch {
    name: String,
    id: i32,
    #[serde(flatten)]
    state: BTreeMap<String, Value>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Definitions {
    version: u32,
    triggers: Vec<Entry>,
    aliases: Vec<Entry>,
    timers: Vec<Entry>,
    #[serde(default)]
    keys: Vec<Entry>,
    #[serde(default)]
    buttons: Vec<Entry>,
    #[serde(default)]
    scripts: Vec<Entry>,
    #[serde(default)]
    stopwatches: Vec<Stopwatch>,
}

/// A reviewed snapshot. `revision` pins the file content that the player saw.
#[derive(Deserialize, Serialize)]
pub struct Selection {
    path: String,
    revision: String,
    #[serde(default)]
    scope: review::Scope,
}

/// Counts and names of what a snapshot would change. It never carries values or Lua.
#[derive(Serialize)]
pub struct Review {
    selection: Selection,
    baseline_revision: Option<String>,
    current: Option<BTreeMap<String, usize>>,
    changed: Option<Vec<&'static str>>,
    changes: Option<BTreeMap<&'static str, Delta>>,
    settings: usize,
    triggers: usize,
    aliases: usize,
    timers: usize,
    keys: usize,
    buttons: usize,
    scripts: usize,
    stopwatches: usize,
}

fn path(state: &Launcher, input: &str) -> Result<PathBuf> {
    let value = state.expand(input)?;
    let file = PathBuf::from(&value);
    if value.len() > 4096
        || value.chars().any(char::is_control)
        || !file.is_absolute()
        || !file.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
    {
        return Err("Choose a .json snapshot. Relative paths require portable mode.".into());
    }
    Ok(file)
}

/// Reads a regular file of at most `limit` bytes. `invalid` is the message for anything else.
pub(super) fn read_file(file: &std::path::Path, limit: u64, invalid: &str) -> Result<Vec<u8>> {
    if !file.symlink_metadata().is_ok_and(|m| m.is_file() && m.len() <= limit) {
        return Err(invalid.into());
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use rustix::fs::OFlags;
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32);
    }
    let opened = options.open(file).map_err(|e| e.to_string())?;
    if !opened.metadata().is_ok_and(|m| m.is_file()) {
        return Err(invalid.into());
    }
    let mut bytes = Vec::new();
    opened
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > limit {
        return Err(invalid.into());
    }
    Ok(bytes)
}

fn inspect(file: PathBuf, normal: &std::path::Path, detail: Option<&str>) -> Result<Review> {
    let bytes = read_file(&file, LIMIT, "Choose a regular snapshot file no larger than 8 MiB.")?;
    let snapshot: Snapshot = serde_json::from_slice(&bytes).map_err(|_| "Expected a saveProfile JSON snapshot.")?;
    if let Some(console) = &snapshot.console {
        console.validate()?;
    }
    let d = snapshot.automation;
    if snapshot.version != 1 || d.version != 1 {
        return Err("Unsupported snapshot or automation version.".into());
    }
    if snapshot
        .config
        .values()
        .any(|v| v.is_array() || v.is_object() || v.is_null())
    {
        return Err("Invalid snapshot setting.".into());
    }
    for entries in [&d.triggers, &d.aliases, &d.timers, &d.keys, &d.buttons, &d.scripts] {
        if entries
            .iter()
            .enumerate()
            .any(|(i, entry)| entry.parent.is_some_and(|p| p >= i))
        {
            return Err("Invalid automation parent in snapshot.".into());
        }
    }
    let loaded = baseline(normal);
    let baseline = loaded.as_ref().map(|(definitions, _)| definitions);
    Ok(Review {
        selection: Selection {
            path: file.display().to_string(),
            revision: review::revision(&bytes),
            scope: review::Scope::default(),
        },
        baseline_revision: loaded.as_ref().map(|(_, revision)| revision.clone()),
        current: baseline.map(Definitions::counts),
        changed: baseline.map(|b| b.changed(&d)),
        changes: baseline.map(|b| b.changes(&d, detail)),
        settings: snapshot.config.len() + usize::from(snapshot.console.is_some()),
        triggers: d.triggers.len(),
        aliases: d.aliases.len(),
        timers: d.timers.len(),
        keys: d.keys.len(),
        buttons: d.buttons.len(),
        scripts: d.scripts.len(),
        stopwatches: d.stopwatches.len(),
    })
}

/// Finds the newest snapshots the profile has saved, at most 20.
#[tauri::command]
pub async fn recent_snapshots(state: State<'_, Launcher>, profile: Profile) -> Result<Vec<String>> {
    let profile = state.expand_profile(profile)?;
    profile.live_args(None)?;
    let root = state.directory.clone();
    tauri::async_runtime::spawn_blocking(move || recent_files(root, &profile.name))
        .await
        .map_err(|e| e.to_string())?
}

fn recent_files(mut root: PathBuf, name: &str) -> Result<Vec<String>> {
    for part in ["profiles", name, "snapshots"] {
        root.push(part);
        match root.symlink_metadata() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(e.to_string()),
            Ok(m) if !m.is_dir() || m.is_symlink() => return Err("Choose the snapshot file manually.".into()),
            _ => {}
        }
    }
    let mut files = Vec::new();
    for entry in root.read_dir().map_err(|e| e.to_string())?.take(4096).flatten() {
        let path = entry.path();
        if !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("json")) {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if meta.is_file() && meta.len() <= LIMIT {
            if let Some(path) = path.to_str() {
                files.push((meta.modified().ok(), path.to_owned()));
            }
        }
    }
    files.sort_unstable_by(|a, b| b.cmp(a));
    Ok(files.into_iter().take(20).map(|(_, p)| p).collect())
}

/// Compares a snapshot with the automation file that the profile normally uses.
#[tauri::command]
pub async fn review_snapshot(
    state: State<'_, Launcher>,
    input: String,
    profile: Profile,
    detail: Option<String>,
) -> Result<Review> {
    let file = path(&state, &input)?;
    let profile = state.expand_profile(profile)?;
    profile.live_args(None)?;
    let normal = if profile.automation.is_empty() {
        state
            .directory
            .join("profiles")
            .join(&profile.name)
            .join("mist-automation.json")
    } else {
        PathBuf::from(&profile.automation)
    };
    tauri::async_runtime::spawn_blocking(move || inspect(file, &normal, detail.as_deref()))
        .await
        .map_err(|e| e.to_string())?
}

fn baseline(path: &std::path::Path) -> Option<(Definitions, String)> {
    if !path.try_exists().ok()? {
        return Some((
            Definitions {
                version: 1,
                ..Default::default()
            },
            String::new(),
        ));
    }
    let data = read_file(path, LIMIT, "Invalid automation").ok()?;
    let normal: Definitions = serde_json::from_slice(&data).ok()?;
    (normal.version == 1).then(|| (normal, review::revision(&data)))
}

#[derive(Default, Serialize, Debug, PartialEq)]
struct Delta {
    added: usize,
    removed: usize,
    edited: usize,
    reordered: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    entries: Vec<Change>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    truncated: bool,
}

#[derive(Serialize, Debug, PartialEq)]
struct Change {
    kind: &'static str,
    name: String,
    usual: Option<usize>,
    snapshot: Option<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    fields: Vec<&'static str>,
}

impl Delta {
    // Names are requested separately for a single expanded category. Never
    // return source, pattern data, options or configuration values.
    fn record(
        &mut self,
        kind: &'static str,
        name: &str,
        usual: Option<usize>,
        snapshot: Option<usize>,
        fields: &[Option<&'static str>],
    ) {
        if self.entries.len() >= 100 {
            self.truncated = true;
            return;
        }
        let mut chars = name.chars().map(|c| {
            if c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') {
                '�'
            } else {
                c
            }
        });
        let mut label: String = chars.by_ref().take(100).collect();
        if chars.next().is_some() {
            label.push('…');
        }
        self.entries.push(Change {
            kind,
            name: label,
            usual,
            snapshot,
            fields: fields.iter().flatten().copied().collect(),
        });
    }
}

// Match repeated names in occurrence order. Use a queue so even a file
// containing only unnamed entries stays linear in the number of matches.
fn compare<T, K: Ord, const N: usize>(
    old: &[T],
    new: &[T],
    detail: bool,
    name: impl Fn(&T) -> &str,
    key: impl Fn(&T) -> K,
    differences: impl Fn(&T, &T, &[Option<usize>]) -> [Option<&'static str>; N],
) -> Delta {
    let mut indices = BTreeMap::<K, std::collections::VecDeque<usize>>::new();
    for (i, item) in old.iter().enumerate() {
        indices.entry(key(item)).or_default().push_back(i);
    }
    let mut delta = Delta {
        removed: old.len(),
        ..Default::default()
    };
    let mut positions = vec![None; old.len()];
    let mut previous = None;
    let mut matches = Vec::new();
    for (i, item) in new.iter().enumerate() {
        let Some(index) = indices.get_mut(&key(item)).and_then(|q| q.pop_front()) else {
            delta.added += 1;
            if detail {
                delta.record("Added", name(item), None, Some(i + 1), &[]);
            }
            continue;
        };
        delta.removed -= 1;
        delta.reordered |= previous.is_some_and(|p| p > index);
        previous = Some(index);
        let fields = differences(&old[index], item, &positions);
        if fields.iter().any(Option::is_some) {
            delta.edited += 1;
            if detail {
                delta.record("Edited", name(item), Some(index + 1), Some(i + 1), &fields);
            }
        }
        if detail {
            matches.push(index);
        }
        positions[index] = Some(i);
    }
    if detail {
        // Compare relative ranks of matched entries only. Insertions and
        // removals can shift absolute positions without changing order.
        let mut rank = 0;
        for (index, position) in positions.into_iter().enumerate() {
            if let Some(i) = position {
                if matches[rank] != index {
                    delta.record("Reordered", name(&new[i]), Some(index + 1), Some(i + 1), &[]);
                }
                rank += 1;
            } else {
                delta.record("Removed", name(&old[index]), Some(index + 1), None, &[]);
            }
        }
    }
    delta
}

fn rule_delta(old: &[Entry], new: &[Entry], detail: bool) -> Delta {
    compare(
        old,
        new,
        detail,
        |item| &item.name,
        |item| item.name.clone(),
        |a, b, positions| {
            // Parents precede children. An insertion before a group shifts its
            // index without moving its children into a different group.
            let same_parent = match (a.parent, b.parent) {
                (None, None) => true,
                (Some(p), Some(q)) => positions.get(p) == Some(&Some(q)),
                _ => false,
            };
            [
                (!same_parent).then_some("group"),
                (a.enabled != b.enabled).then_some(if b.enabled { "enabled" } else { "disabled" }),
                (a.source != b.source).then_some("Lua source"),
                (a.data != b.data).then_some("rule data"),
                (a.options != b.options).then_some("options"),
            ]
        },
    )
}

impl Definitions {
    fn changes(&self, other: &Self, detail: Option<&str>) -> BTreeMap<&'static str, Delta> {
        BTreeMap::from([
            (
                "scripts",
                rule_delta(&self.scripts, &other.scripts, detail == Some("scripts")),
            ),
            (
                "triggers",
                rule_delta(&self.triggers, &other.triggers, detail == Some("triggers")),
            ),
            (
                "aliases",
                rule_delta(&self.aliases, &other.aliases, detail == Some("aliases")),
            ),
            (
                "timers",
                rule_delta(&self.timers, &other.timers, detail == Some("timers")),
            ),
            ("keys", rule_delta(&self.keys, &other.keys, detail == Some("keys"))),
            (
                "buttons",
                rule_delta(&self.buttons, &other.buttons, detail == Some("buttons")),
            ),
            (
                "stopwatches",
                compare(
                    &self.stopwatches,
                    &other.stopwatches,
                    detail == Some("stopwatches"),
                    |item| &item.name,
                    |item| item.id,
                    |a, b, _| {
                        [
                            (a.name != b.name).then_some("name"),
                            (a.state != b.state).then_some("stopwatch state"),
                        ]
                    },
                ),
            ),
        ])
    }

    fn counts(&self) -> BTreeMap<String, usize> {
        let counts = [
            self.scripts.len(),
            self.triggers.len(),
            self.aliases.len(),
            self.timers.len(),
            self.keys.len(),
            self.buttons.len(),
            self.stopwatches.len(),
        ];
        review::CATEGORIES[1..]
            .iter()
            .zip(counts)
            .map(|(k, n)| (k.to_string(), n))
            .collect()
    }

    // Preserve exact comparison for the category selection controls.
    fn changed(&self, other: &Self) -> Vec<&'static str> {
        [
            ("scripts", self.scripts != other.scripts),
            ("triggers", self.triggers != other.triggers),
            ("aliases", self.aliases != other.aliases),
            ("timers", self.timers != other.timers),
            ("keys", self.keys != other.keys),
            ("buttons", self.buttons != other.buttons),
            ("stopwatches", self.stopwatches != other.stopwatches),
        ]
        .into_iter()
        .filter_map(|(key, changed)| changed.then_some(key))
        .collect()
    }
}

pub(super) fn configure(
    state: &Launcher,
    cmd: &mut Command,
    mut profile: Profile,
    replay: Option<&str>,
    record: Option<&str>,
    snapshot: Option<Selection>,
) -> Result<()> {
    let script = profile.script.take();
    // The Lua runtime selects its own API version. Old lua_compat fields
    // remain readable for rollback and never override an inherited opt-out.
    cmd.env_remove(review::REVISION_ENV);
    if let Some(snapshot) = snapshot {
        if replay.is_some()
            || snapshot.revision.len() != 64
            || !snapshot.revision.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err("Review a snapshot before connecting.".into());
        }
        let source = path(state, &snapshot.path)?;
        snapshot.scope.validate()?;
        if snapshot.scope.replaces_all_rules() {
            profile.automation.clear();
        }
        cmd.args(state.launch_args(profile, None, record)?)
            .arg("--snapshot")
            .arg(source)
            .arg("--snapshot-parts")
            .arg(snapshot.scope.0.join(","))
            .env(review::REVISION_ENV, snapshot.revision);
    } else {
        cmd.args(state.launch_args(profile, replay, record)?);
    }
    cmd.env_remove("MUD_SCRIPT_REVISION");
    if let Some(script) = script {
        cmd.arg("--script")
            .arg(script.verify(state)?)
            .env("MUD_SCRIPT_REVISION", &script.revision);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const EXAMPLE: &str = r#"{"version":1,"config":{"enableGMCP":false},
        "automation":{"version":1,"aliases":[{"name":"go","source":"send('n')","enabled":true,"data":"^go$","parent":null}],"triggers":[],"timers":[]}}"#;

    #[test]
    fn legacy_profile_flags_do_not_override_lua_version() {
        let dir = tempfile::tempdir().unwrap();
        let state = Launcher::new(Some(dir.path().to_owned())).unwrap();
        for replay in [None, Some("replay.dat")] {
            for enabled in [true, false] {
                let mut profile = super::super::tests::example();
                profile.lua_compat = enabled;
                for setting in [None, Some("native")] {
                    let mut command = Command::new("game");
                    if let Some(value) = setting {
                        command.env("MUD_CLIENT_LUA_COMPAT", value);
                    }
                    configure(&state, &mut command, profile.clone(), replay, None, None).unwrap();
                    let value = command.get_envs().find(|(k, _)| *k == "MUD_CLIENT_LUA_COMPAT");
                    assert_eq!(value.map(|(_, v)| v), setting.map(|s| Some(std::ffi::OsStr::new(s))));
                }
            }
        }
    }

    #[test]
    fn comparison_tracks_duplicate_names_shifted_groups_and_reordering() {
        let entry = |name: &str, parent: Option<usize>| Entry {
            name: name.to_owned(),
            parent,
            source: String::new(),
            enabled: true,
            data: Value::Null,
            options: None,
        };
        let old = [
            entry("group", None),
            entry("go", Some(0)),
            entry("go", None),
            entry("old", None),
        ];
        let new = [
            entry("new", None),
            entry("group", None),
            entry("go", Some(1)),
            entry("go", Some(1)),
        ];
        assert_eq!(
            rule_delta(&old, &new, false),
            Delta {
                added: 1,
                removed: 1,
                edited: 1,
                ..Default::default()
            }
        );
        let detailed = rule_delta(&old, &new, true);
        assert_eq!(
            detailed
                .entries
                .iter()
                .map(|e| (e.kind, e.name.as_str(), e.usual, e.snapshot))
                .collect::<Vec<_>>(),
            [
                ("Added", "new", None, Some(1)),
                ("Edited", "go", Some(3), Some(4)),
                ("Removed", "old", Some(4), None)
            ]
        );
        assert_eq!(detailed.entries[1].fields, ["group"]);
        let many: Vec<_> = (0..101).map(|_| entry(&"a\n\u{202e}".repeat(50), None)).collect();
        let bounded = rule_delta(&[], &many, true);
        assert!(bounded.truncated);
        assert_eq!(bounded.entries.len(), 100);
        assert_eq!(bounded.entries[0].name.chars().count(), 101);
        assert!(bounded.entries[0].name.starts_with("a��"));
        let moved = [
            entry("old", None),
            entry("group", None),
            entry("go", Some(1)),
            entry("go", None),
        ];
        let reordered = rule_delta(&old, &moved, true);
        assert_eq!(reordered.entries.len(), 4);
        assert!(reordered.entries.iter().all(|e| e.kind == "Reordered"));
        assert_eq!(
            rule_delta(&old, &moved, false),
            Delta {
                reordered: true,
                ..Default::default()
            }
        );
    }

    #[test]
    fn comparison_detects_same_count_edits_without_disclosing_contents() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("snapshot.json");
        let normal = dir.path().join("normal.json");
        fs::write(&file, EXAMPLE).unwrap();
        let compare = || inspect(file.clone(), &normal, None).unwrap();
        let summary = compare();
        assert!(summary.changes.as_ref().unwrap()["aliases"].entries.is_empty());
        let details = inspect(file.clone(), &normal, Some("aliases")).unwrap();
        assert_eq!(details.changes.as_ref().unwrap()["aliases"].entries[0].name, "go");
        assert!(!serde_json::to_string(&details).unwrap().contains("send("));
        assert_eq!(summary.changed.unwrap(), ["aliases"]);
        let snapshot: Value = serde_json::from_str(EXAMPLE).unwrap();
        let mut modern = snapshot.clone();
        modern["console"] = serde_json::json!({
            "family":"private font", "points":17, "borders":[0,2,3,4],
            "wrap":120, "indent":2, "hanging_indent":0
        });
        fs::write(&file, modern.to_string()).unwrap();
        let view = compare();
        assert_eq!(view.settings, summary.settings + 1);
        assert!(!serde_json::to_string(&view).unwrap().contains("private font"));
        modern["console"]["indent"] = Value::from(-1);
        fs::write(&file, modern.to_string()).unwrap();
        assert!(inspect(file.clone(), &normal, None).is_err());
        fs::write(&file, EXAMPLE).unwrap();
        let baseline = snapshot["automation"].to_string();
        fs::write(&normal, &baseline).unwrap();
        assert!(compare().changed.unwrap().is_empty());
        for modified in [
            baseline.replace("send('n')", "secret()"),
            baseline.replace("^go$", "^start$"),
            baseline.replace("true", "false"),
        ] {
            fs::write(&normal, modified).unwrap();
            let view = compare();
            assert_eq!(view.current.as_ref().unwrap()["aliases"], view.aliases);
            assert_eq!(view.changes.as_ref().unwrap()["aliases"].edited, 1);
            let json = serde_json::to_string(&view).unwrap();
            assert!(!json.contains("secret") && !json.contains("send("));
            assert_eq!(view.changed.unwrap(), ["aliases"]);
        }
        let mut modified = snapshot["automation"].clone();
        let alias = &mut modified["aliases"][0];
        alias["enabled"] = Value::Bool(false);
        alias["source"] = Value::from("secret()");
        alias["data"] = Value::from("secret pattern");
        alias["options"] = serde_json::json!({"private":"secret option"});
        fs::write(&normal, modified.to_string()).unwrap();
        let details = inspect(file.clone(), &normal, Some("aliases")).unwrap();
        assert_eq!(
            details.changes.as_ref().unwrap()["aliases"].entries[0].fields,
            ["enabled", "Lua source", "rule data", "options"]
        );
        let json = serde_json::to_string(&details).unwrap();
        assert!(!json.contains("secret") && !json.contains("send(") && !json.contains("^go$"));
        fs::write(&normal, "invalid").unwrap();
        assert!(compare().changed.is_none());
    }

    /// The client's tests show that Mist writes and restores this very file.
    #[test]
    fn a_snapshot_with_every_category_is_counted_and_compared() {
        const FULL: &str = include_str!("../../../crates/mud-client/tests/fixtures/every-category.json");
        let dir = tempfile::tempdir().unwrap();
        let (file, normal) = (dir.path().join("snapshot.json"), dir.path().join("normal.json"));
        fs::write(&file, FULL).unwrap();
        let snapshot: Value = serde_json::from_str(FULL).unwrap();
        let review = |detail| serde_json::to_value(inspect(file.clone(), &normal, detail).unwrap()).unwrap();
        let view = review(None);
        for key in &review::CATEGORIES[1..] {
            let count = snapshot["automation"][key].as_array().unwrap().len();
            assert_eq!(view[key], count, "{key}");
            assert_eq!(view["current"][key], 0, "{key}");
            assert_eq!(view["changes"][key]["added"], count, "{key}");
            assert!(
                view["changed"].as_array().unwrap().contains(&Value::from(*key)),
                "{key}"
            );
        }
        fs::write(&normal, snapshot["automation"].to_string()).unwrap();
        assert_eq!(review(None)["changed"], serde_json::json!([]));
        for key in &review::CATEGORIES[1..] {
            let mut usual = snapshot["automation"].clone();
            let last = usual[key].as_array_mut().unwrap().last_mut().unwrap();
            last["name"] = Value::from("usual");
            last["id"] = Value::from(7);
            if *key != "stopwatches" {
                last.as_object_mut().unwrap().remove("id");
            }
            fs::write(&normal, usual.to_string()).unwrap();
            let view = review(Some(key));
            assert_eq!(view["changed"], serde_json::json!([key]));
            assert_eq!(view["changes"][key]["entries"][1]["name"], "usual", "{key}");
        }
        let mut broken = snapshot.clone();
        broken["automation"]["buttons"][1]["parent"] = Value::from(1);
        fs::write(&file, broken.to_string()).unwrap();
        assert!(inspect(file, &normal, None).is_err());
    }

    #[test]
    fn one_time_snapshot_uses_reviewed_revision_and_keeps_profile_resources() {
        let dir = tempfile::tempdir().unwrap();
        let state = Launcher::new(Some(dir.path().to_owned())).unwrap();
        let file = path(&state, "my snapshot.json").unwrap();
        fs::write(&file, EXAMPLE).unwrap();
        let view = inspect(file.clone(), &dir.path().join("normal.json"), None).unwrap();
        assert_eq!((view.settings, view.aliases, view.triggers), (1, 1, 0));
        assert!(!serde_json::to_string(&view).unwrap().contains("send("));
        let mut profile = super::super::tests::example();
        profile.automation = "ordinary.json".into();
        profile.map = "world.dat".into();
        let mut command = Command::new("game");
        configure(
            &state,
            &mut command,
            profile.clone(),
            None,
            Some("new.dat"),
            Some(view.selection),
        )
        .unwrap();
        let args: Vec<_> = command.get_args().collect();
        assert!(args.iter().any(|a| *a == "--record"));
        assert!(args.iter().any(|a| *a == "--map"));
        assert!(!args.iter().any(|a| *a == "--automation"));
        assert!(args.windows(2).any(|w| w[0] == "--snapshot" && w[1] == file));
        let digest = review::revision(EXAMPLE.as_bytes());
        assert!(command
            .get_envs()
            .any(|(k, v)| k == review::REVISION_ENV && v == Some(digest.as_ref())));
        assert!(configure(
            &state,
            &mut command,
            profile.clone(),
            Some("play.dat"),
            None,
            Some(inspect(file, &dir.path().join("normal.json"), None).unwrap().selection)
        )
        .is_err());
        assert_eq!(profile.automation, "ordinary.json");
    }

    #[test]
    fn refuse_unsupported_untrusted_or_oversized_inputs() {
        let dir = tempfile::tempdir().unwrap();
        let state = Launcher::new(Some(dir.path().to_owned())).unwrap();
        assert!(path(&state, "../escape.json").is_err());
        assert!(path(&state, "game.xml").is_err());
        let file = path(&state, "demo.json").unwrap();
        for data in [
            EXAMPLE.replace("\"version\":1", "\"version\":2"),
            EXAMPLE.replace("false", "null"),
            EXAMPLE.replace(r#""parent":null"#, r#""parent":0"#),
            EXAMPLE.replace(r#""enabled":true"#, r#""enabled":null"#),
            EXAMPLE.replace(r#""triggers":[]"#, r#""triggers":[null]"#),
            EXAMPLE.replace(r#""aliases""#, r#""unexpected""#),
            EXAMPLE.replace("\"config\"", "\"host\":\"unexpected\",\"config\""),
            "{}".into(),
        ] {
            fs::write(&file, data).unwrap();
            assert!(inspect(file.clone(), &dir.path().join("normal.json"), None).is_err());
        }
        #[cfg(unix)]
        {
            fs::write(&file, EXAMPLE).unwrap();
            let link = dir.path().join("link.json");
            std::os::unix::fs::symlink(&file, &link).unwrap();
            assert!(inspect(link, &dir.path().join("normal.json"), None).is_err());
        }
        fs::File::create(&file).unwrap().set_len(LIMIT + 1).unwrap();
        assert!(inspect(file, &dir.path().join("normal.json"), None).is_err());
    }
}
