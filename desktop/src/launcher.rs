//! Launcher and optional tab hosts. Only local controls may invoke commands.
mod automation;
mod certificates;
mod console;
#[path = "../../crates/mud-core/src/map/label_png.rs"]
mod icons;
mod keygen;
#[path = "../../crates/mud-core/src/server_encodings.rs"]
mod labels;
mod link;
mod links;
mod listings;
mod logs;
mod look;
mod old_versions;
mod packages;
mod picker;
mod presets;
mod proxy;
mod pulse;
mod reader;
mod relay;
#[path = "../../crates/mud-client/src/shared_reader.rs"]
mod shared_reader;
#[path = "../../crates/mud-client/src/theme.rs"]
mod shared_theme;
mod sign_in;
mod snapshots;
mod start;
mod startup;
mod tab_gap;
mod tab_menu;
mod tab_model;
mod tab_panes;
mod tab_process;
mod tab_views;
mod tabs;
mod theme;
mod updates;
#[cfg(any(windows, test))]
#[path = "../../crates/mud-client/src/windows_profile.rs"]
mod windows_profile;

/// Describes a map file by running the client on it. The game is not involved.
#[tauri::command]
async fn inspect_map(
    state: State<'_, Launcher>,
    input: String,
    profile: String,
    query: String,
) -> Result<serde_json::Value> {
    let file = state.expand(&input)?;
    if !Path::new(&file).is_absolute()
        || file.len() > 4096
        || query.len() > 512
        || profile.len() > 512
        || [&file, &profile, &query]
            .iter()
            .any(|s| s.chars().any(char::is_control))
        || !Path::new(&file)
            .extension()
            .is_some_and(|ext| ["dat", "json", "xml"].iter().any(|kind| ext.eq_ignore_ascii_case(kind)))
    {
        return Err("Choose a DAT, JSON or XML map. Relative paths require portable mode.".into());
    }
    tauri::async_runtime::spawn_blocking(move || packages::run(vec!["--inspect-map".into(), file, profile, query]))
        .await
        .map_err(|e| e.to_string())?
}

/// Lists, reviews, pins or forgets the packages that a profile loads at its start.
#[tauri::command]
async fn startup_packages(
    state: State<'_, Launcher>,
    list: String,
    request: packages::Request,
) -> Result<serde_json::Value> {
    let args = packages::args(&state, &list, request)?;
    tauri::async_runtime::spawn_blocking(move || packages::run(args))
        .await
        .map_err(|e| e.to_string())?
}

/// Tells the page whether this system has a file dialog. Without one, paths are typed.
#[tauri::command]
fn has_picker() -> bool {
    cfg!(any(target_os = "linux", windows))
}

/// Opens the file dialog for one form field. None means the player cancelled.
#[tauri::command]
async fn pick_path(
    window: tauri::WebviewWindow,
    state: State<'_, Launcher>,
    field: picker::Field,
) -> Result<Option<String>> {
    #[cfg(any(target_os = "linux", windows))]
    {
        picker::choose(window, &state, field).await
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = (window, state, field);
        Err("Enter a path manually.".into())
    }
}

/// The server encodings a profile can choose.
#[tauri::command]
fn encodings() -> Vec<&'static str> {
    labels::SERVER_ENCODINGS.to_vec()
}

pub use link::is_link;
use serde::{Deserialize, Serialize};
pub use start::hold_game;
use std::{
    collections::BTreeMap,
    env,
    ffi::OsString,
    fs, io,
    io::{Read, Write},
    path::{Component, Path, PathBuf},
    process::Stdio,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex,
    },
};
use tauri::{webview::NewWindowResponse, Manager, State, WebviewUrl, WebviewWindowBuilder};

type Result<T> = std::result::Result<T, String>;
const LIMIT: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Transport {
    Tcp,
    Tls,
    Ssh,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Profile {
    name: String,
    host: String,
    port: u16,
    transport: Transport,
    user: String,
    subsystem: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    identity: String,
    reconnect: bool,
    map: String,
    room: Option<i32>,
    packages: String,
    assets: String,
    automation: String,
    #[serde(default)]
    history: String,
    #[serde(default)]
    character: String,
    #[serde(default)]
    encoding: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    transcript: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    timestamps: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    wrap_width: Option<u16>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    lua_compat: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    script: Option<startup::Script>,
    #[serde(default, skip_serializing_if = "sign_in::SignIn::is_typed")]
    sign_in: sign_in::SignIn,
    /// Where the browser signs in, for a game that is not built in.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    passkey_site: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    proxy: Option<proxy::Proxy>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    open_at_start: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CopySettings {
    name: String,
    user: String,
    map: bool,
    packages: bool,
}

impl Profile {
    fn duplicate(&self, settings: CopySettings) -> Self {
        // Allowlist fields so future credentials or personal settings never
        // silently become part of a new character's connection.
        let mut copy = Self {
            name: settings.name,
            host: self.host.clone(),
            port: self.port,
            transport: self.transport,
            user: String::new(),
            subsystem: String::new(),
            identity: String::new(),
            reconnect: self.reconnect,
            encoding: self.encoding.clone(),
            wrap_width: self.wrap_width,
            character: String::new(),
            transcript: String::new(),
            timestamps: false,
            lua_compat: false,
            script: None,
            sign_in: Default::default(),
            passkey_site: String::new(),
            // Without it the copy would connect directly.
            proxy: self.proxy.clone(),
            open_at_start: false,
            history: String::new(),
            automation: String::new(),
            map: String::new(),
            room: None,
            packages: String::new(),
            assets: String::new(),
        };
        if self.transport == Transport::Ssh {
            copy.user = settings.user;
        }
        if settings.map {
            copy.map.clone_from(&self.map);
            copy.room = self.room;
        }
        if settings.packages {
            copy.packages.clone_from(&self.packages);
            copy.assets.clone_from(&self.assets);
        }
        copy
    }

    // Keep connections.json readable by launchers predating these options.
    fn connection(&self) -> Self {
        let mut profile = self.clone();
        profile.identity.clear();
        profile.transcript.clear();
        profile.timestamps = false;
        profile.wrap_width = None;
        profile.lua_compat = false;
        profile.script = None;
        profile.sign_in = Default::default();
        profile.passkey_site.clear();
        profile.proxy = None;
        profile.open_at_start = false;
        profile
    }

    fn paths(&mut self) -> impl Iterator<Item = &mut String> {
        [
            &mut self.map,
            &mut self.packages,
            &mut self.assets,
            &mut self.automation,
            &mut self.history,
        ]
        .into_iter()
        .chain(self.script.as_mut().map(|script| &mut script.path))
    }

    fn live_args(&self, record: Option<&str>) -> Result<Vec<String>> {
        let mut args = self.args()?;
        args.extend(sign_in::live_args(self)?);
        if let Some(proxy) = &self.proxy {
            args.extend(proxy.args()?);
        }
        if let Some(path) = record {
            if !Path::new(path).is_absolute() || path.chars().any(char::is_control) || path.len() > 4096 {
                return Err("Use an absolute path for a new recording.".into());
            }
            picker::new_recording(Path::new(path))?;
            args.extend(["--record".into(), path.into()]);
        }
        Ok(args)
    }

    fn replay_args(&self, path: &str) -> Result<Vec<String>> {
        if !Path::new(path).is_absolute() || path.chars().any(char::is_control) {
            return Err("Use an absolute path to a Mudlet replay.".into());
        }
        // Keep profile resources. Never forward a gateway, credential option,
        // command history or retry setting into an offline replay.
        let mut offline = self.clone();
        offline.host = "replay.invalid".into();
        offline.port = 1;
        offline.transport = Transport::Tcp;
        offline.reconnect = false;
        offline.identity.clear();
        offline.history.clear();
        offline.transcript.clear();
        offline.timestamps = false;
        let mut args = offline.args()?;
        args[0] = "--replay".into();
        args[1] = path.into();
        Ok(args)
    }

    // Emit individual arguments, never a shell command. In particular a host
    // must not be interpreted as one of the CLI's maintenance subcommands.
    fn args(&self) -> Result<Vec<String>> {
        let clean = |value: &str| value.len() <= 4096 && !value.chars().any(char::is_control);
        #[cfg(windows)]
        if !windows_profile::valid(&self.name) {
            return Err("Choose a profile name valid for a Windows folder.".into());
        }
        if self.name.is_empty()
            || self.name.trim() != self.name
            || self.name.len() > 120
            || !clean(&self.name)
            || self.name.contains(['/', '\\', ':'])
            || matches!(self.name.as_str(), "." | "..")
            || self.name.starts_with("--")
        {
            return Err("Choose a profile name without path separators or surrounding spaces.".into());
        }
        if self.port == 0
            || self.host.is_empty()
            || self.host.len() > 255
            || !clean(&self.host)
            || self.host.starts_with('-')
            || self
                .host
                .contains(|c: char| c.is_whitespace() || "[]*!?,#|@/\\".contains(c))
            || (self.host.contains(':') && self.host.parse::<std::net::Ipv6Addr>().is_err())
        {
            return Err("Enter a host or unbracketed IP address and a port from 1 to 65535.".into());
        }
        let mut args = vec![
            self.host.clone(),
            self.port.to_string(),
            "--profile".into(),
            self.name.clone(),
        ];
        if !self.identity.is_empty()
            && (self.transport != Transport::Ssh
                || !clean(&self.identity)
                || !Path::new(&self.identity).is_absolute()
                || self.identity.to_ascii_lowercase().ends_with(".pub"))
        {
            return Err("Choose an absolute SSH private key path. The .pub file is for the server.".into());
        }
        match self.transport {
            Transport::Tcp => {}
            Transport::Tls => args.push("--tls".into()),
            Transport::Ssh => {
                if self.user.trim().is_empty()
                    || [&self.user, &self.subsystem]
                        .iter()
                        .any(|s| !clean(s) || s.starts_with("--"))
                {
                    return Err("Enter an SSH user and a valid optional subsystem.".into());
                }
                args.extend(["--ssh".into(), self.user.clone()]);
                if !self.identity.is_empty() {
                    args.extend(["--identity".into(), self.identity.clone()]);
                }
                if !self.subsystem.is_empty() {
                    args.extend(["--subsystem".into(), self.subsystem.clone()]);
                }
            }
        }
        match self.transcript.as_str() {
            "" if !self.timestamps => (),
            "text" | "html" => {
                args.extend(["--log".into(), self.transcript.clone()]);
                if self.timestamps {
                    args.push("--log-timestamps".into());
                }
            }
            _ => return Err("Choose a valid session log format.".into()),
        }
        if let Some(width) = self.wrap_width {
            if !(20..=500).contains(&width) {
                return Err("Enter a server wrap width from 20 to 500.".into());
            }
            args.extend(["--undo-server-wrap".into(), width.to_string()]);
        }
        if !self.encoding.is_empty() {
            let label = labels::canonical(&self.encoding).ok_or("Choose a supported game encoding.")?;
            args.extend(["--encoding".into(), label.into()]);
        }
        if !self.character.is_empty() {
            if !clean(&self.character) || self.character.len() > 256 || self.character.starts_with("--") {
                return Err("Enter a valid character name.".into());
            }
            args.extend(["--character".into(), self.character.clone()]);
        }
        if self.reconnect {
            args.push("--reconnect".into());
        }
        if !self.assets.is_empty() && self.packages.is_empty() {
            return Err("Choose a package or list before setting the asset directory.".into());
        }
        let package_flag = if Path::new(&self.packages)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("mpackage"))
        {
            "--package"
        } else {
            "--package-list"
        };
        for (flag, value) in [
            ("--map", &self.map),
            (package_flag, &self.packages),
            ("--asset-dir", &self.assets),
            ("--automation", &self.automation),
            ("--history", &self.history),
        ] {
            if !value.is_empty() {
                if !clean(value) || !Path::new(value).is_absolute() {
                    return Err(format!("Use an absolute path for {flag}."));
                }
                args.extend([flag.into(), value.clone()]);
            }
        }
        if let Some(room) = self.room {
            if room <= 0 || self.map.is_empty() {
                return Err("A starting room needs a map and a positive room ID.".into());
            }
            args.extend(["--room".into(), room.to_string()]);
        }
        Ok(args)
    }
}

// A concurrently spawned process can briefly inherit the open file before
// exec. Explicit unlock on every return avoids waiting for that copy to close.
struct ConnectionLock(fs::File);
impl Drop for ConnectionLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

struct Launcher {
    directory: PathBuf,
    portable: bool,
    sessions: Mutex<BTreeMap<String, Option<bool>>>,
    /// Counts the changes of `sessions`, and how many of them the page has read.
    changes: AtomicUsize,
    told: AtomicUsize,
    start: Mutex<Option<start::Start>>,
}

enum SaveMode<'a> {
    Edit,
    Duplicate(&'a Profile),
    Import,
}

fn same_profile(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        a.to_uppercase() == b.to_uppercase()
    } else {
        a == b
    }
}

impl Launcher {
    fn new(root: Option<PathBuf>) -> io::Result<Self> {
        let portable = root.is_some();
        let directory = match root {
            Some(path) if path.is_absolute() => path,
            Some(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "MUD_PORTABLE_DATA must be an absolute path",
                ))
            }
            None => env::home_dir()
                .ok_or_else(|| io::Error::other("no home directory"))?
                .join(".mud-client"),
        };
        Ok(Self {
            directory,
            portable,
            sessions: Mutex::default(),
            changes: AtomicUsize::default(),
            told: AtomicUsize::default(),
            start: Mutex::default(),
        })
    }

    // Resolve only at launch or validation. Relative resources must never
    // depend on the working directory of the shortcut that opened the app.
    fn expand(&self, value: &str) -> Result<String> {
        let path = Path::new(value);
        if !self.portable || value.is_empty() || path.is_absolute() {
            return Ok(value.to_owned());
        }
        if path
            .components()
            .any(|p| !matches!(p, Component::Normal(_) | Component::CurDir))
        {
            return Err("Use a path within portable data or an explicit absolute path.".into());
        }
        self.directory
            .join(path)
            .into_os_string()
            .into_string()
            .map_err(|_| "The portable file path must be valid UTF-8.".into())
    }

    fn expand_profile(&self, mut profile: Profile) -> Result<Profile> {
        if self.portable {
            for value in profile.paths() {
                *value = self.expand(value)?;
            }
        }
        Ok(profile)
    }

    fn launch_args(&self, mut profile: Profile, replay: Option<&str>, record: Option<&str>) -> Result<Vec<String>> {
        if let Some(path) = replay {
            profile.history.clear();
            self.expand_profile(profile)?.replay_args(&self.expand(path)?)
        } else {
            let recording = record.map(|path| self.expand(path)).transpose()?;
            self.expand_profile(profile)?.live_args(recording.as_deref())
        }
    }

    fn make_relative(&self, profile: &mut Profile) {
        for value in profile.paths() {
            if let Ok(relative) = Path::new(value).strip_prefix(&self.directory) {
                // Preserve explicit absolute paths that traverse outside the root.
                if !relative.components().any(|part| part == Component::ParentDir) {
                    *value = if relative.as_os_str().is_empty() {
                        ".".into()
                    } else {
                        relative.to_string_lossy().into_owned()
                    };
                }
            }
        }
    }

    fn read_records(&self, filename: &str) -> Result<Vec<Profile>> {
        let path = self.directory.join(filename);
        match path.symlink_metadata() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Ok(m) if m.is_file() && m.len() <= LIMIT as u64 => {}
            _ => return Err(format!("Expected a regular {filename} no larger than 1 MiB.")),
        }
        let mut data = Vec::new();
        fs::File::open(path)
            .and_then(|f| f.take(LIMIT as u64 + 1).read_to_end(&mut data))
            .map_err(|e| e.to_string())?;
        if data.len() > LIMIT {
            return Err("Connection file too large.".into());
        }
        serde_json::from_slice(&data).map_err(|e| format!("Could not read {filename} ({e})."))
    }

    fn read(&self) -> Result<Vec<Profile>> {
        let mut profiles = self.read_records("connections.json")?;
        let mut settings = self.settings("session-settings.json")?;
        let mut compat = self.settings("lua-compatibility.json")?;
        let mut identities = self.settings("ssh-identities.json")?;
        let mut sign_ins = self.settings("sign-in.json")?;
        let mut proxies = self.settings("proxies.json")?;
        // A damaged file only means that the player chooses the site again.
        let mut sites = self.settings("passkey-sites.json").unwrap_or_default();
        // A damaged list only means that nothing opens by itself.
        let mut opened = self.settings("open-at-start.json").unwrap_or_default();
        for profile in &mut profiles {
            // Only restore an option if the underlying connection still matches.
            *profile = profile.connection();
            if let Some(mut saved) = settings.remove(&profile.name) {
                if saved.connection() == *profile {
                    saved.lua_compat = false;
                    saved.script = None;
                    saved.identity.clear();
                    saved.sign_in = Default::default();
                    saved.passkey_site.clear();
                    saved.proxy = None;
                    saved.open_at_start = false;
                    *profile = saved;
                }
            }
            if let Some(saved) = identities.remove(&profile.name) {
                if profile.transport == Transport::Ssh && saved.connection() == profile.connection() {
                    profile.identity = saved.identity;
                }
            }
            if let Some(saved) = sign_ins.remove(&profile.name) {
                if saved.connection() == profile.connection() {
                    profile.sign_in = saved.sign_in;
                }
            }
            if let Some(saved) = sites.remove(&profile.name) {
                // An older launcher may have chosen another way to sign in since, or
                // another server. Its other edits do not matter to the site.
                let server = |p: &Profile| (p.host.clone(), p.port, p.transport, p.encoding.clone());
                if profile.sign_in.is_typed() && server(&saved) == server(profile) {
                    profile.sign_in = saved.sign_in;
                    profile.passkey_site = saved.passkey_site;
                }
            }
            // Matched by name alone. A game must not lose its proxy and then
            // connect directly because an older launcher changed its server.
            if let Some(saved) = proxies.remove(&profile.name) {
                profile.proxy = saved.proxy;
            }
            if let Some(saved) = opened.remove(&profile.name) {
                if saved.connection() == profile.connection() {
                    profile.open_at_start = saved.open_at_start;
                }
            }
            if let Some(saved) = compat.remove(&profile.name) {
                if saved.connection() == profile.connection() {
                    profile.lua_compat = saved.lua_compat;
                    profile.script = saved.script;
                }
            }
        }
        Ok(profiles)
    }

    /// Tells the page that a game started or ended.
    fn changed(&self) {
        self.changes.fetch_add(1, Ordering::SeqCst);
        pulse::ring();
    }

    /// Notes what became of a started profile.
    fn session(&self, name: String, state: Option<bool>) {
        let mut sessions = self.sessions.lock().unwrap();
        sessions.insert(name, state);
        self.changed();
    }

    fn settings(&self, filename: &str) -> Result<BTreeMap<String, Profile>> {
        let mut settings = BTreeMap::new();
        for entry in self.read_records(filename)? {
            if settings.insert(entry.name.clone(), entry).is_some() {
                return Err(format!("Duplicate profile in {filename}."));
            }
        }
        Ok(settings)
    }

    /// Games open as tabs unless their own preferences say otherwise. A missing
    /// or damaged file must not stop the game, which reports it itself.
    fn opens_in_tab(&self, name: &str) -> bool {
        self.profile_file(name, "display.json", MAX_DISPLAY_BYTES)
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
            .and_then(|display| display["interface"]["openInTab"].as_bool())
            .unwrap_or(true)
    }

    /// Reads a small regular file of a profile, never through a link.
    fn profile_file(&self, name: &str, file: &str, limit: u64) -> Option<Vec<u8>> {
        let profiles = self.directory.join("profiles");
        let home = profiles.join(name);
        if !profiles.symlink_metadata().ok()?.is_dir() || !home.symlink_metadata().ok()?.is_dir() {
            return None;
        }
        let path = home.join(file);
        let meta = path.symlink_metadata().ok()?;
        if !meta.is_file() || meta.len() > limit {
            return None;
        }
        let mut options = fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use rustix::fs::OFlags;
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32);
        }
        let file = options.open(path).ok()?;
        if !file.metadata().ok()?.is_file() {
            return None;
        }
        let mut bytes = Vec::new();
        file.take(limit + 1).read_to_end(&mut bytes).ok()?;
        (bytes.len() as u64 <= limit).then_some(bytes)
    }

    fn change(&self, old: Option<Profile>, new: Option<Profile>) -> Result<Vec<Profile>> {
        self.save(old, new, SaveMode::Edit)
    }

    fn duplicate(&self, source: Profile, settings: CopySettings) -> Result<Vec<Profile>> {
        let copy = source.duplicate(settings);
        self.save(None, Some(copy), SaveMode::Duplicate(&source))
    }

    fn save(&self, old: Option<Profile>, new: Option<Profile>, mode: SaveMode) -> Result<Vec<Profile>> {
        let removing = new.is_none();
        let names = old
            .as_ref()
            .zip(new.as_ref())
            .map(|(old, new)| (old.name.clone(), new.name.clone()));
        let forgotten = old.as_ref().filter(|_| removing).map(|old| old.name.clone());
        let result = self.persist_profiles(old, new, mode);
        // The change itself is saved, so this must not report that it failed.
        if result.is_ok() && names.is_some_and(|(old, new)| self.look_renamed(&old, &new).is_err()) {
            crate::debug("Could not move the picture and colour of a renamed connection");
        }
        if let Some(name) = forgotten.filter(|_| result.is_ok()) {
            // Most forgotten connections have no folder.
            let _ = self.look_forgotten(&name);
        }
        crate::debug(match (removing, result.is_ok()) {
            (false, true) => "Connection saved",
            (false, false) => "Could not save connection",
            (true, true) => "Connection forgotten",
            (true, false) => "Could not forget connection",
        });
        result
    }

    fn persist_profiles(&self, old: Option<Profile>, mut new: Option<Profile>, mode: SaveMode) -> Result<Vec<Profile>> {
        if let Some(p) = &mut new {
            self.expand_profile(p.clone())?.args()?;
            sign_in::live_args(p)?;
            sign_in::settle_site(p)?;
            if let Some(proxy) = &p.proxy {
                proxy.args()?;
            }
            if let Some(script) = &p.script {
                script.verify(self)?;
            }
        }
        fs::create_dir_all(&self.directory).map_err(|e| e.to_string())?;
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.directory.join("connections.lock"))
            .map_err(|e| e.to_string())?;
        lock.try_lock()
            .map_err(|_| "Another launcher is updating profiles. Try again.")?;
        let _guard = ConnectionLock(lock);
        let mut profiles = self.read()?;
        if let Some(before) = old {
            let idx = profiles
                .iter()
                .position(|p| *p == before)
                .ok_or("The saved profile changed. Reload the list first.")?;
            profiles.remove(idx);
        }
        if let Some(p) = new {
            if profiles.iter().any(|v| same_profile(&v.name, &p.name)) {
                return Err("This profile already exists. Select it to edit it.".into());
            }
            if !matches!(mode, SaveMode::Edit) {
                if matches!(mode, SaveMode::Duplicate(source) if !profiles.contains(source)) {
                    return Err("The source profile changed. Reload the list first.".into());
                }
                // A forgotten connection can still have Lua, logs and host keys.
                // Every session makes the folder, so an empty one holds nothing.
                let folder = self.directory.join("profiles").join(&p.name);
                match folder.symlink_metadata() {
                    Ok(m) if m.is_dir() && fs::read_dir(&folder).map_err(|e| e.to_string())?.next().is_none() => (),
                    Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                    Err(e) => return Err(e.to_string()),
                    Ok(_) => return Err("This name already has profile data. Choose a new name.".into()),
                }
            }
            profiles.push(p);
        }
        if self.portable {
            for profile in &mut profiles {
                self.make_relative(profile);
            }
        }
        profiles.sort_by_key(|v| v.name.to_lowercase());
        let mut connections = Vec::new();
        let mut settings = Vec::new();
        // Release 8 rejects unknown fields in both older files. Keep the
        // compatibility preference separate so a portable rollback still opens.
        let mut compat = Vec::new();
        // Older launchers reject new fields even in the settings sidecars.
        let mut identities = Vec::new();
        let mut sign_ins = Vec::new();
        let mut sites = Vec::new();
        let mut proxies = Vec::new();
        let mut opened = Vec::new();
        for profile in &profiles {
            let plain = profile.connection();
            if profile.lua_compat || profile.script.is_some() {
                compat.push(Profile {
                    lua_compat: profile.lua_compat,
                    script: profile.script.clone(),
                    ..plain.clone()
                });
            }
            if !profile.identity.is_empty() {
                identities.push(Profile {
                    identity: profile.identity.clone(),
                    ..plain.clone()
                });
            }
            // Older launchers know the browser sign-in only for one game. They show this one as typed.
            if !profile.passkey_site.is_empty() {
                sites.push(Profile {
                    sign_in: profile.sign_in,
                    passkey_site: profile.passkey_site.clone(),
                    ..plain.clone()
                });
            } else if !profile.sign_in.is_typed() {
                sign_ins.push(Profile {
                    sign_in: profile.sign_in,
                    ..plain.clone()
                });
            }
            if profile.proxy.is_some() {
                proxies.push(Profile {
                    proxy: profile.proxy.clone(),
                    ..plain.clone()
                });
            }
            if profile.open_at_start {
                opened.push(Profile {
                    open_at_start: true,
                    ..plain.clone()
                });
            }
            let session = Profile {
                identity: String::new(),
                lua_compat: false,
                script: None,
                sign_in: Default::default(),
                passkey_site: String::new(),
                proxy: None,
                open_at_start: false,
                ..profile.clone()
            };
            if plain != session {
                settings.push(session);
            }
            connections.push(plain);
        }
        let stage = |data: Vec<u8>| -> Result<tempfile::NamedTempFile> {
            if data.len() > LIMIT {
                return Err("Connection list or session settings exceed 1 MiB.".into());
            }
            let mut temp = tempfile::NamedTempFile::new_in(&self.directory).map_err(|e| e.to_string())?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                temp.as_file()
                    .set_permissions(fs::Permissions::from_mode(0o600))
                    .map_err(|e| e.to_string())?;
            }
            temp.write_all(&data)
                .and_then(|_| temp.as_file().sync_all())
                .map_err(|e| e.to_string())?;
            Ok(temp)
        };
        let connections = stage(serde_json::to_vec_pretty(&connections).map_err(|e| e.to_string())?)?;
        let mut staged = Vec::new();
        for (filename, records) in [
            ("session-settings.json", settings),
            ("lua-compatibility.json", compat),
            ("ssh-identities.json", identities),
            ("sign-in.json", sign_ins),
            ("passkey-sites.json", sites),
            ("proxies.json", proxies),
            ("open-at-start.json", opened),
        ] {
            let path = self.directory.join(filename);
            if !records.is_empty() || path.try_exists().map_err(|e| e.to_string())? {
                staged.push((stage(serde_json::to_vec(&records).map_err(|e| e.to_string())?)?, path));
            }
        }
        for (temp, path) in staged {
            temp.persist(path).map_err(|e| e.to_string())?;
        }
        connections
            .persist(self.directory.join("connections.json"))
            .map_err(|e| e.to_string())?;
        // Use the same loader as a new launcher, while still holding the
        // write lock. Verify both the connection and its matching sidecars.
        let stored = self.read()?;
        if stored != profiles {
            return Err("The saved profiles did not match the changes. Reload the list and try again.".into());
        }
        Ok(stored)
    }
}

/// Checks, installs or rolls back portable releases. See `updates::perform`.
#[tauri::command]
async fn portable_updates(state: State<'_, Launcher>, action: updates::Action) -> Result<updates::View> {
    updates::perform(&state, action).await
}

/// The data folder in portable mode, else None. Relative paths in a profile start there.
#[tauri::command]
fn portable_data(state: State<Launcher>) -> Option<String> {
    state.portable.then(|| state.directory.display().to_string())
}

#[tauri::command]
fn profiles(state: State<Launcher>) -> Result<Vec<Profile>> {
    state.read()
}

/// Adds a profile (no `old`), changes it, or deletes it (no `new`). The saved login follows the change.
#[tauri::command(async)] // A Linux keyring may ask the player for its password.
fn update_profile(state: State<Launcher>, old: Option<Profile>, new: Option<Profile>) -> Result<Vec<Profile>> {
    let saved = state.change(old.clone(), new.clone())?;
    if let Some(old) = old {
        // Both, also when the first fails.
        sign_in::profile_changed(&old, new.as_ref()).and(proxy::profile_changed(&old, new.as_ref()))?;
    }
    Ok(saved)
}

#[tauri::command]
fn duplicate_profile(state: State<Launcher>, source: Profile, settings: CopySettings) -> Result<Vec<Profile>> {
    state.duplicate(source, settings)
}

/// Polled by the page for profiles that a script wants opened and for SSH questions.
#[tauri::command]
fn requested_profile(available: bool) -> relay::Requests {
    relay::request(available)
}

/// The state of each started profile: None while it runs, then whether it ended well.
#[tauri::command]
fn sessions(state: State<Launcher>) -> BTreeMap<String, Option<bool>> {
    let sessions = state.sessions.lock().unwrap();
    state.told.store(state.changes.load(Ordering::SeqCst), Ordering::SeqCst);
    sessions.clone()
}

const MAX_DISPLAY_BYTES: u64 = 1024 * 1024;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LaunchArgs {
    profile: Profile,
    replay: Option<String>,
    record: Option<String>,
    snapshot: Option<snapshots::Selection>,
    safe: Option<bool>,
    pick_browser: Option<bool>,
}

/// Starts a profile in a window or a tab. A profile that is already running is refused.
#[tauri::command]
async fn connect(app: tauri::AppHandle, state: State<'_, Launcher>, request: tauri::ipc::Request<'_>) -> Result<()> {
    // Read the existing flat launcher payload, including the optional pickBrowser flag.
    let tauri::ipc::InvokeBody::Json(body) = request.body() else {
        return Err("Expected a JSON launch request".into());
    };
    let args = LaunchArgs::deserialize(body).map_err(|e| e.to_string())?;
    crate::debug(if args.replay.is_some() {
        "Opening replay"
    } else {
        "Opening connection"
    });
    let result = launch_session(app, state, args);
    if result.is_err() {
        crate::debug("Session launch failed");
    }
    result
}

fn launch_session(app: tauri::AppHandle, state: State<Launcher>, args: LaunchArgs) -> Result<()> {
    let LaunchArgs {
        mut profile,
        replay,
        record,
        snapshot,
        safe,
        pick_browser,
    } = args;
    let name = profile.name.clone();
    // Host keys, passphrases and certificates are questions for this window.
    let asks = profile.transport != Transport::Tcp;
    let grouped = replay.is_none() && state.opens_in_tab(&name);
    let browser = profile.sign_in == sign_in::SignIn::Browser && replay.is_none();
    let exe = if grouped {
        crate::client_path()
    } else {
        env::current_exe()
    };
    let mut cmd = crate::background_command(exe.map_err(|e| e.to_string())?);
    state.send_theme(&mut cmd);
    state.send_reader(&mut cmd);
    // Preserve the external debug pipe across the second desktop process.
    cmd.stderr(Stdio::inherit());
    let safe = safe.unwrap_or(false);
    if safe {
        if replay.is_some() || snapshot.is_some() {
            return Err("Safe start opens a game, not a replay or a snapshot.".into());
        }
        // Nothing reads it then, so a changed or missing one must not stop the repair.
        profile.script = None;
    }
    snapshots::configure(
        &state,
        &mut cmd,
        profile,
        replay.as_deref(),
        record.as_deref(),
        snapshot,
    )?;
    if safe {
        cmd.arg("--safe-start");
    }
    cmd.env_remove("MUD_PICK_PASSKEY_BROWSER");
    if cfg!(windows) && browser && pick_browser.unwrap_or(false) {
        cmd.env("MUD_PICK_PASSKEY_BROWSER", "1");
    }
    let mut active = state.sessions.lock().unwrap();
    if active
        .iter()
        .any(|(open, status)| status.is_none() && same_profile(open, &name))
    {
        return Err("This profile is already open.".into());
    }
    if !grouped && replay.is_none() {
        start::mark_running(&state.directory, &name, &mut cmd);
    }
    if grouped {
        cmd.arg("--web");
        active.insert(name.clone(), None);
        state.changed();
        drop(active);
        if let Err(e) = tabs::start(app, cmd, name.clone(), asks) {
            state.session(name, Some(false));
            return Err(e);
        }
        return Ok(());
    }
    let (mut child, key) = if replay.is_none() {
        let (child, key) = relay::spawn(cmd, name.clone(), asks).map_err(|e| e.to_string())?;
        (child, Some(key))
    } else {
        (
            cmd.env_remove("MUD_PROFILE_PIPE")
                .stdin(Stdio::null())
                .spawn()
                .map_err(|e| e.to_string())?,
            None,
        )
    };
    crate::debug("Session process started");
    active.insert(name.clone(), None);
    state.changed();
    std::thread::spawn(move || {
        let ok = child.wait().is_ok_and(|s| s.success());
        crate::debug(if ok {
            "Session closed"
        } else {
            "Session exited with an error"
        });
        if let Some(key) = key {
            relay::detach(&name, &key);
        }
        app.state::<Launcher>().session(name, Some(ok));
    });
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum CommandTarget {
    Launcher,
    Strip,
    Reject,
}

fn command_target(label: &str, command: &str) -> CommandTarget {
    match label {
        "launcher" => CommandTarget::Launcher,
        _ if label.starts_with("strip-") && matches!(command, "profile_tabs" | "theme") => CommandTarget::Strip,
        _ => CommandTarget::Reject,
    }
}

fn route(handler: impl Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool, invoke: tauri::ipc::Invoke<tauri::Wry>) -> bool {
    handler(invoke)
}

/// Runs the connection manager until its windows close, and returns the exit code.
/// `args` is empty on a normal start and holds the link when a web site started the app.
pub fn run(args: &[OsString]) -> io::Result<i32> {
    crate::debug("Starting connection manager");
    let launcher = Launcher::new(env::var_os("MUD_PORTABLE_DATA").map(PathBuf::from))?;
    // Held until this process ends.
    let first = start::prepare(&launcher, args, env::var("MUD_MCP_PROFILE").ok());
    let data = crate::webview_directory(launcher.portable.then_some(launcher.directory.as_path()), "launcher")?;
    let context = tauri::generate_context!();
    let app = tauri::Builder::default()
        .plugin(crate::text_menu::plugin())
        .manage(launcher)
        .manage(tabs::Tabs::default())
        .manage(updates::Restart::default())
        .manage(tab_views::Shown::default())
        .on_menu_event(|app, event| tab_menu::chosen(app, &event))
        .invoke_handler(move |invoke| {
            let label = invoke.message.webview_ref().label();
            match command_target(label, invoke.message.command()) {
                CommandTarget::Strip => {
                    return route(tauri::generate_handler![tabs::profile_tabs, theme::theme], invoke)
                }
                CommandTarget::Reject => {
                    invoke.resolver.reject("Unavailable in a game view");
                    return true;
                }
                CommandTarget::Launcher => {}
            }
            route(
                tauri::generate_handler![
                    encodings,
                    has_picker,
                    pick_path,
                    keygen::generate_ssh_key,
                    sign_in::saved_login,
                    sign_in::save_login,
                    sign_in::forget_login,
                    sign_in::profile_opened,
                    proxy::saved_proxy_login,
                    proxy::save_proxy_login,
                    certificates::trusted_certificate,
                    certificates::forget_certificate,
                    relay::answer_ssh,
                    startup_packages,
                    inspect_map,
                    snapshots::recent_snapshots,
                    snapshots::review_snapshot,
                    startup::review_script,
                    automation::check_automation_lua,
                    automation::read_automation,
                    automation::save_automation,
                    portable_data,
                    portable_updates,
                    updates::restart,
                    old_versions::old_versions,
                    profiles,
                    look::profile_icon,
                    look::profile_colour,
                    look::profile_background,
                    look::set_profile_icon,
                    look::set_profile_colour,
                    look::set_profile_background,
                    update_profile,
                    duplicate_profile,
                    logs::transcripts,
                    logs::transcript_page,
                    presets::review_preset,
                    presets::import_preset,
                    presets::export_preset,
                    connect,
                    sessions,
                    requested_profile,
                    theme::theme,
                    theme::set_theme,
                    reader::reader,
                    reader::set_reader,
                    start::started,
                    links::telnet_links,
                    listings::listed_games,
                    listings::listed_badge,
                    listings::open_listing_site,
                    listings::open_muindex,
                    console::debug_console
                ],
                invoke,
            )
        })
        .setup(move |app| {
            let mut builder = WebviewWindowBuilder::new(app, "launcher", WebviewUrl::App("index.html".into()));
            if let Some(data) = data {
                builder = builder.data_directory(data);
            }
            let window = builder
                .visible(false)
                // Reload, print and search of the browser have no place in an app window.
                .browser_accelerator_keys(false)
                .title(format!("{} · Connections", crate::title_name()))
                .inner_size(880., 710.)
                .on_new_window(|_, _| NewWindowResponse::Deny)
                .on_navigation(|url| {
                    matches!(
                        (url.scheme(), url.host_str()),
                        ("tauri", Some("localhost")) | ("http" | "https", Some("tauri.localhost"))
                    ) && matches!(url.path(), "/" | "/index.html")
                        && url.port().is_none()
                })
                .build()?;
            crate::show_fitted(&window, (420., 540.))?;
            let manager = window.clone();
            window.on_window_event(move |event| {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    if manager.state::<tabs::Tabs>().count.load(Ordering::SeqCst) > 0 {
                        api.prevent_close();
                        let _ = manager.hide();
                    }
                }
            });
            pulse::start(app.handle().clone());
            crate::debug("Connection manager ready");
            Ok(())
        })
        .build(context)
        .map_err(io::Error::other)?;
    let handle = app.handle().clone();
    let code = app.run_return(|_, _| {});
    drop(first);
    handle.state::<updates::Restart>().run()?;
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_views_cannot_invoke_launcher_or_tab_commands() {
        for command in [
            "encodings",
            "has_picker",
            "pick_path",
            "generate_ssh_key",
            "saved_login",
            "save_login",
            "forget_login",
            "profile_opened",
            "saved_proxy_login",
            "save_proxy_login",
            "trusted_certificate",
            "forget_certificate",
            "answer_ssh",
            "startup_packages",
            "inspect_map",
            "recent_snapshots",
            "review_snapshot",
            "review_script",
            "check_automation_lua",
            "read_automation",
            "save_automation",
            "portable_data",
            "portable_updates",
            "restart",
            "old_versions",
            "profiles",
            "profile_icon",
            "profile_colour",
            "set_profile_icon",
            "set_profile_colour",
            "profile_background",
            "set_profile_background",
            "update_profile",
            "duplicate_profile",
            "transcripts",
            "transcript_page",
            "review_preset",
            "import_preset",
            "export_preset",
            "connect",
            "sessions",
            "requested_profile",
            "started",
            "telnet_links",
            "debug_console",
        ] {
            assert_eq!(command_target("game-1", command), CommandTarget::Reject, "{command}");
            assert_eq!(command_target("strip-1", command), CommandTarget::Reject, "{command}");
            assert_eq!(command_target("launcher", command), CommandTarget::Launcher);
        }
        assert_eq!(command_target("game-1", "profile_tabs"), CommandTarget::Reject);
        assert_eq!(command_target("own:game-1:0", "profile_tabs"), CommandTarget::Reject);
        assert_eq!(command_target("strip-1", "profile_tabs"), CommandTarget::Strip);
        assert_eq!(command_target("strip-1", "theme"), CommandTarget::Strip);
        assert_eq!(command_target("strip-1", "set_theme"), CommandTarget::Reject);
    }

    #[test]
    fn profiles_open_in_tabs_unless_their_preferences_say_no() {
        let tmp = tempfile::tempdir().unwrap();
        let launcher = Launcher::new(Some(tmp.path().to_owned())).unwrap();
        assert!(launcher.opens_in_tab("Harbour"));
        let home = launcher.directory.join("profiles").join("Harbour");
        fs::create_dir_all(&home).unwrap();
        assert!(launcher.opens_in_tab("Harbour"));
        let path = home.join("display.json");
        for (text, tab) in [
            (r#"{"interface":{"openInTab":false},"font":14}"#, false),
            (r#"{"interface":{"openInTab":true}}"#, true),
            (r#"{"interface":{}}"#, true),
            (r#"{"interface":{"openInTab":0}}"#, true),
            ("[]", true),
            ("{", true),
        ] {
            fs::write(&path, text).unwrap();
            assert_eq!(launcher.opens_in_tab("Harbour"), tab, "{text}");
        }
        let off = r#"{"interface":{"openInTab":false}}"#;
        fs::write(&path, format!("{off}{}", " ".repeat(MAX_DISPLAY_BYTES as usize))).unwrap();
        assert!(launcher.opens_in_tab("Harbour"), "too large");
        fs::remove_file(&path).unwrap();
        #[cfg(unix)]
        {
            fs::write(home.join("other.json"), off).unwrap();
            std::os::unix::fs::symlink("other.json", &path).unwrap();
            assert!(launcher.opens_in_tab("Harbour"), "a link");
        }
    }

    #[test]
    fn launch_args_keep_flat_camel_case_fields() {
        let body = serde_json::json!({"profile":example(), "pickBrowser":true, "safe":true});
        let args = LaunchArgs::deserialize(&body).unwrap();
        assert_eq!(args.pick_browser, Some(true));
        assert_eq!(args.safe, Some(true));
        assert!(args.replay.is_none());
        assert!(LaunchArgs::deserialize(&serde_json::json!({"profile":example(), "safe":1})).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn windows_prevents_profile_aliases() {
        let tmp = tempfile::tempdir().unwrap();
        let launcher = Launcher::new(Some(tmp.path().to_owned())).unwrap();
        let mut p = example();
        launcher.change(None, Some(p.clone())).unwrap();
        p.name.make_ascii_uppercase();
        assert!(launcher.change(None, Some(p.clone())).is_err());
        p.name = "NUL.dat".into();
        assert!(p.args().is_err());
        assert!(launcher.expand(r"C:relative.dat").is_err());
        assert!(launcher.expand(r"\rooted.dat").is_err());
        assert!(launcher.expand(r"..\escape.dat").is_err());
    }

    pub(super) fn example() -> Profile {
        Profile {
            name: "My captain".into(),
            host: "game.example".into(),
            port: 443,
            transport: Transport::Tls,
            user: String::new(),
            subsystem: String::new(),
            identity: String::new(),
            reconnect: true,
            map: "".into(),
            room: None,
            packages: "".into(),
            assets: "".into(),
            automation: "".into(),
            character: String::new(),
            history: String::new(),
            encoding: String::new(),
            transcript: String::new(),
            timestamps: false,
            lua_compat: false,
            script: None,
            sign_in: Default::default(),
            passkey_site: String::new(),
            proxy: None,
            open_at_start: false,
            wrap_width: None,
        }
    }
    pub(super) fn copy_settings(name: &str) -> CopySettings {
        CopySettings {
            name: name.into(),
            user: "new-user".into(),
            map: false,
            packages: false,
        }
    }

    #[test]
    fn duplicate_keeps_only_server_settings_unless_paths_are_selected() {
        let tmp = tempfile::tempdir().unwrap();
        let launcher = Launcher::new(Some(tmp.path().to_owned())).unwrap();
        let mut source = example();
        source.character = "Alice".into();
        source.history = "history.json".into();
        source.automation = "automation.json".into();
        source.map = "maps/coast.dat".into();
        source.room = Some(42);
        source.packages = "packages.json".into();
        source.assets = "assets".into();
        source.encoding = "UTF-8".into();
        source.transcript = "html".into();
        source.timestamps = true;
        source.lua_compat = true;
        source.wrap_width = Some(80);
        launcher.change(None, Some(source.clone())).unwrap();
        let mut expected = example();
        expected.name = "Bob".into();
        expected.encoding = source.encoding.clone();
        expected.wrap_width = source.wrap_width;
        launcher.duplicate(source.clone(), copy_settings("Bob")).unwrap();
        assert_eq!(launcher.read().unwrap(), [expected.clone(), source.clone()]);

        let mut settings = copy_settings("Carol");
        settings.map = true;
        settings.packages = true;
        let mut shared = expected.clone();
        shared.name = settings.name.clone();
        shared.map = source.map.clone();
        shared.room = source.room;
        shared.packages = source.packages.clone();
        shared.assets = source.assets.clone();
        launcher.duplicate(source.clone(), settings).unwrap();
        assert_eq!(launcher.read().unwrap(), [expected, shared, source]);
    }

    #[test]
    fn duplicate_checks_source_and_destination_inside_save_lock() {
        let tmp = tempfile::tempdir().unwrap();
        let launcher = Launcher::new(Some(tmp.path().to_owned())).unwrap();
        let mut source = example();
        source.transport = Transport::Ssh;
        source.user = "original".into();
        source.subsystem = "game".into();
        source.identity = tmp.path().join("test key").display().to_string();
        launcher.change(None, Some(source.clone())).unwrap();
        fs::create_dir_all(tmp.path().join("profiles").join("Forgotten")).unwrap();
        fs::write(tmp.path().join("profiles/Forgotten/notes.lua"), "").unwrap();
        fs::create_dir_all(tmp.path().join("profiles").join("New")).unwrap();
        for name in ["My captain", "Forgotten", "../escape"] {
            assert!(launcher.duplicate(source.clone(), copy_settings(name)).is_err());
        }
        let mut stale = source.clone();
        stale.host = "other.example".into();
        assert!(launcher.duplicate(stale, copy_settings("New")).is_err());
        let mut settings = copy_settings("New");
        settings.user.clear();
        assert!(launcher.duplicate(source.clone(), settings).is_err());
        assert_eq!(launcher.read().unwrap(), [source.clone()]);
        let profiles = launcher.duplicate(source, copy_settings("New")).unwrap();
        assert_eq!(profiles[1].user, "new-user");
        assert_eq!(profiles[1].subsystem, "");
        assert_eq!(profiles[1].identity, "");
    }

    #[test]
    fn session_settings_survive_reload_and_ignore_downgrade_edits() {
        let tmp = tempfile::tempdir().unwrap();
        let launcher = Launcher::new(Some(tmp.path().to_owned())).unwrap();
        let mut p = example();
        p.transcript = "html".into();
        p.timestamps = true;
        p.wrap_width = Some(90);
        p.lua_compat = true;
        launcher.change(None, Some(p.clone())).unwrap();
        let path = tmp.path().join("connections.json");
        let side = tmp.path().join("session-settings.json");
        assert!(!fs::read_to_string(&side).unwrap().contains("lua_compat"));
        let compat = tmp.path().join("lua-compatibility.json");
        assert_eq!(
            fs::read(&path).unwrap(),
            serde_json::to_vec_pretty(&[example()]).unwrap()
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&side).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let reopened = Launcher::new(Some(tmp.path().to_owned())).unwrap();
        assert_eq!(reopened.read().unwrap(), [p.clone()]);
        assert!(reopened.change(Some(example()), None).is_err());
        let mut edited = example();
        edited.host = "new.example".into();
        fs::write(&path, serde_json::to_vec(&[&edited]).unwrap()).unwrap();
        assert_eq!(reopened.read().unwrap(), [edited.clone()]);
        assert!(reopened.change(Some(p), None).is_err());
        reopened.change(Some(edited), Some(example())).unwrap();
        assert_eq!(reopened.read().unwrap(), [example()]);
        assert_eq!(fs::read(&side).unwrap(), b"[]");
        assert_eq!(fs::read(&compat).unwrap(), b"[]");
    }

    #[test]
    fn compatibility_is_independent_per_connection_and_can_be_disabled() {
        let tmp = tempfile::tempdir().unwrap();
        let launcher = Launcher::new(Some(tmp.path().to_owned())).unwrap();
        let mut opted_in = example();
        opted_in.lua_compat = true;
        launcher.change(None, Some(opted_in.clone())).unwrap();
        let mut second = example();
        second.name = "Second".into();
        launcher.change(None, Some(second.clone())).unwrap();
        assert!(!tmp.path().join("session-settings.json").exists());
        let records = launcher.read().unwrap();
        assert!(records.contains(&opted_in) && records.contains(&second));
        launcher.change(Some(opted_in), Some(example())).unwrap();
        assert!(launcher.read().unwrap().iter().all(|p| !p.lua_compat));
    }

    #[test]
    fn session_settings_roundtrip_and_replays_skip_auto_logging() {
        let mut p = example();
        let old = serde_json::to_value(&p).unwrap();
        assert!(old.get("transcript").is_none());
        assert_eq!(serde_json::from_value::<Profile>(old).unwrap(), p);
        p.transcript = "text".into();
        p.timestamps = true;
        p.wrap_width = Some(80);
        assert_eq!(
            serde_json::from_value::<Profile>(serde_json::to_value(&p).unwrap()).unwrap(),
            p
        );
        let args = p.live_args(None).unwrap();
        assert!(args.windows(2).any(|v| v == ["--log", "text"]));
        assert!(args.iter().any(|v| v == "--log-timestamps"));
        let replay = std::env::temp_dir().join("session.dat");
        let args = p.replay_args(replay.to_str().unwrap()).unwrap();
        assert!(args.windows(2).any(|v| v == ["--undo-server-wrap", "80"]));
        assert!(!args.iter().any(|v| v.starts_with("--log")));
        p.wrap_width = Some(501);
        assert!(p.args().is_err());
        p.wrap_width = None;
        p.transcript = "--web".into();
        assert!(p.args().is_err());
    }

    #[test]
    fn portable_resources_follow_moved_data_without_changing_external_paths() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("first drive");
        let next = dir.path().join("second drive");
        let external = dir.path().join("first drive external").join("game.map");
        let launcher = Launcher::new(Some(original.clone())).unwrap();
        let mut profile = example();
        profile.map = external.to_str().unwrap().into();
        profile.packages = original.join("UI.mpackage").to_str().unwrap().into();
        profile.assets = "assets".into();
        profile.automation = original.join("scripts.json").to_str().unwrap().into();
        profile.history = "history.json".into();
        let saved = launcher.change(None, Some(profile.clone())).unwrap();
        assert_eq!(saved[0].packages, "UI.mpackage");
        assert_eq!(saved[0].automation, "scripts.json");
        assert_eq!(saved[0].map, profile.map);
        fs::rename(&original, &next).unwrap();

        let moved = Launcher::new(Some(next.clone())).unwrap();
        let mut profile = moved.read().unwrap().remove(0);
        let live = moved.launch_args(profile.clone(), None, Some("game.dat")).unwrap();
        for (flag, file) in [
            ("--package", "UI.mpackage"),
            ("--asset-dir", "assets"),
            ("--automation", "scripts.json"),
            ("--history", "history.json"),
            ("--record", "game.dat"),
        ] {
            assert!(live
                .windows(2)
                .any(|pair| pair == [flag, next.join(file).to_str().unwrap()]));
        }
        assert!(live.contains(&external.to_str().unwrap().to_owned()));
        fs::write(next.join("game.dat"), []).unwrap();
        assert!(moved.launch_args(profile.clone(), None, Some("game.dat")).is_err());
        let replay = moved.launch_args(profile.clone(), Some("game.dat"), None).unwrap();
        assert_eq!(&replay[..2], ["--replay", next.join("game.dat").to_str().unwrap()]);
        assert!(!replay.iter().any(|s| s == "--history" || s == "--record"));
        profile.map = "local.map".into();
        profile.packages = "packages.json".into();
        let args = moved.launch_args(profile, None, None).unwrap();
        assert!(args
            .windows(2)
            .any(|p| p == ["--package-list", next.join("packages.json").to_str().unwrap()]));
        assert!(args
            .windows(2)
            .any(|p| p == ["--map", next.join("local.map").to_str().unwrap()]));
    }

    #[test]
    fn portable_paths_reject_ambiguous_roots_and_parent_traversal() {
        assert!(Launcher::new(Some("relative".into())).is_err());
        let tmp = tempfile::tempdir().unwrap();
        let mut launcher = Launcher::new(Some(tmp.path().to_owned())).unwrap();
        let mut p = example();
        assert!(launcher.launch_args(p.clone(), Some("../recording.dat"), None).is_err());
        assert!(launcher.launch_args(p.clone(), None, Some("../recording.dat")).is_err());
        p.history = "profiles/../other.json".into();
        assert!(launcher.change(None, Some(p.clone())).is_err());
        launcher.portable = false;
        p.history = "local.json".into();
        assert!(launcher.change(None, Some(p.clone())).is_err());
        p.history = tmp.path().join("local.json").to_str().unwrap().into();
        assert_eq!(launcher.change(None, Some(p.clone())).unwrap(), [p]);
    }

    #[test]
    fn recording_requires_a_new_absolute_path() {
        let p = example();
        assert!(p.live_args(Some("relative.dat")).is_err());
        assert!(p.live_args(Some(std::env::temp_dir().to_str().unwrap())).is_err());
        let target = std::env::temp_dir().join(format!("new recording-{}.dat", std::process::id()));
        let target = target.to_str().unwrap();
        assert!(p
            .live_args(Some(target))
            .unwrap()
            .ends_with(&["--record".into(), target.into()]));
    }
    #[test]
    fn replay_keeps_resources_and_omits_transport_settings() {
        let mut p = example();
        p.host.clear();
        p.transport = Transport::Ssh;
        p.user = "captain".into();
        p.history = "invalid".into();
        p.encoding = "Latin1".into();
        assert!(p.replay_args("relative.dat").is_err());
        let path = std::env::temp_dir().join("saved replay.dat");
        let path = path.to_str().unwrap();
        assert_eq!(
            p.replay_args(path).unwrap(),
            ["--replay", path, "--profile", "My captain", "--encoding", "ISO-8859-1"]
        );
    }
    #[test]
    fn old_profiles_and_optional_game_preferences() {
        let mut old = serde_json::to_value(example()).unwrap();
        for key in ["character", "history", "encoding"] {
            old.as_object_mut().unwrap().remove(key);
        }
        let mut p: Profile = serde_json::from_value(old).unwrap();
        assert_eq!(p, example());
        p.encoding = "latin1".into();
        p.character = "Ship Mate".into();
        p.history = std::env::temp_dir().join("history.json").to_string_lossy().into_owned();
        let args = p.args().unwrap();
        assert!(args.windows(2).any(|v| v == ["--character", "Ship Mate"]));
        assert!(args.windows(2).any(|v| v == ["--encoding", "ISO-8859-1"]));
        assert!(args.windows(2).any(|v| v == ["--history", p.history.as_str()]));
        p.history = "relative".into();
        assert!(p.args().is_err());
        p.history.clear();
        p.encoding = "utf-16".into();
        assert!(p.args().is_err());
    }
    #[test]
    fn legacy_ssh_port_edit_survives_launch_and_restart() {
        let dir = tempfile::tempdir().unwrap();
        let open = || Launcher::new(Some(dir.path().to_owned())).unwrap();
        let legacy = r#"[{"name":"Tsunami","host":"tsunami.thebigwave.net","port":8023,"transport":"ssh",
            "user":"pilot@account","subsystem":"","reconnect":false,"map":"","room":null,
            "packages":"","assets":"","automation":""}]"#;
        let path = dir.path().join("connections.json");
        fs::write(&path, legacy).unwrap();
        let mut record: Vec<Profile> = serde_json::from_str(legacy).unwrap();
        let key = if cfg!(windows) {
            r"\\wsl.localhost\Ubuntu\home\pilot\keys\game"
        } else {
            "/home/pilot/keys/game"
        };
        record[0].identity = key.into();
        fs::write(
            dir.path().join("ssh-identities.json"),
            serde_json::to_vec(&record).unwrap(),
        )
        .unwrap();
        record[0].identity.clear();
        record[0].transcript = "text".into();
        fs::write(
            dir.path().join("session-settings.json"),
            serde_json::to_vec(&record).unwrap(),
        )
        .unwrap();
        for port in [22, 2222] {
            let launcher = open();
            let before = launcher.read().unwrap().remove(0);
            let mut updated = before.clone();
            updated.port = port;
            updated.subsystem = "telnet@thebigwave.net".into();
            let saved = launcher.change(Some(before), Some(updated.clone())).unwrap();
            let args = launcher.launch_args(saved[0].clone(), None, None).unwrap();
            assert_eq!(args[1], port.to_string());
            assert!(args.windows(2).any(|pair| pair == ["--identity", key]));
            drop(launcher);
            assert!(!fs::read_to_string(&path).unwrap().contains("identity"));
            let reopened = open().read().unwrap().remove(0);
            assert_eq!(reopened.transcript, "text");
            assert_eq!(reopened.identity, key);
            assert_eq!(reopened, updated);
        }
    }

    #[test]
    fn ssh_identity_is_bound_to_saved_endpoint_and_excluded_from_replay() {
        let tmp = tempfile::tempdir().unwrap();
        let launcher = Launcher::new(Some(tmp.path().to_owned())).unwrap();
        let mut p = example();
        p.identity = tmp.path().join("private key").display().to_string();
        assert!(p.args().is_err());
        p.transport = Transport::Ssh;
        p.user = "pilot".into();
        let key = p.identity.clone();
        assert!(p.args().unwrap().windows(2).any(|a| a == ["--identity", &key]));
        let replay = tmp.path().join("replay.dat");
        assert!(!p.replay_args(replay.to_str().unwrap()).unwrap().contains(&key));
        launcher.change(None, Some(p.clone())).unwrap();
        assert_eq!(launcher.read().unwrap(), [p.clone()]);
        let main = tmp.path().join("connections.json");
        assert!(!fs::read_to_string(&main).unwrap().contains("identity"));
        let mut edited = p.connection();
        edited.host = "other.example".into();
        fs::write(main, serde_json::to_vec(&[edited]).unwrap()).unwrap();
        assert!(launcher.read().unwrap()[0].identity.is_empty());
        for invalid in ["relative", "--identity", &format!("{key}.pub"), &format!("{key}\n")] {
            p.identity = invalid.into();
            assert!(p.args().is_err());
        }
    }

    #[test]
    fn arguments_keep_transport_and_profile_separate() {
        let mut p = example();
        assert_eq!(
            p.args().unwrap(),
            ["game.example", "443", "--profile", "My captain", "--tls", "--reconnect"]
        );
        p.transport = Transport::Ssh;
        assert!(p.args().is_err());
        p.user = "pilot".into();
        p.subsystem = "mud".into();
        assert_eq!(
            &p.args().unwrap()[4..],
            ["--ssh", "pilot", "--subsystem", "mud", "--reconnect"]
        );
        p.room = Some(2);
        assert!(p.args().is_err());
        p.map = env::temp_dir().join("world map.xml").display().to_string();
        assert_eq!(p.args().unwrap().last().unwrap(), "2");
    }
    #[test]
    fn archive_and_pinned_list_use_separate_modes() {
        let mut p = example();
        p.assets = env::temp_dir().display().to_string();
        assert!(p.args().is_err());
        for (file, flag) in [("UI.mpackage", "--package"), ("packages.json", "--package-list")] {
            p.packages = env::temp_dir().join(file).display().to_string();
            assert!(p
                .args()
                .unwrap()
                .windows(2)
                .any(|pair| pair == [flag, p.packages.as_str()]));
        }
    }

    #[test]
    fn rejects_maintenance_flags_and_profile_traversal() {
        let mut p = example();
        for host in [
            "--asset",
            "--inspect-package",
            "--help",
            "a b",
            "https://game.example",
            "user@localhost",
        ] {
            p.host = host.into();
            assert!(p.args().is_err());
        }
        p.host = "::1".into();
        assert!(p.args().is_ok());
        for name in ["..", "a/b", "--web", "a\\b"] {
            p.name = name.into();
            assert!(p.args().is_err());
        }
    }
    #[test]
    fn conflicts_and_invalid_files_do_not_overwrite_saved_connections() {
        let tmp = tempfile::tempdir().unwrap();
        let manager = Launcher {
            directory: tmp.path().to_owned(),
            portable: false,
            sessions: Mutex::default(),
            changes: AtomicUsize::default(),
            told: AtomicUsize::default(),
            start: Mutex::default(),
        };
        let old = example();
        let mut new = old.clone();
        new.port = 444;
        manager.change(None, Some(old.clone())).unwrap();
        assert!(manager.change(None, Some(old.clone())).is_err());
        manager.change(Some(old.clone()), Some(new.clone())).unwrap();
        assert!(manager.change(Some(old), None).is_err());
        assert_eq!(manager.read().unwrap(), [new.clone()]);
        manager.change(Some(new), None).unwrap();
        assert!(manager.read().unwrap().is_empty());
        let path = tmp.path().join("connections.json");
        fs::write(&path, "broken").unwrap();
        assert!(manager.change(None, Some(example())).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "broken");
    }
}
