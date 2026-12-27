#![cfg(unix)]
use std::{fs, process::Command};

#[test]
fn scripts_require_opt_in_for_lua_process_functions() {
    for allowed in [false, true] {
        let home = tempfile::tempdir().unwrap();
        fs::write(home.path().join("log.dat"), b"\0\0\0\0\0\0\0\x03ok\n").unwrap();
        fs::write(
            home.path().join("check.lua"),
            format!(
                r#"
            local allowed = {allowed}
            local errors = {{}}
            for i, call in ipairs({{io.popen, os.execute, package.loaded.io.popen, package.loaded.os.execute}}) do
                assert(type(call) == 'function')
                local ok, value = pcall(call, 'echo ran > marker' .. i)
                if ok and i % 2 == 1 then assert(value:close()) end
                if ok ~= allowed or (not ok and not tostring(value):find('--allow-spawn',1,true)) then
                    errors[#errors+1] = i .. ': ' .. tostring(value)
                end
            end
            assert(#errors == 0, table.concat(errors, ', '))
            assert(io.open('checked','w')):close()
        "#
            ),
        )
        .unwrap();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_mist-client"));
        cmd.current_dir(home.path())
            .args(["--replay", "log.dat", "--home", ".", "--script", "check.lua"]);
        if allowed {
            cmd.arg("--allow-spawn");
        }
        let output = cmd.output().unwrap();
        let markers: Vec<_> = (1..=4)
            .map(|i| home.path().join(format!("marker{i}")).exists())
            .collect();
        assert_eq!(markers, vec![allowed; 4], "{output:?}");
        assert!(
            output.status.success() && home.path().join("checked").exists(),
            "{output:?}"
        );
    }
}
