"""Import this before anything that opens a window: the desktop tests stay on the xvfb-run screen.

With WAYLAND_DISPLAY set (always so in WSL), GTK opens its windows on the real desktop even under xvfb-run.
"""
import os
import sys

if os.environ.get("DISPLAY", ":0") in ("", ":0", ":0.0"):
    sys.exit("This test opens windows and types into them. Run it with xvfb-run -a.")
os.environ.pop("WAYLAND_DISPLAY", None)
os.environ["GDK_BACKEND"] = "x11"
