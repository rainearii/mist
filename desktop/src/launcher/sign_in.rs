//! How a profile signs in, and the commands for its saved login.
use super::*;
use zeroize::Zeroizing;

#[path = "../../../crates/mud-client/src/saved_login.rs"]
pub(super) mod saved_login;
use saved_login as store;

/// How a profile answers the login prompt: by hand, with the saved login, or through the browser.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum SignIn {
    #[default]
    Typed,
    Saved,
    Browser,
}

impl SignIn {
    pub fn is_typed(&self) -> bool {
        *self == Self::Typed
    }
}

/// The browser gateway serves only this game and accepts only UTF-8.
fn browser_gateway(profile: &Profile) -> bool {
    profile.transport == Transport::Tls
        && profile.host.eq_ignore_ascii_case("tsunami.thebigwave.net")
        && profile.port == 8023
        && (profile.encoding.is_empty() || profile.encoding.eq_ignore_ascii_case("UTF-8"))
}

/// The client argument for the profile's sign-in, or an error when its server cannot use that way.
pub(super) fn arg(profile: &Profile, saved_logins: bool) -> Result<Option<&'static str>> {
    match profile.sign_in {
        SignIn::Typed => Ok(None),
        SignIn::Browser if profile.proxy.is_some() => {
            Err("Your browser would not use the proxy. Choose another way to sign in, or no proxy.".into())
        }
        SignIn::Browser if browser_gateway(profile) => Ok(Some("--tsunami-passkey")),
        SignIn::Browser => Err("Browser sign-in needs the Tsunami TLS address, port 8023 and UTF-8.".into()),
        SignIn::Saved if profile.transport == Transport::Ssh => {
            Err("SSH signs in with your key, not with a saved password.".into())
        }
        // A copy opened on another system asks for the login as usual.
        SignIn::Saved => Ok(saved_logins.then_some("--saved-login")),
    }
}

pub(super) fn live_arg(profile: &Profile) -> Result<Option<&'static str>> {
    arg(profile, store::SUPPORTED)
}

#[derive(Deserialize)]
pub(super) struct Server {
    name: String,
    host: String,
    port: u16,
    transport: Transport,
}

impl Server {
    fn target(&self) -> Option<String> {
        (self.transport != Transport::Ssh)
            .then(|| store::target(&self.name, &self.host, self.port, self.transport == Transport::Tls))
    }
}

impl From<&Profile> for Server {
    fn from(profile: &Profile) -> Self {
        Self {
            name: profile.name.clone(),
            host: profile.host.clone(),
            port: profile.port,
            transport: profile.transport,
        }
    }
}

#[derive(Serialize)]
pub(super) struct Status {
    supported: bool,
    /// The login name only. The password never returns to the window.
    name: Option<String>,
}

/// Tells whether a login is saved for the server, and its name.
#[tauri::command]
pub(super) fn saved_login(server: Server) -> Result<Status> {
    let name = match server.target() {
        Some(target) => store::name(&target).map_err(|_| "Could not read the Windows Credential Manager.")?,
        None => None,
    };
    Ok(Status {
        supported: store::SUPPORTED,
        name,
    })
}

fn check(server: &Server, login: &store::Login, unencrypted: bool) -> Result<String> {
    let target = server
        .target()
        .ok_or("SSH signs in with your key, not with a saved password.")?;
    if server.transport == Transport::Tcp && !unencrypted {
        return Err("Telnet sends the password unencrypted. Tick the box to allow that, or choose TLS.".into());
    }
    if !store::valid(&login.name) || !store::valid(&login.password) {
        return Err("Enter a login name and password, each on one line of up to 256 characters.".into());
    }
    Ok(target)
}

/// Saves a login in the Windows Credential Manager. Plain Telnet needs `unencrypted`, the player's consent
/// to send the password in the clear.
#[tauri::command]
pub(super) fn save_login(server: Server, login: String, password: String, unencrypted: bool) -> Result<()> {
    let login = store::Login {
        name: login,
        password: Zeroizing::new(password),
    };
    let target = check(&server, &login, unencrypted)?;
    store::save(&target, &login).map_err(|_| "Could not save to the Windows Credential Manager.".into())
}

/// Removes the saved login of the server.
#[tauri::command]
pub(super) fn forget_login(server: Server) -> Result<()> {
    match server.target() {
        Some(target) => {
            store::forget(&target).map_err(|_| "Could not remove the login from the Windows Credential Manager.".into())
        }
        None => Ok(()),
    }
}

#[derive(Debug, PartialEq)]
pub(super) enum Follow {
    Keep,
    Rename,
    Forget,
}

/// A login stays with its server. A renamed profile keeps it, a changed
/// address, port or transport does not.
fn follow(old: &Profile, new: Option<&Profile>) -> Follow {
    let Some(new) = new else { return Follow::Forget };
    if Server::from(old).target() == Server::from(new).target() {
        return Follow::Keep;
    }
    let same_server =
        old.host.eq_ignore_ascii_case(&new.host) && old.port == new.port && old.transport == new.transport;
    if same_server {
        Follow::Rename
    } else {
        Follow::Forget
    }
}

/// Call after the profile change is on disk.
pub(super) fn profile_changed(old: &Profile, new: Option<&Profile>) -> Result<()> {
    let Some(target) = Server::from(old).target() else {
        return Ok(());
    };
    let renamed = new.and_then(|new| Server::from(new).target());
    follow_login(follow(old, new), &target, renamed)
}

/// Moves or removes the login saved as `target`.
pub(super) fn follow_login(change: Follow, target: &str, renamed: Option<String>) -> Result<()> {
    let failed = "The profile was saved, but its login in the Windows Credential Manager could not be updated.";
    if change == Follow::Keep {
        return Ok(());
    }
    if let (Follow::Rename, Some(renamed)) = (&change, renamed) {
        if let Some(login) = store::name(target)
            .and_then(|name| name.map_or(Ok(None), |_| store::read(target)))
            .map_err(|_| failed)?
        {
            store::save(&renamed, &login).map_err(|_| failed)?;
        }
    }
    store::forget(target).map_err(|_| failed.into())
}

/// Scripts, map and replays are offered once a game window has been open.
#[tauri::command]
pub(super) fn profile_opened(state: State<Launcher>, name: String) -> bool {
    opened(&state, &name)
}

fn opened(state: &Launcher, name: &str) -> bool {
    // Only a saved profile may be asked about, never an arbitrary path.
    let known = state
        .read()
        .is_ok_and(|all| all.iter().any(|p| p.name == name && p.args().is_ok()));
    let folder = |path: PathBuf| path.symlink_metadata().is_ok_and(|m| m.is_dir());
    known && folder(state.directory.join("profiles")) && folder(state.directory.join("profiles").join(name))
}

#[cfg(test)]
mod tests {
    use super::super::tests::example;
    use super::*;

    fn tsunami(sign_in: SignIn) -> Profile {
        Profile {
            host: "tsunami.thebigwave.net".into(),
            port: 8023,
            sign_in,
            ..example()
        }
    }

    #[test]
    fn each_sign_in_choice_has_its_own_flag() {
        assert_eq!(arg(&tsunami(SignIn::Typed), true).unwrap(), None);
        assert_eq!(arg(&tsunami(SignIn::Saved), true).unwrap(), Some("--saved-login"));
        assert_eq!(arg(&tsunami(SignIn::Saved), false).unwrap(), None);
        assert_eq!(arg(&tsunami(SignIn::Browser), true).unwrap(), Some("--tsunami-passkey"));
        let args = tsunami(SignIn::Browser).live_args(None).unwrap();
        assert!(args.contains(&"--tsunami-passkey".to_string()));

        let change: [fn(&mut Profile); 4] = [
            |p| p.host = "game.example".into(),
            |p| p.port = 4000,
            |p| p.transport = Transport::Tcp,
            |p| p.encoding = "ISO 8859-1".into(),
        ];
        for change in change {
            let mut profile = tsunami(SignIn::Browser);
            change(&mut profile);
            assert!(arg(&profile, true).is_err());
        }
        let ssh = Profile {
            transport: Transport::Ssh,
            ..tsunami(SignIn::Saved)
        };
        assert!(arg(&ssh, true).is_err());
    }

    #[test]
    fn replays_never_sign_in() {
        let replay = if cfg!(windows) { r"C:\log.dat" } else { "/log.dat" };
        for sign_in in [SignIn::Saved, SignIn::Browser] {
            let args = tsunami(sign_in).replay_args(replay).unwrap();
            assert!(!args.iter().any(|a| a == "--saved-login" || a == "--tsunami-passkey"));
        }
    }

    #[test]
    fn a_sign_in_choice_belongs_to_the_saved_server() {
        let tmp = tempfile::tempdir().unwrap();
        let launcher = Launcher::new(Some(tmp.path().to_owned())).unwrap();
        let profile = tsunami(SignIn::Browser);
        launcher.change(None, Some(profile.clone())).unwrap();
        assert_eq!(launcher.read().unwrap(), std::slice::from_ref(&profile));
        // Older launchers reject fields they do not know.
        for file in ["connections.json", "session-settings.json"] {
            let text = fs::read_to_string(tmp.path().join(file)).unwrap_or_default();
            assert!(!text.contains("sign_in"), "{file}");
        }
        assert_eq!(
            profile.duplicate(super::super::tests::copy_settings("Bob")).sign_in,
            SignIn::Typed
        );

        // An older launcher that changes the server must not keep the choice.
        let path = tmp.path().join("connections.json");
        let text = fs::read_to_string(&path).unwrap();
        fs::write(&path, text.replace("tsunami.thebigwave.net", "other.example")).unwrap();
        assert_eq!(launcher.read().unwrap()[0].sign_in, SignIn::Typed);
    }

    #[test]
    fn telnet_needs_consent_and_ssh_never_saves_a_password() {
        let login = |name: &str, password: &str| store::Login {
            name: name.into(),
            password: Zeroizing::new(password.into()),
        };
        let server = |transport| Server {
            transport,
            ..Server::from(&example())
        };
        let good = login("robin", "pass word");
        assert!(check(&server(Transport::Tls), &good, false).is_ok());
        assert!(check(&server(Transport::Tcp), &good, false).is_err());
        assert!(check(&server(Transport::Tcp), &good, true).is_ok());
        assert!(check(&server(Transport::Ssh), &good, true).is_err());
        for bad in [login("", "x"), login("robin", ""), login("robin", "one\ntwo")] {
            assert!(check(&server(Transport::Tls), &bad, false).is_err());
        }
    }

    #[test]
    fn a_login_follows_a_rename_but_never_another_server() {
        let old = example();
        let with = |change: fn(&mut Profile)| {
            let mut new = example();
            change(&mut new);
            follow(&old, Some(&new))
        };
        assert_eq!(with(|p| p.reconnect = false), Follow::Keep);
        assert_eq!(with(|p| p.name = "Other".into()), Follow::Rename);
        assert_eq!(with(|p| p.host = "other.example".into()), Follow::Forget);
        assert_eq!(with(|p| p.port = 444), Follow::Forget);
        assert_eq!(with(|p| p.transport = Transport::Tcp), Follow::Forget);
        assert_eq!(with(|p| p.transport = Transport::Ssh), Follow::Forget);
        assert_eq!(follow(&old, None), Follow::Forget);
    }

    #[test]
    fn a_profile_counts_as_opened_once_it_has_a_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let launcher = Launcher::new(Some(tmp.path().to_owned())).unwrap();
        fs::create_dir_all(tmp.path().join("profiles/Stranger")).unwrap();
        launcher.change(None, Some(example())).unwrap();
        assert!(!opened(&launcher, "My captain"));
        assert!(!opened(&launcher, "Stranger"));
        assert!(!opened(&launcher, ".."));
        fs::create_dir(tmp.path().join("profiles/My captain")).unwrap();
        assert!(opened(&launcher, "My captain"));
    }

    #[cfg(windows)]
    #[test]
    fn windows_moves_and_removes_a_login_with_its_profile() {
        let mut old = example();
        old.name = format!("mist-test-{}", std::process::id());
        let mut new = old.clone();
        new.name += "-renamed";
        save_login(Server::from(&old), "tester".into(), "secret".into(), false).unwrap();
        profile_changed(&old, Some(&new)).unwrap();
        assert!(saved_login(Server::from(&old)).unwrap().name.is_none());
        assert_eq!(saved_login(Server::from(&new)).unwrap().name.as_deref(), Some("tester"));
        profile_changed(&new, None).unwrap();
        assert!(saved_login(Server::from(&new)).unwrap().name.is_none());
    }
}
