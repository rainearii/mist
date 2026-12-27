//! Mudlet TLuaInterpreter::unzipAsync. Each worker stages a new directory.
//! Lua receives the original names, even if the working directory changes.
use super::*;
use std::fs;
use std::io::{self, Cursor, Read};
use std::path::Path;

pub struct Report {
    source: String,
    destination: String,
    success: bool,
}

impl Report {
    pub(super) fn deliver(self, session: &Session) -> mlua::Result<()> {
        let event = if self.success { "sysUnzipDone" } else { "sysUnzipError" };
        let args = MultiValue::from_vec(vec![
            Value::String(session.lua.create_string(self.source)?),
            Value::String(session.lua.create_string(self.destination)?),
        ]);
        automation::raise_event(&session.lua, &session.profile.automation, event, &args);
        Ok(())
    }
}

pub(super) fn submit(lua: &Lua, state: &mut Requests, a: &Args) -> Ret {
    let source = a.string(1, "zip location")?;
    let mut destination = a.string(2, "extract location")?;
    if [&source, &destination]
        .iter()
        .any(|p| p.is_empty() || p.contains('\0') || p.len() > 4096)
    {
        return warn(lua, "expected nonempty ZIP and output paths up to 4096 bytes");
    }
    #[cfg(windows)]
    {
        destination = destination.replace('\\', "/");
    }
    let (Ok(input), Ok(output)) = (std::path::absolute(&source), std::path::absolute(&destination)) else {
        return warn(lua, "could not resolve ZIP or output path");
    };
    if !destination.ends_with('/') {
        destination.push('/');
    }
    let Ok(permit) = state.tx.clone().try_reserve_owned() else {
        return warn(lua, "script request queue is full");
    };
    tokio::spawn(async move {
        let success = matches!(crate::blocking(move || extract(&input, &output)).await, Ok(Ok(())));
        permit.send(Completion::Unzip(Report {
            source,
            destination,
            success,
        }));
    });
    ret(lua, true)
}

const MAX_ZIP: u64 = 32 * 1024 * 1024;
const MAX_FILE: u64 = 16 * 1024 * 1024;
const MAX_TOTAL: u64 = 64 * 1024 * 1024;

fn safe_name(name: &str) -> bool {
    let path = name.strip_suffix('/').unwrap_or(name);
    path.len() <= 4096
        && path.split('/').count() <= 64
        && path.split('/').all(|part| {
            if part.is_empty()
                || part.ends_with(['.', ' '])
                || part.contains([':', '\\'])
                || part.chars().any(char::is_control)
            {
                return false;
            }
            // Avoid DOS device aliases even when the ZIP was made on Unix.
            let stem = part.split('.').next().unwrap().trim_end().to_ascii_uppercase();
            !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
                && !["COM", "LPT"].iter().any(|p| {
                    stem.strip_prefix(p)
                        .is_some_and(|n| n.chars().count() == 1 && n.chars().all(char::is_numeric))
                })
        })
}

mod sync;
pub(crate) use sync::{install, GLOBAL};

type Archive = zip::ZipArchive<Cursor<Vec<u8>>>;
fn archive(input: &Path) -> io::Result<Archive> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "invalid or oversized ZIP");
    let mut data = Vec::new();
    crate::storage::regular(input, false)?
        .take(MAX_ZIP + 1)
        .read_to_end(&mut data)?;
    if data.len() as u64 > MAX_ZIP {
        return Err(invalid());
    }
    let zip = zip::ZipArchive::new(Cursor::new(data))?;
    if zip.len() > 4096 {
        return Err(invalid());
    }
    Ok(zip)
}

fn extract(input: &Path, output: &Path) -> io::Result<()> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "invalid or oversized ZIP");
    let mut zip = archive(input)?;
    let parent = output.parent().ok_or_else(invalid)?;
    let target = parent.join(output.file_name().ok_or_else(invalid)?);
    if target.is_symlink() || target.try_exists()? {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    fs::create_dir_all(parent)?;
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    let stage = builder.prefix(".unzip-").tempdir_in(parent)?;
    let mut remaining = MAX_TOTAL;
    for i in 0..zip.len() {
        let entry = zip.by_index(i)?;
        let name = entry.name()?;
        if !safe_name(&name) || entry.is_symlink() || entry.encrypted() {
            return Err(invalid());
        }
        let path = stage.path().join(name.as_ref());
        let size = entry.size();
        if entry.is_dir() {
            if size != 0 {
                return Err(invalid());
            }
            fs::create_dir_all(path)?;
            continue;
        }
        if size > remaining.min(MAX_FILE) {
            return Err(invalid());
        }
        remaining -= size;
        fs::create_dir_all(path.parent().ok_or_else(invalid)?)?;
        let mut out = fs::File::create_new(path)?;
        if io::copy(&mut entry.take(size + 1), &mut out)? != size {
            return Err(invalid());
        }
    }
    #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
    {
        use rustix::fs::{renameat_with, RenameFlags, CWD};
        renameat_with(CWD, stage.path(), CWD, target, RenameFlags::NOREPLACE)?;
    }
    #[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
    {
        if target.is_symlink() || target.try_exists()? {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        fs::rename(stage.path(), target)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::{write::SimpleFileOptions, ZipWriter};

    fn archive(path: &Path) -> ZipWriter<fs::File> {
        let mut zip = ZipWriter::new(fs::File::create(path).unwrap());
        zip.start_file("icons/λ.png", SimpleFileOptions::default()).unwrap();
        zip.write_all(b"a\0\xff").unwrap();
        zip
    }

    #[tokio::test]
    async fn asynchronous_events_are_delivered_on_the_lua_thread() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("assets.zip");
        let dst = dir.path().join("new/images");
        let mut zip = archive(&src);
        zip.add_directory("empty/", SimpleFileOptions::default()).unwrap();
        zip.finish().unwrap();
        let s = Session::new("demo", dir.path()).unwrap();
        let mut io = ScriptIo::new(&s).unwrap();
        s.lua.globals().set("src", src).unwrap();
        s.lua.globals().set("dst", dst.clone()).unwrap();
        s.lua
            .load(
                r#"
            count=0
            local function received(event,source,target,...)
                assert(source==src and target==dst:gsub(string.char(92),"/").."/" and select('#',...)==0)
                count=count+1
                if count==1 then
                    assert(event=="sysUnzipDone")
                    assert(unzipAsync(src,dst.."/"))
                else
                    assert(count==2 and event=="sysUnzipError")
                end
            end
            registerAnonymousEventHandler("sysUnzipDone",received)
            registerAnonymousEventHandler("sysUnzipError",received)
            local ok,msg=showUnzipProgress()
            assert(not ok and msg:find("inactive"))
            assert(not unzipAsync("",dst))
            assert(not pcall(unzipAsync,src))
            assert(unzipAsync(src,dst) and count==0)
        "#,
            )
            .exec()
            .unwrap();
        for n in 1..=2 {
            let completion = tokio::time::timeout(Duration::from_secs(10), io.recv())
                .await
                .unwrap()
                .unwrap();
            io.deliver(&s, completion).unwrap();
            assert_eq!(s.lua.globals().get::<i32>("count").unwrap(), n);
            let state = s.profile.automation.borrow();
            assert!(state.errors.is_empty(), "{:?}", state.errors);
        }
        assert_eq!(fs::read(dst.join("icons/λ.png")).unwrap(), b"a\0\xff");
        assert!(dst.join("empty").is_dir());
    }

    #[test]
    fn invalid_archives_leave_no_partial_output() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("demo.zip");
        let dst = dir.path().join("output");
        for name in [
            "../escaped",
            "ok/../../escaped",
            "..\\escaped",
            "CON.txt",
            "C:/file",
            "icons/λ.png/more",
        ] {
            let mut zip = archive(&src);
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.finish().unwrap();
            assert!(extract(&src, &dst).is_err(), "{name}");
            assert!(!dst.exists() && !dir.path().join("escaped").exists());
        }
        let mut zip = archive(&src);
        zip.add_symlink("link", "..", SimpleFileOptions::default()).unwrap();
        zip.finish().unwrap();
        assert!(extract(&src, &dst).is_err());
        let mut zip = archive(&src);
        zip.start_file("too-big", SimpleFileOptions::default()).unwrap();
        io::copy(&mut io::repeat(0).take(MAX_FILE + 1), &mut zip).unwrap();
        zip.finish().unwrap();
        assert!(extract(&src, &dst).is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn reject_linked_source_and_destination() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("a.zip");
        let link = dir.path().join("link");
        let dst = dir.path().join("output");
        archive(&src).finish().unwrap();
        symlink(&src, &link).unwrap();
        assert!(extract(&link, &dst).is_err());
        symlink(dir.path(), &dst).unwrap();
        assert!(extract(&src, &dst).is_err());
        assert!(dst.is_symlink() && !dir.path().join("icons").exists());
    }
}
