"""Corrupt room data separately at both read stages for both file formats."""
from pathlib import Path
import subprocess
import sys
import tempfile

script = Path(__file__).with_name("check-look-roundtrip.py").read_text()
with tempfile.TemporaryDirectory(prefix="looks-mutant-") as tmp:
    probe = Path(tmp) / "probe.py"
    for stage in ("mudlet", "readback"):
        for ext in ("dat", "json"):
            source = "mist" if stage == "mudlet" else "mudlet"
            load = f'assert(load{"Json" if ext == "json" else ""}Map(path.."{source}.{ext}"))'
            if script.count(load) != 1:
                raise SystemExit(f"Expected one call to mutate in {stage} for {ext}")
            probe.write_text(script.replace(load, load + '\nassert(setRoomUserData(10,"mist.look","{}"))'))
            for attempt in (1, 2):
                run = subprocess.run(
                    [sys.executable, str(probe), *sys.argv[1:]],
                    stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=150,
                )
                print(run.stdout, flush=True)
                folder = Path(run.stdout.splitlines()[0])
                error = (folder / f"{stage}.result").read_text()
                if not run.returncode or "assertion failed" not in error:
                    raise SystemExit(f"Expected a failed look assertion at {stage} for {ext}")
                print(f"{stage} {ext} attempt {attempt} detected corruption")
