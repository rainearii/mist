"""Launch a real portable pair, move its data, and test from outside the folder."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import launcher_smoke


def run(source, root):
    folder = root / "Portable Client"
    tools = Path(__file__).resolve().parents[1] / "tools"
    subprocess.run([sys.executable, tools / "portable.py", "pack", "--bin", source,
                    "--sequence", "1", "--output", folder], check=True)
    home = root / "home"
    home.mkdir()
    launcher_smoke.check(folder / "mist", home, folder / "data")
    assert not (home / ".mud-client").exists()
    moved = root / "Moved Client"
    folder.rename(moved)
    data = moved / "data"
    assert (data / "webview" / "launcher").is_dir()
    assert (data / "webview" / "game").is_dir()
    (data / "check.lua").write_text("""
        assert(getProfiles().Harbour.host=="127.0.0.1")
        assert(setProfileInformation("moved"))
        assert(saveProfile(nil,"portable"))
        closeProfile()
    """)
    subprocess.run([moved / "mist", "--terminal", "127.0.0.1", "1",
                    "--profile", "Other", "--script", "check.lua"],
                   check=True, cwd=root, env={**os.environ, "HOME": str(home),
                                             "MUD_CLIENT": "/missing"}, timeout=30)
    other = data / "profiles" / "Other"
    assert (other / "description.txt").read_text() == "moved"
    snapshot = json.loads((other / "snapshots" / "portable.json").read_text())
    assert snapshot["version"] == 1
    assert not (home / ".mud-client").exists()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        run(Path(sys.argv[1]).resolve(), Path(directory))
    print("Moved a portable launcher and reopened its saved data from the terminal")
