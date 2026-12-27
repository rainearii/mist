# Opening the private console in a sandbox

A browser can report a missing file after the desktop opener has already
returned success. [The Firefox snap discussion](https://forum.snapcraft.io/t/changing-temp-directory-of-firefox-snap/29686)
describes a private temporary directory. With the [Snap home
interface](https://snapcraft.io/docs/reference/interfaces/home-interface/)
connected, a snap can read user-owned, non-hidden files under the home
directory. [Flatpak filesystem permissions](https://docs.flatpak.org/en/latest/sandbox-permissions.html)
reserve /tmp and allow applications to request xdg-download separately
from access to the whole home directory.

Mist therefore uses the configured Downloads folder on Unix, falling back
to ~/Downloads when unset and the home directory when the folder is absent.
A sandbox without the relevant grant can still deny access. The interactive
launcher always prints a manual hint. Copy the full private Console URL
into the address bar if the browser cannot connect.

On Unix, only the path travels through the opener. The file has an independent
128-bit random name and mode 0600. It contains a one-use random code
instead of the session bearer. The loopback server accepts the code once
within 60 seconds and redirects the browser to the private fragment URL.
The first script clears the fragment before the main application loads,
including on profile reload. If the page or that first script fails to
load, the fragment can remain in the address bar. Responses use no-store and
no-referrer. Expired or reused codes return an empty 403.

Mist removes the file on normal shutdown or after one minute. The next
interactive launch also removes stale regular files owned by this user
whose name is exactly mist- followed by 32 hex digits and .html. It skips
symlinks. Another process with access to the file could still use the code
first during the short window. Use `--web --no-browser` to avoid creating it.

## Linux verification

Run `python3 tools/test_console_launch.py` after building mist-client.
The Linux test uses an isolated home, a custom XDG download directory
with a space, a pseudo-terminal and a capturing opener. It checks the
path, mode, cleanup, expiry, one-use exchange, fallback hint and absence
of the token from the launch page and opener arguments. Snap and Flatpak were assessed from their
documentation. No confined browser was installed for this check.

## Windows Console handoff

Previously the Windows opener passed the complete private Console URL,
including its bearer fragment, to `ShellExecuteW` as `lpFile`. Mist supplied
no `lpParameters`. A registered URL handler can still place the URL on a
browser command line. Portable mode sends the URL on standard input to a
clean child whose only argument is `--mist-browser-handoff`. That child
uses the same shell call.

Both paths now give the shell a URL of the form
`http://127.0.0.1:<port>/launch/<code>`. The independent 256-bit code
uses the same one-use exchange and 60-second lifetime as Unix. A local
process that observes the URL could still redeem it first. Use
`--web --no-browser` and open the printed private URL manually to skip
the handoff. Desktop embedding and the separate HTTPS passkey sign-in
are unchanged.

The URL validator, environment handoff, helper and ShellExecuteW call
compiled in an isolated check for x86_64-pc-windows-gnu. With MinGW GCC 13,
`cargo check --locked --workspace --all-targets --target
x86_64-pc-windows-gnu` passes at 5974475 (type check only). The launch was
not run in a Windows shell or browser.

## Windows GNU cross-check

Install the Rust standard library for `x86_64-pc-windows-gnu` and the
MinGW-w64 compiler `x86_64-w64-mingw32-gcc`. From a clean checkout
run `tools/check-windows.sh`. It checks all targets in the root
and desktop workspaces in sequence. Windows linking,
installation and runtime behaviour require separate verification.
