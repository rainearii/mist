// The folder and config.lua rules are ported from Mudlet src/Host.cpp
// (setPackageInfo, writePackageConfig, uninstallPackage) at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2013-2026 by Stephen Lyons.
// GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

//! The folders packages have in the profile. Mudlet unpacks a package there
//! and deletes the folder on uninstall. Mist mounts the archive instead, so
//! the folder holds only what scripts wrote. It is deleted only if an install
//! made it: older folders and the player's own ones are never on the list.
use super::saved;
use crate::storage::{self, Storage};
use mlua::Lua;
use mud_lua::console::{SharedWindows, Windows};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::rc::Weak;

/// Folder names, each with the [`identity`] of the folder an install made.
const LIST: &str = ".mist-package-folders.json";
const CONFIG_LIMIT: usize = 1 << 20;

// The profile, its scripts or Mudlet's own use these. A package of that name
// would share the folder.
const SHARED: [&str; 15] = [
    "map",
    "maps",
    "log",
    "logs",
    "current",
    "media",
    "snapshots",
    "downloads",
    "images",
    "assets",
    "spelling",
    "tailscale",
    "speech",
    "AdjustableContainer",
    "AdjustableTabWindow",
];

pub(crate) struct Home {
    path: PathBuf,
    windows: Weak<RefCell<Windows>>,
    /// Where each package and module of this session was installed from.
    sources: RefCell<BTreeMap<String, PathBuf>>,
}

/// Tells a folder from a later one of the same name. A copy of the profile
/// gets new ones, and its folders then stay.
#[cfg(unix)]
fn identity(folder: &Path) -> io::Result<String> {
    use std::os::unix::fs::MetadataExt;
    let found = folder.symlink_metadata()?;
    // The number alone is given out again after a folder is deleted.
    let made = found.created()?.duration_since(std::time::UNIX_EPOCH);
    Ok(format!(
        "{}-{}",
        found.ino(),
        made.map_err(io::Error::other)?.as_nanos()
    ))
}

/// The number changes each time Windows gives it out again. The time does not:
/// a folder made soon after one of the same name was deleted has the old time.
#[cfg(windows)]
fn identity(folder: &Path) -> io::Result<String> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT,
    };
    let open = std::fs::OpenOptions::new()
        .access_mode(0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(folder)?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle stays open during the call, and `info` is writable.
    if unsafe { GetFileInformationByHandle(open.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(format!(
        "{:x}-{:x}-{:x}-{:x}",
        info.nFileIndexHigh, info.nFileIndexLow, info.ftCreationTime.dwHighDateTime, info.ftCreationTime.dwLowDateTime
    ))
}

/// Windows and macOS take both names for one folder. Be as careful elsewhere.
fn same(a: &str, b: &str) -> bool {
    let plain = |name: &str| name.trim_end_matches(['.', ' ']).to_lowercase();
    plain(a) == plain(b)
}

/// A folder directly in the profile that can only be the package's.
fn own_name(name: &str) -> bool {
    let mut parts = Path::new(name).components();
    matches!((parts.next(), parts.next()), (Some(Component::Normal(part)), None) if part == name)
        && !name.starts_with('.')
        && !name.contains(['/', '\\', ':'])
        && !SHARED.iter().any(|shared| same(name, shared))
}

fn parse(storage: &Storage) -> io::Result<BTreeMap<String, String>> {
    Ok(match storage.contents() {
        Some(bytes) => serde_json::from_slice(bytes)?,
        None => BTreeMap::new(),
    })
}

/// A Lua string that both clients read back as it was.
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '\\' | '"' => out.extend(['\\', c]),
            '\n' => out.push_str("\\n"),
            c if c.is_ascii_control() => out.push_str(&format!("\\{:03}", c as u32)),
            c => out.push(c),
        }
    }
    out + "\""
}

fn lua_name(key: &str) -> bool {
    const KEYWORDS: [&str; 21] = [
        "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "if", "in", "local", "nil", "not",
        "or", "repeat", "return", "then", "true", "until", "while",
    ];
    !key.starts_with(|c: char| c.is_ascii_digit())
        && !key.is_empty()
        && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !KEYWORDS.contains(&key)
}

fn config(info: &BTreeMap<String, String>) -> String {
    let mut out = String::new();
    // _G goes last, as it replaces the table the _G[...] lines write to.
    for (key, value) in info.iter().filter(|(key, _)| *key != "_G") {
        let value = quoted(value);
        out += &if lua_name(key) {
            format!("{key} = {value}\n")
        } else {
            format!("_G[{}] = {value}\n", quoted(key))
        };
    }
    if let Some(value) = info.get("_G") {
        out += &format!("_G = {}\n", quoted(value));
    }
    out
}

/// What setPackageInfo saved in an earlier session.
pub(super) fn details(home: &Path, name: &str) -> BTreeMap<String, String> {
    let bytes = storage::read(&home.join(name).join("config.lua"), CONFIG_LIMIT);
    let text = bytes.ok().flatten().and_then(|bytes| String::from_utf8(bytes).ok());
    let mut info = text.map_or_else(BTreeMap::new, |text| mud_package::metadata(&text));
    // The file cannot rename the package it belongs to.
    if !info.is_empty() {
        info.insert("mpackage".into(), name.into());
    }
    info
}

impl Home {
    pub(crate) fn new(home: &Path, windows: &SharedWindows) -> io::Result<Self> {
        Ok(Self {
            path: std::path::absolute(home)?,
            windows: std::rc::Rc::downgrade(windows),
            sources: RefCell::default(),
        })
    }

    fn update(&self, change: impl FnOnce(&mut BTreeMap<String, String>) -> bool) -> io::Result<()> {
        let mut storage = Storage::open(&self.path.join(LIST))?;
        let mut list = parse(&storage)?;
        if change(&mut list) {
            storage.save(&serde_json::to_vec_pretty(&list)?)?;
        }
        Ok(())
    }

    /// Whether a file that something was installed from is in this folder.
    fn holds_source(&self, folder: &Path, name: &str, others: &[String]) -> io::Result<bool> {
        let folder = folder.canonicalize()?;
        let sources = self.sources.borrow();
        let mut paths = others
            .iter()
            .map(String::as_str)
            .chain([name])
            .filter_map(|name| sources.get(name));
        Ok(paths.any(|path| path.canonicalize().is_ok_and(|path| path.starts_with(&folder))))
    }

    /// Whether the folder held anything, or None if it was left alone.
    fn delete(&self, name: &str, others: &[String]) -> io::Result<Option<bool>> {
        if !own_name(name) || others.iter().any(|other| same(name, other)) {
            return Ok(None);
        }
        let folder = self.path.join(name);
        // A link is not a folder here, so nothing outside the profile is touched.
        if !folder.symlink_metadata().is_ok_and(|found| found.is_dir()) {
            return Ok(None);
        }
        let list = parse(&Storage::open(&self.path.join(LIST))?)?;
        let Some(made) = list.get(name) else {
            return Ok(None);
        };
        if *made != identity(&folder)? {
            return Ok(None);
        }
        if self.holds_source(&folder, name, others)? {
            return Err(io::Error::other("a package was installed from a file in it"));
        }
        let used = std::fs::read_dir(&folder)?.next().is_some();
        // Move it first. Windows refuses that while a file in it is open, and
        // then the folder stays whole.
        let away = tempfile::Builder::new()
            .prefix(".mist-removed-")
            .tempdir_in(&self.path)?;
        let place = away.path().join("folder");
        storage::while_in_use(|| std::fs::rename(&folder, &place))?;
        if let Err(error) = self
            .update(|list| list.remove(name).is_some())
            .and_then(|()| saved::forget(&self.path, name))
        {
            eprintln!("The removed package folder is still listed: {error}");
        }
        let place = away.path().to_owned();
        away.close()
            .map_err(|e| io::Error::new(e.kind(), format!("{e}. Part of it is left in {}", place.display())))?;
        Ok(Some(used))
    }
}

impl mud_lua::profile::Folders for Home {
    fn installed(&self, name: &str, source: &Path, new: bool) {
        self.sources.borrow_mut().insert(name.to_owned(), source.to_owned());
        if !new || !own_name(name) {
            return;
        }
        let listed = identity(&self.path.join(name))
            .and_then(|made| self.update(|list| list.insert(name.to_owned(), made.clone()).as_ref() != Some(&made)));
        if let Err(error) = listed {
            eprintln!("{LIST}: {error}. This package's folder will stay after an uninstall");
        }
    }

    fn describe(&self, lua: &Lua, name: &str, info: &BTreeMap<String, String>) -> Result<(), String> {
        let text = config(info);
        if text.len() > CONFIG_LIMIT {
            return Err("the details are too long".into());
        }
        let folder = self.path.join(name);
        if folder.is_symlink() {
            return Err("its folder is a link".into());
        }
        let write = || -> Result<(), Box<dyn std::error::Error>> {
            let home: String = lua.globals().get::<mlua::Function>("getMudletHomeDir")?.call(())?;
            saved::replace(lua, &home, &format!("{name}/config.lua"), text.as_bytes())
        };
        write().map_err(|e| e.to_string())
    }

    fn remove(&self, _: &Lua, name: &str, others: &[String]) {
        let shown = crate::package_manager::shown(name);
        let text = match self.delete(name, others) {
            Ok(Some(true)) => format!("Deleted the folder of “{shown}” with the files its scripts saved there.\n"),
            Ok(_) => return,
            Err(error) => format!("Could not delete the folder of “{shown}”: {error}\n"),
        };
        if let Some(windows) = self.windows.upgrade() {
            crate::attempts::print(&windows, &text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const XML: &[u8] = b"<MudletPackage><ScriptPackage><Script isActive=\"yes\"><name>start</name><script>started=true</script></Script></ScriptPackage></MudletPackage>";

    fn archive(path: &Path, entries: &[(&str, &[u8])]) {
        let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        for (name, data) in entries {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
    }

    #[cfg(unix)]
    fn link(to: &Path, from: &Path) {
        std::os::unix::fs::symlink(to, from).unwrap();
    }

    /// A junction, as Windows allows symbolic links only to administrators.
    #[cfg(windows)]
    fn link(to: &Path, from: &Path) {
        let mut command = std::process::Command::new("cmd");
        command.args(["/d", "/c", "mklink", "/J"]).arg(from).arg(to);
        assert!(command.output().unwrap().status.success());
    }

    /// Runs Lua in a new session with these startup packages. Returns the main window.
    fn run(home: &Path, packages: &[&Path], code: &str) -> String {
        play(&["demo.invalid", "23"], home, packages, code)
    }

    fn play(args: &[&str], home: &Path, packages: &[&Path], code: &str) -> String {
        let mut args: Vec<std::ffi::OsString> = args.iter().map(Into::into).collect();
        args.extend(["--home".into(), home.into()]);
        for path in packages {
            args.extend(["--package".into(), path.into()]);
        }
        let options = crate::parse(args.into_iter()).unwrap().unwrap();
        let relay = crate::script_io::peers::Relay::new(false);
        let prepared = crate::prepare(&options, &relay, None).unwrap();
        let lua = &prepared.session.lua;
        lua.load("home=getMudletHomeDir()..'/'").exec().unwrap();
        let make = lua.create_function(|_, (to, from): (String, String)| {
            // mklink does not take the / that getMudletHomeDir returns.
            let from: PathBuf = Path::new(&from).components().collect();
            link(Path::new(&to), &from);
            Ok(())
        });
        lua.globals().set("link", make.unwrap()).unwrap();
        lua.load(code).exec().unwrap();
        lua.load("return table.concat(getLines(0,getLineCount()+1),'\\n')")
            .eval()
            .unwrap()
    }

    fn listed(home: &Path, name: &str) -> bool {
        std::fs::read_to_string(home.join(LIST)).is_ok_and(|text| text.contains(&format!("\"{name}\"")))
    }

    #[tokio::test]
    async fn details_are_saved_to_config_lua_and_read_at_the_next_start() {
        let files = tempfile::tempdir().unwrap();
        let zip = files.path().join("Look.mpackage");
        archive(
            &zip,
            &[
                ("config.lua", b"mpackage = [[Look]]\nauthor = [[Ann]]"),
                ("Look.xml", XML),
            ],
        );
        let xml = files.path().join("Plain.xml");
        std::fs::write(&xml, XML).unwrap();
        for (path, name) in [(&zip, "Look"), (&xml, "Plain")] {
            let home = tempfile::tempdir().unwrap();
            let set = format!("name='{name}' value='a \"b\" \\\\1 ]]\\nü\\1\\127'");
            run(
                home.path(),
                &[path],
                &format!(
                    r#"{set}
                    assert(setPackageInfo(name,'author',value) and setPackageInfo(name,'two words','x'))
                    assert(setPackageInfo(name,'end','y'))
                    -- The file is Lua, as a script or Mudlet reads it.
                    local got = {{}}; got._G = got
                    setfenv(assert(loadfile(home..name..'/config.lua')), got)()
                    assert(got.author==value, got.author) assert(got['two words']=='x' and got['end']=='y', 'keys') assert(got.mpackage==name, 'name')"#
                ),
            );
            run(
                home.path(),
                &[path],
                &format!(
                    "{set} local a, n = getPackageInfo(name,'author'), getPackageInfo(name,'mpackage')
                    assert(a==value, 'author '..a) assert(n==name, 'name '..n)
                    assert(setPackageInfo(name,'author','Bob'))"
                ),
            );
            run(
                home.path(),
                &[path],
                &format!("assert(getPackageInfo('{name}','author')=='Bob')"),
            );
            let names = std::fs::read_dir(home.path().join(name)).unwrap();
            let names: Vec<_> = names.map(|entry| entry.unwrap().file_name()).collect();
            assert_eq!(names, ["config.lua"]);
        }
    }

    #[tokio::test]
    async fn a_package_installed_by_a_script_keeps_its_details_while_config_lua_is_the_same() {
        let files = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let zip = files.path().join("Look.mpackage");
        let path = zip.to_str().unwrap();
        let start = |code: &str| {
            let args = ["demo.invalid", "23", "--allow-package-install", path];
            play(
                &args,
                home.path(),
                &[],
                &format!("assert(installPackage([[{path}]])) {code}"),
            );
        };
        archive(
            &zip,
            &[
                ("config.lua", b"mpackage = [[Look]]\nauthor = [[Ann]]"),
                ("Look.xml", XML),
            ],
        );
        start(
            "for k,v in pairs{author='Bob\\1', ['two words']='x', ['end']='y', ['a=\"b']='z'} do assert(setPackageInfo('Look',k,v)) end",
        );
        // Every key is still there after one of them changes in a later session.
        for author in ["Bob\\1", "Cy"] {
            start(&format!(
                "assert(getPackageInfo('Look','author')=='Bob\\1' and getPackageInfo('Look','mpackage')=='Look')
                assert(getPackageInfo('Look','two words')=='x', 'words') assert(getPackageInfo('Look','end')=='y', 'end')
                assert(getPackageInfo('Look','a=\"b')=='z', 'sign') assert(setPackageInfo('Look','author','{author}'))"
            ));
        }
        start("assert(getPackageInfo('Look','author')=='Cy' and getPackageInfo('Look','two words')=='x')");
        archive(
            &zip,
            &[
                ("config.lua", b"mpackage = [[Look]]\nauthor = [[Eve]]"),
                ("Look.xml", XML),
            ],
        );
        start("assert(getPackageInfo('Look','author')=='Eve')");
    }

    #[tokio::test]
    async fn details_that_cannot_be_saved_change_nothing() {
        let files = tempfile::tempdir().unwrap();
        let zip = files.path().join("Look.mpackage");
        archive(
            &zip,
            &[
                ("config.lua", b"mpackage = [[Look]]\nauthor = [[Ann]]"),
                ("Look.xml", XML),
            ],
        );
        let home = tempfile::tempdir().unwrap();
        std::fs::write(home.path().join(".mist-package-files.json"), "damaged").unwrap();
        run(
            home.path(),
            &[&zip],
            r#"for _=1,2 do
                local ok, why = setPackageInfo('Look','author','Bob')
                assert(ok==nil and why:find('nothing was changed',1,true), why)
            end
            assert(getPackageInfo('Look','author')=='Ann')
            assert(io.open(home..'Look/config.lua'):read('*a'):find('Ann'))"#,
        );
        assert!(!home.path().join("Look/config.lua").exists());
    }

    #[tokio::test]
    async fn a_removed_package_takes_its_folder_and_nothing_outside_it() {
        let files = tempfile::tempdir().unwrap();
        let zip = files.path().join("Look.mpackage");
        archive(&zip, &[("Look.xml", XML), ("prefs.lua", b"return 1")]);
        let home = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("mine.txt"), "mine").unwrap();
        // The folder is still the package's own after a restart.
        run(
            home.path(),
            &[&zip],
            "local f=assert(io.open(home..'Look/prefs.lua','w')); f:write('return 2'); f:close()
            assert(lfs.mkdir(home..'Look/sub')); io.open(home..'Look/sub/a.txt','w'):close()",
        );
        assert!(listed(home.path(), "Look"));
        link(outside.path(), &home.path().join("Look").join("link"));
        // Windows does not delete a read-only file unless told to.
        let locked = home.path().join("Look").join("sub").join("a.txt");
        let mut rights = std::fs::metadata(&locked).unwrap().permissions();
        rights.set_readonly(true);
        std::fs::set_permissions(&locked, rights).unwrap();
        let text = run(
            home.path(),
            &[&zip],
            "registerAnonymousEventHandler('sysUninstallPackage',function() seen=dofile(home..'Look/prefs.lua') end)
            assert(uninstallPackage('Look') and seen==2)",
        );
        assert!(text.contains("Deleted the folder of “Look”"), "{text}");
        assert!(!home.path().join("Look").exists() && !listed(home.path(), "Look"));
        let copies = std::fs::read_to_string(home.path().join(".mist-package-files.json")).unwrap();
        assert!(!copies.contains("Look/"), "{copies}");
        assert_eq!(std::fs::read(outside.path().join("mine.txt")).unwrap(), b"mine");
        let left = std::fs::read_dir(home.path()).unwrap();
        assert!(!left.into_iter().any(|entry| entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".mist-removed-")));
        run(home.path(), &[&zip], "assert(dofile(home..'Look/prefs.lua')==1)");
    }

    #[tokio::test]
    async fn a_folder_that_may_hold_other_files_is_kept() {
        let files = tempfile::tempdir().unwrap();
        let package = |name: &str| {
            let path = files.path().join(format!("{name}.xml"));
            std::fs::write(&path, XML).unwrap();
            path
        };
        let save = |name: &str| format!("io.open(home..'{name}/a.txt','w'):close() ");
        let remove = |name: &str| format!("{} assert(uninstallPackage('{name}'))", save(name));

        // The player's folder was there first.
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir(home.path().join("Look")).unwrap();
        std::fs::write(home.path().join("Look/mine.txt"), "mine").unwrap();
        let text = run(home.path(), &[&package("Look")], &remove("Look"));
        assert!(home.path().join("Look/mine.txt").exists() && !text.contains("Deleted"));

        // Names of folders the profile uses itself.
        for name in ["log", "Media", "current"] {
            let home = tempfile::tempdir().unwrap();
            run(home.path(), &[&package(name)], &remove(name));
            assert!(home.path().join(name).join("a.txt").exists(), "{name}");
        }

        // Another package's name differs only in case.
        let home = tempfile::tempdir().unwrap();
        run(home.path(), &[&package("Look"), &package("LOOK")], &remove("Look"));
        assert!(home.path().join("Look/a.txt").exists());

        // A replay leaves the profile as it is.
        let home = tempfile::tempdir().unwrap();
        run(home.path(), &[&package("Look")], &save("Look"));
        let replay = files.path().join("game.mist");
        std::fs::write(&replay, b"\0\0\0\0\0\0\0\x02hi").unwrap();
        let args = ["--replay", replay.to_str().unwrap()];
        play(
            &args,
            home.path(),
            &[&package("Look")],
            "assert(setPackageInfo('Look','author','Bob') and uninstallPackage('Look'))",
        );
        assert!(home.path().join("Look/a.txt").exists() && !home.path().join("Look/config.lua").exists());
    }

    #[tokio::test]
    async fn a_new_folder_of_the_same_name_is_the_players() {
        let files = tempfile::tempdir().unwrap();
        let xml = files.path().join("Look.xml");
        std::fs::write(&xml, XML).unwrap();
        let home = tempfile::tempdir().unwrap();
        let look = home.path().join("Look");
        run(home.path(), &[&xml], "");
        assert!(listed(home.path(), "Look"));
        // At once, as Windows gives such a folder the old one's creation time.
        std::fs::remove_dir_all(&look).unwrap();
        std::fs::create_dir(&look).unwrap();
        std::fs::write(look.join("mine.txt"), "mine").unwrap();
        run(home.path(), &[&xml], "assert(uninstallPackage('Look'))");
        assert_eq!(std::fs::read(look.join("mine.txt")).unwrap(), b"mine");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_folder_that_cannot_be_read_is_not_taken_for_an_empty_one() {
        use std::os::unix::fs::PermissionsExt;
        let files = tempfile::tempdir().unwrap();
        let xml = files.path().join("Look.xml");
        std::fs::write(&xml, XML).unwrap();
        let home = tempfile::tempdir().unwrap();
        let look = home.path().join("Look");
        std::fs::create_dir(&look).unwrap();
        std::fs::write(look.join("mine.txt"), "mine").unwrap();
        let mode = |mode| std::fs::set_permissions(&look, std::fs::Permissions::from_mode(mode)).unwrap();
        mode(0o000);
        run(home.path(), &[&xml], "");
        mode(0o755);
        run(home.path(), &[&xml], "assert(uninstallPackage('Look'))");
        assert!(look.join("mine.txt").exists());
    }

    #[tokio::test]
    async fn a_folder_with_an_install_file_in_it_is_kept() {
        let files = tempfile::tempdir().unwrap();
        let xml = files.path().join("Look.xml");
        std::fs::write(&xml, XML).unwrap();
        // The module's own file, and the file of another one.
        for name in ["Look", "Other"] {
            let home = tempfile::tempdir().unwrap();
            run(
                home.path(),
                &[],
                &format!("assert(installModule([[{}]]))", xml.display()),
            );
            let inside = home.path().join("Look").join(format!("{name}.xml"));
            std::fs::copy(&xml, &inside).unwrap();
            let first = if name == "Look" {
                String::new()
            } else {
                format!("assert(installModule([[{}]]))", xml.display())
            };
            let text = run(
                home.path(),
                &[],
                &format!("{first} assert(installModule(home..'Look/{name}.xml')) assert(uninstallModule('Look'))"),
            );
            assert!(inside.exists(), "{name}");
            assert!(text.contains("was installed from a file in it"), "{text}");
        }
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn a_folder_with_an_open_file_stays_whole_and_goes_next_time() {
        let files = tempfile::tempdir().unwrap();
        let xml = files.path().join("Look.xml");
        std::fs::write(&xml, XML).unwrap();
        let home = tempfile::tempdir().unwrap();
        run(
            home.path(),
            &[&xml],
            "for _,n in ipairs{'a','b','c'} do io.open(home..'Look/'..n..'.txt','w'):close() end",
        );
        let count = || std::fs::read_dir(home.path().join("Look")).unwrap().count();
        let before = count();
        let open = std::fs::File::open(home.path().join("Look").join("b.txt")).unwrap();
        let text = run(home.path(), &[&xml], "assert(uninstallPackage('Look'))");
        assert!(text.contains("Could not delete the folder of “Look”"), "{text}");
        assert_eq!(count(), before);
        assert!(listed(home.path(), "Look"));
        drop(open);
        let text = run(home.path(), &[&xml], "assert(uninstallPackage('Look'))");
        assert!(text.contains("Deleted the folder"), "{text}");
        assert!(!home.path().join("Look").exists());
    }

    #[tokio::test]
    async fn a_folder_replaced_by_a_link_is_kept() {
        let files = tempfile::tempdir().unwrap();
        let xml = files.path().join("Look.xml");
        std::fs::write(&xml, XML).unwrap();
        let home = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("mine.txt"), "mine").unwrap();
        run(
            home.path(),
            &[&xml],
            &format!(
                "assert(lfs.rmdir(home..'Look')) link([[{}]], home..'Look')
                local ok, why = setPackageInfo('Look','author','Bob') assert(ok==nil and why:find('link'))
                assert(uninstallPackage('Look'))",
                outside.path().display()
            ),
        );
        assert!(home.path().join("Look").is_symlink());
        let left = std::fs::read_dir(outside.path()).unwrap();
        assert_eq!(left.count(), 1);
    }

    #[tokio::test]
    async fn a_module_keeps_its_folder_on_reload_and_loses_it_on_removal() {
        let home = tempfile::tempdir().unwrap();
        let files = tempfile::tempdir().unwrap();
        let xml = files.path().join("Shared.xml");
        std::fs::write(&xml, XML).unwrap();
        run(
            home.path(),
            &[],
            &format!(
                "assert(installModule([[{}]])) io.open(home..'Shared/a.txt','w'):close()
                assert(reloadModule('Shared') and io.exists(home..'Shared/a.txt'))
                assert(uninstallModule('Shared') and not io.exists(home..'Shared'))",
                xml.display()
            ),
        );
        assert!(!home.path().join("Shared").exists());
    }

    #[test]
    fn only_a_plain_name_in_the_profile_is_a_package_folder() {
        for name in [
            "",
            ".",
            "..",
            "a/b",
            "/tmp",
            "a\\b",
            "C:",
            ".mist-packages",
            "Log",
            "maps. ",
            "speech",
            "AdjustableContainer",
            "adjustabletabwindow",
        ] {
            assert!(!own_name(name), "{name:?}");
        }
        assert!(own_name("Look") && own_name("My package 2.0"));
    }
}
