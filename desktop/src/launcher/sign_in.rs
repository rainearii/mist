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

/// This game's sign-in site is built into the client.
fn tsunami(profile: &Profile) -> bool {
    profile.host.eq_ignore_ascii_case("tsunami.thebigwave.net") && profile.port == 8023
}

/// The sign-in site as the client expects it: https, and a path that ends in a slash.
/// An address without `https://` gets it, any other scheme is refused.
fn passkey_site(text: &str) -> Result<String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("Enter the address of the game’s sign-in site.".into());
    }
    let full = if text.contains("://") {
        text.into()
    } else {
        format!("https://{text}")
    };
    let clean = !full.contains(|c: char| c.is_whitespace() || c.is_control() || "\\?#".contains(c));
    tauri::Url::parse(&full)
        .ok()
        .filter(|url| clean && url.scheme() == "https" && url.username().is_empty() && url.password().is_none())
        .filter(|url| url.port() != Some(0))
        .map(|mut url| {
            if !url.path().ends_with('/') {
                url.set_path(&format!("{}/", url.path()));
            }
            String::from(url)
        })
        .filter(|site| site.len() <= 512)
        .ok_or("The sign-in site must be a plain https address, such as https://play.example/.".into())
}

/// Call before saving a profile that `args` accepts. Only a browser sign-in keeps a site.
pub(super) fn settle_site(profile: &mut Profile) -> Result<()> {
    profile.passkey_site = if profile.sign_in == SignIn::Browser && !tsunami(profile) {
        passkey_site(&profile.passkey_site)?
    } else {
        String::new()
    };
    Ok(())
}

/// The client arguments for the profile's sign-in, or an error when its server cannot use that way.
pub(super) fn args(profile: &Profile, saved_logins: bool) -> Result<Vec<String>> {
    match profile.sign_in {
        SignIn::Typed => Ok(Vec::new()),
        SignIn::Browser if profile.proxy.is_some() => {
            Err("Your browser would not use the proxy. Choose another way to sign in, or no proxy.".into())
        }
        SignIn::Browser
            if profile.transport != Transport::Tls
                || !(profile.encoding.is_empty() || profile.encoding.eq_ignore_ascii_case("UTF-8")) =>
        {
            Err("Browser sign-in needs TLS and UTF-8.".into())
        }
        SignIn::Browser if tsunami(profile) => Ok(vec!["--tsunami-passkey".into()]),
        SignIn::Browser => Ok(vec!["--passkey".into(), passkey_site(&profile.passkey_site)?]),
        SignIn::Saved if profile.transport == Transport::Ssh => {
            Err("SSH signs in with your key, not with a saved password.".into())
        }
        // A copy opened on another system asks for the login as usual.
        SignIn::Saved => Ok(saved_logins.then(|| "--saved-login".into()).into_iter().collect()),
    }
}

pub(super) fn live_args(profile: &Profile) -> Result<Vec<String>> {
    args(profile, store::SUPPORTED)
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
    place: &'static str,
    /// The login name only. The password never returns to the window.
    name: Option<String>,
    /// Why the store cannot be used now, such as a Linux desktop without a keyring.
    problem: Option<String>,
}

/// Tells whether a login is saved for the server, and its name.
#[tauri::command(async)]
pub(super) fn saved_login(server: Server) -> Status {
    let found = server.target().map_or(Ok(None), |target| store::name(&target));
    let problem = found.as_ref().err().map(|error| failed("Could not read", error));
    Status {
        supported: store::SUPPORTED,
        place: store::PLACE,
        name: found.unwrap_or_default(),
        problem,
    }
}

/// "Could not read the system keyring." and what is wrong with it.
pub(super) fn failed(what: &str, error: &std::io::Error) -> String {
    store::failed(&format!("{what} the {}.", store::PLACE), error)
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

/// Saves a login in the credential store. Plain Telnet needs `unencrypted`, the player's consent
/// to send the password in the clear.
#[tauri::command(async)]
pub(super) fn save_login(server: Server, login: String, password: String, unencrypted: bool) -> Result<()> {
    let login = store::Login {
        name: login,
        password: Zeroizing::new(password),
    };
    let target = check(&server, &login, unencrypted)?;
    store::save(&target, &login).map_err(|error| failed("Could not save to", &error))
}

/// Removes the saved login of the server.
#[tauri::command(async)]
pub(super) fn forget_login(server: Server) -> Result<()> {
    match server.target() {
        Some(target) => store::forget(&target).map_err(|error| failed("Could not remove the login from", &error)),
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
    follow_login(follow(old, new), &target, renamed, old.sign_in == SignIn::Saved)
}

/// Moves or removes the login saved as `target`. `used`: the profile signed in with it. Without
/// that, a computer that has no credential store is no reason to complain.
pub(super) fn follow_login(change: Follow, target: &str, renamed: Option<String>, used: bool) -> Result<()> {
    if change == Follow::Keep {
        return Ok(());
    }
    move_login(change, target, renamed).or_else(|error| {
        if !used && error.kind() == std::io::ErrorKind::Unsupported {
            return Ok(());
        }
        let failed = format!(
            "The profile was saved, but its login in the {} could not be updated.",
            store::PLACE
        );
        Err(store::failed(&failed, &error))
    })
}

fn move_login(change: Follow, target: &str, renamed: Option<String>) -> std::io::Result<()> {
    if let (Follow::Rename, Some(renamed)) = (change, renamed) {
        if store::name(target)?.is_some() {
            if let Some(login) = store::read(target)? {
                store::save(&renamed, &login)?;
            }
        }
    }
    store::forget(target)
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
    let home = state.directory.join("profiles").join(name);
    // Every session makes the folder. A picture or colour alone does not mean that there was one.
    let only_look = || {
        let mut files = std::fs::read_dir(&home).into_iter().flatten().flatten().peekable();
        files.peek().is_some() && files.all(|file| super::look::is_look(&file.file_name()))
    };
    known && folder(state.directory.join("profiles")) && folder(home.clone()) && !only_look()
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

    /// Another game, with its own sign-in site.
    fn elsewhere() -> Profile {
        Profile {
            sign_in: SignIn::Browser,
            passkey_site: "https://play.example/".into(),
            ..example()
        }
    }

    #[test]
    fn each_sign_in_choice_has_its_own_flag() {
        let none: [&str; 0] = [];
        assert_eq!(args(&tsunami(SignIn::Typed), true).unwrap(), none);
        assert_eq!(args(&tsunami(SignIn::Saved), true).unwrap(), ["--saved-login"]);
        assert_eq!(args(&tsunami(SignIn::Saved), false).unwrap(), none);
        assert_eq!(args(&tsunami(SignIn::Browser), true).unwrap(), ["--tsunami-passkey"]);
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
            assert!(super::args(&profile, true).is_err());
        }
        let ssh = Profile {
            transport: Transport::Ssh,
            ..tsunami(SignIn::Saved)
        };
        assert!(super::args(&ssh, true).is_err());
    }

    #[test]
    fn another_game_signs_in_at_its_own_site() {
        let args = elsewhere().live_args(None).unwrap();
        assert!(args
            .windows(2)
            .any(|pair| pair == ["--passkey", "https://play.example/"]));
        assert!(!args.contains(&"--tsunami-passkey".to_string()));
        // The built-in site wins over a typed one.
        let known = Profile {
            passkey_site: "https://play.example/".into(),
            ..tsunami(SignIn::Browser)
        };
        assert_eq!(super::args(&known, true).unwrap(), ["--tsunami-passkey"]);
        // Unused without the choice.
        let typed = Profile {
            sign_in: SignIn::Typed,
            ..elsewhere()
        };
        assert!(super::args(&typed, true).unwrap().is_empty());
        for change in [
            (|p| p.transport = Transport::Tcp) as fn(&mut Profile),
            |p| p.transport = Transport::Ssh,
            |p| p.encoding = "ISO 8859-1".into(),
            |p| p.passkey_site.clear(),
            |p| p.passkey_site = "http://play.example/".into(),
        ] {
            let mut profile = elsewhere();
            change(&mut profile);
            assert!(super::args(&profile, true).is_err());
        }
    }

    #[test]
    fn a_sign_in_site_is_a_plain_https_address() {
        for (text, site) in [
            ("https://play.example", "https://play.example/"),
            (" play.example ", "https://play.example/"),
            ("play.example:8443/mist", "https://play.example:8443/mist/"),
            ("HTTPS://Play.Example/a/", "https://play.example/a/"),
            ("https://[::1]:8443", "https://[::1]:8443/"),
        ] {
            assert_eq!(passkey_site(text).unwrap(), site);
        }
        for text in [
            "",
            "  ",
            "https://",
            "http://play.example",
            "ws://play.example",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "https://robin@play.example/",
            "https://robin:secret@play.example/",
            "robin@play.example",
            "https://play.example/?",
            "https://play.example/?a=b",
            "https://play.example/#",
            "https://play.example:0/",
            "https://play.example\\@evil.example/",
            "https://play.example/a b",
            "https://play.ex\nample/",
        ] {
            assert!(passkey_site(text).is_err(), "{text:?}");
        }
        let long = |n: usize| format!("https://play.example/{}/", "a".repeat(n - 22));
        assert_eq!(passkey_site(&long(512)).unwrap().len(), 512);
        assert!(passkey_site(&long(513)).is_err());
    }

    #[test]
    fn a_sign_in_site_belongs_to_the_saved_server() {
        let tmp = tempfile::tempdir().unwrap();
        let launcher = Launcher::new(Some(tmp.path().to_owned())).unwrap();
        let typed = Profile {
            passkey_site: "play.example".into(),
            ..elsewhere()
        };
        let profile = elsewhere();
        launcher.change(None, Some(typed)).unwrap();
        assert_eq!(launcher.read().unwrap(), std::slice::from_ref(&profile));
        // Older launchers reject the field, and "browser" without Tsunami. They see a typed login.
        let mut found = Vec::new();
        for entry in fs::read_dir(tmp.path()).unwrap() {
            let path = entry.unwrap().path();
            let text = fs::read_to_string(&path).unwrap();
            if text.contains("passkey") || text.contains("sign_in") {
                found.push(path.file_name().unwrap().to_owned());
            }
        }
        assert_eq!(found, ["passkey-sites.json"]);
        let copy = profile.duplicate(super::super::tests::copy_settings("Bob"));
        assert_eq!((copy.sign_in, copy.passkey_site.as_str()), (SignIn::Typed, ""));

        // An older launcher that changes the server must not keep the site.
        let path = tmp.path().join("connections.json");
        let text = fs::read_to_string(&path).unwrap();
        for (old, new) in [
            ("game.example", "other.example"),
            ("443", "444"),
            (r#""tls""#, r#""tcp""#),
        ] {
            assert!(text.contains(old));
            fs::write(&path, text.replace(old, new)).unwrap();
            let read = launcher.read().unwrap().remove(0);
            assert_eq!((read.sign_in, read.passkey_site.as_str()), (SignIn::Typed, ""), "{new}");
        }
        // Its other edits keep the site.
        assert!(
            text.contains(r#""reconnect": true"#) || text.contains(r#""reconnect":true"#),
            "{text}"
        );
        let edited = text.replace(r#""reconnect": true"#, r#""reconnect": false"#);
        fs::write(&path, edited.replace(r#""reconnect":true"#, r#""reconnect":false"#)).unwrap();
        let read = launcher.read().unwrap().remove(0);
        assert!(!read.reconnect);
        assert_eq!(
            (read.sign_in, read.passkey_site.as_str()),
            (SignIn::Browser, "https://play.example/")
        );
        fs::write(&path, &text).unwrap();
        // A password saved there wins.
        let saved = Profile {
            sign_in: SignIn::Saved,
            ..example()
        };
        let sign_ins = tmp.path().join("sign-in.json");
        fs::write(&sign_ins, serde_json::to_vec(&[&saved]).unwrap()).unwrap();
        assert_eq!(launcher.read().unwrap(), [saved]);
        fs::remove_file(sign_ins).unwrap();
        // Another choice removes the site, and a damaged file only loses the choice.
        let sites = tmp.path().join("passkey-sites.json");
        let plain = Profile {
            sign_in: SignIn::Typed,
            ..profile.clone()
        };
        launcher.change(Some(profile), Some(plain)).unwrap();
        assert_eq!(launcher.read().unwrap(), [example()]);
        assert!(!fs::read_to_string(&sites).unwrap().contains("play.example"));
        fs::write(&sites, "{").unwrap();
        assert_eq!(launcher.read().unwrap(), [example()]);
    }

    #[test]
    fn replays_never_sign_in() {
        let replay = if cfg!(windows) { r"C:\log.dat" } else { "/log.dat" };
        for profile in [tsunami(SignIn::Saved), tsunami(SignIn::Browser), elsewhere()] {
            let args = profile.replay_args(replay).unwrap();
            assert!(!args.iter().any(|a| a == "--saved-login" || a.contains("passkey")));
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
        // A picture and colour can be chosen before the first session.
        for look in ["icon.png", "tile-colour", "tile-picture"] {
            fs::write(tmp.path().join("profiles/My captain").join(look), "").unwrap();
            assert!(!opened(&launcher, "My captain"));
        }
        fs::write(tmp.path().join("profiles/My captain/display.json"), "").unwrap();
        assert!(opened(&launcher, "My captain"));
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[cfg_attr(target_os = "linux", ignore = "tools/test_keyring.py runs it with a keyring")]
    #[test]
    fn the_store_moves_and_removes_a_login_with_its_profile() {
        let mut old = example();
        old.name = format!("mist-test-{}", std::process::id());
        let mut new = old.clone();
        new.name += "-renamed";
        save_login(Server::from(&old), "tester".into(), "secret".into(), false).unwrap();
        profile_changed(&old, Some(&new)).unwrap();
        assert!(saved_login(Server::from(&old)).name.is_none());
        assert_eq!(saved_login(Server::from(&new)).name.as_deref(), Some("tester"));
        profile_changed(&new, None).unwrap();
        assert!(saved_login(Server::from(&new)).name.is_none());
    }

    #[cfg(target_os = "linux")]
    #[ignore = "tools/test_keyring.py runs it without a keyring"]
    #[test]
    fn a_computer_without_a_keyring_still_changes_profiles() {
        let mut old = example();
        assert!(profile_changed(&old, None).is_ok());
        let status = saved_login(Server::from(&old));
        assert!(status.supported && status.name.is_none());
        assert!(status.problem.unwrap().contains("No system keyring is running"));
        old.sign_in = SignIn::Saved;
        assert!(profile_changed(&old, None)
            .unwrap_err()
            .contains("No system keyring is running"));
    }
}
