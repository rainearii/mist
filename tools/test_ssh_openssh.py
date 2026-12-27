"""Connect the built client to a disposable OpenSSH server on loopback.

    python3 tools/test_ssh_openssh.py target/debug/mist-client

The Rust suite uses a russh server; this one checks against OpenSSH's sshd,
run as the current user on a random port with throwaway keys. Needs sshd
and ssh-keygen. Nothing outside the temporary directory is read or written.
"""
import getpass
import os
from pathlib import Path
import pty
import select
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time
import unittest

BINARY = None
SCRIPT = """
registerAnonymousEventHandler("sysConnectionEvent", function()
    local transport, secure, channel = getConnectionTransport()
    assert(secure)
    send(transport .. "-" .. channel, false)
end)
registerAnonymousEventHandler("sysDisconnectionEvent", function() echo("closed\\n") end)
"""
SSHD = shutil.which("sshd") or "/usr/sbin/sshd"


@unittest.skipUnless(os.path.exists(SSHD) and shutil.which("ssh-keygen"), "requires OpenSSH")
class OpenSshTest(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.home = Path(self.directory.name)
        (self.home / "profile").mkdir()
        (self.home / "init.lua").write_text(SCRIPT)
        for name in ("host", "other", "identity", "stranger"):
            subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", self.home / name], check=True)
        shutil.copy(self.home / "identity.pub", self.home / "authorized")
        with socket.socket() as probe:
            probe.bind(("127.0.0.1", 0))
            self.port = probe.getsockname()[1]
        self.server = None

    def tearDown(self):
        self.stop()
        self.directory.cleanup()

    def stop(self):
        if self.server:
            self.server.terminate()
            try:
                self.server.wait(5)
            except subprocess.TimeoutExpired:
                self.server.kill()
                self.server.wait(5)
            self.server.stderr.close()
            self.server = None

    def serve(self, key, extra="ForceCommand read line; printf 'sshd saw %s\\n' \"$line\"\n"):
        self.stop()
        config = self.home / "sshd_config"
        config.write_text(
            f"Port {self.port}\nListenAddress 127.0.0.1\nHostKey {self.home / key}\n"
            f"AuthorizedKeysFile {self.home / 'authorized'}\nPidFile {self.home / 'pid'}\n"
            "StrictModes no\nUsePAM no\nPasswordAuthentication no\nKbdInteractiveAuthentication no\n"
            + extra)
        self.server = subprocess.Popen([SSHD, "-D", "-e", "-f", config], stderr=subprocess.PIPE)
        for _ in range(50):
            with socket.socket() as probe:
                if probe.connect_ex(("127.0.0.1", self.port)) == 0:
                    return
            time.sleep(0.1)
        self.fail("sshd did not start: " + self.server.stderr.read1().decode(errors="replace"))

    def client(self, *extra, identity="identity"):
        return subprocess.run(
            [BINARY, "127.0.0.1", str(self.port), "--home", "profile", "--script", "init.lua",
             "--ssh", getpass.getuser(), "--identity", identity, *extra],
            cwd=self.home, capture_output=True, text=True, timeout=30,
            env=dict(MIST_SSH_CONFIG_DIR=str(self.home / "config"), HOME=str(self.home), PATH="/usr/bin:/bin", SSH_AUTH_SOCK=str(self.home / "none")))

    def test_openssh_session_and_host_key_rules(self):
        self.serve("host")
        unknown = self.client()
        self.assertNotEqual(unknown.returncode, 0)
        self.assertIn("unknown SSH host", unknown.stderr)
        self.assertEqual(unknown.stdout, "")

        accepted = self.client("--accept-new")
        self.assertEqual((accepted.returncode, accepted.stdout), (0, "sshd saw ssh-shell\nclosed\n"), accepted.stderr)
        pins = self.home / "config" / "mist" / "ssh" / "known_hosts"
        self.assertTrue(pins.is_file())
        self.assertFalse((self.home / "profile" / "known_hosts").exists())
        self.assertEqual(pins.stat().st_mode & 0o777, 0o600)
        self.assertEqual(pins.parent.stat().st_mode & 0o777, 0o700)
        again = self.client()
        self.assertEqual((again.returncode, again.stdout), (0, "sshd saw ssh-shell\nclosed\n"), again.stderr)

        refused = self.client(identity="stranger")
        self.assertNotEqual(refused.returncode, 0)
        self.assertEqual(refused.stdout, "")

        self.serve("other")
        changed = self.client("--accept-new")
        self.assertNotEqual(changed.returncode, 0)
        self.assertIn("SSH host key changed", changed.stderr)
        self.assertEqual(changed.stdout, "")

    def test_subsystem_accepted(self):
        script = self.home / "subsys.sh"
        script.write_text("#!/bin/sh\nread line\nprintf 'subsystem saw %s\\n' \"$line\"\n")
        script.chmod(0o755)
        # ForceCommand would override a subsystem, so none is set here.
        self.serve("host", f"Subsystem mud {script}\n")
        result = self.client("--accept-new", "--subsystem", "mud")
        self.assertEqual((result.returncode, result.stdout), (0, "subsystem saw ssh-subsystem\nclosed\n"), result.stderr)
        self.assertNotIn("refused", result.stderr)

    def test_refused_subsystem_falls_back_to_shell(self):
        self.serve("host")
        result = self.client("--accept-new", "--subsystem", "nonesuch")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("The game refused the SSH subsystem nonesuch.", result.stdout)
        self.assertTrue(result.stdout.endswith("sshd saw ssh-shell\nclosed\n"), result.stdout)

    def test_unauthorised_key_is_refused(self):
        self.serve("host")
        result = self.client("--accept-new", identity="stranger")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("SSH authentication failed", result.stderr)
        self.assertEqual(result.stdout, "")

    def test_encrypted_identity_passphrase_from_terminal(self):
        passphrase = "correct horse"
        subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", passphrase, "-f", self.home / "locked"], check=True)
        shutil.copy(self.home / "locked.pub", self.home / "authorized")
        self.serve("host")
        # The passphrase is read from /dev/tty, so the client gets a pty.
        argv = [BINARY, "127.0.0.1", str(self.port), "--home", "profile", "--script", "init.lua",
                "--ssh", getpass.getuser(), "--identity", "locked", "--accept-new"]
        env = dict(MIST_SSH_CONFIG_DIR=str(self.home / "config"), HOME=str(self.home), PATH="/usr/bin:/bin", SSH_AUTH_SOCK=str(self.home / "none"), TERM="dumb")

        def run(secret):
            pid, fd = pty.fork()
            if pid == 0:
                try:
                    os.chdir(self.home)
                    os.execve(BINARY, argv, env)
                finally:
                    os._exit(127)
            output = b""
            sent = left = False
            deadline = time.monotonic() + 20
            try:
                while time.monotonic() < deadline:
                    ready, _, _ = select.select([fd], [], [], 0.5)
                    if ready:
                        try:
                            chunk = os.read(fd, 4096)
                        except OSError:
                            break
                        if not chunk:
                            break
                        output += chunk
                    if not sent and b"passphrase" in output:
                        os.write(fd, secret.encode() + b"\n")
                        sent = True
                    # An interactive client stays open after a failed handshake. Ctrl+D leaves.
                    if not left and b"Type /reconnect" in output:
                        os.write(fd, b"\x04")
                        left = True
                else:
                    os.kill(pid, signal.SIGKILL)
                    os.waitpid(pid, 0)
                    self.fail("client timed out: " + output.decode(errors="replace"))
                _, status = os.waitpid(pid, 0)
            finally:
                os.close(fd)
            return os.waitstatus_to_exitcode(status), output.decode(errors="replace")

        code, output = run(passphrase)
        self.assertEqual(code, 0, output)
        self.assertIn("sshd saw ssh-shell", output)
        self.assertNotIn("Type /reconnect", output)
        _, output = run("wrong")
        self.assertIn("SSH handshake failed", output)
        self.assertIn("Type /reconnect", output)
        self.assertNotIn("sshd saw", output)


if __name__ == "__main__":
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    BINARY = str(Path(sys.argv.pop(1)).resolve())
    unittest.main()
