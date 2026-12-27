//! One reviewed Lua entry point, matching the client's --script option.
use super::{snapshots, Launcher, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tauri::State;

/// A startup script as reviewed. `revision` pins its content.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Script {
    pub path: String,
    pub revision: String,
}

#[derive(Serialize)]
pub struct Review {
    script: Script,
    bytes: usize,
}

fn path(state: &Launcher, input: &str) -> Result<PathBuf> {
    let value = state.expand(input)?;
    let file = PathBuf::from(&value);
    if value.len() > 4096
        || value.chars().any(char::is_control)
        || !file.is_absolute()
        || !file.extension().is_some_and(|e| e.eq_ignore_ascii_case("lua"))
    {
        return Err("Choose a .lua file. Relative paths require portable mode.".into());
    }
    Ok(file)
}

fn inspect(file: &Path, input: String) -> Result<Review> {
    let bytes = snapshots::read_file(file, 2 * 1024 * 1024, "Choose a regular Lua file up to 2 MiB.")?;
    if bytes.contains(&0) || std::str::from_utf8(&bytes).is_err() || bytes.starts_with(b"\x1bLua") {
        return Err("Choose a UTF-8 Lua source file.".into());
    }
    Ok(Review {
        script: Script {
            path: input,
            revision: snapshots::review::revision(&bytes),
        },
        bytes: bytes.len(),
    })
}

impl Script {
    /// Returns the full path, or an error if the script has changed since its review.
    pub(super) fn verify(&self, state: &Launcher) -> Result<PathBuf> {
        let file = path(state, &self.path)?;
        if inspect(&file, self.path.clone())?.script != *self {
            return Err("The startup script changed. Review it again.".into());
        }
        Ok(file)
    }
}

/// Describes a script file and returns the revision to pin. The script is not run.
#[tauri::command]
pub async fn review_script(state: State<'_, Launcher>, input: String) -> Result<Review> {
    let file = path(&state, &input)?;
    tauri::async_runtime::spawn_blocking(move || inspect(&file, input))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, process::Command};
    #[test]
    fn pinned_startup_script_survives_reload_and_rejects_changes() {
        let dir = tempfile::tempdir().unwrap();
        let state = Launcher::new(Some(dir.path().to_owned())).unwrap();
        let file = dir.path().join("test file.lua");
        fs::write(&file, "echo('hello')").unwrap();
        let mut p = super::super::tests::example();
        p.script = Some(inspect(&file, file.to_str().unwrap().into()).unwrap().script);
        state.change(None, Some(p)).unwrap();
        let p = state.read().unwrap().remove(0);
        let script = p.script.as_ref().unwrap();
        assert_eq!(script.path, "test file.lua");
        for replay in [None, Some("offline.dat")] {
            let mut cmd = Command::new("game");
            snapshots::configure(&state, &mut cmd, p.clone(), replay, None, None).unwrap();
            assert!(cmd
                .get_args()
                .collect::<Vec<_>>()
                .windows(2)
                .any(|a| a[0] == "--script" && a[1] == file));
            assert!(cmd
                .get_envs()
                .any(|(k, v)| k == "MUD_SCRIPT_REVISION" && v == Some(script.revision.as_ref())));
        }
        fs::write(&file, "echo('changed')").unwrap();
        assert!(script.verify(&state).is_err());
        assert!(state.change(Some(p.clone()), Some(p.clone())).is_err());
        state.change(Some(p), Some(super::super::tests::example())).unwrap();
        assert!(state.read().unwrap()[0].script.is_none());
        assert!(path(&state, "../file.lua").is_err());
        assert!(path(&state, "file.txt").is_err());
        fs::write(&file, b"foo\0").unwrap();
        assert!(inspect(&file, String::new()).is_err());
    }
}
