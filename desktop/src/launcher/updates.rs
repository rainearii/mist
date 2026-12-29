//! Launcher-only portable maintenance. The running program's path anchors
//! discovery. Never look up a program on PATH or accept a path from the page.
use super::{Launcher, Result};
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    io::Read,
    path::{Path, PathBuf},
    process::Stdio,
};

pub(super) const INVALID: &str = "Could not verify the portable folder. Start the launcher using mist.";
const FAILED: &str = "Maintenance failed. Check the update configuration and connection, then try again.";
const NO_FEED: &str = "No regular updates.json file was found.";

/// What the page may ask of the portable starter. Each action maps to one fixed argument.
#[derive(Debug, Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Status,
    Check,
    Install,
    Rollback,
    Enable,
    Disable,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Selection {
    pub(super) current: u64,
    pub(super) previous: Option<u64>,
    pub(super) highest: u64,
}

// Use strings for release numbers so JS cannot round a u64.
#[derive(Debug, Serialize)]
pub struct View {
    running: String,
    selected: String,
    previous: Option<String>,
    configured: bool,
    automatic: bool,
    available: Option<String>,
}

pub(super) struct Folder {
    pub(super) running: u64,
    pub(super) root: PathBuf,
    pub(super) tool: PathBuf,
}

pub(super) fn program(name: &str) -> String {
    format!("{name}{}", env::consts::EXE_SUFFIX)
}

fn regular(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|meta| meta.is_file())
}

impl Folder {
    fn locate(exe: &Path, data: &Path) -> Option<Self> {
        let release = exe.parent()?;
        let versions = release.parent()?;
        let root = versions.parent()?;
        let running = release.file_name()?.to_str()?.parse::<u64>().ok()?;
        let tool = root.join(program("mist"));
        if !exe.is_absolute()
            || !data.is_absolute()
            || data != root.join("data")
            || running == 0
            || release != root.join("versions").join(running.to_string())
            || exe != release.join(program("mist-desktop"))
            || !regular(exe)
            || !regular(&tool)
            || ![data, versions, release]
                .iter()
                .all(|path| path.symlink_metadata().is_ok_and(|meta| meta.is_dir()))
        {
            return None;
        }
        Some(Self {
            running,
            root: root.to_owned(),
            tool,
        })
    }

    pub(super) fn selection(&self) -> Option<Selection> {
        let path = self.root.join("active.json");
        if !regular(&path) {
            return None;
        }
        let mut bytes = Vec::new();
        fs::File::open(path).ok()?.take(16385).read_to_end(&mut bytes).ok()?;
        if bytes.len() > 16384 {
            return None;
        }
        let state: Selection = serde_json::from_slice(&bytes).ok()?;
        (state.current > 0
            && state.current <= state.highest
            && self.running <= state.highest
            && state.previous.is_none_or(|p| p > 0 && p < state.current))
        .then_some(state)
    }

    fn run(&self, action: Action) -> Result<View> {
        let mut state = self.selection().ok_or(INVALID)?;
        let configured = regular(&self.root.join("updates.json"));
        if !configured
            && matches!(
                action,
                Action::Check | Action::Install | Action::Enable | Action::Disable
            )
        {
            return Err(NO_FEED.into());
        }
        let flag = match action {
            Action::Status => None,
            Action::Enable => Some("--enable-auto-update"),
            Action::Disable => Some("--disable-auto-update"),
            Action::Check => Some("--check-update"),
            Action::Install => Some("--update"),
            Action::Rollback if state.previous.is_some() => Some("--rollback"),
            Action::Rollback => return Err("There is no previous release to restore.".into()),
        };
        let mut available = None;
        if let Some(flag) = flag {
            // Never forward stderr, configuration data, URLs or arbitrary CLI
            // output to the page. The bootstrap owns signing checks and locking.
            let result = crate::background_command(&self.tool)
                .arg(flag)
                .current_dir(&self.root)
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output()
                .map_err(|_| FAILED)?;
            if !result.status.success() {
                return Err(FAILED.into());
            }
            if action == Action::Rollback {
                // Without this the rollback still worked, only a second one is not offered yet.
                let _ = super::old_versions::offer_previous(self);
            }
            state = self.selection().ok_or(INVALID)?;
            if action == Action::Check {
                let output = std::str::from_utf8(&result.stdout).map_err(|_| FAILED)?.trim();
                if output != format!("No newer release. Active {}", state.current) {
                    let n = output
                        .strip_prefix("Release ")
                        .and_then(|line| line.strip_suffix(" available"))
                        .and_then(|number| number.parse::<u64>().ok())
                        .filter(|&number| number > state.highest)
                        .ok_or(FAILED)?;
                    available = Some(n.to_string());
                }
            }
        }
        #[derive(Deserialize)]
        struct Policy {
            automatic: bool,
        }
        let automatic = configured
            && fs::File::open(self.root.join("updates.json"))
                .ok()
                .and_then(|file| serde_json::from_reader::<_, Policy>(file.take(16385)).ok())
                .is_some_and(|policy| policy.automatic);
        Ok(View {
            automatic,
            running: self.running.to_string(),
            selected: state.current.to_string(),
            previous: state.previous.map(|n| n.to_string()),
            configured,
            available,
        })
    }
}

/// The portable folder of the running program, or None outside portable mode.
pub fn root(state: &Launcher) -> Option<PathBuf> {
    folder(state).map(|folder| folder.root)
}

pub(super) fn folder(state: &Launcher) -> Option<Folder> {
    if !state.portable {
        return None;
    }
    Folder::locate(&env::current_exe().ok()?, &state.directory)
}

/// Runs one action through the starter in the portable folder. Refused outside portable mode.
pub async fn perform(state: &Launcher, action: Action) -> Result<View> {
    if !state.portable {
        return Err(INVALID.into());
    }
    let data = state.directory.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let exe = env::current_exe().map_err(|_| INVALID)?;
        Folder::locate(&exe, &data).ok_or(INVALID)?.run(action)
    })
    .await
    .map_err(|_| FAILED)?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let data = root.join("data");
        let release = root.join("versions/1");
        fs::create_dir(&data).unwrap();
        fs::create_dir_all(&release).unwrap();
        let exe = release.join(program("mist-desktop"));
        fs::write(&exe, "").unwrap();
        fs::write(root.join(program("mist")), "").unwrap();
        fs::write(root.join("active.json"), r#"{"current":1,"previous":null,"highest":1}"#).unwrap();
        (tmp, exe, data)
    }

    #[test]
    fn anchors_the_bootstrap_to_the_running_release() {
        let (tmp, exe, data) = setup();
        let root = tmp.path();
        let other = root.join("other");
        fs::create_dir(&other).unwrap();
        assert!(Folder::locate(&exe, &other).is_none());
        assert!(Folder::locate(&exe, Path::new("data")).is_none());
        for bad in ["versions/01", "versions/0", "releases/1", "versions/xyz"] {
            let path = root.join(bad);
            fs::create_dir_all(&path).unwrap();
            let bad_exe = path.join(program("mist-desktop"));
            fs::write(&bad_exe, "").unwrap();
            assert!(Folder::locate(&bad_exe, &data).is_none());
        }
        let status = Folder::locate(&exe, &data).unwrap().run(Action::Status).unwrap();
        assert_eq!(status.running, "1");
        assert!(!status.configured);
        assert!(status.previous.is_none());
        let tool = root.join(program("mist"));
        fs::remove_file(&tool).unwrap();
        assert!(Folder::locate(&exe, &data).is_none());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&exe, tool).unwrap();
            assert!(Folder::locate(&exe, &data).is_none());
        }
    }

    #[test]
    fn rejects_arbitrary_actions_and_invalid_metadata() {
        let (tmp, exe, data) = setup();
        let folder = Folder::locate(&exe, &data).unwrap();
        assert!(serde_json::from_str::<Action>(r#""--terminal""#).is_err());
        assert_eq!(folder.run(Action::Check).unwrap_err(), NO_FEED);
        assert!(folder.run(Action::Rollback).is_err());
        for bad in [
            r#"{"current":0,"highest":1}"#,
            r#"{"current":2,"highest":1}"#,
            r#"{"current":1,"previous":2,"highest":2}"#,
        ] {
            fs::write(tmp.path().join("active.json"), bad).unwrap();
            assert_eq!(folder.run(Action::Status).unwrap_err(), INVALID);
        }
    }

    /// Another process writes the script. If this one did, a program started by another test
    /// could inherit the open file, and Linux refuses to run a file that is open for writing.
    #[cfg(unix)]
    fn write_program(path: &Path, text: &str) {
        let done = std::process::Command::new("sh")
            .args(["-c", r#"printf %s "$2" >"$1" && chmod 755 "$1""#, "sh"])
            .arg(path)
            .arg(text)
            .status()
            .unwrap();
        assert!(done.success());
    }

    #[cfg(unix)]
    #[test]
    fn only_fixed_arguments_reach_the_tool_and_rollback_refreshes_status() {
        let (tmp, exe, data) = setup();
        let root = tmp.path();
        let folder = Folder::locate(&exe, &data).unwrap();
        fs::write(root.join("updates.json"), "private feed data").unwrap();
        write_program(
            &folder.tool,
            r#"#!/bin/sh
[ "$#" = 1 ] || exit 1
echo "$1" >> calls
echo "private error" >&2
case "$1" in
    --check-update) cat result ;;
    --update) echo '{"current":2,"previous":1,"highest":2}' > active.json ;;
    --rollback) echo '{"current":1,"previous":null,"highest":2}' > active.json ;;
    *) exit 1 ;;
esac
"#,
        );
        fs::write(root.join("result"), "Release 2 available\n").unwrap();
        let view = folder.run(Action::Check).unwrap();
        assert_eq!(view.available.as_deref(), Some("2"));
        assert!(!serde_json::to_string(&view).unwrap().contains("private"));
        let view = folder.run(Action::Install).unwrap();
        assert_eq!((view.running.as_str(), view.selected.as_str()), ("1", "2"));
        assert_eq!(view.previous.as_deref(), Some("1"));
        fs::remove_file(root.join("updates.json")).unwrap();
        let view = folder.run(Action::Rollback).unwrap();
        assert_eq!(view.selected, view.running);
        assert!(view.previous.is_none());
        assert_eq!(
            fs::read_to_string(root.join("calls")).unwrap(),
            "--check-update\n--update\n--rollback\n"
        );
        fs::write(root.join("updates.json"), "").unwrap();
        fs::write(root.join("result"), "No newer release. Active 1\n").unwrap();
        assert!(folder.run(Action::Check).unwrap().available.is_none());
        fs::write(root.join("result"), "private output").unwrap();
        assert_eq!(folder.run(Action::Check).unwrap_err(), FAILED);
    }
}
