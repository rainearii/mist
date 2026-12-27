"""Check a trusted native build in a disposable portable installation."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import socket
import subprocess
import sys
import tempfile

from portable import executable


def test_session(root):
    bootstrap = root / executable("mist")
    terminal = [bootstrap, "--terminal"]
    data = root / "data"
    module = Path(__file__).resolve().parents[1] / "examples" / "arithmetic.xml"
    (data / module.name).write_bytes(module.read_bytes())
    rules = ["--edit-automation", "test rules.json"]
    snapshot = json.loads(subprocess.check_output(terminal + rules, timeout=15))
    assert snapshot["revision"] == "new"
    document = snapshot["data"]
    document["aliases"].append(dict(name="Survey", data="^survey$", enabled=True,
                                    source='send("look",false)', parent=None))
    document["triggers"].append(dict(name="Arrival", data=[{"exact": "Landfall at Dawn"}],
                                      enabled=True, parent=None, source="""
        assert(doMath("2 * (3 + 4)") == 14)
        assert(mssp.NAME == 'Harbour' and msspValues.PORT[2] == '5000')
        local log = db:create("Voyage9", {arrivals={port=""}})
        assert(db:add(log.arrivals, {port=mssp.NAME}))
        echo("Stored arrivals: "..#db:fetch(log.arrivals).."\\n")
        echo('Arrival confirmed\\n')
        expandAlias('survey',false)
    """))
    subprocess.run(terminal + rules + ["--save", "new"], input=json.dumps(document).encode(),
                   check=True, timeout=15, stdout=subprocess.PIPE)
    with socket.socket() as server:
        server.bind(("127.0.0.1", 0))
        server.listen()
        server.settimeout(15)
        args = ["--profile", "Voyage", "--automation", "test rules.json", "--module-list", "modules.json"]
        live = terminal + ["127.0.0.1", str(server.getsockname()[1]), "--record", "watch.dat",
                           "--log", "html", "--module", module.name, *args]
        with subprocess.Popen(live, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as process:
            try:
                with server.accept()[0] as peer:
                    peer.settimeout(10)
                    peer.sendall(b"\xff\xfb\x46\xff\xfa\x46\x01NAME\x02Harbour\x01PORT\x024000\x025000\xff\xf0"
                                 b"\xff\xfb\x5b\x1b[1z<!EN port 'Dawn'><!EL highlight '<B>'>"
                                 b"<highlight>Landfall at &port;</highlight>\r\n")
                    received = bytearray()
                    while b"look\r\n" not in received:
                        chunk = peer.recv(4096)
                        if not chunk or len(received) > 65536:
                            raise AssertionError("missing alias dispatch")
                        received.extend(chunk)
                    assert b"\xff\xfd\x46" in received and b"\xff\xfd\x5b" in received
                output, _ = process.communicate(timeout=15)
                assert process.returncode == 0 and b"Arrival confirmed" in output
                assert b"Stored arrivals: 1" in output
            finally:
                if process.poll() is None:
                    process.kill()
    log, = (data / "profiles" / "Voyage" / "logs").glob("*.html")
    assert "Arrival confirmed" in log.read_text(encoding="utf-8")
    assert (data / "watch.dat").stat().st_size > 0
    moved = root.rename(root.with_name("Moved client"))
    replay = [moved / executable("mist"), "--terminal", "--replay", "watch.dat", "--speed", "32", *args]
    result = subprocess.check_output(replay, timeout=20)
    assert b"Arrival confirmed" in result and b"Stored arrivals: 2" in result
    verify = [moved / executable("mist"), "--terminal", "--module-list", "modules.json",
              "--verify-modules"]
    assert b"Verified 1 modules" in subprocess.check_output(verify, timeout=15)
    (moved / "data" / module.name).write_bytes(module.read_bytes() + b" ")
    changed = subprocess.run(replay, capture_output=True, timeout=20)
    assert changed.returncode and b"SHA-256 changed" in changed.stderr
    assert b"Arrival confirmed" not in changed.stdout
    check_startup(moved)


def check_startup(root):
    # Load through the portable bootstrap so path expansion and forwarding of
    # launcher review metadata are exercised together with the Lua driver.
    xml = root / "data" / "Harbour.xml"
    xml.write_bytes(b"""<MudletPackage><ScriptPackage><Script isActive="yes">
        <name>Check port</name><script>
          registerAnonymousEventHandler("sysLoadEvent", function() portReady = true end)
        </script></Script></ScriptPackage></MudletPackage>""")
    packages = [root / executable("mist"), "--terminal", "--startup-packages", "list.json"]
    review = json.loads(subprocess.check_output(packages + ["--review", xml.name], timeout=15))
    assert review["candidate"]["xml"] == ["Scripts \u00b7 Check port"]
    subprocess.check_output(packages + ["--pin", xml.name, review["candidate"]["sha256"],
                                        review["revision"]], timeout=15)
    entry = root / "data" / "reviewed.lua"
    entry.write_bytes(b"""
        assert(getMudletVersion("string") == "5.1.0-compat-mud-client")
        local log = db:create("Voyage9", {arrivals={port=""}})
        assert(#db:fetch(log.arrivals) == 2)
        registerAnonymousEventHandler("sysLoadEvent", function(_, fresh)
            assert(fresh)
            loadVars()
            visits = (visits or 0) + 1
            remember("visits")
        end)
        registerAnonymousEventHandler("sysExitEvent", function()
            assert(portReady)
            assert(saveVars())
            local journal = assert(io.open(getMudletHomeDir().."/visits.txt", "a"))
            journal:write(f"visit {visits}!")
            journal:close()
        end)
        print("verified journal")
        closeProfile()
    """)
    env = dict(os.environ, MUD_SCRIPT_REVISION=hashlib.sha256(entry.read_bytes()).hexdigest())
    env.pop("MUD_CLIENT_LUA_COMPAT", None)
    command = [root / executable("mist"), "--terminal", "127.0.0.1", "1",
               "--profile", "Voyage", "--package-list", "list.json", "--script", entry.name]
    first = subprocess.run(command, env=env, capture_output=True, timeout=15, check=True)
    assert b"verified journal" in first.stdout
    subprocess.run(command, env=env, capture_output=True, timeout=15, check=True)
    journal, = (root / "data").rglob("visits.txt")
    assert journal.read_text() == "visit 1!visit 2!"
    original = xml.read_bytes()
    xml.write_bytes(original.replace(b"portReady = true", b"portReady = false"))
    rejected = subprocess.run(command, env=env, capture_output=True, timeout=15)
    assert rejected.returncode and b"verified journal" not in rejected.stdout
    xml.write_bytes(original)
    entry.write_bytes(b'print("changed entry ran"); closeProfile()')
    changed = subprocess.run(command, env=env, capture_output=True, timeout=15)
    assert changed.returncode and b"script changed after review" in changed.stderr
    assert b"changed entry ran" not in changed.stdout


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", type=Path, required=True, help="directory containing the three trusted programs")
    options = parser.parse_args()
    os.environ.pop("MUD_CLIENT", None)
    with tempfile.TemporaryDirectory() as tmp:
        install = Path(tmp) / "Fresh client"
        subprocess.run([sys.executable, Path(__file__).with_name("portable.py"), "pack", "--bin", options.bin,
                        "--output", install, "--sequence", "1"], check=True, timeout=60)
        test_session(install)
    print("Portable automation, MSSP, MXP, alias dispatch, HTML logging, SQLite relocation, module relocation and digest checks, replay, XML and script review, and saved variables passed")
