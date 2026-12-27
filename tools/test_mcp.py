"""MUD_CLIENT=/path/to/mist-client python3 tools/test_mcp.py

Run the real session host and stdio bridge against an isolated loopback MUD.
No existing profiles, credentials, desktop or external services are needed.
"""

import json
import os
from pathlib import Path
import secrets
import socket
import subprocess
import tempfile
import time
import unittest

ROOT = Path(__file__).resolve().parents[1]
TARGET = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
EXE = "mist-client.exe" if os.name == "nt" else "mist-client"
CLIENT = Path(os.environ.get("MUD_CLIENT", TARGET / "debug" / EXE)).resolve()
PROFILE = "AiriTest"
HOST = "127.0.0.1"
INIT = {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
    "protocolVersion": "2025-06-18", "capabilities": {},
    "clientInfo": {"name": "loopback-test", "version": "1"},
}}
READY = {"jsonrpc": "2.0", "method": "notifications/initialized"}


def stop(proc):
    if proc.poll() is None:
        proc.kill()
    proc.wait(timeout=5)


def call(name, **arguments):
    return "tools/call", {"name": name, "arguments": arguments}


class McpTest(unittest.TestCase):
    def start(self, lua=False, profile=PROFILE, token=True, script=None):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.home = Path(work.name)
        with socket.socket() as mud:
            mud.bind((HOST, 0))
            mud.listen()
            mud.settimeout(15)
            with socket.socket() as probe:
                probe.bind((HOST, 0))
                self.address = probe.getsockname()
            self.env = {k: v for k, v in os.environ.items() if not k.startswith("MUD_MCP_")}
            self.env.update(MUD_MCP_TOKEN=secrets.token_hex(32), MUD_MCP_PROFILE=profile,
                            MUD_MCP_PORT=str(self.address[1]))
            if not token:
                del self.env["MUD_MCP_TOKEN"]
            if lua:
                self.env["MUD_MCP_LUA"] = "1"
            extra = []
            if script:
                path = self.home / "probe.lua"
                path.write_text(script, encoding="utf-8")
                extra = ["--script", path]
            self.proc = subprocess.Popen(
                [CLIENT, HOST, str(mud.getsockname()[1]), "--web", "--profile", PROFILE,
                 "--home", self.home, *extra], cwd=self.home, env=self.env,
                stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            self.addCleanup(stop, self.proc)
            self.game, _ = mud.accept()
            self.addCleanup(self.game.close)
        self.game.settimeout(5)
        # WILL GMCP, then a Char.Vitals message and normal console output.
        self.game.sendall(b'\xff\xfb\xc9\xff\xfa\xc9Char.Vitals {"hp":173}\xff\xf0MCP live marker\r\n')
        self.assertTrue(self.game.recv(4096), "session disconnected before GMCP negotiation")
        if token and profile == PROFILE:
            deadline = time.monotonic() + 5
            while True:
                try:
                    with socket.create_connection(self.address, timeout=1):
                        break
                except OSError:
                    if time.monotonic() >= deadline:
                        self.fail("no MCP listener on the requested loopback port")
                    time.sleep(0.05)

    def bridge(self, *requests, bad_token=False):
        messages = [INIT, READY]
        for i, (method, params) in enumerate(requests, 2):
            messages.append({"jsonrpc": "2.0", "id": i, "method": method, "params": params})
        env = self.env.copy()
        if bad_token:
            env["MUD_MCP_TOKEN"] = secrets.token_hex(32)
        data = "".join(json.dumps(msg) + "\n" for msg in messages)
        run = subprocess.run([CLIENT, "--mcp-bridge"], cwd=self.home, env=env, timeout=15,
                             input=data, capture_output=True, text=True, encoding="utf-8")
        for token in [self.env["MUD_MCP_TOKEN"], env["MUD_MCP_TOKEN"]]:
            self.assertFalse(token in run.stdout + run.stderr, "credential leaked by bridge")
        self.assertEqual(run.returncode, 0, run.stderr)
        replies = [json.loads(line) for line in run.stdout.splitlines()]
        self.assertEqual([r["id"] for r in replies], list(range(1, len(requests) + 2)))
        for reply in replies:
            self.assertEqual(reply["jsonrpc"], "2.0")
        self.assertIn("tools", replies[0]["result"]["capabilities"])
        self.assertEqual(replies[0]["result"]["serverInfo"]["name"], "mist-client")
        return replies[1:]

    def text(self, reply):
        self.assertNotIn("error", reply)
        result = reply["result"]
        self.assertFalse(result.get("isError"), result)
        return "".join(c["text"] for c in result["content"])

    def test_live_session(self):
        self.start(lua=True)
        listing, console, gmcp, diagnostics, room, automation, answer = self.bridge(
            ("tools/list", {}), call("read_console", lines=10), call("get_gmcp", path="Char.Vitals"),
            call("get_diagnostics"), call("get_map"), call("get_automation"),
            call("execute_lua", code="echo('Lua marker\\n'); return 6*7"))
        names = {t["name"] for t in listing["result"]["tools"]}
        self.assertTrue({"read_console", "get_gmcp", "get_diagnostics", "get_map",
                         "get_automation", "execute_lua"} <= names)
        self.assertIn("MCP live marker", self.text(console))
        self.assertIn("173", self.text(gmcp))
        for reply in [diagnostics, room, automation]:
            self.assertTrue(self.text(reply))
        self.assertIn("42", self.text(answer))
        self.game.sendall(b"second marker\r\n")
        updated, = self.bridge(call("read_console", lines=10))
        self.assertIn("Lua marker", self.text(updated))
        self.assertIn("second marker", self.text(updated))

    def test_read_only_and_authentication(self):
        self.start()
        denied, = self.bridge(call("read_console", lines=10), bad_token=True)
        self.assertIn("error", denied)
        self.assertNotIn("MCP live marker", json.dumps(denied))
        listing, blocked, console, layout = self.bridge(
            ("tools/list", {}), call("execute_lua", code="echo('forbidden\\n')"),
            call("read_console", lines=10), call("get_layout"))
        self.assertIn("get_layout", [t["name"] for t in listing["result"]["tools"]])
        self.assertEqual(json.loads(self.text(layout))["viewport"], [1024, 768])
        self.assertNotIn("execute_lua", [t["name"] for t in listing["result"]["tools"]])
        self.assertTrue("error" in blocked or blocked["result"]["isError"])
        self.assertIn("MCP live marker", self.text(console))
        self.assertNotIn("forbidden", self.text(console))

    def test_read_only_private_protocol_fields(self):
        self.start(script='tempTrigger("MCP live marker",function() error("fake-private-error") end)')
        deadline = time.monotonic() + 5
        while True:
            errors, = self.bridge(call("get_errors"))
            if self.text(errors) or time.monotonic() >= deadline:
                break
            time.sleep(0.05)
        self.assertIn("details require LUA access", self.text(errors))
        self.assertNotIn("fake-private", self.text(errors))
        # Only synthetic data, including the random local test pairing value.
        self.game.sendall(
            b'\xff\xfa\xc9Char.Login.Default {"account":"fake-private-user"}\xff\xf0'
            b'\xff\xfa\xc9Char.Vitals {"hp":201,"inner":[{"accessToken":"fake-private-pass"}]}\xff\xf0'
            + b"marker " + self.env["MUD_MCP_TOKEN"].encode() + b"\r\nPassword: fake-private-word\r\n")
        replies = self.bridge(call("read_console"), call("get_gmcp"),
                              call("get_gmcp", path="gmcp.Char"),
                              call("get_gmcp", path="Char.Vitals"),
                              call("get_gmcp", path="Char.Login.Default"))
        self.assertIn("marker [redacted]", self.text(replies[0]))
        for reply in replies[1:4]:
            self.assertIn("201", self.text(reply))
        self.assertTrue(replies[4]["result"]["isError"])
        self.assertNotIn("fake-private", json.dumps(replies))

    def test_pause_during_server_echo(self):
        self.start(lua=True)
        self.game.sendall(b"\xff\xfb\x01")  # WILL ECHO
        data = b""
        while b"\xff\xfd\x01" not in data:
            chunk = self.game.recv(4096)
            self.assertTrue(chunk)
            data += chunk
        for reply in self.bridge(call("read_console"), call("execute_lua", code="return 42"),
                                 call("get_errors"), call("get_gmcp"), call("get_layout")):
            self.assertTrue(reply["result"]["isError"])
            self.assertNotIn("MCP live marker", json.dumps(reply))

    def assert_no_listener(self):
        with self.assertRaises(ConnectionRefusedError):
            socket.create_connection(self.address, timeout=2).close()
        self.assertIsNone(self.proc.poll())

    def test_other_profile_has_no_listener(self):
        self.start(profile="AnotherProfile")
        self.assert_no_listener()

    def test_no_token_has_no_listener(self):
        self.start(token=False)
        self.assert_no_listener()


if __name__ == "__main__":
    unittest.main()
