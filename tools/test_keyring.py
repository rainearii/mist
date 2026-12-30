#!/usr/bin/env python3
"""Tests saved logins on Linux with a small keyring on a private D-Bus, never the real one.

Usage: tools/test_keyring.py CLIENT UNIT_TESTS [LAUNCHER_TESTS]
CLIENT is a mist-client. The others are the test programs of mud-client and of desktop/ that
`cargo test --no-run` prints. Needs dbus-run-session, libsecret-1, python3-dbus and python3-gi.
"""
import os
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import threading
import time

PASSWORD = "m4de-up-w\u00f6rd"
LOCKED = "The system keyring is locked."
MODES = ("open", "granted", "refused", "silent", "absent", "keeps")


def keyring(mode, *seeds):
    """The part of the Secret Service that libsecret uses. A seed is target, name and password."""
    import dbus
    import dbus.service
    from dbus.mainloop.glib import DBusGMainLoop
    from gi.repository import GLib

    DBusGMainLoop(set_as_default=True)
    secret = "org.freedesktop.Secret."
    properties = "org.freedesktop.DBus.Properties"
    root = "/org/freedesktop/secrets"
    login, asking, session = f"{root}/collection/login", f"{root}/prompt/1", f"{root}/session/1"
    none = dbus.ObjectPath("/")
    bus = dbus.SessionBus()
    items, state = {}, {"locked": mode not in ("open", "keeps"), "made": 0}

    class Known(dbus.service.Object):
        @dbus.service.method(properties, in_signature="s", out_signature="a{sv}")
        def GetAll(self, _):
            return self.known()

        @dbus.service.method(properties, in_signature="ss", out_signature="v")
        def Get(self, _, key):
            return self.known()[key]

    def common(label):
        return {"Label": label, "Locked": dbus.Boolean(state["locked"]),
                "Created": dbus.UInt64(1), "Modified": dbus.UInt64(1)}

    class Item(Known):
        def __init__(self, path, attributes, label, value):
            super().__init__(bus, path)
            self.path, self.attributes, self.label, self.value = path, attributes, label, value
            self.modified = state["made"]

        def known(self):
            return {**common(self.label), "Modified": dbus.UInt64(self.modified), "Attributes": dbus.Dictionary(self.attributes, signature="ss")}

        @dbus.service.method(secret + "Item", out_signature="o")
        def Delete(self):
            if mode == "keeps":
                raise dbus.DBusException("no", name="org.freedesktop.DBus.Error.Failed")
            self.remove_from_connection()
            del items[self.path]
            return none

    def add(attributes, label, value):
        state["made"] += 1
        path = f"{login}/{state['made']}"
        items[path] = Item(path, attributes, label, value)
        return path

    class Collection(Known):
        def known(self):
            return {**common("Login"), "Items": dbus.Array(list(items), signature="o")}

        @dbus.service.method(secret + "Collection", in_signature="a{sv}(oayays)b", out_signature="oo")
        def CreateItem(self, wanted, value, replace):
            if state["locked"]:
                raise dbus.DBusException("locked", name=secret + "Error.IsLocked")
            attributes = dict(wanted[secret + "Item.Attributes"])
            for path, item in items.items():
                if replace and item.attributes == attributes:
                    item.value = value
                    return dbus.ObjectPath(path), none
            return dbus.ObjectPath(add(attributes, str(wanted[secret + "Item.Label"]), value)), none

    class Prompt(dbus.service.Object):
        @dbus.service.method(secret + "Prompt", in_signature="s")
        def Prompt(self, _):
            if mode != "silent":
                GLib.timeout_add(50, self.answer)

        def answer(self):
            state["locked"] = mode != "granted"
            done = [] if state["locked"] else self.wanted
            self.Completed(state["locked"], dbus.Array(done, signature="o", variant_level=1))

        @dbus.service.method(secret + "Prompt")
        def Dismiss(self):
            print("dismissed", file=sys.stderr, flush=True)

        @dbus.service.signal(secret + "Prompt", signature="bv")
        def Completed(self, dismissed, result):
            pass

    class Service(Known):
        def known(self):
            return {"Collections": dbus.Array([login], signature="o")}

        @dbus.service.method(secret + "Service", in_signature="sv", out_signature="vo")
        def OpenSession(self, algorithm, _):
            if algorithm != "plain":
                raise dbus.DBusException("no", name="org.freedesktop.DBus.Error.NotSupported")
            return dbus.String("", variant_level=1), dbus.ObjectPath(session)

        @dbus.service.method(secret + "Service", in_signature="s", out_signature="o")
        def ReadAlias(self, _):
            return dbus.ObjectPath(login)

        @dbus.service.method(secret + "Service", in_signature="a{ss}", out_signature="aoao")
        def SearchItems(self, wanted):
            found = [path for path, item in items.items() if wanted.items() <= item.attributes.items()]
            found, empty = dbus.Array(found, signature="o"), dbus.Array([], signature="o")
            return (empty, found) if state["locked"] else (found, empty)

        @dbus.service.method(secret + "Service", in_signature="ao", out_signature="aoo")
        def Unlock(self, wanted):
            if not state["locked"]:
                return wanted, none
            prompt.wanted = wanted
            return dbus.Array([], signature="o"), dbus.ObjectPath(asking)

        @dbus.service.method(secret + "Service", in_signature="aoo", out_signature="a{o(oayays)}")
        def GetSecrets(self, wanted, _):
            return dbus.Dictionary({path: items[path].value for path in wanted}, signature="o(oayays)")

    keep = [Collection(bus, f"{root}/aliases/default"), Collection(bus, login), Service(bus, root)]
    prompt = Prompt(bus, asking)
    for target, name, password in zip(*[iter(seeds)] * 3):
        value = (dbus.ObjectPath(session), dbus.ByteArray(b""), dbus.ByteArray(password.encode()), "text/plain")
        add({"target": target, "name": name, "xdg:schema": "me.qeepto.mist.Login"}, target, value)
    keep.append(dbus.service.BusName("org.freedesktop.secrets", bus))
    print("ready", flush=True)
    GLib.MainLoop().run()


def read(peer, marker, limit=20):
    """What arrives until the marker."""
    peer.settimeout(limit)
    data = b""
    while marker not in data:
        got = peer.recv(4096)
        if not got:
            break
        data += got
    return data


def game(listener, seen):
    """Asks for a name and a hidden password, as a game does."""
    peer = listener.accept()[0]
    with peer:
        if "proxy" in seen:
            assert read(peer, b"\x05")[:1] == b"\x05"
            peer.sendall(b"\x05\x02")
            seen["proxy"] = peer.recv(600)
            peer.sendall(b"\x01\x00")
            peer.recv(600)
            peer.sendall(b"\x05\x00\x00\x01\x00\x00\x00\x00\x00\x00")
        peer.sendall(b"Welcome.\r\nName? ")
        try:
            seen["name"] = read(peer, b"\r\n", 6)
            peer.sendall(b"Password: \xff\xfb\x01")
            data = read(peer, b"\r\n", 6)
            seen["password"] = data
            peer.sendall(b"\xff\xfc\x01\r\nYou are in the harbour.\r\n")
        except TimeoutError:
            pass
        seen["ready"].set()
        seen["done"].wait(20)
        try:
            peer.settimeout(0.3)
            seen["after"] = peer.recv(4096)
        except OSError:
            pass


def play(client, mode, proxied=False):
    """One real client in a keyring mode. Returns what the game saw and what the client wrote."""
    seen = {"ready": threading.Event(), "done": threading.Event()}
    if proxied:
        seen["proxy"] = b""
    with socket.create_server(("127.0.0.1", 0)) as listener, tempfile.TemporaryDirectory() as home:
        port = listener.getsockname()[1]
        thread = threading.Thread(target=game, args=(listener, seen), daemon=True)
        thread.start()
        address = f"127.0.0.1:{port}"
        target = f"Mist game login: default | telnet://{address}"
        proxy = f"Mist proxy login: default | socks5://{address}"
        seeds = [target, "hero", PASSWORD, target + "0", "other", "not this one", proxy, "gate", PASSWORD]
        args = [client, "127.0.0.1", str(port), "--web", "--no-browser", "--home", home, "--saved-login",
                "--history", f"{home}/history", "--record", f"{home}/recording", "--script", f"{home}/look.lua"]
        # A script can open files, but not the memory with the password.
        Path(home, "look.lua").write_text(
            f'local log = io.open("{home}/looked", "w") for _, name in ipairs {{"mem", "status"}} do '
            'local file = io.open("/proc/self/" .. name, "r+b") or io.open("/proc/self/" .. name, "rb") '
            'log:write(name, file and " open " or " shut ") end log:close()')
        if proxied:
            args += ["--proxy", f"socks5://{address}", "--proxy-login"]
        service = None
        if mode != "absent":
            service = subprocess.Popen([sys.executable, __file__, "--keyring", mode, *seeds],
                                       stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
            assert service.stdout.readline() == "ready\n"
        running = subprocess.Popen(args, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        try:
            end = time.monotonic() + 25
            while running.poll() is None and not seen["ready"].wait(0.1) and time.monotonic() < end:
                pass
            time.sleep(0.5)
            secret = PASSWORD.encode()
            if running.poll() is None:
                assert Path(home, "looked").read_text() == "mem shut status open "
                assert secret not in Path(f"/proc/{running.pid}/cmdline").read_bytes(), "password in cmdline"
                try:
                    environ = Path(f"/proc/{running.pid}/environ").read_bytes()
                except PermissionError:
                    environ = b""  # The client hides it.
                assert secret not in environ, "password in environ"
            seen["done"].set()
            thread.join(5)
        finally:
            running.terminate()
            output = running.communicate()[0]
            if service:
                service.kill()
                service.wait()
        assert secret not in output, "password in the output"
        kept = [path for path in Path(home).rglob("*") if path.is_file()]
        for path in kept:
            assert secret not in path.read_bytes(), f"password in {path}"
        if "password" in seen:
            assert any(b"harbour" in path.read_bytes() for path in kept), f"nothing was recorded: {kept}"
        return seen, output.decode(errors="replace")


def inside(client, unit, launcher, mode):
    secret = PASSWORD.encode()
    if mode in ("open", "granted"):
        for proxied in (False, True):
            seen, output = play(client, mode, proxied)
            assert seen.get("name", b"").endswith(b"hero\r\n"), (seen, output)
            assert seen["password"].endswith(secret + b"\r\n") and seen["password"].count(secret) == 1, seen
            assert secret not in seen["name"] and secret not in seen.get("after", b"")
            if proxied:
                assert seen["proxy"] == b"\x01\x04gate" + bytes([len(secret)]) + secret, seen
    elif mode in ("refused", "absent"):
        seen, output = play(client, mode)
        assert "name" not in seen, "a login was typed without a password"
        seen, output = play(client, mode, True) if mode == "refused" else (seen, output)
        reason = LOCKED if mode == "refused" else "No system keyring is running"
        if mode == "refused":
            assert "The saved proxy password could not be read. " + reason in output, output

    def run(program, test):
        subprocess.run([program, "--ignored", "--exact", "--test-threads=1", test], check=True)

    tests = {
        "open": [(unit, "saved_login::tests::the_store_keeps_replaces_and_forgets_a_login"),
                 (launcher, "launcher::sign_in::tests::the_store_moves_and_removes_a_login_with_its_profile"),
                 (launcher, "launcher::proxy::tests::the_store_moves_and_removes_a_proxy_login_with_its_profile")],
        "refused": [(unit, "saved_login::store::tests::a_refused_question_means_locked")],
        "silent": [(unit, "saved_login::store::tests::a_silent_keyring_is_given_up")],
        "absent": [(unit, "saved_login::store::tests::no_keyring_is_said"),
                   (launcher, "launcher::sign_in::tests::a_computer_without_a_keyring_still_changes_profiles")],
        "keeps": [(unit, "saved_login::store::tests::a_login_the_keyring_keeps_is_not_used")],
        "granted": [],
    }[mode]
    service = None
    if tests and mode != "absent":
        seeds = [] if mode == "open" else ["mist test", "hero", PASSWORD]
        service = subprocess.Popen([sys.executable, __file__, "--keyring", mode, *seeds],
                                   stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        assert service.stdout.readline() == "ready\n"
    try:
        for program, test in tests:
            if program:
                run(program, test)
    finally:
        if service:
            service.kill()
            errors = service.communicate()[1]
    if mode == "silent":
        assert "dismissed" in errors, "the question stayed on the screen"


def main():
    if sys.argv[1:2] == ["--keyring"]:
        return keyring(*sys.argv[2:])
    if sys.argv[1:2] == ["--inside"]:
        client, unit, launcher, mode = sys.argv[2:]
        return inside(client, unit, launcher, mode)
    if len(sys.argv) not in (3, 4):
        sys.exit(__doc__)
    programs = [os.path.abspath(path) for path in sys.argv[1:]] + [""] * (4 - len(sys.argv))
    # Each mode has its own bus, so they run side by side.
    clean = {key: value for key, value in os.environ.items() if not key.startswith("DBUS_")}
    running = {mode: subprocess.Popen(["dbus-run-session", "--", sys.executable, os.path.abspath(__file__),
                                       "--inside", *programs, mode], env=clean, stdout=subprocess.PIPE,
                                      stderr=subprocess.STDOUT, text=True) for mode in MODES}
    failed = 0
    for mode, process in running.items():
        output = process.communicate(timeout=120)[0]
        print(f"{mode}: {'ok' if process.returncode == 0 else 'FAILED'}")
        if process.returncode:
            failed += 1
            print(output[-3000:])
    sys.exit(1 if failed else 0)


main()
