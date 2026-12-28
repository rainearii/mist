//! The website of a passkey sign-in. Only the player chooses it, with a flag.
#[cfg(target_os = "emscripten")]
use crate::web::reqwest;
use reqwest::Url;

const FORM: &str = "expected a sign-in site as https://HOST/ with no user, password, query or fragment";
const MAX: usize = 512;

#[derive(Clone, Debug)]
pub struct Site {
    url: Url,
    /// The game named to the gateway. None for the preset, which leads to one game.
    game: Option<(String, u16)>,
}

impl Site {
    pub fn tsunami() -> Self {
        Self::parse("https://client.thebigwave.net/").expect("preset site")
    }

    /// Errors never repeat the text, which may hold a password by mistake.
    pub fn parse(text: &str) -> Result<Self, &'static str> {
        // The URL parser would quietly repair or drop all of these.
        let rest = match text.split_at_checked(8) {
            Some((scheme, rest)) if scheme.eq_ignore_ascii_case("https://") => rest,
            _ => return Err(FORM),
        };
        let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
        if host.is_empty()
            || host.contains('@')
            || text.contains(|c: char| c.is_whitespace() || c.is_control() || c == '\\')
        {
            return Err(FORM);
        }
        let mut url = Url::parse(text).map_err(|_| FORM)?;
        if url.query().is_some() || url.fragment().is_some() || url.port() == Some(0) {
            return Err(FORM);
        }
        if !url.path().ends_with('/') {
            url.set_path(&format!("{}/", url.path()));
        }
        if url.as_str().len() > MAX {
            return Err(FORM);
        }
        Ok(Self { url, game: None })
    }

    pub fn for_game(mut self, host: &str, port: u16) -> Self {
        self.game = Some((host.to_owned(), port));
        self
    }

    /// The page to open for a checked sign-in ID.
    pub fn page(&self, id: &str) -> String {
        format!("{}desktop#{id}", self.url)
    }

    /// Whether the browser came back from this site, by the `site=` field of its address. Another
    /// site could otherwise send the player on to this page, and get a login for a different game.
    /// The preset's own page does not name itself.
    pub fn returned(&self, field: Option<&str>) -> bool {
        let Some(field) = field else { return self.game.is_none() };
        Url::parse(&format!("https://localhost/?{field}"))
            .is_ok_and(|url| url.query_pairs().eq([("site".into(), self.url.as_str().into())]))
    }

    /// Host without brackets, and port, for the connection.
    pub fn address(&self) -> (&str, u16) {
        let host = self.url.host_str().unwrap_or_default();
        let host = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')).unwrap_or(host);
        (host, self.url.port_or_known_default().unwrap_or(443))
    }

    pub fn socket(&self) -> String {
        let mut url = self.url.clone();
        if let Some((host, port)) = &self.game {
            url.query_pairs_mut()
                .append_pair("host", host)
                .append_pair("port", &port.to_string());
        }
        url.as_str().replacen("https", "wss", 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sites_are_strict_and_normalised() {
        for (text, page, address) in [
            ("https://game.example", "https://game.example/", ("game.example", 443)),
            (
                "HTTPS://Game.Example:443/",
                "https://game.example/",
                ("game.example", 443),
            ),
            (
                "https://game.example:8443/play/now",
                "https://game.example:8443/play/now/",
                ("game.example", 8443),
            ),
            (
                "https://game.example/a/../b/",
                "https://game.example/b/",
                ("game.example", 443),
            ),
            (
                "https://game.example/@me/",
                "https://game.example/@me/",
                ("game.example", 443),
            ),
            ("https://[::1]:8443/", "https://[::1]:8443/", ("::1", 8443)),
            ("https://127.0.0.1/", "https://127.0.0.1/", ("127.0.0.1", 443)),
            (
                "https://b\u{fc}cher.example",
                "https://xn--bcher-kva.example/",
                ("xn--bcher-kva.example", 443),
            ),
        ] {
            let site = Site::parse(text).unwrap();
            assert_eq!(site.page("7"), format!("{page}desktop#7"));
            assert_eq!(site.address(), address);
        }
        let long = |n: usize| format!("https://game.example/{}", "a".repeat(n - 21));
        assert!(Site::parse(&long(511)).is_ok());
        let grows = format!("https://game.example/{}/", "\u{fc}".repeat(200));
        assert!(grows.len() < MAX);
        for bad in [
            "",
            "https://",
            "https:///game.example/",
            "https:game.example",
            "http://game.example/",
            "wss://game.example/",
            "game.example",
            "https://me:hunter2@game.example/",
            "https://hunter2@game.example/",
            "https://@game.example/",
            "https://game.example/?hunter2",
            "https://game.example/?",
            "https://game.example/#hunter2",
            "https://game.example/#",
            "https://game.example:0/",
            "https://game.example:65536/",
            "https://[::1/",
            "https://game.example\\@other.example/",
            "https://game.example\\other/",
            " https://game.example/",
            "https://game.example/\n",
            "https://ga\tme.example/",
            &long(512), // One more with its closing slash.
            &long(513),
            &grows,
        ] {
            assert_eq!(Site::parse(bad).unwrap_err(), FORM, "{bad}");
        }
    }

    #[test]
    fn the_browser_must_return_from_the_same_site() {
        let preset = Site::tsunami();
        assert!(preset.returned(None));
        assert!(!preset.returned(Some("site=https%3A%2F%2Fsign.example%2F")));
        let site = Site::parse("https://Sign.example/in%20/a+b")
            .unwrap()
            .for_game("game.example", 4000);
        assert!(site.returned(Some("site=https%3A%2F%2Fsign.example%2Fin%2520%2Fa%2Bb%2F")));
        for bad in [
            None,
            Some("site="),
            Some("site=https%3A%2F%2Fsign.example%2F"),
            Some("site=https%3A%2F%2Fother.example%2Fin%2520%2Fa%2Bb%2F"),
            Some("site=https%3A%2F%2Fsign.example%2Fin%2520%2Fa%2Bb%2F&site=x"),
        ] {
            assert!(!site.returned(bad), "{bad:?}");
        }
    }

    #[test]
    fn only_a_chosen_site_is_told_the_game() {
        let preset = Site::tsunami();
        assert_eq!(preset.address(), ("client.thebigwave.net", 443));
        assert_eq!(preset.socket(), "wss://client.thebigwave.net/");
        assert_eq!(preset.page("7"), "https://client.thebigwave.net/desktop#7");
        let site = Site::parse("https://sign.example/in").unwrap();
        for (host, query) in [
            ("game.example", "host=game.example&port=4000"),
            ("2001:db8::1", "host=2001%3Adb8%3A%3A1&port=4000"),
            ("a&port=1%=\u{fc}", "host=a%26port%3D1%25%3D%C3%BC&port=4000"),
        ] {
            let site = site.clone().for_game(host, 4000);
            assert_eq!(site.socket(), format!("wss://sign.example/in/?{query}"));
            assert_eq!(site.page("7"), "https://sign.example/in/desktop#7");
        }
    }
}
