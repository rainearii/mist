"""Try two real installers on Windows, the older one first.

    python tools/check_windows_installer.py OLD-setup.exe NEW-setup.exe WORK

WORK is a new directory. It installs, updates and removes M*st there. The Start menu
entry and the entry in Windows' list of apps are the real ones of this user, so it
refuses to start when M*st is already installed.
"""
import hashlib
import json
from pathlib import Path
import re
import shutil
import socket
import subprocess
import sys
import time
import winreg

UNINSTALL = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Mist"
TELNET = r"Software\Classes\Mist.telnet"


def value(key, name=""):
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, key) as handle:
            return winreg.QueryValueEx(handle, name)[0]
    except FileNotFoundError:
        return None


def tree(root):
    return {p.relative_to(root).as_posix(): hashlib.sha256(p.read_bytes()).hexdigest()
            for p in root.rglob("*") if p.is_file()}


def number(setup):
    return int(re.search(r"-(\d+)-setup\.exe$", setup.name)[1])


def main():
    old, new = (Path(a).resolve(strict=True) for a in sys.argv[1:3])
    work = Path(sys.argv[3]).resolve()
    before, after = number(old), number(new)
    assert before < after
    programs = Path(subprocess.check_output(
        ["powershell", "-NoProfile", "-Command", "[Environment]::GetFolderPath('Programs')"], text=True).strip())
    link = programs / "Mist.lnk"
    assert value(UNINSTALL, "InstallLocation") is None and value(TELNET) is None and not link.exists(), \
        "M*st is already installed for this user"
    work.mkdir()
    home = work / "My Games" / "Mist"

    def setup(program):
        return subprocess.run(f'"{program}" /S /D={home}', timeout=120).returncode

    def remove():
        """Without /S's usual copy to the temporary folder, so that the exit code is the real one."""
        return subprocess.run(f'"{home}\\uninstall.exe" /S _?={home}', timeout=120).returncode

    def state():
        return json.loads((home / "active.json").read_bytes())

    try:
        assert setup(old) == 0
        assert state() == {"current": before, "previous": None, "highest": before}, state()
        assert value(UNINSTALL, "InstallLocation") == str(home)
        target = subprocess.check_output(
            ["powershell", "-NoProfile", "-Command",
             "(New-Object -ComObject WScript.Shell).CreateShortcut($args[0]).TargetPath".replace("$args[0]", f"'{link}'")],
            text=True).strip()
        assert target == str(home / "mist.exe"), target
        status = subprocess.run([home / "mist.exe", "--portable-status"], capture_output=True, text=True, timeout=30)
        assert status.returncode == 0 and f"Release {before}" in status.stdout, status
        print("ok: new install starts")

        mine = {"data/profiles/Harbour/notes.txt": b"mine", "data/connections.json": b"{}", "docs/mine.txt": b"mine",
                "versions/mine.txt": b"mine"}
        for name, content in mine.items():
            (home / name).parent.mkdir(parents=True, exist_ok=True)
            (home / name).write_bytes(content)
        updates = json.loads((home / "updates.json").read_bytes())
        (home / "updates.json").write_text(json.dumps(updates | {"automatic": False}))
        settings = (home / "updates.json").read_bytes()

        # A guide that cannot be replaced: the old build stays chosen.
        was = state()
        guide = home / "PORTABLE.md"
        guide.write_bytes(b"old guide")
        lock = subprocess.Popen(
            ["powershell", "-NoProfile", "-Command",
             f"$f=[IO.File]::Open('{guide}','Open','Read','None'); 'ready'; [Console]::In.ReadLine()"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        assert lock.stdout.readline().strip() == "ready"
        code = setup(new)
        lock.communicate("\n", timeout=20)
        assert code != 0 and state() == was, (code, state())
        print("ok: a failed update keeps the old build")

        with socket.create_server(("127.0.0.1", 0)) as server:
            game = subprocess.Popen(
                [home / f"versions/{before}/mist-client.exe", "127.0.0.1", str(server.getsockname()[1]), "--web",
                 "--no-browser", "--home", home / "data"], stdin=subprocess.PIPE, stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL, creationflags=subprocess.CREATE_NO_WINDOW)
            try:
                time.sleep(1)
                assert game.poll() is None, "the client did not stay open"
                files = tree(home / "versions")
                assert (setup(new), remove()) == (3, 3)
                assert tree(home / "versions") == files and state() == was
            finally:
                game.kill()
                game.wait()
        print("ok: an open game stops Setup and the uninstaller")

        assert setup(new) == 0
        assert state() == {"current": after, "previous": before, "highest": after}, state()
        assert (home / f"versions/{before}/mist-client.exe").is_file()
        assert (home / "updates.json").read_bytes() == settings
        for name, content in mine.items():
            assert (home / name).read_bytes() == content, name
        assert guide.read_bytes() != b"old guide"
        status = subprocess.run([home / "mist.exe", "--portable-status"], capture_output=True, text=True, timeout=30)
        assert f"Release {after}" in status.stdout, status
        print("ok: an update keeps games and settings")

        files = tree(home)
        assert setup(old) == 4 and tree(home) == files
        print("ok: an older Setup changes nothing")
        # As after --rollback: running the same Setup again chooses its build.
        (home / "active.json").write_text(f'{{"current":{before},"previous":null,"highest":{after}}}')
        assert setup(new) == 0 and state() == {"current": after, "previous": before, "highest": after}, state()
        assert setup(new) == 0 and state()["previous"] == before, state()
        print("ok: Setup repairs its own build")

        # Links that belong to another copy stay. Links of this copy go.
        for owner in (work / "other.exe", home / "mist.exe"):
            with winreg.CreateKey(winreg.HKEY_CURRENT_USER, TELNET + r"\shell\open\command") as key:
                winreg.SetValueEx(key, "", 0, winreg.REG_SZ, f'"{owner}" "%1"')
            if owner.parent != home:
                assert remove() == 0
                assert value(TELNET + r"\shell\open\command") is not None
                assert setup(new) == 0
        subprocess.run([home / "uninstall.exe", "/S"], timeout=60, check=True)  # The way Windows runs it.
        end = time.monotonic() + 60
        while (value(UNINSTALL, "InstallLocation") or (home / "uninstall.exe").exists()) and time.monotonic() < end:
            time.sleep(0.2)
        left = {name: content for name, content in tree(home).items()}
        assert left.keys() == mine.keys(), left.keys() ^ mine.keys()
        assert value(TELNET + r"\shell\open\command") is None and not link.exists()
        assert value(UNINSTALL, "InstallLocation") is None
        print("ok: removing keeps the player's files and nothing else")
    finally:
        if value(UNINSTALL, "InstallLocation") == str(home):
            link.unlink(missing_ok=True)
            winreg.DeleteKey(winreg.HKEY_CURRENT_USER, UNINSTALL)
        if (value(TELNET + r"\shell\open\command") or "").startswith(f'"{work}'):
            for tail in (r"\shell\open\command", r"\shell\open", r"\shell", ""):
                winreg.DeleteKey(winreg.HKEY_CURRENT_USER, TELNET + tail)
    shutil.rmtree(work)


if __name__ == "__main__":
    main()
