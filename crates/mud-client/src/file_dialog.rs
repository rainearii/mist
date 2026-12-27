//! Synchronous native chooser for trusted Lua. The application delegates
//! to a GTK helper or a Windows STA thread without using browser IPC.
mod protocol;
use crate::Session;
use mlua::Lua;
use mud_lua::{ret, warn, Args, Registrar, Ret};
use protocol::Request;
use std::{
    cell::RefCell,
    io,
    path::{Path, PathBuf},
    rc::Rc,
};

type Choose = Box<dyn Fn(&Request) -> io::Result<Option<PathBuf>>>;
struct Dialog {
    home: PathBuf,
    choose: Option<Choose>,
}

pub fn register(session: &Session, home: &Path, web: bool) -> crate::Result<()> {
    install(
        &session.lua,
        Dialog {
            home: std::path::absolute(home)?,
            choose: native(web),
        },
    )?;
    Ok(())
}

fn install(lua: &Lua, dialog: Dialog) -> mlua::Result<()> {
    Registrar::new(lua)?.add("invokeFileDialog", &Rc::new(RefCell::new(dialog)), invoke)
}

fn invoke(lua: &Lua, dialog: &mut Dialog, args: &Args) -> Ret {
    let file = args.boolean(1, "fileOrFolder")?;
    let title = args.string(2, "dialogTitle")?;
    let location = if args.len() > 2 {
        let raw = args.string(3, "dialogLocation")?;
        std::path::absolute(raw).ok().filter(|p| p.is_dir())
    } else {
        None
    };
    let Some(choose) = &dialog.choose else {
        return warn(lua, "file dialogs require the Linux or Windows desktop client");
    };
    let request = Request {
        parent: std::process::id(),
        file,
        title,
        directory: location.or_else(|| dialog.home.is_dir().then(|| dialog.home.clone())),
    };
    if !request.valid() {
        return warn(lua, "invalid file dialog title or location");
    }
    match choose(&request) {
        Ok(None) => ret(lua, ""),
        Ok(Some(path)) if path.is_absolute() && (if file { path.is_file() } else { path.is_dir() }) => {
            match path.to_str() {
                Some(text) => ret(lua, text),
                None => warn(lua, "selected path is not UTF-8"),
            }
        }
        Ok(Some(_)) => warn(lua, "the selected file or directory is unavailable"),
        Err(error) => warn(lua, error.to_string()),
    }
}

#[cfg(windows)]
pub(crate) mod windows_picker;

#[cfg(windows)]
fn native(web: bool) -> Option<Choose> {
    if !web || std::env::var("MUD_DESKTOP_DIALOG_PID").ok()?.parse::<u32>().ok()? == 0 {
        return None;
    }
    Some(Box::new(|request| {
        let folder = !request.file;
        let title = format!("M*st — {}", request.title);
        let directory = request.directory.clone();
        // Keep shell callbacks off the Lua thread and avoid conflicting
        // with existing COM initialization in the async runtime.
        std::thread::Builder::new()
            .name("file chooser".into())
            .spawn(move || {
                windows_picker::choose(None, folder, None, &title, directory.as_deref())
                    .map_err(|error| io::Error::other(error.to_string()))
            })?
            .join()
            .map_err(|_| io::Error::other("file chooser failed"))?
    }))
}

#[cfg(not(any(target_os = "linux", windows)))]
fn native(_: bool) -> Option<Choose> {
    None
}

#[cfg(target_os = "linux")]
fn native(web: bool) -> Option<Choose> {
    use rustix::process::getppid;
    if !web {
        return None;
    }
    let pid = std::env::var("MUD_DESKTOP_DIALOG_PID").ok()?.parse::<i32>().ok()?;
    if getppid()?.as_raw_pid() != pid {
        return None;
    }
    Some(Box::new(move |request| {
        if getppid().map(|p| p.as_raw_pid()) != Some(pid) {
            return Err(io::Error::other("desktop parent closed"));
        }
        let mut command = std::process::Command::new(format!("/proc/{pid}/exe"));
        command
            .arg("--native-file-dialog")
            .env_remove("MUD_DESKTOP_RESIZE_KEY")
            .env_remove("MUD_DESKTOP_DIALOG_PID");
        exchange(command, request, std::time::Duration::from_secs(300))
    }))
}

#[cfg(target_os = "linux")]
fn exchange(
    mut command: std::process::Command,
    request: &Request,
    limit: std::time::Duration,
) -> io::Result<Option<PathBuf>> {
    use std::{
        io::{Read, Write},
        net::Shutdown,
        os::{fd::OwnedFd, unix::net::UnixStream},
        process::Stdio,
        time::{Duration, Instant},
    };
    // One local socket pair keeps both directions private and avoids sharing
    // the console's stdin or mixing a selected path with game output.
    let (mut local, peer) = UnixStream::pair()?;
    local.set_write_timeout(Some(Duration::from_secs(2)))?;
    local.set_read_timeout(Some(Duration::from_secs(2)))?;
    local.write_all(&serde_json::to_vec(request)?)?;
    local.shutdown(Shutdown::Write)?;
    let mut child = command
        .stdin(OwnedFd::from(peer.try_clone()?))
        .stdout(OwnedFd::from(peer))
        .stderr(Stdio::null())
        .spawn()?;
    drop(command);
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => return Err(io::Error::other("desktop file chooser failed")),
            Ok(None) if start.elapsed() < limit => std::thread::sleep(Duration::from_millis(50)),
            result => {
                let _ = child.kill();
                let _ = child.wait();
                result?;
                return Ok(None);
            }
        }
    }
    let mut data = Vec::new();
    local.take(32769).read_to_end(&mut data)?;
    if data.len() > 32768 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(serde_json::from_slice(&data)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn returns_selection_or_empty_cancel_and_falls_back_to_profile() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().to_owned();
        let folder = home.join("folder space");
        std::fs::create_dir(&folder).unwrap();
        let file = folder.join("choice-α.txt");
        std::fs::write(&file, []).unwrap();
        let lua = Lua::new();
        lua.globals().set("folder", folder.to_str().unwrap()).unwrap();
        lua.globals().set("file", file.to_str().unwrap()).unwrap();
        install(
            &lua,
            Dialog {
                home: home.clone(),
                choose: Some(Box::new(move |r| match r.title.as_str() {
                    "open" => {
                        assert!(r.file);
                        assert_eq!(r.directory.as_ref(), Some(&folder));
                        Ok(Some(file.clone()))
                    }
                    "folder" => {
                        assert!(!r.file);
                        assert_eq!(r.directory.as_ref(), Some(&home));
                        Ok(Some(folder.clone()))
                    }
                    "invalid" => Ok(Some(folder.clone())),
                    "cancel" => Ok(None),
                    _ => panic!("unexpected request"),
                })),
            },
        )
        .unwrap();
        lua.load(
            r#"
            assert(invokeFileDialog(true, "open", folder) == file)
            assert(invokeFileDialog(false, "folder", file) == folder)
            assert(invokeFileDialog(true, "cancel") == "")
            assert(invokeFileDialog(true, "invalid") == nil)
            assert(invokeFileDialog(true, "bad\nname") == nil)
            assert(not pcall(invokeFileDialog, 1, "open"))
        "#,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn plain_client_has_no_chooser() {
        let lua = Lua::new();
        install(
            &lua,
            Dialog {
                home: ".".into(),
                choose: native(false),
            },
        )
        .unwrap();
        lua.load(r#"local path, why = invokeFileDialog(true, "open"); assert(path == nil and why:find("desktop"))"#)
            .exec()
            .unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn helper_timeout_is_cancel_and_invalid_output_is_rejected() {
        use std::{process::Command, time::Duration};
        let request = Request {
            parent: std::process::id(),
            file: true,
            title: String::new(),
            directory: None,
        };
        let mut command = Command::new("sleep");
        command.arg("30");
        assert!(exchange(command, &request, Duration::from_millis(50))
            .unwrap()
            .is_none());
        assert!(exchange(Command::new("cat"), &request, Duration::from_secs(2)).is_err());
    }
}
