"""Start only the upstream loopback peers requested by each trusted spec."""
from contextlib import contextmanager, ExitStack
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import time


SERVERS = {
    "http": ("http-fixture-server.py", {"Networking", "Media", "MSP", "Telnet"}),
    "telnet": ("telnet-fixture-server.py", {"Networking", "Miscallaneous", "MxpParsing", "TBufferEncoding", "Telnet"}),
    "mmcp": ("mmcp-peer.py", {"Networking"}),
}


def stage(source, work, name):
    # Some checkouts include only src/. Read the same revision locally
    # without changing its sparse checkout or fetching any missing objects.
    path = source / "CI" / name
    if path.is_file():
        data = path.read_bytes()
    else:
        data = subprocess.check_output(["git", "-C", str(source), "show", f"HEAD:CI/{name}"],
                                       env={"GIT_NO_LAZY_FETCH": "1", "PATH": "/usr/bin:/bin"})
    target = work / name
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_bytes(data)
    return target


def stop(server):
    if server.poll() is None:
        server.terminate()
        try:
            server.wait(timeout=3)
        except subprocess.TimeoutExpired:
            server.kill()
            server.wait()


@contextmanager
def fixtures(source, filename, root, enabled):
    if not enabled:
        yield {}
        return
    env = {}
    with ExitStack() as stack:
        for kind, (script, suites) in SERVERS.items():
            if filename.removesuffix("_spec.lua") not in suites:
                continue
            work = Path(stack.enter_context(TemporaryDirectory(dir=root)))
            entry = stage(source, work, script)
            port = work / "port"
            if kind == "http":
                for asset in ("binary.bin", "bom.json", "fixture.txt"):
                    stage(source, work, "http-fixtures/" + asset)
                config = {"MUDLET_TEST_HTTP_PORT_FILE": str(port)}
            else:
                config = {f"MUDLET_TEST_{kind.upper()}_DIR": str(work)}
            server = subprocess.Popen([sys.executable, "-I", str(entry)], cwd=work,
                                      env={"HOME": str(work), "PATH": "/usr/bin:/bin", **config},
                                      stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL)
            stack.callback(stop, server)
            deadline = time.monotonic() + 10
            while not port.exists() and server.poll() is None and time.monotonic() < deadline:
                time.sleep(.02)
            if server.poll() is not None or not port.exists():
                raise RuntimeError(f"{kind} fixture failed to start")
            number = int(port.read_text().strip())
            if not 0 < number < 65536:
                raise RuntimeError(f"invalid {kind} port")
            if kind == "http":
                env["MUDLET_TEST_HTTP_PORT"] = str(number)
            else:
                env.update(config)
        yield env
