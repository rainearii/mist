"""Run two negative controls in an isolated archive of the current commit."""
from pathlib import Path
import os
import subprocess
import tempfile


def mutate(root):
    p=root / Path("crates/mud-core/src/map/look.rs")
    s=p.read_text()
    s=s.replace("self.store(map, None)","Ok(())")
    s=s.replace("match (area, key.as_str()) {","match (area, key.as_str()) {\n            (_, \"texture\" | \"extra\") => continue,")
    s=s.replace("result.extend(own);","result.extend(own); if let Some(env)=env{result.extend(env.clone());}")
    p.write_text(s)
    p=root / Path("crates/mud-core/src/map/file.rs")
    p.write_text(p.read_text().replace("let mut user_data = room.user_data.clone();","let mut user_data = room.user_data.clone(); user_data.remove(\"mist.look\");"))


repo = Path(__file__).resolve().parents[2]
with tempfile.TemporaryDirectory(prefix="looks-red-") as tmp:
    root = Path(tmp) / "source"
    root.mkdir()
    archive = subprocess.check_output(["git", "archive", "HEAD"], cwd=repo)
    subprocess.run(["tar", "-xm", "-C", str(root)], input=archive, check=True, cwd=repo)
    mutate(root)
    # Keep the modified build out of the regular target directory.
    env = dict(os.environ, CARGO_TARGET_DIR=str(Path(tmp) / "target"),
               CARGO_BUILD_JOBS="2", CARGO_INCREMENTAL="0", CARGO_PROFILE_DEV_DEBUG="0")
    for attempt in (1, 2):
        run = subprocess.run(
            ["cargo", "test", "--offline", "--locked", "-p", "mud-lua", "--test", "mapper_looks"],
            cwd=root, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
        )
        if not run.returncode or "0 passed; 5 failed" not in run.stdout:
            print(run.stdout)
            raise SystemExit("Expected all five looks tests to fail")
        print(f"Run {attempt} caught all five failures")
