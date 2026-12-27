"""Local checks for the opt-in upstream CI fixtures."""
import http.client
import json
import os
from pathlib import Path
import socket
import subprocess
import tempfile
import time
import unittest

if __package__:
    from .spec_fixtures import fixtures
else:
    from spec_fixtures import fixtures


class FixtureTest(unittest.TestCase):
    def test_disabled_does_not_need_a_checkout(self):
        with fixtures(None, None, None, False) as env:
            self.assertEqual(env, {})

    def test_failed_startup_raises(self):
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            (root / "CI").mkdir()
            (root / "CI/telnet-fixture-server.py").write_text("raise SystemExit(1)\n")
            with self.assertRaisesRegex(RuntimeError, "telnet"):
                with fixtures(root, "Miscallaneous_spec.lua", root, True):
                    self.fail("bad peer reported ready")

    @unittest.skipUnless(os.getenv("MUDLET_SOURCE"), "set MUDLET_SOURCE to a trusted Mudlet checkout")
    def test_connected_client(self):
        # Unlike the offline spec runner, this starts the real event loop
        # using only a fixed local script and three ephemeral loopback peers.
        upstream = Path(os.environ["MUDLET_SOURCE"]).resolve()
        binary = Path(os.getenv("MUD_CLIENT", Path(__file__).resolve().parents[1] / "target/debug/mist-client"))
        with tempfile.TemporaryDirectory() as directory:
            home = Path(directory)
            with fixtures(upstream, "Networking_spec.lua", home, True) as env:
                telnet = Path(env["MUDLET_TEST_TELNET_DIR"])
                chat = Path(env["MUDLET_TEST_MMCP_DIR"])
                script = home / "local.lua"
                script.write_text(f"""
                    registerAnonymousEventHandler("sysGetHttpDone", function(_,url,body,info)
                        assert(body:find("Mudlet self-test HTTP fixture",1,true) and info.status==200)
                        send("http-ok",false)
                    end)
                    registerAnonymousEventHandler("sysMMCPPeerUpdateEvent",function(_,name)
                        if name=="BustedPeer" and mmcp.getClientList() then send("chat-ok",false) end
                    end)
                    registerAnonymousEventHandler("sysConnectionEvent",function()
                        send("telnet-ok",false)
                        assert(getHTTP("http://127.0.0.1:{int(env['MUDLET_TEST_HTTP_PORT'])}/fixture.txt"))
                        assert(mmcp.call("127.0.0.1",{int((chat / 'port').read_text())}))
                    end)
                """)
                port = str(int((telnet / "port").read_text()))
                with subprocess.Popen([binary.resolve(), "127.0.0.1", port, "--home", home, "--script", script],
                                      env={"HOME": directory, "PATH": "/usr/bin:/bin"}, cwd=directory,
                                      stdin=subprocess.PIPE, stdout=subprocess.DEVNULL) as client:
                    try:
                        capture = telnet / "capture.json"
                        received = b""
                        for _ in range(300):
                            if capture.exists():
                                received = bytes.fromhex(json.loads(capture.read_text())["received"])
                                if all(s in received for s in [b"http-ok", b"chat-ok", b"telnet-ok"]):
                                    return
                            if client.poll() is not None:
                                break
                            time.sleep(.05)
                        self.fail(f"missing completion from local client: {received!r}")
                    finally:
                        client.kill()

    @unittest.skipUnless(os.getenv("MUDLET_SOURCE"), "set MUDLET_SOURCE to a trusted Mudlet checkout")
    def test_real_upstream_peers(self):
        upstream = Path(os.environ["MUDLET_SOURCE"]).resolve()
        with tempfile.TemporaryDirectory() as root:
            with fixtures(upstream, "Networking_spec.lua", Path(root), True) as env:
                httpd = http.client.HTTPConnection("127.0.0.1", int(env["MUDLET_TEST_HTTP_PORT"]), timeout=3)
                try:
                    httpd.request("GET", "/fixture.txt")
                    self.assertIn(b"Mudlet self-test HTTP fixture", httpd.getresponse().read())
                finally:
                    httpd.close()
                telnet = Path(env["MUDLET_TEST_TELNET_DIR"])
                chat = Path(env["MUDLET_TEST_MMCP_DIR"])
                with socket.create_connection(("127.0.0.1", int((telnet / "port").read_text())), 3) as client:
                    client.sendall(b"look")
                    for _ in range(150):
                        capture = telnet / "capture.json"
                        if capture.exists() and json.loads(capture.read_text())["received"] == b"look".hex():
                            break
                        time.sleep(.02)
                    else:
                        self.fail("Telnet server never recorded look")
                with socket.create_connection(("127.0.0.1", int((chat / "port").read_text())), 3) as client:
                    client.sendall(b"CHAT:Fixture\n127.0.0.14050 ")
                    self.assertEqual(client.recv(4, socket.MSG_WAITALL), b"YES:")
            self.assertFalse((telnet / "port").exists())
            self.assertFalse((chat / "port").exists())


if __name__ == "__main__":
    unittest.main()
