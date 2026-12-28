//! Exchange just a server endpoint. Importing always creates a fresh profile.
use super::{Launcher, Profile, Result, SaveMode, Transport};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::PathBuf,
};
use tauri::State;

const LIMIT: u64 = 4096;

/// The whole content of a shared server file: no login, key, path or automation.
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Preset {
    version: u8,
    host: String,
    port: u16,
    transport: Transport,
}

impl Preset {
    fn profile(self, name: String, user: String) -> Result<Profile> {
        if self.version != 1 {
            return Err("Unsupported server preset version.".into());
        }
        if self.host.parse::<std::net::Ipv6Addr>().is_err()
            && !self
                .host
                .strip_suffix('.')
                .unwrap_or(&self.host)
                .split('.')
                .all(|label| {
                    (1..=63).contains(&label.len())
                        && !label.starts_with('-')
                        && !label.ends_with('-')
                        && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                })
        {
            return Err("Use an ASCII or punycode hostname for a portable preset.".into());
        }
        let profile = Profile {
            name,
            host: self.host,
            port: self.port,
            transport: self.transport,
            user: if self.transport == Transport::Ssh {
                user
            } else {
                String::new()
            },
            subsystem: String::new(),
            identity: String::new(),
            reconnect: false,
            encoding: String::new(),
            wrap_width: None,
            character: String::new(),
            transcript: String::new(),
            timestamps: false,
            lua_compat: false,
            script: None,
            sign_in: Default::default(),
            passkey_site: String::new(),
            proxy: None,
            open_at_start: false,
            history: String::new(),
            automation: String::new(),
            map: String::new(),
            room: None,
            packages: String::new(),
            assets: String::new(),
        };
        profile.args()?;
        Ok(profile)
    }

    fn checked(self) -> Result<Self> {
        self.clone().profile("preview".into(), "preview".into())?;
        Ok(self)
    }
}

impl Launcher {
    fn preset_path(&self, path: &str) -> Result<PathBuf> {
        let path = PathBuf::from(self.expand(path)?);
        if !path.is_absolute()
            || !path
                .file_name()
                .and_then(|v| v.to_str())
                .is_some_and(|v| v.ends_with(".mud.json"))
        {
            return Err("Choose a .mud.json file using an absolute path or a portable data path.".into());
        }
        Ok(path)
    }

    fn export_server(&self, source: Profile, path: &str) -> Result<()> {
        if !self.read()?.contains(&source) {
            return Err("The saved connection changed. Reload the list first.".into());
        }
        let preset = Preset {
            version: 1,
            host: source.host,
            port: source.port,
            transport: source.transport,
        }
        .checked()?;
        let path = self.preset_path(path)?;
        let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap()).map_err(|e| e.to_string())?;
        let data = serde_json::to_vec_pretty(&preset).map_err(|e| e.to_string())?;
        tmp.write_all(&data)
            .and_then(|_| tmp.as_file().sync_all())
            .map_err(|e| e.to_string())?;
        tmp.persist_noclobber(path)
            .map_err(|_| "Choose a new preset filename in a writable folder.")?;
        Ok(())
    }

    fn read_server(&self, path: &str) -> Result<Preset> {
        let path = self.preset_path(path)?;
        let invalid = "Choose a regular server preset no larger than 4 KiB.";
        if !path.symlink_metadata().is_ok_and(|m| m.is_file() && m.len() <= LIMIT) {
            return Err(invalid.into());
        }
        let mut options = fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use rustix::fs::OFlags;
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32);
        }
        let file = options.open(path).map_err(|e| e.to_string())?;
        if !file.metadata().is_ok_and(|m| m.is_file()) {
            return Err(invalid.into());
        }
        let mut data = Vec::new();
        file.take(LIMIT + 1).read_to_end(&mut data).map_err(|e| e.to_string())?;
        if data.len() as u64 > LIMIT {
            return Err(invalid.into());
        }
        serde_json::from_slice::<Preset>(&data)
            .map_err(|_| "Invalid server preset. Only version, host, port and transport are accepted.")?
            .checked()
    }

    fn import_server(&self, preset: Preset, name: String, user: String) -> Result<Vec<Profile>> {
        self.save(None, Some(preset.profile(name, user)?), SaveMode::Import)
    }
}

/// Writes the host, port and transport of a profile to a new file. An existing file is never replaced.
#[tauri::command]
pub fn export_preset(state: State<Launcher>, source: Profile, path: String) -> Result<()> {
    state.export_server(source, &path)
}

/// Reads and checks a server file, and changes nothing.
#[tauri::command]
pub fn review_preset(state: State<Launcher>, path: String) -> Result<Preset> {
    state.read_server(&path)
}

/// Adds the reviewed server as a new profile.
#[tauri::command]
pub fn import_preset(state: State<Launcher>, preset: Preset, name: String, user: String) -> Result<Vec<Profile>> {
    state.import_server(preset, name, user)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn endpoint() -> Preset {
        Preset {
            version: 1,
            host: "game.example".into(),
            port: 22,
            transport: Transport::Ssh,
        }
    }

    #[test]
    fn export_allowlist_is_exclusive_and_never_overwrites() {
        let temp = tempfile::tempdir().unwrap();
        let launcher = Launcher::new(Some(temp.path().into())).unwrap();
        let mut source = endpoint().profile("Local".into(), "secret".into()).unwrap();
        source.character = "private".into();
        source.automation = "rules.json".into();
        source.history = "history".into();
        source.subsystem = "custom".into();
        source.reconnect = true;
        launcher.change(None, Some(source.clone())).unwrap();
        let path = "server.mud.json";
        launcher.export_server(source.clone(), path).unwrap();
        assert_eq!(launcher.read_server(path).unwrap(), endpoint());
        assert!(launcher.export_server(source.clone(), path).is_err());
        assert!(launcher.export_server(source.clone(), "../escape.mud.json").is_err());
        assert!(launcher.export_server(source.clone(), "connections.json").is_err());
        source.port = 42;
        assert!(launcher.export_server(source, "changed.mud.json").is_err());
        assert_eq!(
            fs::read_to_string(temp.path().join(path)).unwrap(),
            serde_json::to_string_pretty(&endpoint()).unwrap()
        );
    }

    #[test]
    fn import_requires_fresh_name_and_local_ssh_user() {
        let temp = tempfile::tempdir().unwrap();
        let launcher = Launcher::new(Some(temp.path().into())).unwrap();
        fs::create_dir_all(temp.path().join("profiles/Forgotten")).unwrap();
        fs::write(temp.path().join("profiles/Forgotten/notes.lua"), "").unwrap();
        let save = |name: &str, user: &str| launcher.import_server(endpoint(), name.into(), user.into());
        assert!(save("Forgotten", "local").is_err());
        assert!(save("../bad", "local").is_err());
        assert!(save("New", "").is_err());
        let profiles = save("New", "local").unwrap();
        assert_eq!(
            profiles[0].args().unwrap(),
            ["game.example", "22", "--profile", "New", "--ssh", "local"]
        );
        assert!(save("New", "other").is_err());
        assert_eq!(launcher.read().unwrap(), profiles);
    }

    #[test]
    fn review_rejects_extra_fields_and_bad_endpoints() {
        let temp = tempfile::tempdir().unwrap();
        let launcher = Launcher::new(Some(temp.path().into())).unwrap();
        let path = "server.mud.json";
        let write = |text: &str| {
            fs::write(temp.path().join(path), text).unwrap();
            assert!(launcher.read_server(path).is_err());
        };
        for change in [
            ("version", serde_json::json!(2)),
            ("host", serde_json::json!("user@host")),
            ("host", serde_json::json!("host;secret")),
            ("port", serde_json::json!(0)),
            ("transport", serde_json::json!("http")),
            ("automation", serde_json::json!("script")),
            ("user", serde_json::json!("Alice")),
            ("passkey_site", serde_json::json!("https://play.example/")),
        ] {
            let mut json = serde_json::to_value(endpoint()).unwrap();
            json[change.0] = change.1;
            write(&json.to_string());
        }
        write(&" ".repeat(4097));
        write(r#"{"version":1,"host":"a","host":"b","port":1,"transport":"tls"}"#);
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(temp.path().join(path), temp.path().join("link.mud.json")).unwrap();
            fs::write(temp.path().join(path), serde_json::to_vec(&endpoint()).unwrap()).unwrap();
            assert!(launcher.read_server("link.mud.json").is_err());
        }
        assert!(launcher.read().unwrap().is_empty());
    }
}
