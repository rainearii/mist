//! Portable Windows sessions redirect profile directories. Run ShellExecute
//! in a clean child so the browser sees the signed-in user's environment.
//! Never temporarily mutate the multithreaded client's environment.

use crate::passkey_site::Site;

/// Longer addresses do not reach the browser from a portable session.
const MAX_URL: usize = 8192;

/// The sign-in page of an OpenID provider, with what oidc.rs adds to it. The provider
/// chooses the rest of the address, so only an https page can be opened this way.
fn valid_provider(text: &str) -> bool {
    let Ok(url) = url::Url::parse(text) else {
        return false;
    };
    let only = |name: &str| {
        let mut values = url.query_pairs().filter(|(key, _)| key == name).map(|(_, value)| value);
        values.next().filter(|_| values.next().is_none())
    };
    url.as_str() == text
        && text.len() <= MAX_URL
        && text.bytes().all(|byte| byte.is_ascii_graphic())
        && url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
        && only("response_type").is_some_and(|kind| kind == "code")
        && only("code_challenge_method").is_some_and(|method| method == "S256")
        && only("redirect_uri").is_some_and(|back| {
            back.strip_prefix("http://127.0.0.1:")
                .and_then(|rest| rest.strip_suffix("/callback"))
                .and_then(|port| port.parse::<u16>().ok())
                .is_some_and(|port| port != 0 && *back == format!("http://127.0.0.1:{port}/callback"))
        })
}

pub(crate) fn valid_target(url: &str) -> bool {
    let valid_id = |id: &str| id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase());
    if let Some((site, id)) = url.split_once("desktop#") {
        // Only the exact form that Site itself produces.
        return valid_id(id) && Site::parse(site).is_ok_and(|site| site.page(id) == url);
    }
    if url.starts_with("https://") {
        return valid_provider(url);
    }
    let Some((base, code)) = url.split_once("/launch/") else {
        return false;
    };
    valid_id(code)
        && base
            .strip_prefix("http://127.0.0.1:")
            .and_then(|port| port.parse::<u16>().ok())
            .is_some_and(|port| port != 0 && base == format!("http://127.0.0.1:{port}"))
}

#[cfg(windows)]
pub const HELPER: &str = "--mist-browser-handoff";

/// The desktop program runs the client with this for a page that it links to.
#[cfg(windows)]
pub const PAGE: &str = "--mist-web-page";

#[cfg(any(windows, test))]
pub fn valid_page(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|page| page.as_str() == url && matches!(page.scheme(), "http" | "https"))
}

#[cfg(windows)]
pub fn dispatch(valid: fn(&str) -> bool) -> std::process::ExitCode {
    use std::{io::Read, process::ExitCode};
    let mut url = String::new();
    // One more, so that a longer address is refused and not cut off.
    if std::io::stdin()
        .take(MAX_URL as u64 + 1)
        .read_to_string(&mut url)
        .is_ok()
        && valid(&url)
        && crate::bridge::shell_open(&url)
    {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(windows)]
pub fn open(url: &str) -> std::io::Result<bool> {
    use std::{
        io::Write,
        os::windows::process::CommandExt,
        process::{Command, Stdio},
    };
    if !valid_target(url) {
        return Ok(false);
    }
    let mut cmd = Command::new(std::env::current_exe()?);
    crate::user_environment::restore(&mut cmd)?;
    // No login ID or web console token in the helper's arguments or environment.
    let mut child = cmd
        .arg(HELPER)
        .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let sent = child.stdin.take().unwrap().write_all(url.as_bytes());
    let status = child.wait()?;
    sent?;
    Ok(status.success())
}

#[test]
fn a_page_must_be_a_web_address() {
    for good in ["https://mu-index.com/g/tsunami", "http://game.example/"] {
        assert!(valid_page(good), "{good}");
    }
    for bad in [
        "file:///c:/windows/system32/calc.exe",
        "calc.exe",
        "ms-settings:",
        "https://a.example/ b",
        "",
    ] {
        assert!(!valid_page(bad), "{bad}");
    }
}

#[test]
fn handoff_only_accepts_generated_url_forms() {
    let id = "ab".repeat(32);
    assert!(valid_target(&format!("https://client.thebigwave.net/desktop#{id}")));
    assert!(valid_target(&format!("https://sign.example:8443/in/desktop#{id}")));
    assert!(valid_target(&format!("http://127.0.0.1:8000/launch/{id}")));
    assert!(!valid_target(&format!("http://127.0.0.1:8000/#{id}")));
    assert!(!valid_target(&format!("http://127.0.0.1:0/launch/{id}")));
    assert!(!valid_target(&format!("http://127.0.0.1:80@evil/launch/{id}")));
    for base in [
        "file:///tmp/example",
        "https://client.thebigwave.net/desktop?redirect=bad",
        "http://client.thebigwave.net/desktop",
        "https://client.thebigwave.net/other",
        "https://me@client.thebigwave.net/desktop",
        "https://client.thebigwave.net/in/../desktop",
        "https://client.thebigwave.net/desktop#desktop",
        "http://127.0.0.1:0/",
        "http://127.0.0.1:80@evil/",
        "http://127.0.0.1:8000/\0",
    ] {
        assert!(!valid_target(&format!("{base}#{id}")));
    }
    assert!(!valid_target("https://client.thebigwave.net/desktop#short"));
    assert!(!valid_target(&format!("http://127.0.0.1:8000/launch/{id}\n")));
    assert!(!valid_target(&format!("http://127.0.0.1:8000/launch/{id}#extra")));
}

#[test]
fn handoff_accepts_the_page_of_an_openid_provider() {
    const BACK: &str = "redirect_uri=http%3A%2F%2F127.0.0.1%3A40000%2Fcallback";
    let good = format!("https://id.example/authorize?tenant=a&response_type=code&{BACK}&code_challenge_method=S256");
    assert!(valid_target(&good));
    for (from, to) in [
        ("https://", "http://"),
        ("https://", "file://"),
        ("https://", "https://me@"),
        ("https://", "https://:word@"),
        ("https://", "HTTPS://"),
        ("response_type=code&", ""),
        ("response_type=code", "response_type=token"),
        ("tenant=a", "response_type=token"),
        ("=S256", "=plain"),
        (&format!("&{BACK}"), ""),
        ("tenant=a", BACK),
        ("127.0.0.1", "evil.example"),
        ("127.0.0.1", "127.0.0.1%3A80%40evil.example"),
        ("40000", "0"),
        ("40000", "040000"),
        ("%2Fcallback", "%2Fother"),
        ("tenant=a", "tenant=a b"),
        ("tenant=a", "tenant=ü"),
        ("tenant=a", "tenant=\"a\""),
        ("tenant=a", &"a".repeat(MAX_URL)),
        ("=S256", "=S256#part"),
        ("=S256", "=S256\n"),
    ] {
        let bad = good.replacen(from, to, 1);
        assert!(bad != good && !valid_target(&bad), "{bad}");
    }
}

// Never take an executable path from the webview, a game or a profile.
// Resolve the user's one-time selection before requesting a login ID.
#[cfg(windows)]
#[cfg_attr(test, allow(dead_code))]
pub fn choose() -> Option<std::path::PathBuf> {
    let path = crate::file_dialog::windows_picker::choose(
        None,
        false,
        None,
        "Choose the installed browser (Floorp, Firefox, Chrome, Edge, Brave or Vivaldi)",
        None,
    )
    .ok()??;
    supported(&path).then_some(path)
}

fn supported(path: &std::path::Path) -> bool {
    path.file_name().is_some_and(|name| {
        [
            "floorp.exe",
            "firefox.exe",
            "chrome.exe",
            "msedge.exe",
            "brave.exe",
            "vivaldi.exe",
        ]
        .iter()
        .any(|item| name.eq_ignore_ascii_case(item))
    })
}

#[cfg(windows)]
#[cfg_attr(test, allow(dead_code))]
pub fn launch_selected(path: &std::path::Path, url: &str) -> std::io::Result<()> {
    use std::process::{Command, Stdio};
    if !matches!(path.components().next(),Some(std::path::Component::Prefix(p)) if matches!(p.kind(),std::path::Prefix::Disk(_)))
        || !path.is_absolute()
        || !path.is_file()
        || !supported(path)
        || !valid_target(url)
        || !url.starts_with("https://")
    {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    let mut cmd = Command::new(path);
    crate::user_environment::restore(&mut cmd)?;
    cmd.current_dir(path.parent().unwrap())
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(())
}

#[test]
fn only_known_browser_names_are_accepted() {
    for name in ["Floorp.exe", "firefox.exe"] {
        assert!(supported(name.as_ref()));
    }
    for name in ["cmd.exe", "floorp.exe.cmd", "fake-firefox.exe"] {
        assert!(!supported(name.as_ref()));
    }
}
