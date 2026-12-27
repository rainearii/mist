//! Only the bundled launcher can edit a user-selected definition file.
//! The sibling client validates declarations with its normal Lua importer.
use super::{Launcher, Result};
use serde_json::Value;
use std::{io::Write, path::Path, process::Stdio};
use tauri::State;

const LIMIT: usize = 8 * 1024 * 1024;

fn arguments(state: &Launcher, path: &str, revision: Option<String>) -> Result<Vec<String>> {
    let path = state.expand(path)?;
    if path.len() > 4096
        || path.chars().any(char::is_control)
        || !Path::new(&path).is_absolute()
        || !Path::new(&path)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
    {
        return Err("Choose a .json file. Relative paths require portable mode.".into());
    }
    let mut args = vec!["--edit-automation".into(), path];
    if let Some(revision) = revision {
        if revision != "new" && (revision.len() != 64 || !revision.bytes().all(|c| c.is_ascii_hexdigit())) {
            return Err("Invalid automation revision.".into());
        }
        args.extend(["--save".into(), revision]);
    }
    Ok(args)
}

fn run(args: Vec<String>, data: Option<Value>) -> Result<Value> {
    let bytes = data
        .map(|v| serde_json::to_vec(&v))
        .transpose()
        .map_err(|e| e.to_string())?;
    if bytes.as_ref().is_some_and(|data| data.len() > LIMIT) {
        return Err("Automation exceeds 8 MiB.".into());
    }
    let mut child = crate::background_command(crate::client_path().map_err(|e| e.to_string())?)
        .args(args)
        .env_remove("MUD_PROFILE_PIPE")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    // A conflict can make the child exit before it reads stdin. Drain
    // diagnostics concurrently, including long Lua compilation errors.
    let mut pipe = child.stdin.take().unwrap();
    let writer = std::thread::spawn(move || pipe.write_all(bytes.as_deref().unwrap_or_default()));
    let result = child.wait_with_output().map_err(|e| e.to_string())?;
    let sent = writer.join().map_err(|_| "Automation input interrupted.")?;
    if !result.status.success() {
        return Err(String::from_utf8_lossy(&result.stderr)
            .trim()
            .chars()
            .take(800)
            .collect());
    }
    sent.map_err(|e| e.to_string())?;
    serde_json::from_slice(&result.stdout).map_err(|_| "Unexpected response from mist-client.".into())
}

/// Checks in a client process that the Lua of a draft compiles. Drafts over 256 KiB are refused.
#[tauri::command]
pub async fn check_automation_lua(draft: String) -> Result<Value> {
    if draft.len() > 256 * 1024 {
        return Err("Draft exceeds 256 KiB.".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        run(
            vec!["--edit-automation".into(), "--check-lua".into()],
            Some(Value::String(draft)),
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Reads one automation file for the editor, with the revision that `save_automation` needs.
#[tauri::command]
pub async fn read_automation(state: State<'_, Launcher>, path: String) -> Result<Value> {
    let args = arguments(&state, &path, None)?;
    tauri::async_runtime::spawn_blocking(move || run(args, None))
        .await
        .map_err(|e| e.to_string())?
}

/// Saves an edited automation file. `revision` names the version that was read: if the file has changed
/// since then, nothing is written.
#[tauri::command]
pub async fn save_automation(state: State<'_, Launcher>, path: String, revision: String, data: Value) -> Result<Value> {
    let args = arguments(&state, &path, Some(revision))?;
    tauri::async_runtime::spawn_blocking(move || run(args, Some(data)))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn portable_automation_is_scoped_and_uses_fixed_arguments() {
        let tmp = tempfile::tempdir().unwrap();
        let launcher = Launcher::new(Some(tmp.path().to_owned())).unwrap();
        let path = "ship rules.json";
        let args = arguments(&launcher, path, Some("new".into())).unwrap();
        assert_eq!(args[0], "--edit-automation");
        assert_eq!(Path::new(&args[1]), tmp.path().join(path));
        assert_eq!(args[2..], ["--save", "new"]);
        assert!(arguments(&launcher, "../escape.json", None).is_err());
        assert!(arguments(&launcher, "init.lua", None).is_err());
        assert!(arguments(&launcher, path, Some("--profile".into())).is_err());
    }
}
