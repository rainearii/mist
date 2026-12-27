use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

fn invoke(path: &Path, save: Option<(&str, &[u8])>) -> Result<Value, String> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mist-client"));
    command.arg("--edit-automation").arg(path);
    if let Some((revision, _)) = save {
        command.args(["--save", revision]);
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Some((_, bytes)) = save {
        child.stdin.take().unwrap().write_all(bytes).unwrap();
    }
    let output = child.wait_with_output().unwrap();
    if !output.status.success() {
        assert!(output.stdout.is_empty());
        return Err(String::from_utf8(output.stderr).unwrap());
    }
    Ok(serde_json::from_slice(&output.stdout).unwrap())
}

#[test]
fn offline_edit_preserves_saved_values_and_never_executes_sources() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("rules.json");
    let view = invoke(&file, None).unwrap();
    assert_eq!(
        view,
        json!({"revision":"new","data":{"version":1,"aliases":[],"triggers":[],"timers":[]}})
    );
    assert!(!file.exists());
    let mut data = view["data"].clone();
    data["scripts"] = json!([{"name":"Echo","parent":null,"enabled":true,"source":"error('script ran')","data":null}]);
    data["stopwatches"] = json!([{"id":1,"name":"running","elapsed_ms":-321,"saved_at_ms":1}]);
    let bytes = serde_json::to_vec(&data).unwrap();
    let saved = invoke(&file, Some(("new", &bytes))).unwrap();
    assert_eq!(saved["data"], data);
    assert_eq!(invoke(&file, None).unwrap(), saved);
    assert!(invoke(&file, Some(("new", &bytes))).is_err());
    let rev = saved["revision"].as_str().unwrap();
    assert_eq!(rev.len(), 64);
    let replacement = serde_json::to_vec(&view["data"]).unwrap();
    let updated = invoke(&file, Some((rev, &replacement))).unwrap();
    assert_ne!(saved["revision"], updated["revision"]);
    assert!(invoke(&file, Some((rev, &bytes))).is_err());
    assert_eq!(fs::read(&file).unwrap(), replacement);
    fs::remove_file(&file).unwrap();
    assert!(invoke(&file, Some((rev, &bytes))).is_err());
    assert!(!file.exists());
}

#[test]
fn rejects_bad_sources_parents_patterns_and_unsafe_stopwatch_numbers() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("actions.json");
    let mut data = invoke(&path, None).unwrap()["data"].clone();
    for (parent, regex, source) in [(None, "[", ""), (None, "ok", "if then"), (Some(0), "ok", "")] {
        data["aliases"] = json!([{"name":"a","source":source,"parent":parent,"enabled":true,"data":regex}]);
        assert!(invoke(&path, Some(("new", &serde_json::to_vec(&data).unwrap()))).is_err());
        assert!(!path.exists());
    }
    data["aliases"] = json!([]);
    data["stopwatches"] = json!([{"id":1,"name":"clock","elapsed_ms":2,"saved_at_ms":9007199254740993u64}]);
    let bytes = serde_json::to_vec(&data).unwrap();
    assert!(invoke(&path, Some(("new", &bytes)))
        .unwrap_err()
        .contains("safe integer"));
    assert!(!path.exists());
    fs::write(&path, &bytes).unwrap();
    assert!(invoke(&path, None).unwrap_err().contains("safe integer"));
    assert_eq!(fs::read(path).unwrap(), bytes);
}

#[test]
fn refuses_oversized_input_before_parsing() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("rules");
    assert!(invoke(&file, Some(("new", &vec![b' '; 8 * 1024 * 1024 + 1])))
        .unwrap_err()
        .contains("8 MiB"));
    assert!(!file.exists());
}

#[test]
fn a_damaged_file_is_named_and_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("broken rules.json");
    for bytes in ["{", r#"{"version":2}"#] {
        fs::write(&path, bytes).unwrap();
        for save in [None, Some(("new", &b"{}"[..]))] {
            let error = invoke(&path, save).unwrap_err();
            assert!(save.is_some() || error.contains("broken rules.json"), "{error}");
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), bytes);
        assert!(fs::read_dir(dir.path()).unwrap().count() == 1);
    }
}
