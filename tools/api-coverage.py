"""Check live Lua global registration against the Mudlet e78d575 inventory."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]


def names(path, expected):
    result = set(path.read_text(encoding="utf8").splitlines())
    if len(result) != expected or not all(name.isidentifier() for name in result):
        raise ValueError(f"Invalid name inventory in {path}")
    return result


def probe(binary, inventory, enabled, profile=None):
    with tempfile.TemporaryDirectory() as work:
        home = Path(work)
        script = home / "check.lua"
        # Stop during startup, before transport setup. No user packages or profiles.
        script.write_text(
            "for _, key in ipairs({" + ",".join(map(json.dumps, sorted(inventory))) + "}) do\n"
            "    if type(_G[key]) == 'function' then print(key) end\n"
            "end\nos.exit(0)\n",
            encoding="utf8",
        )
        command = [binary, "127.0.0.1", "1", "--home", home, "--script", script]
        if profile:
            command.extend(["--profile", profile])
        if enabled:
            fixture = home / "Inventory.mpackage"
            with zipfile.ZipFile(fixture, "w") as archive:
                archive.writestr("Inventory.xml", "<MudletPackage/>")
            command.extend(["--package", fixture, "--asset-dir", home])
        run = subprocess.run(command, capture_output=True, text=True, timeout=30)
        if run.returncode:
            raise RuntimeError(run.stderr)
        found = set(run.stdout.splitlines()) & inventory
        if not found:
            raise RuntimeError("Lua registration probe produced no results")
        return found


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", default=os.environ.get("MUD_CLIENT", ROOT / "target/debug/mist-client"))
    parser.add_argument("--json", action="store_true", help="include sorted lists of gaps for automation")
    options = parser.parse_args()
    inventory = names(ROOT / "tools/mudlet-c-api-e78d575.txt", 645)
    tsunami = names(ROOT / "crates/mud-lua/tests/tsunamiui-mudlet-api.txt", 86)
    base = probe(options.binary, inventory | tsunami, False)
    packages = probe(options.binary, inventory | tsunami, True)
    self_test = probe(options.binary, inventory, False, "Mudlet self-test")
    report = {}
    for label, active, target in [("fresh", base, inventory), ("packages", packages, inventory),
                                  ("self-test", self_test, inventory), ("tsunami", packages, tsunami)]:
        count = len(active & target)
        report[label] = dict(registered=count, total=len(target), missing=sorted(target - active))
        if not options.json:
            print(f"{label:<10} {count:>3}/{len(target)} ({count / len(target):.1%})")
    if options.json:
        print(json.dumps(report, indent=2))
    else:
        print("Registration only. Partial implementations count.")
    return int(bool(tsunami - packages or inventory - self_test))


if __name__ == "__main__":
    raise SystemExit(main())
