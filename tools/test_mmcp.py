"""Run two real clients against a loopback MUD with MUD_CLIENT=/path/to/mist-client."""

import os
from pathlib import Path
import socket
import subprocess
import tempfile
import unittest


HOST = "127.0.0.1"
TARGET = Path(os.environ.get("CARGO_TARGET_DIR", Path(__file__).resolve().parents[1] / "target"))
EXE = "mist-client.exe" if os.name == "nt" else "mist-client"
CLIENT = Path(os.environ.get("MUD_CLIENT", TARGET / "debug" / EXE)).resolve()


class ChatTest(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.game = socket.socket()
        self.addCleanup(self.game.close)
        self.game.bind((HOST, 0))
        self.game.listen()
        self.game.settimeout(30)

    def start(self, name, script, *flags):
        home = self.root / name
        home.mkdir()
        startup = home / "start.lua"
        startup.write_text(f'assert(mmcp.chatName("{name}"))\n' + script, encoding="utf8")
        proc = subprocess.Popen(
            [CLIENT, HOST, str(self.game.getsockname()[1]), "--home", home, "--script", startup, *flags],
            stdin=subprocess.PIPE, stdout=subprocess.DEVNULL,
        )

        def stop():
            try:
                proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()
            finally:
                proc.stdin.close()

        self.addCleanup(stop)
        conn, _ = self.game.accept()
        self.addCleanup(conn.close)
        conn.settimeout(15)
        return conn

    def test_chat_between_sessions_does_not_reach_game(self):
        with socket.socket() as reserved:
            reserved.bind((HOST, 0))
            port = reserved.getsockname()[1]
        server = self.start("Responder", """
            assert(mmcp.startServer())
            registerAnonymousEventHandler("sysMMCPPeerUpdateEvent",function(_,name)
              if mmcp.getClientList() then
                assert(name=="Caller" and mmcp.getClientList()[1].pending)
                assert(mmcp.accept(name))
                assert(mmcp.stopServer())
              end
            end)
            registerAnonymousEventHandler("sysMMCPChatMessage",function(_,name,text)
              assert(name=="Caller" and text:find("chat-probe",1,true))
              assert(mmcp.chatTo(name,"chat-reply"))
              send("responder-done",false)
            end)
        """, "--mmcp-listen", f"{HOST}:{port}")
        caller = self.start("Caller", f"""
            assert(not mmcp.startServer())
            registerAnonymousEventHandler("sysMMCPPeerUpdateEvent",function(_,name)
              if mmcp.getClientList() then assert(mmcp.chatTo(name,"chat-probe")) end
            end)
            registerAnonymousEventHandler("sysMMCPChatMessage",function(_,name,text)
              assert(name=="Responder" and text:find("chat-reply",1,true))
              send("caller-done",false)
            end)
            assert(mmcp.call("{HOST}",{port}))
        """)
        for connection, marker in [(caller, b"caller-done"), (server, b"responder-done")]:
            wire = bytearray()
            while marker not in wire:
                part = connection.recv(4096)
                self.assertTrue(part)
                wire.extend(part)
                self.assertLess(len(wire), 65536)
            self.assertNotIn(b"chat-probe", wire)
            self.assertNotIn(b"chat-reply", wire)


if __name__ == "__main__":
    unittest.main()
