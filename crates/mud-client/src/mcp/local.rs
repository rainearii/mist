//! Access that the player gives in Preferences: the key file that an assistant on
//! this computer reads, and the remembered choice. Both stay outside portable profiles.
use super::{pairing, Config, Preferences, Result, Session};
use crate::{assets::digest, storage::Storage, ProfileHome};
use std::{
    env,
    path::{Path, PathBuf},
};

#[cfg_attr(windows, path = "local/windows.rs")]
#[cfg_attr(unix, path = "local/unix.rs")]
mod system;
#[cfg(windows)]
pub(super) use system::{close_own_console, directory, dpapi};

/// Whether the launcher opened this game in a desktop window.
pub(super) fn desktop() -> bool {
    ["MUD_PROFILE_PIPE", "MUD_DESKTOP_RESIZE_KEY"]
        .iter()
        .all(|name| env::var(name).is_ok_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())))
}

/// Where an assistant's bridge finds the key of the game on `port`.
pub(super) fn key_path(dir: &Path, port: u16) -> PathBuf {
    dir.join(system::bridge_file(port))
}

/// The key of the game that now has `port`.
pub(super) fn saved_key(dir: &Path, port: u16) -> Result<zeroize::Zeroizing<String>> {
    system::read_bridge_key(&key_path(dir, port))
}

/// Remembered access, valid for one profile folder, name, server and transport.
pub(super) struct Store {
    dir: PathBuf,
    grant: system::Grant,
}

pub(super) struct Pairing(Storage);
impl Drop for Pairing {
    fn drop(&mut self) {
        // Storage refuses to remove a replacement written by another launch.
        let _ = self.0.remove();
    }
}

impl Store {
    pub(super) fn new(session: &Session) -> Result<Self> {
        let home = session
            .lua
            .app_data_ref::<ProfileHome>()
            .ok_or("missing profile directory")?;
        if !home.0.is_absolute() {
            return Err("expected absolute profile directory".into());
        }
        let name = &session.profile.map.borrow().profile_name;
        let state = session.profile.automation.borrow();
        let endpoint = state.peer.as_ref().ok_or("missing server")?;
        let scope = digest(&serde_json::to_vec(&(
            "mist-local-mcp-v1",
            &home.0,
            name,
            endpoint,
            format!("{:?}", state.transport),
        ))?);
        Self::open(pairing::directory(false)?, scope)
    }

    fn open(dir: PathBuf, scope: String) -> Result<Self> {
        let grant = system::Grant::open(&dir, scope)?;
        Ok(Self { dir, grant })
    }

    /// Only a grant that is enabled, remembered and has a port or a device is valid.
    pub(super) fn read(&self) -> Result<Option<Preferences>> {
        let settings = self.grant.read()?;
        if settings.is_some_and(|s| !s.enabled || !s.remember || (s.port == 0 && s.peer.is_none())) {
            return Err("invalid remembered MCP preference".into());
        }
        Ok(settings)
    }

    pub(super) fn forget(&mut self) -> Result<()> {
        self.grant.remove()
    }

    /// Saves the choice, or clears an earlier one if the player does not want it remembered.
    pub(super) fn remember(&mut self, settings: Preferences) -> Result<()> {
        if !settings.remember {
            return self.forget();
        }
        #[cfg(unix)]
        pairing::checked(self.dir.clone(), true)?;
        self.grant.save(settings)
    }

    pub(super) fn pair(&mut self, config: &Config, settings: Preferences, persist: bool) -> Result<Pairing> {
        // Storage would create the folder with ordinary permissions.
        #[cfg(unix)]
        pairing::checked(self.dir.clone(), true)?;
        let path = key_path(&self.dir, config.addr.port());
        let mut pair = Storage::open(&path)?;
        let previous = pair.contents().map(Vec::from);
        pair.save(system::bridge_key(config)?.as_bytes())?;
        if persist {
            if let Err(error) = self.remember(settings) {
                if let Some(bytes) = previous {
                    pair.save(&bytes)?;
                } else {
                    pair.remove()?;
                }
                return Err(error);
            }
        }
        Ok(Pairing(pair))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PREFS: Preferences = Preferences {
        enabled: true,
        lua: true,
        port: 47552,
        remember: true,
        peer: None,
    };

    #[cfg(windows)]
    #[test]
    fn protected_pairing_rotates_and_grants_cannot_move_between_profiles() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut store = Store::open(dir.path().into(), "one".into())?;
        assert!(store.read()?.is_none());
        let config = Config::fresh(PREFS.port)?;
        let pair = store.pair(&config, PREFS, true)?;
        let path = dir.path().join("loopback-47552.dpapi");
        let hex = std::fs::read_to_string(&path)?;
        assert!(!hex.contains(config.token.as_str()));
        assert_eq!(*saved_key(dir.path(), PREFS.port)?, *config.token);
        let bytes = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect::<Vec<_>>();
        let raw = dpapi(&bytes, None, false)?;
        assert_eq!(
            *raw,
            config
                .token
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>()
        );
        std::fs::copy(
            dir.path().join("profile-one.dpapi"),
            dir.path().join("profile-two.dpapi"),
        )?;
        assert!(Store::open(dir.path().into(), "two".into())?.read().is_err());
        let mut next = Store::open(dir.path().into(), "one".into())?;
        assert!(next.read()?.unwrap().lua);
        let second = next.pair(&Config::fresh(PREFS.port)?, PREFS, false)?;
        drop(pair);
        assert_ne!(std::fs::read_to_string(&path)?, hex);
        assert_ne!(*saved_key(dir.path(), PREFS.port)?, *config.token);
        drop(second);
        assert!(!path.exists());
        next.forget()?;
        assert!(next.read()?.is_none());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn key_rotates_is_private_and_goes_away() -> Result<()> {
        use std::{fs, os::unix::fs::PermissionsExt};
        let root = tempfile::tempdir()?;
        let dir = root.path().join("keys");
        let open = || Store::open(dir.clone(), "one".into());
        let mut store = open()?;
        assert!(store.read()?.is_none());
        assert!(!dir.exists());
        let config = Config::fresh(PREFS.port)?;
        let pair = store.pair(&config, PREFS, true)?;
        assert_eq!(fs::metadata(&dir)?.permissions().mode() & 0o777, 0o700);
        let path = key_path(&dir, PREFS.port);
        assert_eq!(*saved_key(&dir, PREFS.port)?, *config.token);
        let mut next = open()?;
        assert!(next.read()?.unwrap().lua);
        let second = next.pair(&Config::fresh(PREFS.port)?, PREFS, false)?;
        drop(pair);
        assert_ne!(*saved_key(&dir, PREFS.port)?, *config.token);
        drop(second);
        assert!(!path.exists());
        next.forget()?;
        assert!(open()?.read()?.is_none());

        // A folder that others can open is refused before a key is written.
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755))?;
        assert!(next.pair(&config, PREFS, true).is_err());
        assert!(!path.exists());
        assert!(next.remember(PREFS).is_err());
        assert!(open()?.read()?.is_none());
        Ok(())
    }
}
