"""Test offline CLI package review, pinning and startup with the native game client."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import zipfile


def check(binary, home, xml=False):
    archive = home / ("Sailor.xml" if xml else "Test Pack.mpackage")
    manifest = home / "startup.json"
    if xml:
        archive.write_text("""<!DOCTYPE MudletPackage><MudletPackage>
        <HostPackage><Host><password>excluded</password></Host></HostPackage>
        <ScriptPackage><Script><name>Boot</name><script>reviewed = 1</script></Script></ScriptPackage>
        <AliasPackage><Alias><name>Survey</name><regex>^survey$</regex><script>reviewed = reviewed + 1</script>
        </Alias></AliasPackage></MudletPackage>""")
    else:
        with zipfile.ZipFile(archive, "w") as bundle:
            bundle.writestr("Test.xml", """<MudletPackage><ScriptPackage><Script><name>boot</name>
                <script>error("No Lua during review")</script></Script></ScriptPackage></MudletPackage>""")
    client = Path(os.environ.get("MUD_CLIENT", binary.with_name("mist-client"))).resolve()
    manage = [client, "--startup-packages", manifest]
    view = json.loads(subprocess.check_output([*manage, "--review", archive], timeout=10))
    assert not manifest.exists()
    subprocess.check_output([*manage, "--pin", archive, view["candidate"]["sha256"], view["revision"]], timeout=10)
    entry, = json.loads(manifest.read_text())["packages"]
    assert entry["name"] == ("Sailor" if xml else "Test") and entry["path"] == str(archive)
    assert entry["sha256"] == hashlib.sha256(archive.read_bytes()).hexdigest()
    if xml:
        assert "excluded" not in manifest.read_text()
        script = home / "check.lua"
        script.write_text("""
            assert(reviewed == 1)
            expandAlias("survey", false)
            assert(reviewed == 2)
            print("verified import")
            closeProfile()
        """)
        command = [client, "127.0.0.1", "1", "--home", home, "--package-list", manifest, "--script", script]
        result = subprocess.run(command, capture_output=True, timeout=10)
        assert result.returncode == 0 and b"verified import" in result.stdout, result
        archive.write_text("<MudletPackage/>")
        changed = subprocess.run(command, capture_output=True, timeout=10)
        assert changed.returncode != 0 and b"SHA-256 changed" in changed.stderr, changed


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        check(Path(sys.argv[1]).resolve(), Path(directory))
    with tempfile.TemporaryDirectory() as directory:
        check(Path(sys.argv[1]).resolve(), Path(directory), xml=True)
    print("Native archive and XML review, script startup, alias dispatch and changed file refusal passed")
