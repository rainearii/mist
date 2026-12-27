//! Drive the real terminal executable with a local game server. No external
//! connection, credentials or pre-existing profile are required.
use flate2::{write::ZlibEncoder, Compression};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{Shutdown, TcpListener, TcpStream},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

fn read_until(socket: &mut TcpStream, suffix: &[u8]) -> Vec<u8> {
    let mut data = Vec::new();
    let mut buf = [0; 1024];
    while !data.ends_with(suffix) {
        let n = socket.read(&mut buf).unwrap();
        assert!(n > 0 && data.len() < 16384, "unexpected client bytes {data:?}");
        data.extend_from_slice(&buf[..n]);
    }
    data
}

fn accept(listener: &TcpListener, client: &mut Child) -> TcpStream {
    let deadline = Instant::now() + Duration::from_secs(10);
    let socket = loop {
        match listener.accept() {
            Ok((socket, _)) => break socket,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if client.try_wait().unwrap().is_some() || Instant::now() >= deadline {
                    let _ = client.kill();
                    let _ = client.wait();
                    let mut diagnostic = String::new();
                    client.stderr.take().unwrap().read_to_string(&mut diagnostic).unwrap();
                    panic!("client failed to connect: {diagnostic}");
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(e) => panic!("{e}"),
        }
    };
    // Windows sockets inherit this from the listener.
    socket.set_nonblocking(false).unwrap();
    socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    socket
}

#[test]
fn executable_plays_a_telnet_session() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut client = Command::new(env!("CARGO_BIN_EXE_mist-client"))
        .arg("127.0.0.1")
        .arg(listener.local_addr().unwrap().port().to_string())
        .args(["--home", ".", "--script", "tests/loopback.lua"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut socket = accept(&listener, &mut client);
    assert_eq!(read_until(&mut socket, b"ready\r\n"), b"ready\r\n");
    client.stdin.as_mut().unwrap().write_all(b"l\n").unwrap();
    assert_eq!(read_until(&mut socket, b"look\r\n"), b"look\r\n");
    let mut wire = b"\xff\xfb\xc9\xff\xfb\x56\xff\xfa\x56\xff\xf0".to_vec();
    let mut encoder = ZlibEncoder::new(&mut wire, Compression::fast());
    encoder
        .write_all(b"\xff\xfa\xc9Char.Vitals {\"hp\":23}\xff\xf0\x1b[31mred\x1b[0m\r\nHP> \xff\xf9")
        .unwrap();
    encoder.finish().unwrap();
    wire.extend_from_slice(b"plain again\r\n");
    socket.write_all(&wire).unwrap();
    let replies = read_until(&mut socket, b"timer\r\n");
    assert!(replies.starts_with(b"\xff\xfd\xc9\xff\xfa\xc9Core.Hello "));
    assert!(replies.ends_with(b"\xff\xfd\x56hp 23\r\nprompt\r\ntimer\r\n"));
    socket.shutdown(Shutdown::Both).unwrap();
    let output = client.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "online\nred\nHP> plain again\noffline\n"
    );
}

#[test]
fn reconnect_keeps_lua_state_and_drops_offline_input() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let home = tempfile::tempdir().unwrap();
    let script = home.path().join("reconnect.lua");
    std::fs::write(
        &script,
        r#"
        local count, loads, exits = 0, 0, 0
        registerAnonymousEventHandler("sysLoadEvent", function(_,fresh)
            assert(fresh and count == 0)
            loads=loads+1
        end)
        registerAnonymousEventHandler("sysExitEvent",function()
            exits=exits+1
            lifecycle={count,loads,exits}
            remember("lifecycle")
            assert(saveVars())
        end)
        registerAnonymousEventHandler("sysConnectionEvent", function()
            count = count + 1
            send("ready " .. count, false)
        end)
        registerAnonymousEventHandler("sysDisconnectionEvent", function()
            send("stale", false)
            echo("offline\n")
        end)
    "#,
    )
    .unwrap();
    let mut client = Command::new(env!("CARGO_BIN_EXE_mist-client"))
        .arg("127.0.0.1")
        .arg(listener.local_addr().unwrap().port().to_string())
        .arg("--reconnect")
        .arg("--record")
        .arg(home.path().join("live.dat"))
        .arg("--home")
        .arg(home.path())
        .arg("--script")
        .arg(script)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut first = accept(&listener, &mut client);
    assert_eq!(read_until(&mut first, b"\r\n"), b"ready 1\r\n");
    let stdout = client.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            if line.unwrap() == "offline" && tx.send(()).is_err() {
                break;
            }
        }
    });
    first.write_all(b"first session\n").unwrap();
    first.shutdown(Shutdown::Both).unwrap();
    // Wait for the Lua callback so that this line arrives during backoff.
    rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let mut stdin = client.stdin.take().unwrap();
    stdin.write_all(b"offline command\n").unwrap();
    let mut second = accept(&listener, &mut client);
    assert_eq!(read_until(&mut second, b"\r\n"), b"ready 2\r\n");
    stdin.write_all(b"look\n").unwrap();
    assert_eq!(read_until(&mut second, b"\r\n"), b"look\r\n");
    second.write_all(b"second session\n").unwrap();
    drop(stdin);
    assert_eq!(second.read(&mut [0]).unwrap(), 0);
    rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(5)),
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected),
        "client continued running after stdin EOF"
    );
    let output = client.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let profile = mud_client::Session::new("Test", home.path()).unwrap();
    profile
        .lua
        .load("loadVars(); assert(compare(lifecycle, {2,1,1}))")
        .exec()
        .unwrap();
    for (name, expected) in [("live.dat", "first session\n"), ("live.dat.1", "second session\n")] {
        let result = Command::new(env!("CARGO_BIN_EXE_mist-client"))
            .arg("--replay")
            .arg(home.path().join(name))
            .args(["--speed", "32"])
            .arg("--home")
            .arg(home.path())
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        assert_eq!(result.stdout, expected.as_bytes());
    }
}

#[test]
fn archive_inspection_and_startup_use_separate_paths() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("demo.mpackage");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    let entries = [
        (
            "config.lua",
            "mpackage = [[Demo]]\nversion = '7'\nerror('never evaluate config')",
        ),
        (
            "Demo.xml",
            r#"<MudletPackage>
          <ScriptPackage><Script isActive="yes"><name>boot</name>
          <script>
            local mark = assert(io.open(getMudletHomeDir()..'/started','w'))
            mark:close()
            assert(debug.getregistry == nil and debug.traceback('trace'):find('trace'))
            local dir = getMudletHomeDir()..'/settings'
            assert(lfs.mkdir(dir) and lfs.attributes(dir, 'mode') == 'directory')
            local t = {v = 3}
            t.self = t
            assert(table.save(dir..'/data.lua', t))
            local loaded = {}
            table.load(dir..'/data.lua', loaded)
            assert(loaded.v == 3 and loaded.self == loaded)
            local seen = {}
            for item in lfs.dir(dir) do seen[item] = true end
            assert(seen['data.lua'])
            function boot(event, name, file)
                assert(name == 'Demo' and file:match('demo.mpackage$'))
                local root = getMudletHomeDir()..'/Demo/'
                local f = assert(io.open(root..'data','rb'))
                assert(f:read('*a') == 'abc')
                f:close()
                f = assert(io.open(root..'data','a')); f:write('d'); f:close()
                f = assert(io.open(root..'data')); assert(f:read('*a') == 'abcd'); f:close()
                assert(not loadfile(root..'bad.lua'))
                first, second = dofile(root..'start.lua')
            end
          </script><eventHandlerList><string>sysInstallPackage</string></eventHandlerList>
          </Script></ScriptPackage>
          <AliasPackage><Alias isActive="yes"><name>quick</name><regex>^go (.+)$</regex>
          <command>look</command><script>send(matches[2], false)</script>
          </Alias></AliasPackage>
          <TriggerPackage>
            <TriggerGroup isActive="yes"><name>Combat</name>
              <Trigger isActive="yes"><name>Counter</name>
                <regexCodeList><string>^Attack from (.+)$</string><string>Retreat</string></regexCodeList>
                <regexCodePropertyList><integer>1</integer><integer>3</integer></regexCodePropertyList>
                <mCommand>defend</mCommand>
                <script>send("target "..matches[2],false);disableTrigger("Combat");enableTimer("Bell")</script>
              </Trigger>
            </TriggerGroup>
            <Trigger isActive="yes" isFilterTrigger="yes"><name>Unsupported</name></Trigger>
          </TriggerPackage>
          <TimerPackage><TimerGroup isActive="yes"><name>Schedule</name>
            <Timer isActive="yes"><name>Bell</name><time>00:00:00.025</time>
              <command>check</command><script>disableTimer("Bell");send("done",false)</script>
            </Timer>
          </TimerGroup></TimerPackage>
          </MudletPackage>"#,
        ),
        (
            "start.lua",
            "return getPackages()[1], getPackageInfo('Demo', 'version')",
        ),
        ("bad.lua", "not valid Lua"),
        ("data", "abc"),
    ];
    for (file, content) in entries {
        zip.start_file(file, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(content.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    let inspect = Command::new(env!("CARGO_BIN_EXE_mist-client"))
        .arg("--inspect-package")
        .arg(&path)
        .env("HOME", home.path())
        .output()
        .unwrap();
    assert!(inspect.status.success(), "{inspect:?}");
    for item in [
        "Active aliases: 1",
        "Active triggers: 1",
        "Active timers: 1",
        "Skipped: Trigger Unsupported",
    ] {
        assert!(String::from_utf8_lossy(&inspect.stdout).contains(item), "{inspect:?}");
    }
    assert_eq!(std::fs::read_dir(home.path()).unwrap().count(), 1);
    // A MUSHclient world is neither kind of package. Say where it can be imported.
    let world = home.path().join("Game.MCL");
    std::fs::write(
        &world,
        "<?xml version=\"1.0\"?><muclient><world name=\"Game\"/></muclient>",
    )
    .unwrap();
    let refused = Command::new(env!("CARGO_BIN_EXE_mist-client"))
        .arg("--inspect-package")
        .arg(&world)
        .env("HOME", home.path())
        .output()
        .unwrap();
    assert!(!refused.status.success());
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("More → MUSHclient world…"),
        "{refused:?}"
    );
    let script = home.path().join("check.lua");
    std::fs::write(
        &script,
        r#"
        assert(first == 'Demo' and second == '7')
        assert(exists("Counter","trigger")==1 and exists("Combat","trigger")==1)
        assert(isActive("Bell","timer")==1 and disableTimer("Bell"))
    "#,
    )
    .unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut client = Command::new(env!("CARGO_BIN_EXE_mist-client"))
        .arg("127.0.0.1")
        .arg(listener.local_addr().unwrap().port().to_string())
        .arg("--home")
        .arg(home.path())
        .arg("--package")
        .arg(path)
        .arg("--script")
        .arg(script)
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut socket = accept(&listener, &mut client);
    client.stdin.as_mut().unwrap().write_all(b"go west\n").unwrap();
    assert_eq!(read_until(&mut socket, b"west\r\n"), b"look\r\nwest\r\n");
    socket.write_all(b"Attack from gull\r\nAttack from shark\r\n").unwrap();
    assert_eq!(
        read_until(&mut socket, b"done\r\n"),
        b"defend\r\ntarget gull\r\ncheck\r\ndone\r\n"
    );
    socket.shutdown(Shutdown::Both).unwrap();
    let output = client.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(home.path().join("started").exists());
    // Only the file the script wrote to is on disk. The archive is not unpacked.
    assert_eq!(std::fs::read_dir(home.path().join("Demo")).unwrap().count(), 1);
    assert_eq!(std::fs::read(home.path().join("Demo/data")).unwrap(), b"abcd");
}

#[test]
#[ignore = "runs trusted TsunamiUI and TsunamiMapper scripts from TSUNAMI_PACKAGE_DIR"]
fn real_packages_start_headlessly() {
    let directory = std::path::PathBuf::from(std::env::var_os("TSUNAMI_PACKAGE_DIR").unwrap())
        .canonicalize()
        .unwrap();
    for name in ["TsunamiMapper", "TsunamiUI"] {
        let home = tempfile::tempdir().unwrap();
        let script = home.path().join("check.lua");
        std::fs::write(
            &script,
            format!(
                r#"
            local function check()
                if {name} and {name}.loaded then send("BOOT_OK", false)
                else tempTimer(0.1, check) end
            end
            tempTimer(0.1, check)
        "#
            ),
        )
        .unwrap();
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_mist-client"))
            .current_dir(home.path())
            .env("HOME", home.path())
            .arg("127.0.0.1")
            .arg(listener.local_addr().unwrap().port().to_string())
            .arg("--home")
            .arg(home.path())
            .arg("--package")
            .arg(directory.join(format!("{name}.mpackage")))
            .arg("--script")
            .arg(script)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut socket = accept(&listener, &mut child);
        let response = read_until(&mut socket, b"BOOT_OK\r\n");
        socket.shutdown(Shutdown::Both).unwrap();
        let output = child.wait_with_output().unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success() && !stderr.contains("Lua:"),
            "{name}: {stderr}\n{response:?}"
        );
    }
}

#[test]
#[ignore = "runs trusted TsunamiUI with local artwork archives from TSUNAMI_PACKAGE_DIR/assets"]
fn artwork_installs_once_and_restores_offline() {
    let root = std::path::PathBuf::from(std::env::var_os("TSUNAMI_PACKAGE_DIR").unwrap())
        .canonicalize()
        .unwrap();
    let home = tempfile::tempdir().unwrap();
    let script = home.path().join("check.lua");
    std::fs::write(
        &script,
        r#"
        local function check()
            if TsunamiUI and TsunamiUI.loaded and not TsunamiUI.assets.running then
                local f = assert(io.open(getMudletHomeDir().."/TsunamiUI/asset-manifest.json","rb"))
                local manifest = yajl.to_value(f:read("*a"))
                f:close()
                local seen = {}
                for _,name in ipairs(getPackages()) do seen[name] = true end
                for _,bundle in ipairs(manifest.artwork) do
                    if not seen[bundle.name] then return send("missing "..bundle.name,false) end
                end
                TsunamiUI.assets.map(function(ok)
                    if not ok then return send("map failed",false) end
                    for _,name in ipairs(getPackages()) do
                        if name == manifest.map.name then return send("ART_OK",false) end
                    end
                    send("missing map",false)
                end)
            else tempTimer(0.2,check) end
        end
        registerAnonymousEventHandler("sysDownloadError", function(_,reason) send("error "..reason,false) end)
        tempTimer(0.5,check)
    "#,
    )
    .unwrap();
    for first in [true, false] {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_mist-client"));
        command
            .current_dir(home.path())
            .env("HOME", home.path())
            .arg("127.0.0.1")
            .arg(listener.local_addr().unwrap().port().to_string())
            .arg("--home")
            .arg(home.path())
            .arg("--package")
            .arg(root.join("TsunamiUI.mpackage"))
            .arg("--script")
            .arg(&script);
        if first {
            command.arg("--asset-dir").arg(root.join("assets"));
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut socket = accept(&listener, &mut child);
        socket.set_read_timeout(Some(Duration::from_secs(180))).unwrap();
        let response = read_until(&mut socket, b"\r\n");
        socket.shutdown(Shutdown::Both).unwrap();
        let output = child.wait_with_output().unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success() && !stderr.contains("Lua:") && response == b"ART_OK\r\n",
            "{stderr} {}",
            String::from_utf8_lossy(&response)
        );
    }
}

#[test]
fn named_automation_survives_restarts_only_when_requested() {
    let home = tempfile::tempdir().unwrap();
    let profile = home.path().join("trusted.json");
    let script = home.path().join("first.lua");
    std::fs::write(
        &script,
        r#"
        createStopWatch("forgotten", true)
        local id = createStopWatch("voyage")
        assert(adjustStopWatch(id, -1.25) and setStopWatchPersistence(id, true))
        permAlias("scan", "", "^scan$", "send('look',false)")
        permRegexTrigger("once", "", {"^Gift: (.+)$"}, [[
            send("take "..matches[2],false)
            disableTrigger("once")
        ]])
        tempAlias("^temp$",function() send("temporary",false) end)
    "#,
    )
    .unwrap();

    for run in 0..4 {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_mist-client"));
        cmd.arg("127.0.0.1")
            .arg(listener.local_addr().unwrap().port().to_string())
            .arg("--home")
            .arg(home.path())
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .stdout(Stdio::null());
        if run != 3 {
            cmd.arg("--automation").arg(&profile);
        }
        if run != 0 {
            let check = match run {
                1 => "assert(getStopWatchTime('voyage') == -1.25 and not getStopWatchTime('forgotten')); assert(adjustStopWatch('voyage', 5))",
                2 => "assert(getStopWatchTime('voyage') == 3.75)",
                _ => "assert(not getStopWatchTime('voyage'))",
            };
            std::fs::write(&script, check).unwrap();
        }
        cmd.arg("--script").arg(&script);
        let mut client = cmd.spawn().unwrap();
        let mut socket = accept(&listener, &mut client);
        client.stdin.as_mut().unwrap().write_all(b"scan\ntemp\n").unwrap();
        let expected = match run {
            0 => "look\r\ntemporary\r\n",
            3 => "scan\r\ntemp\r\n",
            _ => "look\r\ntemp\r\n",
        };
        assert_eq!(read_until(&mut socket, expected.as_bytes()), expected.as_bytes());
        if run == 1 {
            socket.write_all(b"Gift: emerald\r\n").unwrap();
            assert_eq!(read_until(&mut socket, b"\r\n"), b"take emerald\r\n");
        } else if run == 2 {
            socket.write_all(b"Gift: ruby\r\n\xff\xfb\x03").unwrap();
            // The negotiation response follows any trigger output in this read.
            assert_eq!(read_until(&mut socket, b"\xff\xfe\x03"), b"\xff\xfe\x03");
        }
        socket.shutdown(Shutdown::Both).unwrap();
        let output = client.wait_with_output().unwrap();
        assert!(output.status.success(), "{output:?}");
    }
    let saved = std::fs::read_to_string(&profile).unwrap();
    assert!(!saved.contains("temporary"));
    assert!(saved.contains("scan"));
}

#[test]
fn pinned_archive_restores_nested_rules_and_rejects_changes_before_startup() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("Chat.mpackage");
    let list = home.path().join("packages.json");
    let script = home.path().join("reset.lua");
    std::fs::write(&script, "assert(disableTimer('Beat'))").unwrap();
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    zip.start_file("Chat.xml", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(
        br#"<MudletPackage>
      <ScriptPackage><Script isActive="yes"><name>boot</name>
        <script>assert(io.open(getMudletHomeDir()..'/boot','w')):close()</script>
      </Script></ScriptPackage>
      <TriggerPackage>
        <Trigger isActive="yes" isFilterTrigger="yes"><name>Channel</name>
          <regexCodeList><string>^Chat: (.+)$</string></regexCodeList>
          <regexCodePropertyList><integer>1</integer></regexCodePropertyList>
          <TriggerGroup isActive="yes"><name>Replies</name>
            <Trigger isActive="yes"><name>Greet</name>
              <regexCodeList><string>wave</string></regexCodeList>
              <regexCodePropertyList><integer>3</integer></regexCodePropertyList>
              <mCommand>hello</mCommand><script>enableTimer("Beat")</script>
            </Trigger>
          </TriggerGroup>
        </Trigger>
      </TriggerPackage>
      <TimerPackage><Timer isActive="yes"><name>Beat</name><time>00:00:00.150</time>
        <command>first</command>
        <Timer isActive="yes" isOffsetTimer="yes"><name>After</name><time>00:00:00.010</time>
          <command>second</command><script>disableTimer("Beat")</script>
        </Timer>
      </Timer></TimerPackage>
    </MudletPackage>"#,
    )
    .unwrap();
    zip.finish().unwrap();

    let exe = env!("CARGO_BIN_EXE_mist-client");
    for first in [true, false] {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let mut cmd = Command::new(exe);
        cmd.arg("127.0.0.1")
            .arg(listener.local_addr().unwrap().port().to_string())
            .arg("--home")
            .arg(home.path())
            .arg("--package-list")
            .arg(&list)
            .arg("--script")
            .arg(&script)
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .stdout(Stdio::null());
        if first {
            cmd.arg("--package").arg(&path);
        }
        let mut client = cmd.spawn().unwrap();
        let mut socket = accept(&listener, &mut client);
        socket.write_all(b"wave\r\nChat: wave\r\n").unwrap();
        assert_eq!(read_until(&mut socket, b"second\r\n"), b"hello\r\nfirst\r\nsecond\r\n");
        socket.shutdown(Shutdown::Both).unwrap();
        let output = client.wait_with_output().unwrap();
        assert!(output.status.success(), "{output:?}");
        std::fs::remove_file(home.path().join("boot")).unwrap();
    }
    std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(b"changed")
        .unwrap();
    let result = Command::new(exe)
        .args(["127.0.0.1", "1", "--home"])
        .arg(home.path())
        .arg("--package-list")
        .arg(&list)
        .output()
        .unwrap();
    assert!(
        !result.status.success() && String::from_utf8_lossy(&result.stderr).contains("SHA-256"),
        "{result:?}"
    );
    assert!(!home.path().join("boot").exists());
    let result = Command::new(exe)
        .arg("--package-list")
        .arg(&list)
        .args(["--forget-package", "Chat"])
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    assert!(path.exists());
}

#[test]
fn scripts_can_request_a_new_connection_then_close_it_without_auto_retry() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let home = tempfile::tempdir().unwrap();
    let script = home.path().join("request.lua");
    std::fs::write(
        &script,
        r#"
        local n=0
        registerAnonymousEventHandler("sysConnectionEvent",function()
            n=n+1
            sendSocket("connection "..n.."<LF>",true)
            if n==1 then reconnect() else disconnect() end
        end)
    "#,
    )
    .unwrap();
    let mut client = Command::new(env!("CARGO_BIN_EXE_mist-client"))
        .arg("127.0.0.1")
        .arg(listener.local_addr().unwrap().port().to_string())
        .arg("--home")
        .arg(home.path())
        .arg("--script")
        .arg(script)
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    for n in 1..=2 {
        let mut peer = accept(&listener, &mut client);
        assert_eq!(read_until(&mut peer, b"\n"), format!("connection {n}\n").as_bytes());
        assert_eq!(peer.read(&mut [0]).unwrap(), 0);
    }
    assert!(client.wait().unwrap().success());
}

#[test]
fn startup_and_live_server_changes_and_profile_close() {
    let listeners = [0, 1].map(|_| {
        let socket = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        socket.set_nonblocking(true).unwrap();
        socket
    });
    let [one, two] = listeners.each_ref().map(|l| l.local_addr().unwrap().port());
    let root = tempfile::tempdir().unwrap();
    let script = root.path().join("hop.lua");
    std::fs::write(
        &script,
        format!(
            r#"
        local tab, reason = getProfileTabNumber()
        assert(tab == nil and reason == "could not retrieve the tab number")
        assert(not closeProfile("wrong"))
        assert(not connectToServer("127.0.0.1",0))
        assert(not connectToServer("127.0.0.1",65536))
        assert(not connectToServer("127.0.0.1",23,true))
        assert(not connectToServer("telnet://game"))
        assert(not connectFromGameLink("telnet://game"))
        assert(connectToServer("127.0.0.1",{one}))
        registerAnonymousEventHandler("sysConnectionEvent",function()
            local host,port,on=getConnectionInfo()
            local p=getProfiles().voyage
            assert(p.loaded and p.connected and p.host==host and p.port==tostring(port) and on)
            send("online "..port,false)
            if port=={one} then
                assert(connectToServer("127.0.0.1",{two}))
            else
                assert(closeProfile("voyage"))
            end
        end)
    "#
        ),
    )
    .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_mist-client"))
        .args(["127.0.0.1", "1", "--profile", "voyage", "--home"])
        .arg(root.path())
        .arg("--script")
        .arg(script)
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    for listener in &listeners {
        let mut peer = accept(listener, &mut child);
        assert_eq!(
            read_until(&mut peer, b"\r\n"),
            format!("online {}\r\n", listener.local_addr().unwrap().port()).as_bytes()
        );
        assert_eq!(peer.read(&mut [0]).unwrap(), 0);
    }
    assert!(child.wait().unwrap().success());
}

#[test]
fn profile_reset_keeps_compression_and_recovers_from_bad_replacement() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let home = tempfile::tempdir().unwrap();
    let script = home.path().join("reset.lua");
    let startup = r#"
        assert(not resetProfile())
        registerAnonymousEventHandler("sysConnectionEvent",function()
            obsolete=true
            assert(setConfig("mapRoomSize",9))
            assert(addRoom(100))
            permAlias("survivor","","^test$","send('still here',false)")
            send("online",false)
        end)
        tempExactMatchTrigger("reset",function()
            assert(resetProfile() and not resetProfile())
        end)
        tempExactMatchTrigger("ping",function()
            send(obsolete and "old" or "new",false)
        end)
        registerAnonymousEventHandler("sysLoadEvent",function(_,fresh)
            if fresh then return end
            assert(fresh==false and obsolete==nil and not resetProfile())
            assert(getConfig("mapRoomSize")==9 and roomExists(100))
            assert(exists("survivor","alias")==1)
            send("reset complete",false)
        end)
    "#;
    std::fs::write(&script, startup).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_mist-client"))
        .arg("127.0.0.1")
        .arg(listener.local_addr().unwrap().port().to_string())
        .arg("--home")
        .arg(home.path())
        .arg("--script")
        .arg(&script)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut socket = accept(&listener, &mut child);
    socket.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    assert_eq!(read_until(&mut socket, b"\r\n"), b"online\r\n");
    socket.write_all(b"\xff\xfb\x56\xff\xfa\x56\xff\xf0").unwrap();
    let mut encoder = ZlibEncoder::new(socket.try_clone().unwrap(), Compression::fast());
    let mut send = |line: &[u8]| {
        encoder.write_all(line).unwrap();
        encoder.flush().unwrap();
    };
    let errors = child.stderr.take().unwrap();
    let (failed, notice) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(errors).lines().map_while(Result::ok) {
            if line.contains("Profile reset failed:") {
                let _ = failed.send(line);
            }
        }
    });
    std::fs::write(&script, "invalid lua !").unwrap();
    send(b"reset\r\n");
    assert_eq!(read_until(&mut socket, b"\xff\xfd\x56"), b"\xff\xfd\x56");
    // Negotiation can finish before the compressed reset request arrives.
    // Do not replace the script until the loader has rejected its broken copy.
    assert!(notice
        .recv_timeout(Duration::from_secs(20))
        .unwrap()
        .contains("syntax error"));
    // A request after the failed attempt still reaches the old VM.
    send(b"ping\r\n");
    assert_eq!(read_until(&mut socket, b"\r\n"), b"old\r\n");
    std::fs::write(&script, startup).unwrap();
    send(b"reset\r\n");
    assert_eq!(read_until(&mut socket, b"\r\n"), b"reset complete\r\n");
    send(b"ping\r\n");
    assert_eq!(read_until(&mut socket, b"\r\n"), b"new\r\n");
    child.stdin.as_mut().unwrap().write_all(b"test\n").unwrap();
    assert_eq!(read_until(&mut socket, b"\r\n"), b"still here\r\n");
    encoder.finish().unwrap();
    socket.shutdown(Shutdown::Both).unwrap();
    assert!(child.wait().unwrap().success());
}

#[test]
#[ignore = "optional trusted DisdainUI archive via DISDAIN_UI_PACKAGE"]
fn disdain_ui_handles_gmcp_in_a_fresh_profile() {
    let Some(archive) = std::env::var_os("DISDAIN_UI_PACKAGE") else {
        eprintln!("Skipping optional DisdainUI check without DISDAIN_UI_PACKAGE");
        return;
    };
    let home = tempfile::tempdir().unwrap();
    let script = home.path().join("probe.lua");
    std::fs::write(
        &script,
        r#"
        local function poll()
            if DisdainUI and DisdainUI.loaded and TacticalUI and TacticalUI.enabled
               and next(TacticalUI.widgets) and TsunamiMapper and TsunamiMapper.loaded then
                send("READY",false)
                return
            end
            tempTimer(0.1,poll)
        end
        tempTimer(0.1,poll)
        registerAnonymousEventHandler("gmcp.char.vitals",function()
            tempTimer(0.05,function()
                local quay = GrimoireMap.lookup("harbour/quay")
                local pier = GrimoireMap.lookup("harbour/pier")
                assert(quay and pier and pier ~= quay, "missing learned rooms")
                assert(getRoomExits(quay).east == pier, "forward stub not resolved")
                assert(getRoomExits(pier).west == quay, "return exit not learned")
                assert(getPlayerRoom() == pier, "player did not move")
                if TacticalUI.lastHp==73 and TacticalUI.lastSp==42 then
                    send("VITALS_OK",false)
                else
                    send("VITALS_FAILED",false)
                end
            end)
        end)
    "#,
    )
    .unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_mist-client"))
        .current_dir(home.path())
        .env("HOME", home.path())
        .env_remove("MUD_CLIENT_LUA_COMPAT")
        .arg("127.0.0.1")
        .arg(listener.local_addr().unwrap().port().to_string())
        .arg("--home")
        .arg(home.path())
        .arg("--package")
        .arg(std::path::Path::new(&archive).canonicalize().unwrap())
        .arg("--script")
        .arg(script)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut socket = accept(&listener, &mut child);
    // Give both full UI packages the same startup allowance on busy builders.
    socket.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    socket.write_all(b"\xff\xfb\xc9").unwrap();
    let mut response = Vec::new();
    let mut ready = false;
    let mut ok = false;
    let mut buf = [0; 4096];
    while response.len() < 65536 {
        let Ok(n) = socket.read(&mut buf) else { break };
        if n == 0 {
            break;
        }
        response.extend_from_slice(&buf[..n]);
        let text = String::from_utf8_lossy(&response);
        if !ready && text.contains("READY\r\n") {
            ready = true;
            // Learn an exit before its destination exists, then visit it.
            for packet in [
                r#"char.status {"name":"Harbour","level":10}"#,
                r#"room {"id":"/harbour/quay.c","areaid":"Docks","exit_ids":{"east":"/harbour/pier.c"}}"#,
                r#"room {"id":"/harbour/pier.c","areaid":"Docks","exit_ids":{"west":"/harbour/quay.c"}}"#,
                r#"char.vitals {"hp":73,"max_hp":100,"sp":42,"max_sp":80}"#,
            ] {
                socket.write_all(b"\xff\xfa\xc9").unwrap();
                socket.write_all(packet.as_bytes()).unwrap();
                socket.write_all(b"\xff\xf0").unwrap();
            }
        }
        if text.contains("VITALS_") && text.ends_with("\r\n") {
            ok = text.contains("VITALS_OK\r\n");
            break;
        }
    }
    socket.shutdown(Shutdown::Both).unwrap();
    let output = child.wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        ready && ok && output.status.success() && !stderr.contains("Lua:"),
        "DisdainUI ready={ready} vitals={ok}: {stderr}\n{}",
        String::from_utf8_lossy(&output.stdout)
    );
}

#[test]
fn alias_recursion_never_forwards_private_expansions_to_the_socket() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let home = tempfile::tempdir().unwrap();
    let script = home.path().join("alias-guard.lua");
    std::fs::write(
        &script,
        r#"
        local calls = 0
        tempAlias("^(guard|private fixture)$", function()
            calls = calls + 1
            local level = calls
            -- Keep the test finite even without the recursion guard.
            if level < 55 then expandAlias("private fixture", false) end
            if level > 1 then expandAlias("pending private", false) end
        end)
        tempAlias("^guard$", function()
            expandAlias("after " .. calls, false)
        end)
        registerAnonymousEventHandler("sysConnectionEvent", function() send("ready", false) end)
    "#,
    )
    .unwrap();
    let mut client = Command::new(env!("CARGO_BIN_EXE_mist-client"))
        .arg("127.0.0.1")
        .arg(listener.local_addr().unwrap().port().to_string())
        .arg("--home")
        .arg(home.path())
        .arg("--script")
        .arg(script)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut socket = accept(&listener, &mut client);
    assert_eq!(read_until(&mut socket, b"ready\r\n"), b"ready\r\n");
    let mut stdin = client.stdin.take().unwrap();
    stdin.write_all(b"guard\nfinished\n").unwrap();
    let mut wire = read_until(&mut socket, b"finished\r\n");
    drop(stdin);
    // Check through EOF so a late or separately flushed command cannot escape detection.
    socket.read_to_end(&mut wire).unwrap();
    let output = client.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(wire, b"after 50\r\nfinished\r\n");
}

#[test]
fn startup_disconnect_cancels_the_dial_until_rearmed() {
    for (script, dial) in [
        ("", true),
        ("top", true),
        ("disconnect()", false),
        ("disconnect(); assert(not connectToServer('127.0.0.1',0))", false),
        ("assert(connectToServer('127.0.0.1', (select(2,getConnectionInfo())))); disconnect()", false),
        ("disconnect(); assert(connectToServer('127.0.0.1', (select(2,getConnectionInfo())))); assert(not feedTelnet(''))", true),
        (
            "reconnect(); assert(not feedTelnet('')); disconnect(); assert(feedTelnet(''))",
            false,
        ),
        ("disconnect(); reconnect(); assert(not feedTelnet(''))", true),
    ] {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let root = tempfile::tempdir().unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_mist-client"));
        command
            .arg("127.0.0.1")
            .arg(listener.local_addr().unwrap().port().to_string())
            .arg("--home")
            .arg(root.path())
            .stdin(Stdio::piped())
            .stderr(Stdio::piped());
        if !script.is_empty() {
            let path = root.path().join("startup.lua");
            let source = if script == "top" {
                "disconnect()".to_owned()
            } else {
                format!("registerAnonymousEventHandler('sysLoadEvent', function() {script} end)")
            };
            std::fs::write(&path, source).unwrap();
            command.arg("--script").arg(path);
        }
        let mut child = command.spawn().unwrap();
        if dial {
            drop(accept(&listener, &mut child));
        } else {
            let deadline = Instant::now() + Duration::from_secs(10);
            while child.try_wait().unwrap().is_none() && Instant::now() < deadline {
                if listener.accept().is_ok() {
                    let _ = child.kill();
                    let _ = child.wait();
                    panic!("dialled after {script}");
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            if child.try_wait().unwrap().is_none() {
                let _ = child.kill();
            }
            assert_eq!(listener.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
        }
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{script}: {output:?}");
    }
}

#[tokio::test]
async fn refused_dial_displays_the_failure_and_honours_a_single_script_retry() {
    let reserved = tokio::net::TcpSocket::new_v4().unwrap();
    reserved.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let root = tempfile::tempdir().unwrap();
    let script = root.path().join("retry.lua");
    std::fs::write(
        &script,
        r#"
        local attempts = 0
        registerAnonymousEventHandler("sysDisconnectionEvent", function()
            attempts = attempts + 1
            assert(not select(3, getConnectionInfo()))
            if attempts == 1 then reconnect() else disconnect() end
        end)
    "#,
    )
    .unwrap();
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_mist-client"))
        .arg("127.0.0.1")
        .arg(reserved.local_addr().unwrap().port().to_string())
        .arg("--home")
        .arg(root.path())
        .arg("--script")
        .arg(script)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let _stdin = child.stdin.take();
    let output = tokio::time::timeout(Duration::from_secs(8), child.wait_with_output())
        .await
        .unwrap()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "Unable to connect\nUnable to connect\n"
    );
}

#[tokio::test]
async fn disconnect_in_drop_handler_stops_automatic_redial() {
    let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let root = tempfile::tempdir().unwrap();
    let script = root.path().join("stop.lua");
    std::fs::write(
        &script,
        r#"
        registerAnonymousEventHandler("sysConnectionEvent",function() send("ready",false) end)
        registerAnonymousEventHandler("sysDisconnectionEvent",function() echo("drop\n"); disconnect() end)
    "#,
    )
    .unwrap();
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_mist-client"))
        .arg("127.0.0.1")
        .arg(server.local_addr().unwrap().port().to_string())
        .arg("--home")
        .arg(root.path())
        .arg("--script")
        .arg(script)
        .arg("--reconnect")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let _stdin = child.stdin.take();
    let wait = async {
        use tokio::io::AsyncReadExt;
        let (mut peer, _) = server.accept().await.unwrap();
        let mut ready = [0; 7];
        peer.read_exact(&mut ready).await.unwrap();
        assert_eq!(&ready, b"ready\r\n");
        peer.set_zero_linger().unwrap();
        drop(peer);
        tokio::select! {
            _=server.accept()=>panic!("redialled despite disconnect"),
            output=child.wait_with_output()=>output.unwrap(),
        }
    };
    let output = tokio::time::timeout(Duration::from_secs(6), wait).await.unwrap();
    assert!(!output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"drop\n");
}

#[tokio::test]
async fn eof_during_script_retry_keeps_the_dial_error() {
    let reserved = tokio::net::TcpSocket::new_v4().unwrap();
    reserved.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("retry.lua"),
        r#"registerAnonymousEventHandler("sysDisconnectionEvent",function() reconnect() end)"#,
    )
    .unwrap();
    let child = tokio::process::Command::new(env!("CARGO_BIN_EXE_mist-client"))
        .current_dir(root.path())
        .arg("127.0.0.1")
        .arg(reserved.local_addr().unwrap().port().to_string())
        .args(["--home", ".", "--script", "retry.lua"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let output = tokio::time::timeout(Duration::from_secs(8), child.wait_with_output())
        .await
        .unwrap()
        .unwrap();
    assert!(!output.status.success());
    assert_eq!(output.stdout, b"Unable to connect\n");
}

#[tokio::test]
async fn stopping_a_drop_or_script_reconnect_keeps_the_web_console_idle() {
    for scripted in [false, true] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let root = tempfile::tempdir().unwrap();
        let mut source = String::from(
            r#"
registerAnonymousEventHandler("sysDisconnectionEvent",function()
disconnect()
tempTimer(0.1,function()
assert(io.open("idle","w")):close()
closeProfile()
end)
end)
"#,
        );
        if scripted {
            source.push_str(r#"registerAnonymousEventHandler("sysConnectionEvent",function() reconnect() end)"#);
        } else {
            source
                .push_str(r#"registerAnonymousEventHandler("sysConnectionEvent",function() send("ready",false) end)"#);
        }
        std::fs::write(root.path().join("idle.lua"), source).unwrap();
        let child = tokio::process::Command::new(env!("CARGO_BIN_EXE_mist-client"))
            .current_dir(root.path())
            .arg("127.0.0.1")
            .arg(listener.local_addr().unwrap().port().to_string())
            .args([
                "--home",
                ".",
                "--script",
                "idle.lua",
                "--web",
                "--no-browser",
                "--reconnect",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        tokio::time::timeout(Duration::from_secs(10), async {
            use tokio::io::AsyncReadExt;
            let (mut peer, _) = listener.accept().await.unwrap();
            if !scripted {
                let mut ready = [0; 7];
                peer.read_exact(&mut ready).await.unwrap();
                peer.set_zero_linger().unwrap();
                drop(peer);
            }
            tokio::select! {
            _=listener.accept()=>panic!("redialled after disconnect"),
            output=child.wait_with_output()=>{
            let output=output.unwrap();
            assert!(output.status.success());
            assert!(root.path().join("idle").exists());
            assert!(!String::from_utf8_lossy(&output.stderr).contains("Reconnecting in"));
            }
            }
        })
        .await
        .unwrap();
    }
}

async fn count_short_connections(scripted: bool, refill: bool) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let root = tempfile::tempdir().unwrap();
    let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_mist-client"));
    command
        .arg("127.0.0.1")
        .arg(listener.local_addr().unwrap().port().to_string())
        .arg("--home")
        .arg(root.path());
    if scripted {
        let script = root.path().join("redial.lua");
        std::fs::write(
            &script,
            r#"registerAnonymousEventHandler("sysConnectionEvent",function() reconnect() end)"#,
        )
        .unwrap();
        command.arg("--script").arg(script);
    } else {
        command.arg("--reconnect");
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let _stdin = child.stdin.take();
    let expected = if refill { 5 } else { 4 };
    tokio::time::timeout(Duration::from_secs(35), async {
        let mut accepted = 0;
        let output = child.wait_with_output();
        tokio::pin!(output);
        loop {
            tokio::select! {
                biased;
                result=listener.accept()=>{
                    let (mut stream,_)=result.unwrap();
                    accepted+=1;
                    assert!(accepted<=expected,"retry budget refilled too early");
                    if refill && accepted==2 {
                        tokio::time::sleep(Duration::from_millis(5300)).await;
                    }else if scripted{
                        // Let the script end the connection.
                        use tokio::io::AsyncReadExt;
                        let mut buf=[0;128];
                        while stream.read(&mut buf).await.unwrap()!=0 {}
                    }
                }
                result=&mut output=>{
                    let result=result.unwrap();
                    assert_eq!(accepted,expected);
                    let stderr=String::from_utf8_lossy(&result.stderr);
                    assert!(stderr.contains("retry limit exhausted"),"{stderr}");
                    break;
                }
            }
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn short_connections_share_the_automatic_retry_limit() {
    count_short_connections(false, false).await;
}

#[tokio::test]
async fn short_connections_share_the_script_retry_limit() {
    count_short_connections(true, false).await;
}

#[tokio::test]
async fn five_seconds_connected_refills_the_retry_limit() {
    count_short_connections(false, true).await;
}
