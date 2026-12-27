"""Exercise a trusted mist-client.exe with an isolated Win32 console and a loopback MUD."""
import ctypes as c
from ctypes import wintypes as w
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import time
import traceback


class Key(c.Structure):
    _fields_ = [("down", w.BOOL), ("repeat", w.WORD), ("vk", w.WORD),
                ("scan", w.WORD), ("unit", w.WORD), ("flags", w.DWORD)]


class Record(c.Structure):
    _fields_ = [("event", w.WORD), ("key", Key)]


class Coord(c.Structure):
    _fields_ = [("x", w.SHORT), ("y", w.SHORT)]


class Screen(c.Structure):
    _fields_ = [("size", Coord), ("cursor", Coord), ("attributes", w.WORD),
                ("window", w.SHORT * 4), ("maximum", Coord)]


def checked(ok):
    if not ok:
        raise c.WinError(c.get_last_error())


def run(binary, home):
    api = c.WinDLL("kernel32", use_last_error=True)
    api.GetStdHandle.restype = w.HANDLE
    processes = (w.DWORD * 2)()
    if api.GetConsoleProcessList(processes, 2) != 1:
        raise RuntimeError("This test must start in a private console")
    stdin = w.HANDLE(api.GetStdHandle(-10))
    stdout = w.HANDLE(api.GetStdHandle(-11))

    def mode(handle):
        value = w.DWORD()
        checked(api.GetConsoleMode(handle, c.byref(value)))
        return value.value

    def enter(*parts):
        records = []
        for part in parts:
            if isinstance(part, int):
                records.append(Record(1, Key(1, 1, part, 0, 0, 0)))
            else:
                raw = part.encode("utf-16-le")
                for offset in range(0, len(raw), 2):
                    unit = int.from_bytes(raw[offset:offset+2], "little")
                    records.append(Record(1, Key(1, 1, 0, 0, unit, 0)))
        count = w.DWORD()
        batch = (Record * len(records))(*records)
        checked(api.WriteConsoleInputW(stdin, batch, len(batch), c.byref(count)))
        assert count.value == len(records)

    def screen_contains(needle):
        deadline = time.monotonic() + 10
        while time.monotonic() < deadline:
            info = Screen()
            checked(api.GetConsoleScreenBufferInfo(stdout, c.byref(info)))
            first = max(0, info.cursor.y - 40)
            length = info.size.x * (info.cursor.y - first + 1)
            buf = c.create_unicode_buffer(length)
            count = w.DWORD()
            checked(api.ReadConsoleOutputCharacterW(stdout, buf, length, Coord(0, first), c.byref(count)))
            text = buf[:count.value]
            if needle in text:
                return text
            time.sleep(.03)
        raise TimeoutError(needle)

    original = mode(stdin), mode(stdout)
    history = home / "history.json"
    with socket.socket() as server:
        server.bind(("127.0.0.1", 0))
        server.listen()
        server.settimeout(10)
        app = subprocess.Popen([binary, "127.0.0.1", str(server.getsockname()[1]),
                                "--home", home, "--history", history])
        try:
            with server.accept()[0] as peer:
                peer.settimeout(10)

                def received(expected):
                    data = bytearray()
                    while not data.endswith(expected.encode() + b"\r\n"):
                        part = peer.recv(1024)
                        assert part and len(data) < 4096, data
                        data.extend(part)

                peer.sendall(b"Landfall\r\n")
                screen_contains("Landfall")
                assert mode(stdin) & 7 == 0 and mode(stdout) & 4
                enter("look!大", "\b", 0x25, 0x2e, "\r")
                received("look")
                enter("say 海😀", 0x26, 0x28, "\r")
                received("say 海😀")
                peer.sendall(b"\xff\xfb\x01Password: ")
                screen_contains("[Input hidden]")
                enter(0x26, "private-sample\r")
                received("private-sample")
                peer.sendall(b"\xff\xfc\x01Welcome!\r\n")
                assert "private-sample" not in screen_contains("Welcome!")
                enter(0x26, "\r")
                received("say 海😀")
                enter("\x03")
                assert app.wait(timeout=10) == 0
            assert (mode(stdin), mode(stdout)) == original
            assert b"private-sample" not in history.read_bytes()
            assert b"look" in history.read_bytes()
        finally:
            if app.poll() is None:
                app.kill()
                app.wait()


if __name__ == "__main__":
    worker = len(sys.argv) == 3 and sys.argv[2] == "--private-console" and sys.flags.isolated
    if sys.platform != "win32" or (not worker and len(sys.argv) != 2):
        raise SystemExit("Run on Windows with one argument, the path to mist-client.exe")
    if worker:
        # The parent explicitly creates a new console for this interpreter.
        try:
            run(Path(sys.argv[1]), Path.cwd())
        except BaseException:
            Path("failure.txt").write_text(traceback.format_exc(), encoding="utf-8")
            raise
    else:
        with tempfile.TemporaryDirectory() as temp:
            result = subprocess.run([sys.executable, "-I", Path(__file__).resolve(), Path(sys.argv[1]).resolve(),
                                     "--private-console"],
                                    creationflags=subprocess.CREATE_NEW_CONSOLE, cwd=temp, timeout=90)
            if result.returncode:
                report = Path(temp) / "failure.txt"
                if report.exists():
                    print(report.read_text(encoding="utf-8"), file=sys.stderr)
                result.check_returncode()
        print("Windows editing, Unicode input, draft recall, hidden input and mode restoration passed")
