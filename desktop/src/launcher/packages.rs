//! Only the local launcher can request offline package operations. No
//! connection arguments, executable paths or script strings pass through.
use super::{Launcher, Result};
use serde::Deserialize;
use std::{path::Path, process::Stdio};

/// What the startup package dialog may ask for. Changes name the list revision they were based on.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Request {
    List {},
    Review {
        archive: String,
    },
    Pin {
        archive: String,
        sha256: String,
        revision: String,
    },
    Forget {
        name: String,
        revision: String,
    },
}

fn checked(state: &Launcher, value: &str, ext: &str) -> Result<String> {
    let value = state.expand(value)?;
    let path = Path::new(&value);
    if !path.is_absolute()
        || value.len() > 4096
        || value.chars().any(char::is_control)
        || !path.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext))
    {
        return Err(format!("Choose a .{ext} file. Relative paths require portable mode."));
    }
    Ok(value)
}

fn candidate(state: &Launcher, path: &str) -> Result<String> {
    checked(state, path, "mpackage")
        .or_else(|_| checked(state, path, "xml"))
        .map_err(|_| "Choose a .mpackage archive or a Mudlet .xml file. Relative paths require portable mode.".into())
}

/// Builds the client arguments for a request. Every value is checked, because it comes from the webview.
pub(super) fn args(state: &Launcher, list: &str, request: Request) -> Result<Vec<String>> {
    let mut args = vec!["--startup-packages".into(), checked(state, list, "json")?];
    match request {
        Request::List {} => {}
        Request::Review { archive } => args.extend(["--review".into(), candidate(state, &archive)?]),
        Request::Pin {
            archive,
            sha256,
            revision,
        } => args.extend(["--pin".into(), candidate(state, &archive)?, sha256, revision]),
        Request::Forget { name, revision } => args.extend(["--forget".into(), name, revision]),
    }
    if args
        .iter()
        .any(|arg| arg.is_empty() || arg.len() > 4096 || arg.chars().any(char::is_control))
    {
        return Err("Invalid package argument.".into());
    }
    Ok(args)
}

/// Runs the client for one offline package operation and returns its JSON reply.
pub(super) fn run(args: Vec<String>) -> Result<serde_json::Value> {
    serde_json::from_slice(&output(args)?).map_err(|_| "Unexpected response from mist-client.".into())
}

/// Runs the client without a connection and returns what it prints.
pub(super) fn output(args: Vec<String>) -> Result<Vec<u8>> {
    let output = crate::background_command(crate::client_path().map_err(|e| e.to_string())?)
        .args(args)
        .env_remove("MUD_PROFILE_PIPE")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr)
            .trim()
            .chars()
            .take(500)
            .collect());
    }
    if output.stdout.len() > 1024 * 1024 {
        return Err("Package list too large for preview.".into());
    }
    Ok(output.stdout)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn portable_package_operation_is_fixed_and_scoped() {
        let tmp = tempfile::tempdir().unwrap();
        let launcher = Launcher::new(Some(tmp.path().to_owned())).unwrap();
        let review = || Request::Review {
            archive: "Some Pack.mpackage".into(),
        };
        let a = args(&launcher, "list.json", review()).unwrap();
        assert_eq!(a[0], "--startup-packages");
        assert_eq!(Path::new(&a[1]), tmp.path().join("list.json"));
        assert_eq!(a[2], "--review");
        assert_eq!(Path::new(&a[3]), tmp.path().join("Some Pack.mpackage"));
        assert!(candidate(&launcher, "Harbour.XML").is_ok());
        assert!(candidate(&launcher, "../Harbour.xml").is_err());
        assert!(candidate(&launcher, "Hero.lua").is_err());
        for path in ["../list.json", "--script", "archive.mpackage"] {
            assert!(args(&launcher, path, review()).is_err());
        }
        assert!(serde_json::from_str::<Request>(r#"{"kind":"list","args":["--script"]}"#).is_err());
    }
}
