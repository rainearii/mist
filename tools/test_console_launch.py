"""Check the actual interactive Unix console launch using an isolated opener."""
import json
import http.client
import os
from pathlib import Path
import sys
import unittest
import re
import select
import socket
import subprocess
import tempfile
import time
from urllib.parse import unquote, urlsplit


@unittest.skipUnless(sys.platform.startswith("linux"), "requires xdg-open")
class ConsoleLaunchTest(unittest.TestCase):
    def test_private_launch(self):
        self.check_launch(False)

    def test_expired_launch(self):
        self.check_launch(True)

    def check_launch(self, expire):
        import pty
        with tempfile.TemporaryDirectory() as directory, socket.socket() as listener:
            home = Path(directory)
            downloads = home / "Received files"
            downloads.mkdir()
            config = home / ".config"
            config.mkdir()
            (config / "user-dirs.dirs").write_text('XDG_DOWNLOAD_DIR="$HOME/Received files"\n')
            old = downloads / ("mist-" + "a"*32 + ".html")
            other = downloads / ("mist-" + "b"*31 + ".html")
            fresh = downloads / ("mist-" + "c"*32 + ".html")
            symbolic = downloads / ("mist-" + "d"*32 + ".html")
            symbolic.symlink_to(other)
            for item in (old, other, fresh):
                item.touch()
            for item in (old, other, symbolic):
                os.utime(item, (1, 1), follow_symlinks=False)
            opener = home / "xdg-open"
            opener.write_text("""#!/usr/bin/python3
import json, sys, os
with open(os.environ["REPORT"], "w") as stream:
    json.dump(sys.argv[1:], stream)
""")
            opener.chmod(0o700)
            report = home / "argv"
            env = dict(os.environ, HOME=directory, XDG_CONFIG_HOME=str(config), TMPDIR=directory, REPORT=str(report), PATH=f"{home}:" + os.environ["PATH"])
            env.pop("MUD_DESKTOP_RESIZE_KEY", None)
            listener.bind(("127.0.0.1", 0))
            listener.listen()
            master, slave = pty.openpty()
            with subprocess.Popen([os.environ.get("MUD_CLIENT", "target/debug/mist-client"),
                                   "127.0.0.1", str(listener.getsockname()[1]), "--home", home, "--web"],
                                  stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=slave, env=env) as process:
                try:
                    os.close(slave)
                    deadline = time.monotonic() + 15
                    output = b""
                    while time.monotonic() < deadline:
                        if select.select([master], [], [], .05)[0]:
                            output += os.read(master, 8192)
                        if report.exists() and report.stat().st_size:
                            break
                    url = re.search(rb"Console: (http://127[.]0[.]0[.]1:\d+/#\w{64})", output).group(1).decode()
                    args = json.loads(report.read_text())
                    self.assertTrue(all(urlsplit(url).fragment not in arg for arg in args), "console token in opener argv")
                    target, = args
                    parsed = urlsplit(target)
                    self.assertEqual(parsed.scheme, "file")
                    launch = Path(unquote(parsed.path))
                    self.assertEqual(launch.parent, downloads)
                    self.assertRegex(launch.name, r"^mist-[a-f0-9]{32}\.html$")
                    self.assertIn(b"Open the private Console URL above", output)
                    self.assertEqual(launch.stat().st_mode & 0o777, 0o600)
                    html = launch.read_text()
                    with self.subTest("bearer absent"):
                        self.assertFalse(urlsplit(url).fragment in html)
                    with self.subTest("cleanup"):
                        self.assertFalse(old.exists())
                        self.assertTrue(other.is_file() and fresh.is_file() and symbolic.is_symlink())
                    redirect = urlsplit(re.search(r'content="0;url=([^"]+)"', html).group(1))
                    self.assertEqual(redirect.netloc, urlsplit(url).netloc)
                    def redeem(expected):
                        conn = http.client.HTTPConnection(redirect.netloc, timeout=5)
                        try:
                            conn.request("GET", redirect.path)
                            response = conn.getresponse()
                            self.assertEqual(response.status, expected)
                            self.assertEqual(response.getheader("Referrer-Policy"), "no-referrer")
                            self.assertEqual(response.getheader("Cache-Control"), "no-store")
                            if expected == 303:
                                self.assertTrue(response.getheader("Location") == url)
                            else:
                                self.assertIsNone(response.getheader("Location"))
                                self.assertFalse(response.read())
                        finally:
                            conn.close()
                    if expire:
                        time.sleep(61)
                        redeem(403)
                    else:
                        with self.subTest("first redemption"):
                            redeem(303)
                        with self.subTest("second redemption"):
                            redeem(403)
                finally:
                    os.close(master)
                    process.terminate()
                    process.wait(timeout=10)

if __name__ == "__main__":
    unittest.main()
