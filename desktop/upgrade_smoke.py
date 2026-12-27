"""Exercise a Linux portable upgrade with real binaries and an isolated local feed."""
import filecmp
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import zipfile

import launcher_smoke

TOOL = Path(__file__).resolve().parents[1] / "tools" / "portable.py"


def run(*args, cwd=None):
    return subprocess.run(args, check=True, cwd=cwd, timeout=45, stdout=subprocess.PIPE).stdout


def check(root, previous, candidate):
    home = root / "home"
    home.mkdir()
    install = root / "Portable Client"
    signing_key = root / "key.pem"
    feed = root / "local feed"
    run("openssl", "genpkey", "-algorithm", "ED25519", "-out", signing_key)
    public = root / "public.pem"
    run("openssl", "pkey", "-in", signing_key, "-pubout", "-out", public)
    run(sys.executable, TOOL, "pack", "--output", install, "--sequence", "1",
        "--bin", previous, "--feed", feed, "--public-key", public, "--automatic")
    run(sys.executable, TOOL, "publish", "--output", feed, "--sequence", "2",
        "--bin", candidate, "--signing-key", signing_key)
    data = install / "data"
    (data / "keep.txt").write_text("original")
    current = lambda: json.loads((install / "active.json").read_bytes())["current"]
    # Release 1 stays open while the launcher installs release 2 beside it.
    launcher_smoke.check(install / "mist", home, data, lambda: current() == 2)
    assert "Release 2" in run(install / "mist", "--portable-status").decode()
    for program in ("mist-client", "mist-desktop"):
        assert filecmp.cmp(candidate / program, install / "versions" / "2" / program, shallow=False)
    assert (data / "keep.txt").read_text() == "original"

    # Verify that the terminal sees what the graphical launcher saved.
    (data / "verify.lua").write_text("""
        assert(getProfiles().Harbour.host == "127.0.0.1")
        setConfig("logInHTML", true)
        local ok, msg, name = startLogging(true)
        assert(ok and name:match("%.html$"))
        echo("<b>live & safe</b>")
        assert(startLogging(false))
        closeProfile()
    """)
    run(install / "mist", "--terminal", "127.0.0.1", "1", "--profile", "Other",
        "--script", "verify.lua", cwd=root)
    log, = (data / "profiles" / "Other" / "logs").glob("*.html")
    assert "&lt;b&gt;live &amp; safe&lt;/b&gt;" in log.read_text()
    relative_log = log.relative_to(install)

    def manage(*args):
        return json.loads(run(install / "mist", "--terminal", "--startup-packages",
                              "packages.json", *args, cwd=root))

    with zipfile.ZipFile(data / "Test.mpackage", "w") as archive:
        archive.writestr("Test.xml", "<MudletPackage/>")
    review = manage("--review", "Test.mpackage")
    manage("--pin", "Test.mpackage", review["candidate"]["sha256"], review["revision"])
    install = install.rename(root / "Moved Install")
    saved = manage()
    manifest = (install / "data" / "packages.json").read_bytes()
    assert saved["packages"][0]["path"] == "Test.mpackage"
    assert (install / "data" / "Test.mpackage").is_file()
    run(install / "mist", "--rollback")
    assert current() == 1
    assert (install / "data" / "packages.json").read_bytes() == manifest
    assert json.loads((install / "data" / "connections.json").read_bytes())[0]["name"] == "Harbour"
    assert (install / relative_log).is_file()
    assert (install / "data" / "keep.txt").read_text() == "original"


if __name__ == "__main__":
    os.environ.pop("MUD_CLIENT", None)
    previous, candidate = (Path(arg).resolve() for arg in sys.argv[1:])
    with tempfile.TemporaryDirectory() as directory:
        check(Path(directory), previous, candidate)
    print("Signed auto-update, saved profile, HTML logging, package relocation and rollback passed")
