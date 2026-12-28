# Playing in a terminal

Choose the transport your game supports. The examples use placeholder hosts
and ports. Only load trusted Lua files. Scripts run locally with access to
the operating system.

In these examples `mist` is the program from the [download](../README.md#download):
`./mist` on Linux, `.\mist.exe` on Windows. Relative paths start in its `data` folder.
In a source build use `target/debug/mist-client` instead of `mist --terminal`.

    mist --terminal --help
    mist --terminal game.example 443 --tls
    mist --terminal gateway.example 2222 --ssh guest --profile demo
    mist --terminal localhost 4000 --profile demo --script demo.lua

**Without a transport flag the client uses unencrypted TCP.** Ordinary game
input remains visible even on encrypted connections. Never enter passwords
over plain TCP or when input is visible. On an interactive Unix terminal or
Windows console the client prints `[Input hidden]` when the server
requests remote echo.
Hidden lines bypass Lua and history. Servers can still send text back.
On Windows, `--saved-login` logs in over Telnet or TLS with the
[name and password saved](../desktop/README.md#saved-passwords) for the profile.

When stdin and stdout are interactive, use Left, Right, Home, End,
Delete and Backspace to edit a line. Up and Down recall up to 200 recent
commands and return to your draft. Ctrl+U clears the line, Ctrl+K cuts
to the end, and Ctrl+C or Ctrl+D on an empty line exits. Input over
8,192 UTF-8 bytes is discarded on submission. Changing echo mode or
disconnecting clears pending input. To opt into plain-text persistence
use [`--history PATH`](preferences.md). Pipes and replay retain their
previous line handling.

On Windows 10 or 11, use a console with virtual terminal output enabled
or available, such as Windows Terminal. The editor reads Unicode console keys, reports the visible window
size for Telnet NAWS and restores console modes when it exits normally.
Redirecting input or output or using a terminal backed by pipes disables
the editor. See [Windows terminal checks](windows-terminal.md).

In a source checkout on Unix, run `python3 tools/check_terminal.py target/debug/mist-client`
to check editing, hidden input and terminal restoration on a pseudo-terminal.

## TLS

`--tls` starts TLS immediately and checks the certificate against the host
and bundled public roots. For a private server, supply its trusted PEM bundle
with `--tls-ca PATH`. That bundle replaces the public roots for the original
host on any port. A switch to another host uses the public roots.

### When the certificate is not accepted

M\*st refuses a certificate it cannot confirm. It says why, for example that the
certificate is self-signed, has expired or was made for another address. It also
shows the dates and the SHA-256 fingerprint. Nothing is sent to the game first.

When you play in a terminal or start a game from the desktop window, M\*st then asks
whether to trust this certificate for this game. Compare the fingerprint with one the
game publishes. In a terminal type `yes`. Anything else cancels.

- The answer covers this one certificate at this one address and port.
- If the server later shows another certificate that cannot be confirmed, M\*st refuses
  it and says that it changed. Remove the old one first if the change is real.
- If the game later gets a valid certificate, M\*st just connects.
- Scripts, packages and the game cannot answer the question. It appears only when you
  open a game. A later reconnect or move to another server only shows the reason.

    mist --terminal --trusted-certificates
    mist --terminal --forget-certificate game.example 443

The first line lists what you trust, the second removes one. In the desktop window
look under **Advanced connection settings**. The list is kept
[outside the profiles](backup.md#ssh-hosts-and-certificates-you-trust).

## SSH

Use `--ssh USER` only with a dedicated game gateway. This opens a shell by
default. A general-purpose SSH server could execute game input as commands.
Use `--subsystem telnet@thebigwave.net` for a gateway that supports Telnet
passthrough. If the gateway refuses it, M\*st uses a shell and says so in the
game window.

In the [desktop launcher](../desktop/README.md#ssh-keys), choose SSH agent or
Private key file. You can generate an encrypted key pair, review the host
fingerprint and unlock the key in the launcher.

In the terminal, the first attempt reports the unknown host's SHA-256 fingerprint and stops.
Verify it with the gateway operator before trusting the host. You can
preload its public key in Mist's host configuration (see below). Alternatively,
`--accept-new` trusts the key presented on that connection and records it.
A changed key stops the connection even with `--accept-new`.

Mist shares `mist/ssh/known_hosts` across profiles under the host's config
directory. Linux uses `$XDG_CONFIG_HOME` or `~/.config`, macOS uses
`~/Library/Application Support`, and Windows uses Local AppData.
The download keeps it [inside `data`](backup.md#ssh-hosts-and-certificates-you-trust) instead.
An absolute `MIST_SSH_CONFIG_DIR` overrides this base for an isolated host. It
also moves the answers about [package shaders](views.md#permission).
On Unix the SSH directory has mode 0700 and the file has mode 0600.
At SSH startup Mist moves the old `<profile>/known_hosts` if the destination
is absent. If both exist it keeps the host file, warns and leaves the
profile copy untouched for manual review. Keeping pins outside
`getMudletHomeDir()` helps prevent accidental edits and casual tampering.
Lua can still access files with your permissions, including these pins.

The default login method uses the SSH agent on Unix or the local Windows OpenSSH agent service. Use `--identity PATH`
for an Ed25519 private key or `--ssh-password` for a separate hidden prompt.
The default profile directory is `data/profiles/NAME` in the download and
`~/.mud-client/profiles/NAME` in a source build. Use
`--home DIR` to choose a different directory.

### GMCP on a plain SSH shell

A plain shell has no Telnet options, so the game cannot send GMCP the usual way
and cannot learn your window width. Use the subsystem if the game has one.

Tsunami can send GMCP as text instead. Type `gmcp text on` in the game,
or press the button in **Help → Connection health**. M\*st
then reads vitals, room data and other messages from it, and scripts get the
usual `gmcp` events. It works in one direction only, so `sendGMCP` sends
nothing. The game's explored-map data must be asked for, so the map adds only
rooms you visit.

This text is easier to fake than Telnet data. M\*st reads it only on a plain SSH
shell and ignores these messages:

- everything under `Client`, such as package offers, sounds and videos
- sign-in messages, and any message with a field such as a password, token or account
- damaged messages and messages over 1 MiB

M\*st requests no terminal (PTY) on SSH, so the game picks its own line width,
often 80 columns.

## Proxy

A proxy is another computer that passes your game connection on. M\*st supports SOCKS5
and HTTP proxies that allow `CONNECT`. Both work with plain Telnet, TLS and SSH.

    mist --terminal game.example 443 --tls --proxy socks5://proxy.example:1080
    mist --terminal game.example 4000 --proxy http://proxy.example:8080 --proxy-user robin

`--proxy-user` asks for the proxy password without showing it. M\*st sends it to the
proxy unencrypted, as these proxies expect. In the desktop window set the proxy per game
under **Advanced connection settings**. On Windows, `--proxy-login` uses the proxy login
saved there for the profile instead of asking.

If the proxy fails, the connection fails. M\*st never connects directly instead. The
proxy looks up the game's address, so this computer does not.

| Uses the proxy | Does not use the proxy |
|---|---|
| The game connection | Package, map, sound, picture and font downloads |
| Reconnects, also from scripts | IRC and player-to-player (MMCP) chat |
| Moves to another server, such as `connectToServer` | Discord, updates, sharing and web pages |
| | MCP and connections that scripts open themselves |

Sign-in through the browser ([passkey](passkey.md) or [OpenID Connect](oidc.md)) does not
work together with a proxy, so M\*st refuses that combination. Some downloads follow the [proxy settings of your
system](script-io.md#http-requests) instead.

## Reconnect

See [switching servers](telnet.md#switching-servers) for Lua connection
requests and game link confirmation.

Add `--reconnect` to retry after a dropped session. The first waits are 1, 2
and 4 seconds. A window or interactive terminal then keeps trying for about
15 minutes, at most 30 seconds apart, so it comes back after a game restarts.
Piped runs stop after the first three. Scripted retries share the same limit.
The limit resets after five seconds online or a typed `/reconnect`. Brief
connections use the remaining retries. EOF cancels retries and preserves a pending dial error.
While waiting, the client discards other input and keeps Lua timers running.

In the browser and the desktop window, a bar above the command line counts down
to the next try and shows which try it is. **Try now** connects at once.
**Stop trying** cancels the wait or the try in progress, also when a script asked
for it. When Mist does not try again, the bar says "Disconnected." and offers
**Reconnect**. If you are not looking at Mist when a lost game returns, you get
[an alert](preferences.md#focus-alerts-and-notifications).

On an initial TCP refusal a script can retry or call `disconnect()` to
stay offline in an interactive profile. Otherwise the client exits.
Interactive clients return to idle after handshake failures.
Browser and desktop sessions also stay open when the game ends the session,
so its last text can be read. Terminal and piped runs exit.
Data that cannot be read, such as damaged compression, counts as a dropped
connection. Your text and scripts stay, and the retry limit then resets only
after a minute online.
Type `/reconnect` to connect again, or press **Alt+R** in the browser or
desktop window. Profiles with a saved password log in again, and passkey
profiles open the browser again. A typed SSH password is not kept,
so those profiles must be restarted.
The desktop window ignores a browser refresh (F5 or Ctrl+R), so the game stays open.
`--reconnect` also retries interrupted TLS handshakes and timeouts. If the first
connection of a window or interactive terminal fails, it waits for `/reconnect` instead. Certificate,
SSH host key and login failures never trigger automatic retries.
The launcher keeps an unlocked key in memory until the game window closes.
Terminal SSH reconnects require an agent or an unencrypted key.
