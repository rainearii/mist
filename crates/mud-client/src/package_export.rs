//! "Make a package": puts chosen permanent rules and files the player picked
//! into a .mpackage. Nothing else of the profile can enter the archive.
use crate::package_manager::valid_name;
use crate::{Result, Session};
use mud_package::profile::{Kind, Profile};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};

pub const FOLDER: &str = "exported-packages";
/// The JSON part of a request.
pub const MAX_SPEC: usize = 1024 * 1024;
const MAX_FIELD: usize = 200;
const MAX_DESCRIPTION: usize = 64 * 1024;

const SECTIONS: [(&str, Kind); 6] = [
    ("triggers", Kind::Trigger),
    ("timers", Kind::Timer),
    ("aliases", Kind::Alias),
    ("scripts", Kind::Script),
    ("keys", Kind::Key),
    ("buttons", Kind::Action),
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    /// The rules as the player reviewed them.
    revision: String,
    #[serde(default)]
    replace: bool,
    name: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    author: String,
    #[serde(default)]
    description: String,
    rules: BTreeMap<String, BTreeSet<usize>>,
    icon: Option<Part>,
    #[serde(default)]
    files: Vec<Part>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Part {
    name: String,
    size: usize,
}

pub struct Request {
    spec: Spec,
    icon: Option<(String, Vec<u8>)>,
    files: Vec<(String, Vec<u8>)>,
}

impl Request {
    /// Four length bytes, the JSON, the icon, then each file.
    pub fn read(body: &[u8]) -> Result<Self> {
        let bad = "The package request is damaged.";
        let (len, rest) = body.split_first_chunk::<4>().ok_or(bad)?;
        let len = u32::from_le_bytes(*len) as usize;
        if len > MAX_SPEC {
            return Err("The package details are too long.".into());
        }
        let (spec, mut rest) = rest.split_at_checked(len).ok_or(bad)?;
        let spec: Spec = serde_json::from_slice(spec)?;
        let mut take = |part: &Part| -> Result<(String, Vec<u8>)> {
            let (bytes, tail) = rest.split_at_checked(part.size).ok_or(bad)?;
            rest = tail;
            Ok((part.name.clone(), bytes.to_vec()))
        };
        let icon = spec.icon.as_ref().map(&mut take).transpose()?;
        let files = spec.files.iter().map(&mut take).collect::<Result<_>>()?;
        if !rest.is_empty() {
            return Err(bad.into());
        }
        Ok(Self { spec, icon, files })
    }
}

/// Files that hold logins, settings, logs or known servers.
fn private_file(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let ends = |list: &[&str]| list.iter().any(|end| name.ends_with(end));
    name.starts_with("known_hosts")
        || name.starts_with("mist-")
        || name.starts_with(".env")
        || name.starts_with("id_") && !name.contains('.')
        || matches!(
            name.as_str(),
            "history.json" | "login" | "login.json" | "password" | "credentials" | "credentials.json" | "url" | "port"
        )
        || ends(&[".log", ".pem", ".key", ".ppk", ".pfx", ".p12", ".kdbx"])
}

fn check_file(name: &str) -> Result<()> {
    let lower = name.to_ascii_lowercase();
    if !valid_name(name) || name.starts_with('.') {
        return Err(format!("“{name}” cannot be used as a file name in a package.").into());
    }
    if private_file(name) {
        return Err(format!("“{name}” looks like a private file (login, settings, key or log). Leave it out.").into());
    }
    // Both clients would run every rule in a second XML file.
    if lower == "config.lua" || lower.ends_with(".xml") || lower.ends_with(".trigger") {
        return Err(format!("“{name}” has a name the package itself needs. Rename the file or leave it out.").into());
    }
    Ok(())
}

/// A Lua string for config.lua, in the form Mudlet itself writes when possible.
fn quoted(value: &str) -> String {
    if !value.contains("]]") && !value.contains("[[") && !value.ends_with(']') && !value.starts_with('\n') {
        return format!("[[{value}]]");
    }
    let mut out = String::from("\"");
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn clean(value: &str, what: &str, limit: usize, lines: bool) -> Result<String> {
    let value = value.replace("\r\n", "\n");
    let value = value.trim();
    if value.len() > limit {
        return Err(format!("The {what} is too long.").into());
    }
    if value
        .chars()
        .any(|c| c.is_control() && !(lines && matches!(c, '\n' | '\t')))
    {
        return Err(format!("The {what} contains characters that cannot be saved.").into());
    }
    Ok(value.to_owned())
}

/// The chosen entries, with parents renumbered to match.
fn pick(all: &[Value], chosen: &BTreeSet<usize>) -> Result<Vec<Value>> {
    let order: BTreeMap<usize, usize> = chosen.iter().enumerate().map(|(new, old)| (*old, new)).collect();
    chosen
        .iter()
        .map(|index| {
            let mut entry = all.get(*index).ok_or("A chosen rule no longer exists.")?.clone();
            if let Some(parent) = entry["parent"].as_u64() {
                let parent = order
                    .get(&(parent as usize))
                    .ok_or("A chosen rule is inside a group that was not chosen.")?;
                entry["parent"] = json!(parent);
            }
            Ok(entry)
        })
        .collect()
}

fn build(request: &Request, data: &Value) -> Result<(String, Vec<u8>, Vec<String>)> {
    let spec = &request.spec;
    let name = clean(&spec.name, "package name", 100, false)?;
    if !valid_name(&name) || name.starts_with('.') {
        return Err("Choose a package name without / \\ : * ? \" < > |, and without a dot at the start or end.".into());
    }
    let mut profile = Profile::default();
    let mut count = 0;
    let mut notes = Vec::new();
    let mut off = false;
    if spec
        .rules
        .keys()
        .any(|key| !SECTIONS.iter().any(|(name, _)| name == key))
    {
        return Err("The package request is damaged.".into());
    }
    for (key, kind) in SECTIONS {
        let Some(chosen) = spec.rules.get(key).filter(|c| !c.is_empty()) else {
            continue;
        };
        let entries = pick(
            data[key].as_array().ok_or("The profile's rules are unavailable.")?,
            chosen,
        )?;
        if kind == Kind::Timer {
            for timer in entries.iter().filter(|t| t["data"].is_object()) {
                notes.push(format!(
                    "The timer “{}” runs once or at a set time. Mudlet has no such timer, so it is saved switched off.",
                    timer["name"].as_str().unwrap_or_default()
                ));
            }
        }
        off |= entries.iter().any(|entry| entry["enabled"] == false);
        count += entries.len();
        profile.items.insert(kind, crate::profile_save::rules(kind, &entries)?);
    }
    if count == 0 && request.files.is_empty() {
        return Err("Choose at least one rule or file.".into());
    }

    let mut config = format!("mpackage = {}\n", quoted(&name));
    let mut parts: Vec<(String, &[u8])> = Vec::new();
    if let Some((icon, bytes)) = &request.icon {
        check_file(icon)?;
        let image = [".png", ".jpg", ".jpeg", ".gif", ".svg", ".webp", ".ico", ".bmp"];
        if !image.iter().any(|end| icon.to_ascii_lowercase().ends_with(end)) {
            return Err("The icon must be an image file.".into());
        }
        parts.push((format!(".mudlet/Icon/{icon}"), bytes));
    }
    for (key, value) in [
        ("author", clean(&spec.author, "author", MAX_FIELD, false)?),
        (
            "icon",
            request.icon.as_ref().map(|(name, _)| name.clone()).unwrap_or_default(),
        ),
        ("title", clean(&spec.title, "title", MAX_FIELD, false)?),
        (
            "description",
            clean(&spec.description, "description", MAX_DESCRIPTION, true)?,
        ),
        ("version", clean(&spec.version, "version", MAX_FIELD, false)?),
    ] {
        config.push_str(&format!("{key} = {}\n", quoted(&value)));
    }
    let created = jiff::Timestamp::now().strftime("%Y-%m-%dT%H:%M:%SZ");
    config.push_str(&format!("created = \"{created}\"\n"));

    let mut seen = HashSet::new();
    for (file, bytes) in &request.files {
        check_file(file)?;
        if !seen.insert(file.to_lowercase()) {
            return Err(format!("Two files are named “{file}”.").into());
        }
        parts.push((file.clone(), bytes));
    }

    let xml = profile.xml()?;
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    let xml_name = format!("{name}.xml");
    let own = [("config.lua", config.as_bytes()), (xml_name.as_str(), xml.as_bytes())];
    for (path, bytes) in own.into_iter().chain(parts.iter().map(|(p, b)| (p.as_str(), *b))) {
        zip.start_file(path, options)?;
        zip.write_all(bytes)?;
    }
    let bytes = zip.finish()?.into_inner();
    // Never hand out a file this client would itself refuse.
    let made = mud_package::Package::from_bytes(&bytes).map_err(|e| format!("This package cannot be saved: {e}"))?;
    if made.name != name {
        return Err("This package name cannot be saved.".into());
    }
    if off {
        notes.push(
            "Some of these rules are switched off. Mudlet installs them switched off; M*st leaves them out.".into(),
        );
    }
    notes.extend(made.skipped);
    Ok((name, bytes, notes))
}

fn write(home: &Path, name: &str, bytes: &[u8], replace: bool) -> Result<Option<PathBuf>> {
    let folder = home.join(FOLDER);
    match folder.symlink_metadata() {
        Ok(meta) if meta.is_dir() => (),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => std::fs::create_dir(&folder)?,
        _ => return Err(format!("“{FOLDER}” in the profile folder is not a folder.").into()),
    }
    let path = folder.join(format!("{name}.mpackage"));
    match path.symlink_metadata() {
        Ok(meta) if !meta.is_file() => return Err("Something that is not a file already has this name.".into()),
        Ok(_) if !replace => return Ok(None),
        _ => (),
    }
    let mut file = tempfile::NamedTempFile::new_in(&folder)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    if replace {
        file.persist(&path).map_err(|e| e.error)?;
    } else if let Err(e) = crate::storage::publish_new(file, &path) {
        if e.error.kind() == std::io::ErrorKind::AlreadyExists {
            return Ok(None);
        }
        return Err(e.error.into());
    }
    Ok(Some(path))
}

pub fn save(session: &Session, home: &Path, request: Request) -> Result<Value> {
    let (revision, data) = crate::edit_automation::rules(session)?;
    if revision != request.spec.revision {
        return Err("Your rules changed since you opened this window. Close it and start again.".into());
    }
    let (name, bytes, notes) = build(&request, &data)?;
    let Some(path) = write(home, &name, &bytes, request.spec.replace)? else {
        return Ok(json!({"exists": format!("{name}.mpackage")}));
    };
    use base64::Engine;
    Ok(json!({
        "path": path.to_string_lossy(),
        "file": format!("{name}.mpackage"),
        "notes": notes,
        "archive": base64::engine::general_purpose::STANDARD.encode(&bytes),
    }))
}

#[cfg(test)]
#[path = "package_export_tests.rs"]
mod tests;
