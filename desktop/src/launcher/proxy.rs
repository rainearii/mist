//! The proxy a profile connects through, and the commands for its saved login.
use super::sign_in::{failed, follow_login, saved_login as store, Follow};
use super::*;
use zeroize::Zeroizing;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Kind {
    Socks5,
    Http,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Socks5 => "socks5",
            Self::Http => "http",
        }
    }
}

/// Holds no user name or password. Those are in the credential store.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Proxy {
    kind: Kind,
    host: String,
    port: u16,
    /// The proxy wants the saved user name and password.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    login: bool,
}

impl Proxy {
    pub fn args(&self) -> Result<Vec<String>> {
        let host = &self.host;
        if self.port == 0
            || host.is_empty()
            || host.len() > 255
            || host.contains(|c: char| c.is_whitespace() || c.is_control() || "[]/?#@\\".contains(c))
            || (host.contains(':') && host.parse::<std::net::Ipv6Addr>().is_err())
        {
            return Err("Enter the proxy’s address and a port from 1 to 65535.".into());
        }
        let host = if host.contains(':') {
            format!("[{host}]")
        } else {
            host.clone()
        };
        let mut args = vec!["--proxy".into(), format!("{}://{host}:{}", self.kind.name(), self.port)];
        if self.login {
            args.push("--proxy-login".into());
        }
        Ok(args)
    }

    fn target(&self, profile: &str) -> String {
        store::proxy_target(profile, self.kind.name(), &self.host, self.port)
    }
}

/// The saved login a profile uses for its proxy, if any.
fn login_target(profile: &Profile) -> Option<String> {
    let proxy = profile.proxy.as_ref().filter(|proxy| proxy.login)?;
    Some(proxy.target(&profile.name))
}

/// A renamed profile keeps the login of its proxy. Another proxy never gets it.
fn follow(old: &Profile, new: Option<&Profile>) -> Follow {
    let after = new.and_then(login_target);
    if login_target(old) == after {
        Follow::Keep
    } else if after.is_some() && new.is_some_and(|new| new.proxy == old.proxy) {
        Follow::Rename
    } else {
        Follow::Forget
    }
}

/// Call after the profile change is on disk.
pub(super) fn profile_changed(old: &Profile, new: Option<&Profile>) -> Result<()> {
    let Some(target) = login_target(old) else {
        return Ok(());
    };
    follow_login(follow(old, new), &target, new.and_then(login_target), true)
}

/// The name of the login saved for the proxy. The password never returns to the window.
#[tauri::command(async)]
pub(super) fn saved_proxy_login(profile: String, proxy: Proxy) -> Result<Option<String>> {
    store::name(&proxy.target(&profile)).map_err(|error| failed("Could not read", &error))
}

fn check(proxy: &Proxy, login: &store::Login) -> Result<()> {
    proxy.args()?;
    if ![&login.name, &*login.password]
        .iter()
        .all(|part| store::valid(part) && part.len() <= 255)
    {
        return Err("Enter the proxy’s user name and password, each on one line of up to 255 characters.".into());
    }
    if proxy.kind == Kind::Http && login.name.contains(':') {
        return Err("An HTTP proxy’s user name cannot contain a colon.".into());
    }
    Ok(())
}

/// Saves the login of the proxy in the credential store.
#[tauri::command(async)]
pub(super) fn save_proxy_login(profile: String, proxy: Proxy, login: String, password: String) -> Result<()> {
    let login = store::Login {
        name: login,
        password: Zeroizing::new(password),
    };
    check(&proxy, &login)?;
    store::save(&proxy.target(&profile), &login).map_err(|error| failed("Could not save to", &error))
}

#[cfg(test)]
mod tests {
    use super::super::tests::{copy_settings, example};
    use super::*;

    fn proxy() -> Proxy {
        Proxy {
            kind: Kind::Socks5,
            host: "proxy.example".into(),
            port: 1080,
            login: true,
        }
    }

    fn proxied() -> Profile {
        Profile {
            proxy: Some(proxy()),
            ..example()
        }
    }

    fn has_proxy(args: &[String]) -> bool {
        args.windows(2)
            .any(|pair| pair == ["--proxy", "socks5://proxy.example:1080"])
    }

    #[test]
    fn a_live_game_gets_the_proxy_and_a_replay_does_not() {
        let args = proxied().live_args(None).unwrap();
        assert!(has_proxy(&args));
        assert!(args.contains(&"--proxy-login".into()));
        let replay = if cfg!(windows) { r"C:\log.dat" } else { "/log.dat" };
        let args = proxied().replay_args(replay).unwrap();
        assert!(!args.iter().any(|arg| arg.starts_with("--proxy")));
        let ipv6 = Proxy {
            kind: Kind::Http,
            host: "::1".into(),
            login: false,
            ..proxy()
        };
        assert_eq!(ipv6.args().unwrap(), ["--proxy", "http://[::1]:1080"]);
    }

    #[test]
    fn an_unusable_proxy_stops_the_connection() {
        for host in ["", "a b", "user@proxy", "http://proxy", "one:two", "a\nb"] {
            let mut profile = proxied();
            profile.proxy.as_mut().unwrap().host = host.into();
            assert!(profile.live_args(None).is_err(), "{host:?}");
        }
        let mut profile = proxied();
        profile.proxy.as_mut().unwrap().port = 0;
        assert!(profile.live_args(None).is_err());
        let tmp = tempfile::tempdir().unwrap();
        let launcher = Launcher::new(Some(tmp.path().to_owned())).unwrap();
        assert!(launcher.change(None, Some(profile)).is_err());
        assert!(launcher.change(None, Some(proxied())).is_ok());
    }

    #[test]
    fn browser_sign_in_would_go_around_the_proxy() {
        let mut profile = Profile {
            host: "tsunami.thebigwave.net".into(),
            port: 8023,
            sign_in: sign_in::SignIn::Browser,
            ..proxied()
        };
        assert!(profile.live_args(None).is_err());
        profile.proxy = None;
        assert!(profile.live_args(None).is_ok());
        let mut other = Profile {
            sign_in: sign_in::SignIn::Browser,
            passkey_site: "https://play.example/".into(),
            ..proxied()
        };
        assert!(other.live_args(None).is_err());
        other.proxy = None;
        assert!(other.live_args(None).is_ok());
    }

    #[test]
    fn a_saved_proxy_survives_changes_by_an_older_launcher() {
        let tmp = tempfile::tempdir().unwrap();
        let launcher = Launcher::new(Some(tmp.path().to_owned())).unwrap();
        let profile = Profile {
            character: "Robin".into(),
            ..proxied()
        };
        launcher.change(None, Some(profile.clone())).unwrap();
        assert_eq!(launcher.read().unwrap(), std::slice::from_ref(&profile));
        // Older launchers reject fields they do not know.
        let mut found = Vec::new();
        for entry in fs::read_dir(tmp.path()).unwrap() {
            let path = entry.unwrap().path();
            if path.is_file() && fs::read_to_string(&path).unwrap().contains("proxy") {
                found.push(path.file_name().unwrap().to_owned());
            }
        }
        assert_eq!(found, ["proxies.json"]);
        // Losing the proxy here would connect directly without a word.
        let path = tmp.path().join("connections.json");
        let text = fs::read_to_string(&path).unwrap();
        fs::write(&path, text.replace("game.example", "other.example")).unwrap();
        let read = launcher.read().unwrap().remove(0);
        assert_eq!((read.host.as_str(), &read.proxy), ("other.example", &profile.proxy));
        assert_eq!(profile.duplicate(copy_settings("Bob")).proxy, profile.proxy);
        // Removing it is remembered too.
        let direct = Profile {
            proxy: None,
            ..read.clone()
        };
        launcher.change(Some(read), Some(direct.clone())).unwrap();
        assert_eq!(launcher.read().unwrap(), [direct]);
    }

    #[test]
    fn a_proxy_login_follows_a_rename_but_never_another_proxy() {
        let with = |change: fn(&mut Profile)| {
            let mut new = proxied();
            change(&mut new);
            follow(&proxied(), Some(&new))
        };
        assert_eq!(with(|p| p.host = "other.example".into()), Follow::Keep);
        assert_eq!(with(|p| p.name = "Other".into()), Follow::Rename);
        assert_eq!(with(|p| p.proxy.as_mut().unwrap().port = 1), Follow::Forget);
        assert_eq!(
            with(|p| p.proxy.as_mut().unwrap().host = "other.example".into()),
            Follow::Forget
        );
        assert_eq!(with(|p| p.proxy.as_mut().unwrap().kind = Kind::Http), Follow::Forget);
        assert_eq!(with(|p| p.proxy.as_mut().unwrap().login = false), Follow::Forget);
        assert_eq!(with(|p| p.proxy = None), Follow::Forget);
        assert_eq!(follow(&proxied(), None), Follow::Forget);
    }

    #[test]
    fn a_proxy_login_must_fit_the_proxy() {
        let login = |name: &str, password: &str| store::Login {
            name: name.into(),
            password: Zeroizing::new(password.into()),
        };
        let http = Proxy {
            kind: Kind::Http,
            ..proxy()
        };
        assert!(check(&proxy(), &login("a:b", "pass word")).is_ok());
        assert!(check(&http, &login("a:b", "pass word")).is_err());
        for bad in [login("", "x"), login("robin", ""), login("robin", "one\ntwo")] {
            assert!(check(&http, &bad).is_err());
        }
        assert!(check(&http, &login("robin", &"é".repeat(200))).is_err());
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[cfg_attr(target_os = "linux", ignore = "tools/test_keyring.py runs it with a keyring")]
    #[test]
    fn the_store_moves_and_removes_a_proxy_login_with_its_profile() {
        let mut old = proxied();
        old.name = format!("mist-proxy-test-{}", std::process::id());
        let mut new = old.clone();
        new.name += "-renamed";
        let saved = |profile: &Profile| saved_proxy_login(profile.name.clone(), proxy()).unwrap();
        save_proxy_login(old.name.clone(), proxy(), "tester".into(), "secret".into()).unwrap();
        profile_changed(&old, Some(&new)).unwrap();
        assert!(saved(&old).is_none());
        assert_eq!(saved(&new).as_deref(), Some("tester"));
        profile_changed(&new, None).unwrap();
        assert!(saved(&new).is_none());
    }
}
