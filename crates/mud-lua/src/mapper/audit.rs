//! Map loader reports go to the profile's error log. A logging failure
//! cannot invalidate a map which has already passed the loader's checks.
use super::{Lua, Map, RefCell};
use std::{
    fs,
    io::{self, Write},
    path::Path,
    rc::Weak,
};

pub(super) struct Output(pub Weak<RefCell<crate::console::Windows>>);

pub(super) fn clean(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(4096).collect()
}

fn append(home: &Path, title: &str, messages: &[String]) -> io::Result<()> {
    let dir = home.join("log");
    if !dir.exists() {
        fs::create_dir(&dir)?;
    }
    if !dir.symlink_metadata()?.is_dir() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let path = dir.join("errors.txt");
    let mut options = fs::OpenOptions::new();
    options.append(true);
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() => (),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            options.create_new(true);
        }
        _ => return Err(io::ErrorKind::InvalidInput.into()),
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || !path.symlink_metadata()?.is_file() || meta.len() > 16 * 1024 * 1024 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
    }
    let mut report = format!("\n{title}\n");
    for (header, kind) in [("Map", 0), ("Area", 1), ("Room", 2)] {
        report.push_str(&format!("= {header} issues =\n"));
        for message in messages {
            let section = if message.starts_with("Room id:") {
                2
            } else if message.starts_with("Area id:") {
                1
            } else {
                0
            };
            if section == kind {
                if report.len() > 256 * 1024 {
                    report.push_str("Report truncated\n");
                    break;
                }
                report.push_str(&clean(message));
                report.push('\n');
            }
        }
    }
    file.write_all(report.as_bytes())
}

pub(super) fn notify(lua: &Lua, message: &str) -> bool {
    let Some(output) = lua.app_data_ref::<Output>().and_then(|o| o.0.upgrade()) else {
        return false;
    };
    let Ok(mut model) = output.try_borrow_mut() else {
        return false;
    };
    model.echo_main(&format!("\n{message}\n"));
    true
}

pub(super) fn record(lua: &Lua, map: &Map, path: &Path, action: &str, messages: &[String]) {
    if messages.is_empty() {
        return;
    }
    let Some(home) = &map.profile_dir else { return };
    let title = format!(
        "{action} \"{}\" at {}",
        clean(&path.to_string_lossy()),
        time::OffsetDateTime::now_utc()
    );
    let result = if append(home, &title, messages).is_ok() {
        "See log/errors.txt"
    } else {
        "Could not write log/errors.txt"
    };
    notify(lua, &format!("Map report \"{title}\". {result}"));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn appends_reports_and_escapes_line_breaks() {
        let dir = tempfile::tempdir().unwrap();
        for i in 1..=2 {
            append(
                dir.path(),
                &format!("Load {i}"),
                &["Area id: 3: damaged\nrecord".to_owned()],
            )
            .unwrap();
        }
        let log = fs::read_to_string(dir.path().join("log/errors.txt")).unwrap();
        assert!(log.contains("Load 1") && log.contains("Load 2"));
        assert_eq!(log.matches("damagedrecord").count(), 2);
    }
    #[cfg(unix)]
    #[test]
    fn skips_linked_logs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("other");
        fs::write(&path, "untouched").unwrap();
        fs::create_dir(dir.path().join("log")).unwrap();
        std::os::unix::fs::symlink(&path, dir.path().join("log/errors.txt")).unwrap();
        assert!(append(dir.path(), "Load", &[]).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "untouched");
    }
}
