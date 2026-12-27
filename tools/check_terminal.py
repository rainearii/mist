"""Drive a Unix terminal through a real PTY and a local Telnet server."""
import os
from pathlib import Path
import pty
import re
from urllib.parse import unquote, urlsplit
import select
import signal
import socket
import subprocess
import sys
import tempfile
import termios
import time


def expect(fd, token):
    data = bytearray()
    until = time.monotonic() + 10
    while token not in data:
        if not select.select([fd], [], [], max(0, until - time.monotonic()))[0]:
            raise AssertionError((token, data))
        block = os.read(fd, 4096)
        assert block, (token, data)
        data.extend(block)
    return data


def run(binary, home, stop):
    master, slave = pty.openpty()
    original = termios.tcgetattr(slave)
    history = home / "history.json"
    args = ["--home", home]
    if stop == "keyboard":
        script = home / "guard.lua"
        script.write_text('tempAlias("^private-sample$", function() send("alias-ran", false) end)')
        args.extend(["--history", history, "--script", script])
    try:
        with socket.socket() as server:
            server.bind(("127.0.0.1", 0))
            server.listen()
            server.settimeout(10)
            app = subprocess.Popen([binary, "127.0.0.1", str(server.getsockname()[1]), *args],
                                   stdin=slave, stdout=slave, stderr=slave)
            try:
                with server.accept()[0] as peer:
                    peer.sendall(b"Landfall\r\n")
                    expect(master, b"Landfall")
                    assert not termios.tcgetattr(slave)[3] & (termios.ICANON | termios.ECHO)
                    if stop == "keyboard":
                        os.write(master, b"loK\x7fok\r")
                        expect(peer.fileno(), b"look\r\n")
                        os.write(master, "say 海!".encode() + b"\x1b[D")
                        expect(master, "海!".encode())
                        peer.sendall(b"Wind rises\r\n")
                        expect(master, b"Wind rises")
                        os.write(master, b"\x1b[3~\r")
                        expect(peer.fileno(), "say 海\r\n".encode())
                        os.write(master, b"draft\x1b[A\x1b[B\r")
                        expect(peer.fileno(), b"draft\r\n")
                        peer.sendall(b"\xff\xfb\x01Password: ")
                        assert b"[Input hidden]" in expect(master, b"Password:")
                        os.write(master, b"\x1b[Aprivate-sample\r")
                        assert b"alias-ran" not in expect(peer.fileno(), b"private-sample\r\n")
                        os.write(master, b"abandoned-secret")
                        peer.sendall(b"\xff\xfc\x01Welcome!\r\n")
                        output = expect(master, b"Welcome!")
                        assert b"private-sample" not in output and b"abandoned-secret" not in output
                        os.write(master, b"\x1b[A\r")
                        expect(peer.fileno(), b"draft\r\n")
                        assert b"private-sample" not in history.read_bytes()
                        assert b"draft" in history.read_bytes()
                        os.write(master, b"\x03")
                    elif stop == "signal":
                        app.send_signal(signal.SIGTERM)
                    if stop != "disconnect":
                        assert app.wait(timeout=10) == 0
                assert app.wait(timeout=10) == 0
                assert termios.tcgetattr(slave) == original
            finally:
                if app.poll() is None:
                    app.kill()
                    app.wait()
    finally:
        os.close(master)
        os.close(slave)


def check_refused_redial(binary, home):
    script = home / "reconnect.lua"
    script.write_text('registerAnonymousEventHandler("sysDisconnectionEvent", function() reconnect() end)\n')
    failure = b"Unable to connect"
    limit = b"Retry limit exhausted"
    idle = b"Disconnected. Type /reconnect to try again."

    def expect_idle():
        # The three real backoffs total seven seconds. Read the whole cycle
        # together so adjacent notices in one PTY read cannot get lost.
        data = bytearray()
        deadline = time.monotonic() + 30
        quiet_until = None
        while True:
            now = time.monotonic()
            assert app.poll() is None, (app.returncode, data)
            if quiet_until is not None and now >= quiet_until:
                break
            assert now < deadline, data
            if not select.select([master], [], [], 0.25)[0]:
                continue
            block = os.read(master, 4096)
            assert block, data
            data.extend(block)
            if quiet_until is None and idle in data:
                # Stay idle past the first automatic retry interval.
                quiet_until = time.monotonic() + 1.5
        assert data.count(failure) == 4, data
        assert data.count(limit) == data.count(idle) == 1, data
        assert data.rindex(failure) < data.index(limit) < data.index(idle), data
        assert b"Reconnecting in " not in data.split(idle, 1)[1], data
        assert not termios.tcgetattr(slave)[3] & (termios.ICANON | termios.ECHO)

    # Reserve the port for both cycles without ever accepting connections.
    with socket.socket() as reserved:
        reserved.bind(("127.0.0.1", 0))
        args = [binary, "127.0.0.1", str(reserved.getsockname()[1]), "--home", home, "--script", script]
        master, slave = pty.openpty()
        try:
            original = termios.tcgetattr(slave)
            app = subprocess.Popen(args, stdin=slave, stdout=slave, stderr=slave)
            try:
                expect_idle()
                os.write(master, b"/reconnect\r")
                expect_idle()
                os.write(master, b"\x03")
                assert app.wait(timeout=10) == 0
                assert termios.tcgetattr(slave) == original
            finally:
                if app.poll() is None:
                    app.kill()
                    app.wait()
        finally:
            os.close(master)
            os.close(slave)


def check_browser(binary, home, automatic):
    # Intercept the desktop opener so CI never starts a browser or leaks the token.
    output = home / "opened"
    opener = home / "xdg-open"
    opener.write_text('#!/bin/sh\nprintf "%s" "$1" > "$CAPTURE"\n')
    opener.chmod(0o700)
    env = dict(os.environ, HOME=str(home), XDG_CONFIG_HOME=str(home / ".config"),
               PATH=str(home) + os.pathsep + os.environ["PATH"], CAPTURE=str(output))
    env.pop("MUD_DESKTOP_RESIZE_KEY", None)
    master, slave = pty.openpty()
    try:
        with socket.socket() as server:
            server.bind(("127.0.0.1", 0))
            server.listen()
            server.settimeout(10)
            args = [binary, "127.0.0.1", str(server.getsockname()[1]), "--home", home, "--web"]
            if not automatic:
                args.append("--no-browser")
            app = subprocess.Popen(args, env=env, stderr=slave)
            try:
                with server.accept()[0]:
                    data = expect(master, b"Console: ")
                    _, _, url = data.partition(b"Console: ")
                    if b"\n" not in url:
                        url.extend(expect(master, b"\n"))
                    if automatic:
                        for _ in range(100):
                            if output.exists() and output.stat().st_size:
                                break
                            time.sleep(.05)
                        else:
                            raise AssertionError("Expected a private launch page")
                        console = urlsplit(url.splitlines()[0].strip().decode())
                        target = urlsplit(output.read_text())
                        assert target.scheme == "file" and not target.netloc
                        page = Path(unquote(target.path))
                        assert page.parent == home and page.stat().st_mode & 0o777 == 0o600
                        html = page.read_text()
                        assert console.fragment and console.fragment not in html + output.read_text()
                        redirect = urlsplit(re.search(r'content="0;url=([^"]+)"', html).group(1))
                        assert redirect.scheme == "http" and redirect.netloc == console.netloc
                        assert re.fullmatch(r"/launch/[0-9a-f]{64}", redirect.path)
                    else:
                        time.sleep(.5)
                        assert not output.exists()
            finally:
                app.terminate()
                app.wait(timeout=10)
    finally:
        os.close(master)
        os.close(slave)


if __name__ == "__main__":
    if sys.platform.startswith("linux"):
        for automatic in [True, False]:
            with tempfile.TemporaryDirectory() as folder:
                check_browser(Path(sys.argv[1]).resolve(), Path(folder), automatic)
        print("Interactive web launch and manual URL mode passed")
    with tempfile.TemporaryDirectory() as folder:
        check_refused_redial(Path(sys.argv[1]).resolve(), Path(folder))
    print("TTY refusal limit, manual redial and idle exit passed")
    for mode in ["keyboard", "signal", "disconnect"]:
        with tempfile.TemporaryDirectory() as folder:
            run(Path(sys.argv[1]).resolve(), Path(folder), mode)
    print("TTY editing, draft recall, hidden input and terminal restoration passed")
