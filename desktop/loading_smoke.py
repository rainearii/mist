"""The game window opens before the client is ready, then becomes the console.

A stand-in client reports its address only when told to, so the order is
certain. Requires Xvfb and xdotool. Pass the path to mist-desktop.
"""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import time

import virtual_screen

CLIENT = """#!/bin/sh
echo $$ > "$STAGE/pid"
if [ -n "$SIGN_IN" ]; then
  echo "MudReady: $(printf '%064d' 0)" >&2
  while [ ! -e "$STAGE/signed" ]; do sleep .05; done
  echo "MudReady: $MUD_DESKTOP_RESIZE_KEY" >&2
fi
while [ ! -e "$STAGE/go" ]; do sleep .05; done
[ -n "$FAIL" ] && exit 7
echo "Console: http://127.0.0.1:$PORT/#$TOKEN" >&2
while [ ! -e "$STAGE/end" ]; do sleep .05; done
exit 5
"""
# Going back, another page and a refresh without the key may not replace a
# running game. The page's own reload, with the key, may.
PAGE = b"""<!doctype html><title>console</title><script>
const hash = location.hash;
if (sessionStorage.again) fetch("/again" + hash.slice(1, 3));
else {
  fetch("/token" + hash.slice(1, 3));
  history.replaceState(null, "", "/");
  setTimeout(() => history.back(), 500);
  setTimeout(() => { location.href = "/other"; }, 1000);
  setTimeout(() => { sessionStorage.again = 1; location.reload(); }, 1500);
  setTimeout(() => fetch("/still"), 2500);
  setTimeout(() => { history.replaceState(null, "", "/" + hash); location.reload(); }, 3000);
}
</script>"""


def visible():
    found = subprocess.run(["xdotool", "search", "--onlyvisible", "--name", "^M[*]st$"],
                           capture_output=True, text=True).stdout.split()
    return found[-1] if found else None


def wait_for(check, what, seconds=20):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if value := check():
            return value
        time.sleep(.05)
    raise AssertionError(f"timed out: {what}")


class Session:
    def __init__(self, binary, home, *args, fail=False, sign_in=False):
        self.stage, self.seen = home, []
        seen = self.seen

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self):
                seen.append(self.path)
                self.send_response(200)
                self.send_header("Content-Type", "text/html")
                self.end_headers()
                self.wfile.write(PAGE)

            def do_POST(self):
                body = self.rfile.read(int(self.headers["Content-Length"]))
                seen.append((self.path, self.headers["Authorization"], self.headers["Host"],
                             self.headers["Content-Type"], body))
                self.send_response(204)
                self.end_headers()

            def log_message(self, *_):
                pass

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        client = home / "client"
        client.write_text(CLIENT)
        client.chmod(0o700)
        self.app = subprocess.Popen([binary, "game.invalid", "4000", *args], env={
            **os.environ, "HOME": str(home), "MUD_CLIENT": str(client), "STAGE": str(home),
            "PORT": str(self.server.server_port), "TOKEN": "ab" * 32,
            "FAIL": "1" if fail else "", "SIGN_IN": "1" if sign_in else "", "MESA_SHADER_CACHE_DISABLE": "true"})

    def __enter__(self):
        self.pid = int(wait_for(lambda: (self.stage / "pid").exists()
                                and (self.stage / "pid").read_text(), "client started"))
        return self

    def __exit__(self, *_):
        if self.app.poll() is None:
            self.app.kill()
        self.app.wait()
        (self.stage / "go").touch()
        (self.stage / "end").touch()
        self.server.shutdown()

    def go(self, name="go"):
        (self.stage / name).touch()


def run(name, check, *args, **options):
    with tempfile.TemporaryDirectory() as home, Session(BINARY, Path(home), *args, **options) as s:
        check(s)
    wait_for(lambda: not visible(), "window closed")
    print(name)


def opens_early(s):
    wait_for(visible, "window before the client is ready")
    assert not s.seen
    s.go()
    wait_for(lambda: "/still" in s.seen, "console kept")
    assert "/other" not in s.seen, "left the console page"
    assert "/tokenab" in s.seen
    assert "/again" not in s.seen, "a refresh lost the console's key"
    wait_for(lambda: "/againab" in s.seen, "the page's own reload")
    s.go("end")
    assert s.app.wait(timeout=15) == 5


def failure_code(s):
    wait_for(visible, "window before the client fails")
    s.go()
    assert s.app.wait(timeout=15) == 7


def close_stops_client(s):
    time.sleep(1)
    close()
    s.app.wait(timeout=15)
    assert not s.seen
    wait_for(lambda: not alive(s), "client stopped", 5)


def alive(s):
    return Path(f"/proc/{s.pid}").exists()


def close():
    window = wait_for(visible, "window to close")
    subprocess.run(["/usr/bin/python3", "-c", CLOSE, window], check=True)


def asked_to_quit(s):
    s.go()
    wait_for(lambda: "/still" in s.seen, "console page")
    close()
    port = s.server.server_port
    request = ("/input", "Bearer " + "ab" * 32, f"127.0.0.1:{port}",
               "application/json", b'{"type":"quit"}')
    wait_for(lambda: request in s.seen, "quit request")
    time.sleep(1)
    assert alive(s), "client had no time to save"


def quits_after_saving(s):
    asked_to_quit(s)
    s.go("end")
    s.app.wait(timeout=2)
    assert not alive(s)


def stuck_client_is_stopped(s):
    asked_to_quit(s)
    s.app.wait(timeout=10)
    wait_for(lambda: not alive(s), "client stopped", 5)


def opens_after_sign_in(s):
    time.sleep(4)
    assert not visible(), "window opened for another session's key"
    s.go("signed")
    wait_for(visible, "loading window after sign-in")
    assert not s.seen, "the console was not ready yet"
    s.go()
    wait_for(lambda: "/still" in s.seen, "console kept")


def waits_for_prompts(s):
    time.sleep(4)
    assert not visible(), "window covers the sign-in questions"
    s.go()
    wait_for(visible, "window after sign-in")
    wait_for(lambda: "/" in s.seen, "console page")


# What a title bar's close button sends. There is no window manager here.
CLOSE = """
import ctypes, sys
x = ctypes.CDLL("libX11.so.6")
x.XOpenDisplay.restype = ctypes.c_void_p
x.XInternAtom.restype = ctypes.c_ulong
x.XInternAtom.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_int]
d = x.XOpenDisplay(None)
class Message(ctypes.Structure):
    _fields_ = [("type", ctypes.c_int), ("serial", ctypes.c_ulong), ("sent", ctypes.c_int),
                ("display", ctypes.c_void_p), ("window", ctypes.c_ulong), ("kind", ctypes.c_ulong),
                ("format", ctypes.c_int), ("data", ctypes.c_long * 5), ("pad", ctypes.c_long * 24)]
m = Message(type=33, window=int(sys.argv[1]), kind=x.XInternAtom(d, b"WM_PROTOCOLS", 0), format=32)
m.data[0] = x.XInternAtom(d, b"WM_DELETE_WINDOW", 0)
x.XSendEvent.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_int, ctypes.c_long, ctypes.c_void_p]
assert x.XSendEvent(d, m.window, 0, 0, ctypes.byref(m))
x.XCloseDisplay.argtypes = [ctypes.c_void_p]
x.XCloseDisplay(d)
"""

if __name__ == "__main__":
    BINARY = str(Path(sys.argv[1]).resolve())
    run("The window opened first and then kept the console", opens_early)
    run("A client that fails to start closes the window with its exit code", failure_code, fail=True)
    run("Closing the loading window stops the client", close_stops_client)
    run("SSH and passkey questions are not covered", waits_for_prompts, "--ssh", "pilot")
    run("The SSH window opens after sign-in, before the client is ready", opens_after_sign_in,
        "--ssh", "pilot", sign_in=True)
    run("Closing the game window lets the client save", quits_after_saving)
    run("A client that ignores the request is stopped", stuck_client_is_stopped)
