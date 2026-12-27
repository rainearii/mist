use std::{fs, process::Command};

fn packet(bytes: &mut Vec<u8>, wide: bool, delay: i32, data: &[u8]) {
    if wide {
        bytes.extend_from_slice(&[0; 4]);
    }
    bytes.extend_from_slice(&delay.to_be_bytes());
    bytes.extend_from_slice(&(data.len() as i32).to_be_bytes());
    bytes.extend_from_slice(data);
}

#[test]
fn profile_folder_is_private_and_absolute_before_scripts_run() {
    let dir = tempfile::tempdir().unwrap();
    let mut bytes = Vec::new();
    packet(&mut bytes, false, 0, b"ok\n");
    fs::write(dir.path().join("game.dat"), bytes).unwrap();
    fs::write(
        dir.path().join("write.lua"),
        r#"
        local home = getMudletHomeDir()
        assert(io.open(home .. "/x.txt", "w")):close()
        echo(home .. "\n")
        "#,
    )
    .unwrap();
    fs::create_dir(dir.path().join("kept")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir.path().join("kept"), fs::Permissions::from_mode(0o755)).unwrap();
    }
    for (flag, folder) in [
        (Some("new/profile"), "new/profile"),
        (None, ".mud-client/profiles/default"),
        (Some("kept"), "kept"),
    ] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_mist-client"));
        command
            .current_dir(dir.path())
            .env("HOME", dir.path())
            .env("USERPROFILE", dir.path())
            .env_remove("MUD_PORTABLE_DATA")
            .args(["--replay", "game.dat", "--script", "write.lua"]);
        if let Some(path) = flag {
            command.args(["--home", path]);
        }
        let output = command.output().unwrap();
        assert!(output.status.success(), "{output:?}");
        let stdout = String::from_utf8(output.stdout).unwrap();
        let home = std::path::Path::new(stdout.lines().next().unwrap());
        assert!(home.is_absolute(), "{stdout}");
        assert!(dir.path().join(folder).join("x.txt").exists(), "{folder}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &str| fs::metadata(dir.path().join(path)).unwrap().permissions().mode() & 0o777;
        for created in ["new", "new/profile", ".mud-client/profiles/default"] {
            assert_eq!(mode(created), 0o700, "{created}");
        }
        assert_eq!(mode("kept"), 0o755);
    }
}

#[test]
fn replay_lua_api_defaults_to_51_with_explicit_native_opt_out() {
    let home = tempfile::tempdir().unwrap();
    let replay = home.path().join("game.dat");
    let script = home.path().join("version.lua");
    let mut bytes = Vec::new();
    packet(&mut bytes, false, 0, b"ok\n");
    fs::write(&replay, bytes).unwrap();
    fs::write(&script, r#"echo(getMudletVersion("string").."\n")"#).unwrap();
    for setting in [None, Some("5.1"), Some("native")] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_mist-client"));
        cmd.env_remove("MUD_CLIENT_LUA_COMPAT");
        if let Some(value) = setting {
            cmd.env("MUD_CLIENT_LUA_COMPAT", value);
        }
        let result = cmd
            .arg("--replay")
            .arg(&replay)
            .arg("--home")
            .arg(home.path())
            .arg("--script")
            .arg(&script)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        let expected = match setting {
            Some("native") => concat!(env!("CARGO_PKG_VERSION"), "-mud-client"),
            _ => "5.1.0-compat-mud-client",
        };
        assert_eq!(result.stdout, format!("{expected}\nok\n").as_bytes());
    }
}

#[test]
fn replay_runs_offline_with_split_telnet_and_unicode_and_never_dials() {
    for wide in [false, true] {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path();
        fs::create_dir(dir.join("log")).unwrap();
        let replay = dir.join("log/game.dat");
        let mut bytes = vec![];
        packet(&mut bytes, wide, 0, b"\xff\xfb\x56\xff\xfa\x56\xff\xf0");
        packet(&mut bytes, wide, 1, b"\xff\xfb");
        packet(
            &mut bytes,
            wide,
            2,
            b"\xc9\xff\xfa\xc9Char.Vitals {\"hp\":42}\xff\xf0caf\xc3",
        );
        packet(&mut bytes, wide, 0, b"\xa9\r\nHP>\xff\xf9");
        fs::write(&replay, &bytes).unwrap();
        let script = dir.join("demo.lua");
        for mode in ["cli", "loadReplay", "loadRawFile"] {
            let select = if mode == "cli" {
                String::new()
            } else {
                format!("assert({mode}('game.dat'))")
            };
            fs::write(
                &script,
                format!(
                    r#"
                local loads = 0
                registerAnonymousEventHandler("sysLoadEvent",function(_,fresh)
                    assert(fresh)
                    loads = loads + 1
                end)
                registerAnonymousEventHandler("sysExitEvent",function()
                    local file = assert(io.open(getMudletHomeDir().."/finished","a"))
                    file:write(tostring(loads))
                    file:close()
                end)
                {select}
                assert(not loadReplay("game.dat"))
                tempExactMatchTrigger("café",function()
                    assert(gmcp.Char.Vitals.hp==42)
                    assert(not sendSocket("no"))
                    echo("matched\n")
                end)
                tempPromptTrigger(function() echo("prompt\n") end)
            "#
                ),
            )
            .unwrap();
            let mut child = Command::new(env!("CARGO_BIN_EXE_mist-client"));
            if mode == "cli" {
                child.arg("--replay").arg(&replay).args(["--speed", "32"]);
            } else {
                child.args(["127.0.0.1", "1"]);
            }
            let result = child
                .arg("--home")
                .arg(dir)
                .arg("--script")
                .arg(&script)
                .output()
                .unwrap();
            assert!(result.status.success(), "{:?}", result);
            assert_eq!(fs::read_to_string(dir.join("finished")).unwrap(), "1");
            fs::remove_file(dir.join("finished")).unwrap();
            assert_eq!(String::from_utf8(result.stdout).unwrap(), "cafématched\nHP>prompt\n");
        }
    }
}

#[test]
fn zero_idle_cap_crosses_long_gaps_without_dropping_packets() {
    use std::{
        process::Stdio,
        time::{Duration, Instant},
    };
    let dir = tempfile::tempdir().unwrap();
    let recording = dir.path().join("pauses.dat");
    let mut bytes = Vec::new();
    let mut expected = String::new();
    for index in 0..70 {
        let line = format!("Packet {index}\n");
        packet(&mut bytes, false, 3600000, line.as_bytes());
        expected.push_str(&line);
    }
    fs::write(&recording, &bytes).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_mist-client"))
        .arg("--replay")
        .arg(&recording)
        .arg("--home")
        .arg(dir.path())
        .args(["--replay-idle-cap", "0"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    // Bound a regression to seconds instead of waiting for seventy recorded hours.
    let deadline = Instant::now() + Duration::from_secs(15);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("idle cap did not skip long pauses");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, expected.as_bytes());
    assert_eq!(fs::read(recording).unwrap(), bytes);
}

#[test]
fn corrupt_recordings_never_dispatch_even_the_valid_prefix() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("truncated.dat");
    let mut bytes = vec![];
    packet(&mut bytes, false, 0, b"must not display\n");
    packet(&mut bytes, false, 1, b"truncated");
    bytes.pop();
    fs::write(&path, bytes).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_mist-client"))
        .arg("--replay")
        .arg(&path)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(result.stdout.is_empty());
    assert!(String::from_utf8_lossy(&result.stderr).contains("truncated Mudlet replay"));
}

#[test]
fn record_live_mccp_and_plain_tail_then_play_without_outgoing_data() {
    use std::{
        io::{Read, Write},
        net::TcpListener,
        process::Stdio,
        time::Duration,
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("new.dat");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_mist-client"))
        .arg("127.0.0.1")
        .arg(listener.local_addr().unwrap().port().to_string())
        .arg("--home")
        .arg(dir.path())
        .arg("--record")
        .arg(&path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut socket = (0..500)
        .find_map(|_| {
            std::thread::sleep(Duration::from_millis(10));
            listener.accept().ok()
        })
        .expect("game connection")
        .0;
    socket.set_nonblocking(false).unwrap();
    socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    child.stdin.as_mut().unwrap().write_all(b"private-command\n").unwrap();
    let mut input = [0; 15];
    socket.read_exact(&mut input).unwrap();
    assert_eq!(&input, b"private-command");
    let mut wire = b"before\r\n\xff\xfb\x56\xff\xfa\x56\xff\xf0".to_vec();
    let mut z = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::default());
    z.write_all(b"inflated\r\n").unwrap();
    wire.extend(z.finish().unwrap());
    wire.extend(b"after\r\n");
    socket.write_all(&wire).unwrap();
    socket.shutdown(std::net::Shutdown::Write).unwrap();
    let live = child.wait_with_output().unwrap();
    assert!(live.status.success(), "{live:?}");
    let recorded = fs::read(&path).unwrap();
    assert!(!recorded.windows(input.len()).any(|w| w == input));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o077, 0);
    }
    let playback = Command::new(env!("CARGO_BIN_EXE_mist-client"))
        .arg("--replay")
        .arg(&path)
        .args(["--speed", "32"])
        .arg("--home")
        .arg(dir.path())
        .output()
        .unwrap();
    assert!(playback.status.success(), "{playback:?}");
    assert_eq!(playback.stdout, b"before\ninflated\nafter\n");
    for args in [vec!["127.0.0.1", "1"], vec!["--replay", path.to_str().unwrap()]] {
        let result = Command::new(env!("CARGO_BIN_EXE_mist-client"))
            .args(args)
            .arg("--record")
            .arg(&path)
            .arg("--home")
            .arg(dir.path())
            .output()
            .unwrap();
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("record"));
        assert_eq!(fs::read(&path).unwrap(), recorded);
    }
}

#[test]
fn a_recording_replays_movement_chat_and_combat_in_order() {
    let home = tempfile::tempdir().unwrap();
    let script = home.path().join("trigger.lua");
    fs::write(
        &script,
        r#"tempRegexTrigger("^You strike the straw target",function() echo("combat trigger fired\n") end)"#,
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_mist-client"))
        .arg("--replay")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/movement-chat-combat.dat"
        ))
        .arg("--home")
        .arg(home.path())
        .arg("--script")
        .arg(script)
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        concat!(
            "Name of your character: [North Lane]\n",
            "You say: Mist replay check\n",
            "There is no way up from here.\n",
            "[Old Well]\n",
            "You strike the straw target lightly.combat trigger fired\n",
            "You step away from the straw target.\n"
        )
    );
}
