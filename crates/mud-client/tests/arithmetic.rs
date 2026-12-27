use std::{fs, path::Path, process::Command};

fn check_arithmetic(source: &str) {
    for mode in ["--module", "--package"] {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let script = home.join("check.lua");
        fs::write(&script, source).unwrap();
        let replay = home.join("log.dat");
        fs::write(&replay, b"\0\0\0\0\0\0\0\x03ok\n").unwrap();
        let module = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/arithmetic.xml");
        let output = Command::new(env!("CARGO_BIN_EXE_mist-client"))
            .env_remove("MUD_CLIENT_LUA_COMPAT")
            .arg("--replay")
            .arg(replay)
            .arg("--home")
            .arg(home)
            .arg(mode)
            .arg(module)
            .arg("--script")
            .arg(script)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, b"ok\n");
    }
}

#[test]
fn arithmetic_precedence_and_optional_output() {
    check_arithmetic(
        r#"
        local lines = {}
        echo = function(line) table.insert(lines, line) end
        assert(doMath("  .5 + 2. * (4 - 1.25) ") == 6)
        assert(doMath("2 ^ 3 ^ 2") == 512)
        assert(doMath("-2^2") == -4)
        assert(doMath("(-2)^2") == 4)
        assert(doMath("2^-3") == 0.125)
        assert(doMath("24 / 3 / 2") == 4)
        assert(doMath("8 - 4 - 2") == 2)
        assert(doMath("1 - -2 * +3", false) == 7)
        assert(doMath(string.rep(" ", 511) .. "1") == 1)
        assert(#lines == 0)
        local result = doMath("6 * 7", true)
        assert(result == 42 and #lines == 1 and lines[1] == tostring(result) .. "\n")
        "#,
    );
}

#[test]
fn arithmetic_rejects_code_invalid_numbers_and_excessive_input() {
    check_arithmetic(
        r#"
        local called = false
        function attack() called = true return 1 end
        echo = function() error("unexpected output") end
        for _, input in ipairs({
          "", " ", ".", "1.2.3", "1 2", "2+", "(1", "3)", "2(3)", "1e3", "0x10",
          "attack()", "1; attack()", "1/(2-2)", "(-1)^.5", "10^999", {}, 3,
          string.rep(" ", 512) .. "1", string.rep("-", 33) .. "1",
          string.rep("(", 33) .. "1" .. string.rep(")", 33), string.rep("1^", 33) .. "1"
        }) do
          local value, reason = doMath(input, true)
          assert(value == nil and type(reason) == "string" and #reason > 0, tostring(input))
        end
        assert(not called and doMath("9/3") == 3)
        "#,
    );
}
