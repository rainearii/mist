# Playing in a terminal

Choose the transport your game supports. The hosts and ports below are placeholders. Only
load trusted Lua files: scripts run on your computer with access to the operating system.

In these examples `mist` is the program from the [download](../README.md#download):
`./mist` on Linux, `.\mist.exe` on Windows. Relative paths start in its `data` folder.
In a source build use `target/debug/mist-client` instead of `mist --terminal`.

    mist --terminal --help
    mist --terminal game.example 443 --tls
    mist --terminal gateway.example 2222 --ssh guest --profile demo
    mist --terminal localhost 4000 --profile demo --script demo.lua

**Without a transport flag the client uses unencrypted TCP.** Ordinary game input stays
visible even on encrypted connections. Never enter passwords over plain TCP or when input
is visible.

When the server requests remote echo, an interactive Unix terminal or Windows console
prints `[Input hidden]`. Hidden lines bypass Lua and history. Servers can still send text
back. On Windows and Linux, `--saved-login` logs in over Telnet or TLS with the profile's [saved
name and password](../desktop/README.md#saved-passwords).

When stdin and stdout are interactive, Left, Right, Home, End, Delete and Backspace edit
the line. Up and Down recall up to 200 recent commands and return to your draft. Ctrl+U
clears the line and Ctrl+K cuts to the end. Ctrl+C exits, and so does Ctrl+D on an empty
line.

Input over 8,192 UTF-8 bytes is discarded on submission. Changing echo mode or
disconnecting clears pending input. To keep history in a plain-text file, use
[`--history PATH`](preferences.md). Pipes and replay keep their previous line handling.

On Windows 10 or 11, use a console with virtual terminal output enabled or available, such
as Windows Terminal. The editor reads Unicode keys, reports the visible window size for
Telnet NAWS and restores console modes on a normal exit. Redirected input or output, or a
terminal backed by pipes, disables it. See [Windows terminal checks](windows-terminal.md).

In a source checkout on Unix, run `python3 tools/check_terminal.py target/debug/mist-client`
to check editing, hidden input and terminal restoration on a pseudo-terminal.

## TLS

`--tls` starts TLS immediately and checks the certificate against the host and bundled
public roots. For a private server, pass its trusted PEM bundle with `--tls-ca PATH`. It
replaces the public roots for the original host on any port. If you switch to another
host, that one uses the public roots.

### When the certificate is not accepted

M\*st refuses a certificate it cannot confirm, before anything is sent to the game. It
shows the reason, for example that the certificate is self-signed, has expired or was made
for another address, with its dates and SHA-256 fingerprint.

When you play in a terminal or start a game from the desktop window, M\*st then asks
whether to trust this certificate for this game. Compare the fingerprint with one the game
publishes. In a terminal type `yes`. Anything else cancels.

- The answer covers this one certificate at this one address and port.
- If the server later shows another certificate that cannot be confirmed, M\*st refuses it
  and says that it changed. Remove the old one first if the change is real.
- If the game later gets a valid certificate, M\*st just connects.
- Scripts, packages and the game cannot answer the question. It appears only when you open
  a game. A later reconnect or move to another server only shows the reason.

    mist --terminal --trusted-certificates
    mist --terminal --forget-certificate game.example 443

The first line lists what you trust, the second removes one. In the desktop window look
under **Advanced connection settings**. The list is kept [outside the
profiles](backup.md#ssh-hosts-and-certificates-you-trust).

## SSH

Use `--ssh USER` only with a dedicated game gateway. It opens a shell by default, and a
general-purpose SSH server could execute game input as commands. For a gateway with Telnet
passthrough, use `--subsystem telnet@thebigwave.net`. If the gateway refuses it, M\*st
uses a shell and says so in the game window.

In the [desktop launcher](../desktop/README.md#ssh-keys), choose SSH agent or Private key
file. You can generate an encrypted key pair, review the host fingerprint and unlock the
key there.

In the terminal, the first attempt shows the unknown host's SHA-256 fingerprint and stops.
Verify it with the gateway operator before trusting the host. Then add its public key to
Mist's host file (see below), or use `--accept-new` to trust and record the key presented
on that connection. A changed key stops the connection even with `--accept-new`.

All profiles share `mist/ssh/known_hosts` in the host's config directory:
`$XDG_CONFIG_HOME` or `~/.config` on Linux, `~/Library/Application Support` on macOS,
Local AppData on Windows. The download keeps it [inside
`data`](backup.md#ssh-hosts-and-certificates-you-trust) instead. An absolute
`MIST_SSH_CONFIG_DIR` overrides this base for an isolated host, and moves the answers
about [package shaders](views.md#permission) too. On Unix the SSH directory has mode 0700
and the file 0600.

When SSH starts, Mist moves an old `<profile>/known_hosts` there if that file is absent.
If both exist, it keeps the shared one, warns and leaves the profile copy for you to
review. Keeping it outside `getMudletHomeDir()` helps prevent accidental edits and casual
tampering, but Lua can still access it with your permissions.

The default login uses the SSH agent on Unix or the local Windows OpenSSH agent service.
Use `--identity PATH` for an Ed25519 private key or `--ssh-password` for a separate hidden
prompt. Profiles are in `data/profiles/NAME` in the download and
`~/.mud-client/profiles/NAME` in a source build. `--home DIR` chooses a different
directory.

### GMCP on a plain SSH shell

A plain shell has no Telnet options, so the game cannot send GMCP the usual way or learn
your window width. Use the subsystem if the game has one.

Tsunami can send GMCP as text instead. Type `gmcp text on` in the game, or press the
button in **Help → Connection health**. M\*st then reads vitals, room data and other
messages from it, and scripts get the usual `gmcp` events. It is one-way, so `sendGMCP`
sends nothing. The map adds only rooms you visit, because the game's explored-map data
must be asked for.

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
under **Advanced connection settings**. On Windows and Linux, `--proxy-login` uses the proxy login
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

Add `--reconnect` to retry after a dropped session. The first three waits are 5 seconds
each, and piped runs stop after these. A window or interactive terminal keeps trying
for about 15 minutes, at most 30 seconds apart, so it comes back after a game restarts. A
window stays disconnected if you quit: the last line you sent was a command such as `quit`,
`logout`, `exit`, `camp` or `q`, no more than a minute before the game closed the connection. An
alias, key or button that sends one counts too. If your game uses another word, choose **Stop trying**.

Scripted retries share the limit. It resets after five seconds online or a typed
`/reconnect`. Shorter connections use the remaining retries. While waiting, other input is
discarded and Lua timers keep running. EOF cancels retries and preserves a pending dial
error.

In the browser and the desktop window, a bar above the command line counts down to the
next try and shows which try it is. **Try now** connects at once. **Stop trying** cancels
the wait or the try in progress, also when a script asked for it. When Mist does not try
again, the bar says "Disconnected." and offers **Reconnect**. If you are not looking at
Mist when a lost game returns, you get [an
alert](preferences.md#focus-alerts-and-notifications).

When the game ends the session, browser and desktop windows stay open with its last text.
Terminal and piped runs exit. Type `/reconnect` to connect again, or press **Alt+R** in
the browser or desktop window. Profiles with a saved password log in again, and passkey
profiles open the browser again. A typed SSH password is not kept, so restart those
profiles. The desktop window ignores a browser refresh (F5 or Ctrl+R), so the game stays
open.

If the very first TCP connection is refused, the client exits, even with `--reconnect`. A
script can prevent that: it can retry, or call `disconnect()` to stay offline in an
interactive profile.

`--reconnect` also retries interrupted TLS handshakes and timeouts, but never certificate,
SSH host key or login failures. A window or interactive terminal stays open after a failed
handshake that isn't retried, and waits for `/reconnect`. If the handshake of its first
connection fails, it always waits, unless a script retries.

Data that cannot be read, such as damaged compression, counts as a dropped connection.
Your text and scripts stay, but the retry limit then resets only after a minute online.

The launcher keeps an unlocked key in memory until the game window closes. Terminal SSH
reconnects need an agent or an unencrypted key.
