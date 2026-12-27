use std::process::Command;

#[test]
fn reports_the_replay_seed_before_running() {
    let run = |seed: Option<&str>| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_mist-properties"));
        command.args(["text", "0"]).env_remove("MIST_SEED");
        if let Some(seed) = seed {
            command.env("MIST_SEED", seed);
        }
        command.output().unwrap()
    };
    let random = run(None);
    assert!(random.status.success());
    let stderr = String::from_utf8(random.stderr).unwrap();
    let seed = stderr.lines().next().unwrap().strip_prefix("MIST_SEED=").unwrap();
    seed.parse::<u64>().unwrap();
    for exact in [seed, "20261221", "18446744073709551615"] {
        let replay = run(Some(exact));
        assert!(replay.status.success());
        assert_eq!(
            String::from_utf8(replay.stderr).unwrap().lines().next().unwrap(),
            format!("MIST_SEED={exact}")
        );
        assert!(String::from_utf8(replay.stdout).unwrap().contains("text 32 cases"));
    }
    assert!(!run(Some("invalid")).status.success());
}
