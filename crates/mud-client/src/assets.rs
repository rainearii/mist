//! Data-only bundles pinned by the explicitly trusted startup package.
#[cfg(target_os = "emscripten")]
use crate::web::reqwest;
use mud_package::Package;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, io};

pub struct Manifest(BTreeMap<String, Bundle>);

#[derive(Deserialize, Clone, Debug)]
pub struct Bundle {
    pub name: String,
    pub bytes: usize,
    pub sha256: String,
    #[serde(skip)]
    pub url: String,
    pub files: BTreeMap<String, usize>,
}

pub fn digest(data: &[u8]) -> String {
    digest_hex(Sha256::digest(data))
}

pub fn digest_hex(bytes: impl IntoIterator<Item = u8>) -> String {
    use std::fmt::Write;
    let mut hex = String::with_capacity(64);
    for byte in bytes {
        write!(hex, "{byte:02x}").unwrap();
    }
    hex
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn reserved(name: &str) -> bool {
    let upper = name.split('.').next().unwrap_or_default().to_ascii_uppercase();
    matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || matches!(
            upper.as_bytes(),
            [b'C', b'O', b'M', b'0'..=b'9'] | [b'L', b'P', b'T', b'0'..=b'9']
        )
}

impl Manifest {
    pub fn parse(data: &[u8]) -> io::Result<Self> {
        #[derive(Deserialize)]
        struct Index {
            base: String,
            artwork: Vec<Bundle>,
            map: Option<Bundle>,
        }
        let index: Index = serde_json::from_slice(data)?;
        let base = reqwest::Url::parse(&index.base).map_err(|_| invalid("invalid asset base URL"))?;
        if base.scheme() != "https"
            || !index.base.ends_with('/')
            || !base.username().is_empty()
            || base.password().is_some()
            || base.query().is_some()
            || base.fragment().is_some()
            || !base.path().ends_with('/')
        {
            return Err(invalid("expected an HTTPS asset directory"));
        }
        let mut bundles = BTreeMap::new();
        for mut bundle in index.artwork.into_iter().chain(index.map) {
            if bundle.name.is_empty()
                || bundle.name.len() > 200
                || reserved(&bundle.name)
                || !bundle
                    .name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
                || !(1..=32 * 1024 * 1024).contains(&bundle.bytes)
                || bundle.sha256.len() != 64
                || !bundle.sha256.bytes().all(|c| c.is_ascii_hexdigit())
            {
                return Err(invalid("invalid asset name, length or SHA-256 digest"));
            }
            if bundle.files.is_empty()
                || bundle.files.iter().any(|(file, size)| {
                    *size > 16 * 1024 * 1024
                        || file.contains(['\\', ':'])
                        || file.chars().any(char::is_control)
                        || file.split('/').any(|part| {
                            part.is_empty()
                                || part.ends_with(['.', ' '])
                                || reserved(part)
                                || part.contains(['<', '>', '|', '"', '*', '?'])
                        })
                        || !matches!(file.rsplit_once('.'), Some((_, "json" | "png" | "svg" | "glb")))
                })
            {
                return Err(invalid("invalid artwork or map file declaration"));
            }
            bundle.sha256.make_ascii_lowercase();
            bundle.url = format!("{}{}.mpackage", index.base, bundle.name);
            if bundles.insert(bundle.url.clone(), bundle).is_some() {
                return Err(invalid("duplicate asset bundle"));
            }
        }
        Ok(Self(bundles))
    }

    pub fn lookup(&self, url: &str) -> Option<Bundle> {
        self.0.get(url).cloned()
    }

    pub fn bundles(&self) -> impl Iterator<Item = &Bundle> {
        self.0.values()
    }
}

impl Bundle {
    /// Authenticate the archive before decompression. Only declared data
    /// files are returned to the host, never XML or configuration scripts.
    pub fn verify(&self, data: &[u8]) -> io::Result<Package> {
        if data.len() != self.bytes {
            return Err(invalid("asset archive length mismatch"));
        }
        if digest(data) != self.sha256 {
            return Err(invalid("asset archive SHA-256 mismatch"));
        }
        let mut package = Package::from_bytes(data)?;
        if package.name != self.name
            || !package.scripts.is_empty()
            || !package.aliases.is_empty()
            || !package.keys.is_empty()
            || !package.buttons.is_empty()
            || !package.triggers.is_empty()
            || !package.timers.is_empty()
            || !package.skipped.is_empty()
        {
            return Err(invalid("expected a matching data-only package"));
        }
        for file in ["config.lua", "MANIFEST.json", &format!("{}.xml", self.name)] {
            package.files.remove(file);
        }
        if self.files.len() != package.files.len()
            || self
                .files
                .iter()
                .any(|(name, size)| package.files.get(name).map(Vec::len) != Some(*size))
        {
            return Err(invalid("asset files do not match manifest"));
        }
        Ok(package)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::{Cursor, Write};
    use zip::{write::SimpleFileOptions, ZipWriter};

    fn archive(xml: &str, extra: bool) -> Vec<u8> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let mut files = vec![("Art.xml", xml), ("assets/icon.svg", "<svg/>")];
        if extra {
            files.push(("unexpected.png", "other"));
        }
        for (path, content) in files {
            zip.start_file(path, SimpleFileOptions::default()).unwrap();
            zip.write_all(content.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    fn index(bytes: &[u8]) -> serde_json::Value {
        json!({"base":"https://example.org/assets/", "artwork":[{
            "name":"Art","bytes":bytes.len(),"sha256":digest(bytes),
            "files":{"assets/icon.svg":6}
        }]})
    }

    fn bundle(data: &[u8]) -> Bundle {
        Manifest::parse(index(data).to_string().as_bytes())
            .unwrap()
            .lookup("https://example.org/assets/Art.mpackage")
            .unwrap()
    }

    #[test]
    fn map_is_optional_and_names_must_be_unique() {
        assert_eq!(
            digest(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let mut source = index(b"abc");
        source["map"] = source["artwork"][0].clone();
        assert!(Manifest::parse(source.to_string().as_bytes()).is_err());
        source["map"]["name"] = json!("Map");
        let manifest = Manifest::parse(source.to_string().as_bytes()).unwrap();
        assert_eq!(manifest.bundles().count(), 2);
        assert!(manifest.lookup("https://example.org/assets/Map.mpackage").is_some());
        assert!(manifest.lookup("https://other.org/assets/Map.mpackage").is_none());
    }

    #[test]
    fn verifies_length_and_digest_before_reading_zip() {
        let mut data = archive("<MudletPackage/>", false);
        let art = bundle(&data);
        let package = art.verify(&data).unwrap();
        assert_eq!(package.files.len(), 1);
        assert_eq!(package.files["assets/icon.svg"], b"<svg/>");
        data[0] ^= 1;
        assert!(art.verify(&data).unwrap_err().to_string().contains("SHA-256"));
        data.pop();
        assert!(art.verify(&data).unwrap_err().to_string().contains("length"));
    }

    #[test]
    fn rejects_unsafe_declarations() {
        let mut manifest = index(b"payload");
        for bad in ["CON", "..", "a/b", "a?b", "a:b", "LPT1", "\\data"] {
            manifest["artwork"][0]["name"] = json!(bad);
            assert!(Manifest::parse(manifest.to_string().as_bytes()).is_err());
        }
        manifest["artwork"][0]["name"] = json!("Art");
        for bad in ["../data.svg", "data.lua", "a//b.png", "a:/b.png", "\\b.json", "/a.png"] {
            manifest["artwork"][0]["files"] = json!({(bad):6});
            assert!(Manifest::parse(manifest.to_string().as_bytes()).is_err());
        }
        let mut manifest = index(b"payload");
        for bad in [
            "http://example.org/",
            "https://user@example.org/",
            "https://example.org/?x=/",
        ] {
            manifest["base"] = json!(bad);
            assert!(Manifest::parse(manifest.to_string().as_bytes()).is_err());
        }
    }

    #[test]
    fn even_pinned_archives_must_match_data_inventory() {
        let extra = archive("<MudletPackage/>", true);
        assert!(bundle(&extra).verify(&extra).is_err());
        let script = archive(
            "<MudletPackage><ScriptPackage><Script><name>boot</name></Script></ScriptPackage></MudletPackage>",
            false,
        );
        assert!(bundle(&script).verify(&script).is_err());
        for action in [
            r#"<TimerPackage><Timer isActive="yes"><time>00:00:05</time><command>look</command></Timer></TimerPackage>"#,
            r#"<TriggerPackage><Trigger isActive="yes"><regexCodeList><string>!</string></regexCodeList><regexCodePropertyList><integer>0</integer></regexCodePropertyList></Trigger></TriggerPackage>"#,
            r#"<TriggerPackage><Trigger isActive="yes" isMultiline="yes"/></TriggerPackage>"#,
        ] {
            let data = archive(&format!("<MudletPackage>{action}</MudletPackage>"), false);
            assert!(bundle(&data).verify(&data).is_err());
        }
        let data = archive("<MudletPackage/>", false);
        let mut art = bundle(&data);
        art.files.insert("assets/icon.svg".into(), 1);
        assert!(art.verify(&data).is_err());
        let mut art = bundle(&data);
        art.name = "Other".into();
        assert!(art.verify(&data).is_err());
    }
}
