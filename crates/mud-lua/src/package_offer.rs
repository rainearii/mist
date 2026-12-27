//! Reads the packages a game offers, in the two forms Mudlet accepts:
//! GMCP `Client.GUI` and ATCP `Client.GUI`. Nothing is fetched here. The host
//! asks the player. The address in GMCP `Client.Map` is read here too.
use crate::json::{decode_text, gui_json};
use mud_core::hidden;
use serde_json::Value;
use std::borrow::Cow;
use unicode_normalization::UnicodeNormalization;

const VERSION: usize = 64;
const DESCRIPTION: usize = 600;
const NAME: usize = 100;
const ADDRESS: usize = 4096;

/// What the game sent, cut to a safe length and without control characters.
/// `url` is unchecked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageOffer {
    /// From the file name in the address. Empty if it gives none.
    pub name: String,
    pub version: String,
    pub url: String,
    pub description: String,
    /// False: install it if missing, but leave an installed copy alone.
    pub upgrade: bool,
}

/// A package name for comparing: Windows gives names that differ only in case the
/// same folder. As there, "ß" is not "SS". Accents written in two ways are the same.
pub fn folded(name: &str) -> String {
    let upper = |c: char| {
        let mut upper = c.to_uppercase();
        upper.next().filter(|_| upper.next().is_none()).unwrap_or(c)
    };
    name.nfc().map(upper).collect()
}

pub fn same_name(a: &str, b: &str) -> bool {
    folded(a) == folded(b)
}

fn plain(text: &str, limit: usize) -> String {
    let words = text.split(|c: char| c.is_whitespace() || c.is_control());
    let mut result = String::new();
    for word in words.filter(|w| !w.is_empty()) {
        if !result.is_empty() {
            result.push(' ');
        }
        result.extend(word.chars().filter(|&c| !hidden(c)));
        if result.chars().count() > limit {
            result = result.chars().take(limit - 1).collect();
            result.push('…');
            break;
        }
    }
    result.trim().into()
}

fn percent_decoded(text: &str) -> String {
    let mut bytes = Vec::new();
    let mut rest = text.as_bytes();
    while let [first, tail @ ..] = rest {
        let hex = |b: u8| char::from(b).to_digit(16);
        if let (b'%', [a, b, after @ ..]) = (first, tail) {
            if let (Some(a), Some(b)) = (hex(*a), hex(*b)) {
                bytes.push((a * 16 + b) as u8);
                rest = after;
                continue;
            }
        }
        bytes.push(*first);
        rest = tail;
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Mudlet's rule: the last part of the address, without the file type and dots.
fn name(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or_default();
    let Some((_, path)) = path.split_once("://").and_then(|(_, rest)| rest.split_once('/')) else {
        return String::new();
    };
    let mut name = percent_decoded(path.rsplit('/').next().unwrap_or_default());
    for end in [".zip", ".trigger", ".xml", ".mpackage"] {
        let at = name.len().saturating_sub(end.len());
        if name.get(at..).is_some_and(|tail| tail.eq_ignore_ascii_case(end)) {
            name.truncate(at);
        }
    }
    name.retain(|c| !matches!(c, '/' | '\\' | '.'));
    if name.chars().any(hidden) || name.chars().count() > NAME {
        return String::new();
    }
    name.trim().into()
}

fn offer(version: &str, url: &str, description: &str, upgrade: bool) -> Option<PackageOffer> {
    let (version, url) = (plain(version, VERSION), url.trim());
    (!version.is_empty() && !url.is_empty() && url.len() <= ADDRESS).then(|| PackageOffer {
        name: name(url),
        version,
        url: url.into(),
        description: plain(description, DESCRIPTION),
        upgrade,
    })
}

fn after_name<'a>(message: &'a str, name: &str) -> Option<&'a str> {
    let (start, _) = message.split_at_checked(name.len())?;
    let (header, body) = message.split_once(|c: char| c.is_ascii_whitespace())?;
    (start.eq_ignore_ascii_case(name) && header.len() <= 1024).then_some(body)
}

/// `<version>\n<url>`
fn lines(body: &str) -> Option<PackageOffer> {
    let (version, rest) = body.split_once('\n')?;
    offer(version, rest.lines().next()?, "", true)
}

fn gmcp_text(bytes: &[u8]) -> Cow<'_, str> {
    let bytes = bytes.split(|&b| b == 0).next().unwrap_or_default();
    String::from_utf8_lossy(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
}

/// The address in GMCP `Client.Map {"url":"..."}`, unchecked. Mudlet takes
/// nothing but this object.
pub fn map(bytes: &[u8]) -> Option<String> {
    let message = gmcp_text(bytes);
    let map: Value = serde_json::from_str(&gui_json(after_name(&message, "Client.Map")?, false)).ok()?;
    let url = map.as_object()?.get("url")?.as_str()?.trim();
    (!url.is_empty() && url.len() <= ADDRESS).then(|| url.into())
}

/// GMCP: a JSON object, or the older two lines.
pub fn gmcp(bytes: &[u8]) -> Option<PackageOffer> {
    let message = gmcp_text(bytes);
    let body = after_name(&message, "Client.GUI")?;
    let Ok(Value::Object(gui)) = serde_json::from_str(&gui_json(body, false)) else {
        return lines(body);
    };
    let text = |key: &str| match gui.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    };
    let declined = |key: &str| match gui.get(key) {
        Some(Value::Bool(on)) => !on,
        Some(Value::String(s)) => s.trim().eq_ignore_ascii_case("false"),
        _ => false,
    };
    offer(
        &text("version"),
        &text("url"),
        &text("description"),
        !declined("upgrade"),
    )
}

/// ATCP: the two lines, in the game's own text encoding.
pub fn atcp(encoding: &str, bytes: &[u8]) -> Option<PackageOffer> {
    lines(after_name(&decode_text(encoding, bytes), "Client.GUI")?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_map_offer_is_an_object_with_an_address() {
        let read = |text: &str| map(text.as_bytes());
        let url = Some("https://game.test/map.xml".to_owned());
        assert_eq!(read(r#"Client.Map {"url":"https://game.test/map.xml"}"#), url);
        assert_eq!(read(r#"client.map { "url": " https://game.test/map.xml " }"#), url);
        for bad in [
            "Client.Map",
            "Client.Map https://game.test/map.xml",
            "Client.Map 39\nhttps://game.test/map.xml",
            r#"Client.Map ["https://game.test/map.xml"]"#,
            r#"Client.Map {"url":7}"#,
            r#"Client.Map {"url":" "}"#,
            r#"Client.GUI {"url":"https://game.test/map.xml"}"#,
        ] {
            assert_eq!(read(bad), None, "{bad}");
        }
        let long = format!(r#"Client.Map {{"url":"https://game.test/{}"}}"#, "a".repeat(ADDRESS));
        assert_eq!(read(&long), None);
    }

    #[test]
    fn reads_each_form_mudlet_accepts() {
        let o = gmcp(br#"Client.GUI {"version":"39","url":"https://game.test/files/Our%20Map.mpackage"}"#).unwrap();
        assert_eq!((&*o.name, &*o.version, o.upgrade), ("Our Map", "39", true));
        let o = gmcp(b"client.gui { \"version\": 39, \"url\": \"https://game.test/a.b.ZIP\", \"upgrade\": \"False\", \"description\": \"A\\u202e map\\n\\u0007and more\" }").unwrap();
        assert_eq!((&*o.name, &*o.version, o.upgrade), ("ab", "39", false));
        assert_eq!(o.description, "A map and more");
        let o = gmcp(b"Client.GUI 7\nhttps://game.test/ui.xml\r\n").unwrap();
        assert_eq!(
            (&*o.name, &*o.version, &*o.url),
            ("ui", "7", "https://game.test/ui.xml")
        );
        let o = atcp("ISO-8859-1", b"Client.GUI 7\nhttps://game.test/caf\xe9.zip").unwrap();
        assert_eq!((&*o.name, &*o.version), ("café", "7"));
    }

    #[test]
    fn leaves_out_incomplete_and_misleading_offers() {
        for bad in [
            &br#"Client.GUI {"version":"39"}"#[..],
            br#"Client.GUI {"url":"https://game.test/ui.zip"}"#,
            b"Client.GUI 39",
            b"Client.GUI",
            b"Client.Map 39\nhttps://game.test/ui.zip",
        ] {
            assert_eq!(gmcp(bad), None);
        }
        let long = format!("Client.GUI 1\nhttps://game.test/{}.zip", "a".repeat(101));
        assert_eq!(gmcp(long.as_bytes()).unwrap().name, "");
        assert_eq!(
            gmcp("Client.GUI 1\nhttps://game.test/a%E2%80%AEb.zip".as_bytes())
                .unwrap()
                .name,
            ""
        );
        assert_eq!(gmcp(b"Client.GUI 1\nhttps://game.test").unwrap().name, "");
        let text = format!(
            r#"Client.GUI {{"version":"{0}","url":"https://game.test/a.zip","description":"{0}"}}"#,
            "x".repeat(9000)
        );
        let o = gmcp(text.as_bytes()).unwrap();
        assert_eq!((o.version.chars().count(), o.description.chars().count()), (64, 600));
    }
}
