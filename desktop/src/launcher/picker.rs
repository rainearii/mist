//! Launcher-only native chooser. Selecting a path never creates or opens the
//! requested resource on behalf of the game.
use super::{Launcher, Result};
use serde::Deserialize;
use std::path::Path;

/// The form field a path is chosen for. It decides the kind of dialog and which paths are accepted.
#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Field {
    Identity,
    Newkey,
    Record,
    Import,
    Export,
    Replay,
    Packages,
    Assets,
    Map,
    History,
    Automation,
    Snapshot,
    Script,
}

/// A recording must be a new file in an existing folder, so that no earlier session is overwritten.
pub(super) fn new_recording(path: &Path) -> Result<()> {
    match path.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && path.parent().is_some_and(Path::is_dir) => Ok(()),
        _ => Err("Choose a new recording filename in an existing folder.".into()),
    }
}

#[cfg(any(target_os = "linux", windows, test))]
fn selected(state: &Launcher, field: Field, path: &Path) -> Result<String> {
    if !path.is_absolute() || path.components().any(|p| p == std::path::Component::ParentDir) {
        return Err("Choose an absolute local path.".into());
    }
    match field {
        Field::Record => new_recording(path)?,
        Field::Export | Field::Newkey => (),
        Field::Assets if path.is_dir() => (),
        Field::Assets => return Err("Choose an existing folder.".into()),
        _ if !path.is_file() => return Err("Choose an existing file.".into()),
        _ => (),
    }
    let value = if state.portable && !matches!(field, Field::Identity | Field::Newkey) {
        path.strip_prefix(&state.directory).unwrap_or(path)
    } else {
        path
    };
    if value.as_os_str().is_empty() {
        return Ok(".".into());
    }
    let value = value.to_str().ok_or("Choose a UTF-8 filename.")?;
    if value.trim() != value || value.chars().any(char::is_control) || value.len() > 4096 {
        return Err("The selected path cannot be represented in this form.".into());
    }
    Ok(value.to_owned())
}

#[cfg(any(target_os = "linux", windows))]
fn start_directory(state: &Launcher, field: Field) -> std::path::PathBuf {
    if matches!(field, Field::Identity | Field::Newkey) {
        if let Some(home) = std::env::home_dir() {
            let ssh = home.join(".ssh");
            return if ssh.is_dir() { ssh } else { home };
        }
    }
    state.directory.clone()
}

#[cfg(target_os = "linux")]
pub(super) async fn choose(window: tauri::WebviewWindow, state: &Launcher, field: Field) -> Result<Option<String>> {
    use gtk::{prelude::*, FileChooserAction as Action, FileChooserDialog, ResponseType};
    let (tx, mut rx) = tauri::async_runtime::channel(1);
    let parent = window.clone();
    let folder = start_directory(state, field);
    window
        .run_on_main_thread(move || {
            let Ok(parent) = parent.gtk_window() else {
                return;
            };
            let (title, action, label) = match field {
                Field::Identity => ("Choose SSH private key", Action::Open, "_Open"),
                Field::Newkey => ("New SSH private key", Action::Save, "_Choose"),
                Field::Import => ("Import server preset", Action::Open, "_Open"),
                Field::Export => ("Export server preset", Action::Save, "_Choose"),
                Field::Record => ("New recording", Action::Save, "_Choose"),
                Field::Replay => ("Choose offline replay", Action::Open, "_Open"),
                Field::Assets => ("Choose local assets", Action::SelectFolder, "_Select"),
                Field::Packages => ("Choose package or pinned list", Action::Open, "_Open"),
                Field::Map => ("Choose map", Action::Open, "_Open"),
                Field::History => ("Choose command history", Action::Open, "_Open"),
                Field::Script => ("Choose Lua startup script", Action::Open, "_Open"),
                Field::Snapshot => ("Choose saved profile snapshot", Action::Open, "_Open"),
                Field::Automation => ("Choose automation", Action::Open, "_Open"),
            };
            let dialog = FileChooserDialog::with_buttons(
                Some(title),
                Some(&parent),
                action,
                &[("_Cancel", ResponseType::Cancel), (label, ResponseType::Accept)],
            );
            dialog.set_modal(true);
            dialog.set_local_only(true);
            dialog.set_create_folders(false);
            dialog.set_default_response(ResponseType::Accept);
            if folder.is_dir() {
                dialog.set_current_folder(folder);
            }
            if matches!(field, Field::Newkey) {
                dialog.set_current_name("mist_ed25519");
            } else if matches!(field, Field::Record) {
                dialog.set_current_name("session.dat");
            } else if matches!(field, Field::Export) {
                dialog.set_current_name("server.mud.json");
            }
            dialog.connect_response(move |dialog, response| {
                let path = if response == ResponseType::Accept {
                    dialog.filename()
                } else {
                    None
                };
                let _ = tx.try_send(path);
                dialog.hide();
                if response != ResponseType::DeleteEvent {
                    dialog.close();
                }
            });
            dialog.show();
        })
        .map_err(|e| e.to_string())?;
    rx.recv()
        .await
        .ok_or("The file chooser closed unexpectedly.")?
        .map(|path| selected(state, field, &path))
        .transpose()
}

#[cfg(windows)]
pub(super) async fn choose(window: tauri::WebviewWindow, state: &Launcher, field: Field) -> Result<Option<String>> {
    let (tx, mut rx) = tauri::async_runtime::channel(1);
    let owner = window.clone();
    let directory = start_directory(state, field);
    let suggested = match field {
        Field::Newkey => Some("mist_ed25519"),
        Field::Record => Some("session.dat"),
        Field::Export => Some("server.mud.json"),
        _ => None,
    };
    window
        .run_on_main_thread(move || {
            let result = owner.hwnd().map_err(|e| e.to_string()).and_then(|hwnd| {
                windows_picker::choose(
                    Some(hwnd),
                    matches!(field, Field::Assets),
                    suggested,
                    crate::title_name(),
                    Some(&directory),
                )
                .map_err(|e| e.to_string())
            });
            let _ = tx.try_send(result);
        })
        .map_err(|e| e.to_string())?;
    rx.recv()
        .await
        .ok_or("The file chooser closed unexpectedly.")??
        .map(|path| selected(state, field, &path))
        .transpose()
}

#[cfg(windows)]
#[path = "../../../crates/mud-client/src/file_dialog/windows_picker.rs"]
mod windows_picker;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selection_preserves_portable_paths_and_refuses_existing_recordings() {
        let tmp = tempfile::tempdir().unwrap();
        let folder = tmp.path().join("data");
        std::fs::create_dir(&folder).unwrap();
        let launcher = Launcher::new(Some(folder.clone())).unwrap();
        let file = folder.join("test recording.dat");
        assert_eq!(selected(&launcher, Field::Record, &file).unwrap(), "test recording.dat");
        assert!(!file.exists());
        assert!(selected(&launcher, Field::Replay, &file).is_err());
        std::fs::write(&file, b"untouched").unwrap();
        assert!(selected(&launcher, Field::Record, &file).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), b"untouched");
        assert_eq!(selected(&launcher, Field::Replay, &file).unwrap(), "test recording.dat");
        assert_eq!(selected(&launcher, Field::Assets, &folder).unwrap(), ".");
        assert_eq!(
            selected(&launcher, Field::Assets, tmp.path()).unwrap(),
            tmp.path().to_str().unwrap()
        );
        assert!(selected(&launcher, Field::Map, &folder).is_err());
        assert!(selected(&launcher, Field::Assets, &file).is_err());
        #[cfg(unix)]
        {
            let link = folder.join("missing.dat");
            std::os::unix::fs::symlink(folder.join("missing"), &link).unwrap();
            assert!(selected(&launcher, Field::Record, &link).is_err());
        }
    }
}
