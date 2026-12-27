"""Exercise the native WebView on a local test server using a fresh profile."""
import os
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import time

from loading_smoke import close


def check(binary, home, disdain=False):
    script = home / "resize.lua"
    package = os.environ.get("DISDAIN_UI_PACKAGE" if disdain else "TSUNAMI_UI_PACKAGE")
    name = "DisdainUI" if disdain else "TsunamiUI"
    script.write_text(f'local uiName = "{name}"\n' + """
        local resized = false
        local ready
        registerAnonymousEventHandler("sysWindowResizeEvent", function(_, width, height)
            if width > 0 and height > 0 then resized = true end
        end)
        local function check()
            if resized and ready() then
                send("window-ready", false)
            else
                tempTimer(0.1, check)
            end
        end
        tempTimer(0.1, check)
        local function packagesLoaded()
            local ui = _G[uiName]
            return ui and ui.loaded and TsunamiMapper and TsunamiMapper.loaded
        end
    """ + ("ready = packagesLoaded" if package else """
        -- The child must wait for the first measurement before requesting
        -- a native change. Check actual geometry, not just a queued request.
        assert(setMainWindowSize(720, 510))
        local hook = false
        function handleWindowResizeEvent()
            local w, h = getMainWindowSize()
            hook = w == 720 and h == 510
        end
        ready = function()
            local _, _, w, h = getWindowGeometry("main")
            return hook and w == 720 and h == 510
        end
    """))
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        listener.listen()
        listener.settimeout(40)
        args = [binary, "127.0.0.1", str(listener.getsockname()[1]),
                "--home", home, "--script", script]
        if package:
            args.extend(["--package", Path(package).resolve()])
        with tempfile.TemporaryFile() as diagnostics:
            env = {**os.environ, "HOME": str(home), "MESA_SHADER_CACHE_DISABLE": "true"}
            if disdain:
                env["MUD_CLIENT_LUA_COMPAT"] = "5.1"
            app = subprocess.Popen(args, stdin=subprocess.DEVNULL, stderr=diagnostics,
                                   env=env)
            try:
                with listener.accept()[0] as peer:
                    peer.settimeout(40)
                    peer.sendall(b"Local test server\r\n")
                    with peer.makefile("rb") as stream:
                        if stream.readline(128) != b"window-ready\r\n":
                            raise RuntimeError("expected WebView resize and script readiness")
                # The window keeps the last text until it is closed.
                time.sleep(2)
                if app.poll() is not None:
                    raise RuntimeError("window closed with the connection")
                close()
                if app.wait(timeout=15) != 0:
                    raise RuntimeError("desktop process failed")
                diagnostics.seek(0)
                log = diagnostics.read()
                if b"Console: http://" in log or b"MudWindow:" in log:
                    raise RuntimeError("private protocol data in desktop diagnostics")
            finally:
                if app.poll() is None:
                    app.kill()
                    app.wait()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        check(Path(sys.argv[1]).resolve(), Path(directory))
    print("Native console connected, received WebView resize and stayed open until closed")
    if os.environ.get("DISDAIN_UI_PACKAGE"):
        with tempfile.TemporaryDirectory() as directory:
            check(Path(sys.argv[1]).resolve(), Path(directory), disdain=True)
        print("Native DisdainUI and mapper loaded, resized and closed")
