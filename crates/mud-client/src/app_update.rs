//! Finds and downloads a newer version of the Android app, from the signed feed that the desktop programs use.
//! The app runs this program for it, because Android checks Ed25519 signatures only from version 13 on.
//! Android then checks the app's own signature, as for every installation.
use crate::Result;
use mud_feed::{install, Program, Source};
use serde::Deserialize;
use std::{ffi::OsString, io::Write, path::Path};

#[cfg(target_os = "android")]
pub const SWITCH: &str = "--app-update";
const PLATFORM: &str = "android";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    sequence: u64,
    platform: String,
    app: Program,
}

/// `FEED KEY BUILD [FILE]`: prints the number and size of a version newer than BUILD, or nothing, and
/// then downloads it into the new FILE.
pub fn run(args: &[OsString], out: impl Write) -> Result<()> {
    #[cfg(target_os = "android")]
    let prepare = |builder: reqwest::blocking::ClientBuilder| match crate::transport::tls_config(None) {
        Ok(config) => builder.tls_backend_preconfigured(config),
        // build() then fails instead of asking the system, which this program cannot reach.
        Err(_) => builder.tls_backend_preconfigured(()),
    };
    #[cfg(not(target_os = "android"))]
    let prepare = |builder| builder;
    let [feed, key, build, file @ ..] = args else {
        return Err("incomplete update request".into());
    };
    let text = |value: &OsString| value.to_str().map(str::to_owned).ok_or("invalid update request");
    let source = Source::new(&text(feed)?, prepare)?;
    newer(
        &source,
        &text(key)?,
        text(build)?.parse()?,
        file.first().map(Path::new),
        out,
    )
}

fn newer(source: &Source, key: &str, build: u64, file: Option<&Path>, mut out: impl Write) -> Result<()> {
    let manifest: Manifest = serde_json::from_slice(&source.signed(key, PLATFORM)?)?;
    if manifest.platform != PLATFORM {
        return Err("the update is for another system".into());
    }
    let n = manifest.sequence;
    if n <= build {
        return Ok(());
    }
    writeln!(out, "{n} {}", manifest.app.bytes)?;
    out.flush()?;
    if let Some(file) = file {
        let name = format!("mist-android-{n}.apk");
        let result = install(source, &source.program(n, &name, &name), &manifest.app, file);
        if result.is_err() {
            let _ = std::fs::remove_file(file);
        }
        result?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    use serde_json::json;
    use sha2::{Digest, Sha256};
    use std::fs;

    #[test]
    fn only_a_signed_newer_app_is_downloaded() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let signer = SigningKey::from_bytes(&[7; 32]);
        let key = hex(signer.verifying_key().as_bytes());
        let apk = b"the new app";
        let publish = |platform: &str, signer: &SigningKey| -> Result<()> {
            let list =
                json!({"sequence":12,"platform":platform,"app":{"bytes":apk.len(),"sha256":hex(&Sha256::digest(apk))}});
            fs::write(folder.path().join("latest.json"), list.to_string())?;
            fs::write(
                folder.path().join("latest.sig"),
                signer.sign(list.to_string().as_bytes()).to_bytes(),
            )?;
            Ok(())
        };
        publish(PLATFORM, &signer)?;
        fs::create_dir(folder.path().join("12"))?;
        let there = folder.path().join("12/mist-android-12.apk");
        fs::write(&there, apk)?;
        let file = folder.path().join("update.apk");
        let ask = |build: &str, file: Option<&Path>| -> Result<String> {
            let mut args: Vec<OsString> = vec![folder.path().into(), key.clone().into(), build.into()];
            args.extend(file.map(Into::into));
            let mut said = Vec::new();
            run(&args, &mut said)?;
            Ok(String::from_utf8(said)?)
        };
        assert_eq!(ask("11", None)?, "12 11\n");
        assert!(!file.exists());
        for same_or_older in ["12", "13"] {
            assert_eq!(ask(same_or_older, Some(&file))?, "");
            assert!(!file.exists());
        }
        assert_eq!(ask("11", Some(&file))?, "12 11\n");
        assert_eq!(fs::read(&file)?, apk);
        // A file that is there already is neither trusted nor overwritten.
        fs::write(&file, "older")?;
        assert!(ask("11", Some(&file)).is_err());
        let _ = fs::remove_file(&file);
        for bad in [&b"the bad app"[..], b"short", b"the new app and more"] {
            fs::write(&there, bad)?;
            assert!(ask("11", Some(&file)).is_err(), "{bad:?}");
            assert!(!file.exists(), "{bad:?}");
        }
        fs::write(&there, apk)?;
        // Signed, but for another system, and then by somebody else.
        publish("linux-x86_64", &signer)?;
        assert!(ask("11", Some(&file)).is_err());
        publish(PLATFORM, &SigningKey::from_bytes(&[8; 32]))?;
        assert!(ask("11", Some(&file)).is_err());
        assert!(!file.exists());
        Ok(())
    }
}
