use std::{fs, io::Write, process::Command};
use zip::{write::SimpleFileOptions, ZipWriter};

#[test]
fn module_archive_resources_and_runtime_failure_cleanup() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("Local.mpackage");
    let mut zip = ZipWriter::new(fs::File::create(&path).unwrap());
    for (key, data) in [
        ("config.lua", "mpackage = 'Travel'\nversion = '3'"),
        ("read.lua", "return 'ready'"),
        (
            "Travel.xml",
            r#"<MudletPackage><ScriptPackage>
          <Script isActive="yes"><name>start</name>
            <script>file=getMudletHomeDir().."/Travel/read.lua"; assert(dofile(file)=="ready")</script>
          </Script></ScriptPackage></MudletPackage>"#,
        ),
    ] {
        zip.start_file(key, SimpleFileOptions::default()).unwrap();
        zip.write_all(data.as_bytes()).unwrap();
    }
    drop(zip.finish().unwrap());
    let script = root.join("startup.lua");
    fs::write(
        &script,
        r#"
        assert(getModuleInfo("Travel","version")=="3" and #getPackages()==0)
        assert(io.exists(file) and exists("start","script")==1)
        local source=getModulePath("Travel")
        assert(uninstallModule("Travel") and not io.exists(file) and exists("start","script")==0)
        assert(installModule(source) and io.exists(file))
        assert(not installModule(getMudletHomeDir().."/Broken.xml"))
        assert(not getModulePath("Broken") and exists("partial","script")==0)
        assert(reloadModule("Travel"))
    "#,
    )
    .unwrap();
    fs::write(
        root.join("Broken.xml"),
        r#"<MudletPackage><ScriptPackage>
        <Script isActive="yes"><name>partial</name><script>x=1</script></Script>
        <Script isActive="yes"><name>fail</name><script>error("bad script")</script></Script>
        </ScriptPackage></MudletPackage>"#,
    )
    .unwrap();
    let replay = root.join("log.dat");
    fs::write(&replay, b"\0\0\0\0\0\0\0\x03ok\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_mist-client"))
        .arg("--replay")
        .arg(replay)
        .arg("--home")
        .arg(root)
        .arg("--module")
        .arg(path)
        .arg("--script")
        .arg(script)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"ok\n");
}

#[test]
fn inspect_xml_without_running_scripts_and_preload_before_packages() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let xml = |body: &str| {
        format!(
            r#"<MudletPackage><ScriptPackage>
        <Script isActive="yes"><name>boot</name><script>{body}</script></Script>
        </ScriptPackage></MudletPackage>"#
        )
    };
    let library = root.join("Library.XML");
    fs::write(&library, xml("error('must not execute')")).unwrap();
    let inspect = Command::new(env!("CARGO_BIN_EXE_mist-client"))
        .arg("--inspect-module")
        .arg(&library)
        .output()
        .unwrap();
    assert!(inspect.status.success(), "{inspect:?}");
    let report = String::from_utf8(inspect.stdout).unwrap();
    assert!(report.contains("Module: Library") && report.contains("Active scripts: 1"));
    fs::write(&library, xml("sequence = 'A'")).unwrap();
    let add_on = root.join("Addon.xml");
    fs::write(&add_on, xml("assert(sequence == 'A'); sequence = sequence .. 'B'")).unwrap();
    let late = root.join("Late.xml");
    fs::write(&late, xml("assert(sequence == 'ABC'); sequence = sequence .. 'D'")).unwrap();
    let path = root.join("Panel.mpackage");
    let mut zip = ZipWriter::new(fs::File::create(&path).unwrap());
    zip.start_file("Panel.xml", SimpleFileOptions::default()).unwrap();
    zip.write_all(xml("assert(sequence == 'AB'); sequence = sequence .. 'C'").as_bytes())
        .unwrap();
    drop(zip.finish().unwrap());
    let script = root.join("check.lua");
    fs::write(
        &script,
        "assert(sequence == 'ABCD' and #getModules() == 3 and getPackages()[1] == 'Panel')",
    )
    .unwrap();
    let replay = root.join("log.dat");
    fs::write(&replay, b"\0\0\0\0\0\0\0\x03ok\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_mist-client"))
        .arg("--replay")
        .arg(replay)
        .arg("--home")
        .arg(root)
        .arg("--module")
        .arg(late)
        .arg("--package")
        .arg(path)
        .arg("--preload-module")
        .arg(library)
        .arg("--preload-module")
        .arg(add_on)
        .arg("--script")
        .arg(script)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}

fn module_xml(body: &str) -> String {
    format!(
        r#"<MudletPackage><ScriptPackage>
        <Script isActive="yes"><name>boot</name><script>{body}</script></Script>
        </ScriptPackage></MudletPackage>"#
    )
}

fn listed(root: &std::path::Path) -> Command {
    let replay = root.join("log.dat");
    fs::write(&replay, b"\0\0\0\0\0\0\0\x03ok\n").unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_mist-client"));
    cmd.current_dir(root)
        .env_remove("MUD_PORTABLE_DATA")
        .arg("--replay")
        .arg(replay)
        .arg("--home")
        .arg(root)
        .args(["--module-list", "modules.json"]);
    cmd
}

fn run_ok(cmd: &mut Command) {
    let output = cmd.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"ok\n");
}

#[test]
fn saved_phases_run_around_packages_and_check_all_pins_before_activation() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join("Library.xml"),
        module_xml("sequence = 'A'; io.open('ran', 'w'):close()"),
    )
    .unwrap();
    fs::write(
        root.join("Addon.xml"),
        module_xml("assert(sequence == 'A'); sequence = 'AB'"),
    )
    .unwrap();
    let mut zip = ZipWriter::new(fs::File::create(root.join("Panel.mpackage")).unwrap());
    zip.start_file("Panel.xml", SimpleFileOptions::default()).unwrap();
    zip.write_all(module_xml("assert(sequence == 'AB'); sequence = 'ABC'").as_bytes())
        .unwrap();
    drop(zip.finish().unwrap());
    fs::write(
        root.join("Late.xml"),
        module_xml("assert(sequence == 'ABC'); sequence = 'ABCD'"),
    )
    .unwrap();
    fs::write(
        root.join("check.lua"),
        "assert(sequence == 'ABCD' and #getModules() == 3)",
    )
    .unwrap();
    let start = || {
        let mut cmd = listed(root);
        cmd.args(["--package", "Panel.mpackage", "--script", "check.lua"]);
        cmd
    };
    run_ok(start().args([
        "--module",
        "Late.xml",
        "--preload-module",
        "Library.xml",
        "--preload-module",
        "Addon.xml",
    ]));
    run_ok(&mut start());
    fs::remove_file(root.join("ran")).unwrap();
    let original = fs::read(root.join("modules.json")).unwrap();
    fs::write(root.join("Late.xml"), "invalid xml").unwrap();
    let output = start().args(["--preload-module", "Addon.xml"]).output().unwrap();
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("SHA-256 changed"),
        "{output:?}"
    );
    assert!(!root.join("ran").exists());
    assert_eq!(fs::read(root.join("modules.json")).unwrap(), original);

    fs::create_dir(root.join("new")).unwrap();
    fs::write(root.join("new/Late.xml"), module_xml("sequence = sequence .. 'D'")).unwrap();
    run_ok(start().args(["--module", "new/Late.xml"]));
    run_ok(&mut start());
    fs::remove_file(root.join("new/Late.xml")).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_mist-client"))
        .current_dir(root)
        .args(["--module-list", "modules.json", "--forget-module", "Late"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    fs::write(
        root.join("check.lua"),
        "assert(sequence == 'ABC' and #getModules() == 2)",
    )
    .unwrap();
    run_ok(&mut start());
}

#[test]
fn verified_copy_survives_preload_replacement_and_live_reload_does_not_repin() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("Late.xml"), module_xml("version = 1")).unwrap();
    fs::write(root.join("replacement"), module_xml("version = 2")).unwrap();
    fs::write(
        root.join("Library.xml"),
        module_xml(
            "local f = assert(io.open('replacement', 'r')); local data = f:read('*a'); f:close();
         local out = assert(io.open('Late.xml', 'w')); out:write(data); out:close()",
        ),
    )
    .unwrap();
    fs::write(
        root.join("check.lua"),
        "assert(version == 1); assert(reloadModule('Late')); assert(version == 2)",
    )
    .unwrap();
    run_ok(listed(root).args([
        "--module",
        "Late.xml",
        "--preload-module",
        "Library.xml",
        "--script",
        "check.lua",
    ]));
    let output = listed(root).output().unwrap();
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("SHA-256 changed"),
        "{output:?}"
    );
    run_ok(listed(root).args(["--module", "Late.xml"]));
}

#[test]
fn portable_module_paths_move_with_data_and_reject_parent_components() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("first");
    let dest = dir.path().join("second");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("Local.xml"), module_xml("value = 123")).unwrap();
    run_ok(
        listed(&source)
            .env("MUD_PORTABLE_DATA", &source)
            .args(["--module", "Local.xml"]),
    );
    fs::rename(source, &dest).unwrap();
    let path = dest.join("modules.json");
    let mut list: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(list["modules"][0]["path"], "Local.xml");
    fs::write(dest.join("check.lua"), "assert(value == 123)").unwrap();
    run_ok(
        listed(&dest)
            .env("MUD_PORTABLE_DATA", &dest)
            .args(["--script", "check.lua"]),
    );
    list["modules"][0]["path"] = "../second/Local.xml".into();
    fs::write(path, list.to_string()).unwrap();
    let output = listed(&dest).env("MUD_PORTABLE_DATA", &dest).output().unwrap();
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("invalid portable module path"),
        "{output:?}"
    );
}

#[test]
fn verify_modules_reports_both_phases_without_executing_lua() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let verify = || {
        Command::new(env!("CARGO_BIN_EXE_mist-client"))
            .current_dir(root)
            .args(["--module-list", "modules.json", "--verify-modules"])
            .output()
            .unwrap()
    };
    assert!(!verify().status.success());
    fs::write(root.join("First.xml"), module_xml("io.open('ran', 'w'):close()")).unwrap();
    fs::write(root.join("Last.xml"), module_xml("io.open('ran', 'w'):close()")).unwrap();
    run_ok(listed(root).args(["--module", "Last.xml", "--preload-module", "First.xml"]));
    fs::remove_file(root.join("ran")).unwrap();
    let output = verify();
    assert!(output.status.success(), "{output:?}");
    let report = String::from_utf8(output.stdout).unwrap();
    let mut lines = report.lines();
    assert_eq!(lines.next(), Some("Verified 2 modules"));
    assert!(lines.next().unwrap().starts_with("preload\tFirst\t"));
    assert!(lines.next().unwrap().starts_with("regular\tLast\t"));
    assert!(!root.join("ran").exists());
    fs::write(root.join("Last.xml"), module_xml("error('changed')")).unwrap();
    let output = verify();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
}

#[test]
fn module_list_updates_archive_by_declared_name_and_rejects_conflicts() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut zip = ZipWriter::new(fs::File::create(root.join("Download.mpackage")).unwrap());
    zip.start_file("config.lua", SimpleFileOptions::default()).unwrap();
    zip.write_all(b"mpackage = 'Tools'").unwrap();
    zip.start_file("Tools.xml", SimpleFileOptions::default()).unwrap();
    zip.write_all(module_xml("version = 1").as_bytes()).unwrap();
    drop(zip.finish().unwrap());
    run_ok(listed(root).args(["--module", "Download.mpackage"]));
    fs::write(
        root.join("check.lua"),
        "assert(version == 1 and getModulePath('Tools'))",
    )
    .unwrap();
    run_ok(listed(root).args(["--script", "check.lua"]));
    fs::write(root.join("Tools.xml"), module_xml("version = 2")).unwrap();
    let original = fs::read(root.join("modules.json")).unwrap();
    let output = listed(root)
        .args(["--module", "Download.mpackage", "--preload-module", "Tools.xml"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("duplicate explicit module Tools"),
        "{output:?}"
    );
    assert_eq!(original, fs::read(root.join("modules.json")).unwrap());
    fs::remove_file(root.join("Download.mpackage")).unwrap();
    run_ok(listed(root).args(["--preload-module", "Tools.xml"]));
    let list: serde_json::Value = serde_json::from_slice(&fs::read(root.join("modules.json")).unwrap()).unwrap();
    assert_eq!(list["modules"].as_array().unwrap().len(), 1);
    assert_eq!(list["modules"][0]["preload"], true);
    fs::write(root.join("check.lua"), "assert(version == 2 and #getModules() == 1)").unwrap();
    run_ok(listed(root).args(["--script", "check.lua"]));
}
