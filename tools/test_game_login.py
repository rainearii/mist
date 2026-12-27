#!/usr/bin/env python3
"""Log a test character in to a local game over Telnet and TLS, and check its GMCP.

Usage: MIST_GAME_USER=name MIST_GAME_PASSWORD=... python3 tools/test_game_login.py BINARY PORT [GameLogin.test_x]

The game must listen on 127.0.0.1 and prompt for account, password and character.
Each test plays that character, so use a test character and one test at a time
per character. TLS runs through a local proxy with a throwaway CA.
The password reaches the client only through its terminal.
"""
import json
import os
import pathlib
import pty
import re
import select
import socket
import ssl
import subprocess
import sys
import tempfile
import threading
import time
import unittest

HOST = "127.0.0.1"
SCRIPT = r"""
local seen = {}
registerAnonymousEventHandler("*", function(event)
  if not tostring(event):find("^gmcp%.") then return end
  seen[event] = (seen[event] or 0) + 1
  local file = assert(io.open(getMudletHomeDir().."/gmcp.json", "w"))
  file:write(yajl.to_string({events = seen, data = gmcp}))
  file:close()
end)
"""


class GameLogin(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix="mist-game-")
        self.addCleanup(self.temp.cleanup)
        self.home = pathlib.Path(self.temp.name)
        (self.home / "init.lua").write_text(SCRIPT)
        (self.home / "profile").mkdir()

    def redact(self, text):
        return text.replace(PASSWORD, "<password>")

    def play(self, port, *options, login=True):
        """Return the exit code and everything the terminal showed."""
        argv = [BINARY, "localhost" if "--tls" in options else HOST, str(port), "--home", "profile",
                "--script", "init.lua", *options]
        env = dict(HOME=str(self.home), PATH="/usr/bin:/bin", TERM="dumb", LANG="C.UTF-8")
        fd, terminal = pty.openpty()
        child = subprocess.Popen(argv, cwd=self.home, env=env, stdin=terminal, stdout=terminal, stderr=terminal,
                                 start_new_session=True)
        os.close(terminal)
        # Each step waits for new text, then types a line.
        steps = [(rb"Account Name", USER), (rb"assword", PASSWORD), (rb"Select|haracter", USER),
                 (None, "score"), (None, "look"), (None, "quit")] if login else \
                [(rb"press Enter to stop", "")]
        output, mark, quiet = b"", 0, time.monotonic()
        deadline = time.monotonic() + 45
        try:
            while time.monotonic() < deadline:
                if select.select([fd], [], [], 0.1)[0]:
                    try:
                        chunk = os.read(fd, 65536)
                    except OSError:
                        break
                    if not chunk:
                        break
                    output += chunk
                    quiet = time.monotonic()
                if steps:
                    prompt, line = steps[0]
                    idle = time.monotonic() - quiet
                    if (re.search(prompt, output[mark:]) and idle > 0.3) if prompt else idle > 1.5:
                        mark = len(output)
                        os.write(fd, line.encode() + b"\n")
                        quiet = time.monotonic()
                        steps.pop(0)
                elif b"Type /reconnect" in output[mark:]:
                    os.write(fd, b"\x04")
                    mark = len(output)
            else:
                self.fail("client timed out: " + self.redact(output.decode(errors="replace"))[-3000:])
            code = child.wait(10)
        finally:
            child.kill()
            child.wait()
            os.close(fd)
        return code, output.decode(errors="replace")

    def check_session(self, port, *options):
        code, output = self.play(port, *options)
        shown = self.redact(output)
        self.assertEqual(code, 0, shown[-3000:])
        # assertNotIn would print the password.
        self.assertFalse(PASSWORD in output, "the terminal showed the password")
        self.assertRegex(shown, r"(?i)level")
        found = list(self.home.rglob("gmcp.json"))
        self.assertEqual(len(found), 1, "no GMCP arrived\n" + shown[-3000:])
        received = json.loads(found[0].read_text())
        print(f"\n{self._testMethodName}: " + ", ".join(f"{k} x{v}" for k, v in sorted(received["events"].items())))
        for event in EVENTS:
            self.assertIn(event, received["events"])
            value = received["data"]
            for key in event.split(".")[1:]:
                value = value[key]
            self.assertTrue(value, event)

    def certificate(self):
        """A CA and a certificate for localhost signed by it."""
        def openssl(*args):
            subprocess.run(["openssl", *args], cwd=self.home, check=True, capture_output=True)
        curve = ["-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes"]
        openssl("req", "-x509", *curve, "-keyout", "ca.key", "-out", "ca.pem", "-days", "2", "-subj", "/CN=Mist test CA")
        openssl("req", *curve, "-keyout", "game.key", "-out", "game.csr", "-subj", "/CN=localhost")
        (self.home / "san").write_text("subjectAltName=DNS:localhost\nbasicConstraints=CA:FALSE\n")
        openssl("x509", "-req", "-in", "game.csr", "-CA", "ca.pem", "-CAkey", "ca.key", "-CAcreateserial",
                "-out", "game.pem", "-days", "2", "-extfile", "san")

    def tls_proxy(self):
        self.certificate()
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        context.load_cert_chain(self.home / "game.pem", self.home / "game.key")
        listener = socket.create_server((HOST, 0))
        self.addCleanup(listener.close)
        self.decrypted = 0

        def serve():
            while True:
                try:
                    raw, _ = listener.accept()
                except OSError:
                    return
                raw.settimeout(10)
                try:
                    client = context.wrap_socket(raw, server_side=True)
                except (OSError, ssl.SSLError):
                    raw.close()
                    continue
                with client, socket.create_connection((HOST, PORT)) as game:
                    client.settimeout(0.05)
                    game.settimeout(0.05)
                    while True:
                        try:
                            for source, target in ((client, game), (game, client)):
                                try:
                                    data = source.recv(65536)
                                except (TimeoutError, ssl.SSLWantReadError):
                                    continue
                                if not data:
                                    raise EOFError
                                if source is client:
                                    self.decrypted += len(data)
                                target.sendall(data)
                        except (EOFError, OSError):
                            break
                    # Close TLS properly, or the client rightly reports a cut connection.
                    try:
                        client.settimeout(5)
                        client.unwrap()
                    except (OSError, ssl.SSLError):
                        pass

        threading.Thread(target=serve, daemon=True).start()
        return listener.getsockname()[1]

    def test_telnet(self):
        self.check_session(PORT)

    def test_tls(self):
        self.check_session(self.tls_proxy(), "--tls", "--tls-ca", "ca.pem")
        self.assertGreater(self.decrypted, 0)

    def test_tls_untrusted_certificate_is_refused(self):
        _, output = self.play(self.tls_proxy(), "--tls", login=False)
        self.assertNotIn("Account Name", output)
        self.assertRegex(output, r"(?i)certificate")
        self.assertIn("press Enter to stop", output)
        self.assertEqual(self.decrypted, 0)


if __name__ == "__main__":
    if len(sys.argv) < 3:
        sys.exit(__doc__)
    BINARY, PORT = os.path.abspath(sys.argv[1]), int(sys.argv[2])
    USER, PASSWORD = os.environ["MIST_GAME_USER"], os.environ.pop("MIST_GAME_PASSWORD")
    EVENTS = os.environ.get("MIST_GAME_EVENTS", "gmcp.char.vitals,gmcp.char.status").split(",")
    unittest.main(argv=[sys.argv[0], *sys.argv[3:]])
