# When something goes wrong

Look for the message or the symptom below. If nothing fits, see
[Report a problem](#report-a-problem).

`mist` in the commands below means `./mist` on Linux and `.\mist.exe` on Windows, run
from the M\*st folder.

## See what works on this connection

Open **Help → Connection health**. It lists the connection and whether it is
encrypted, the SSH channel, GMCP, vitals, room data, the window width the game was
told, packages and script errors. Where something can be fixed, it says how or has a
button for the right setting.

On Tsunami's plain SSH shell, one button types `gmcp text on` for you. Log in before
you press it. M\*st never sends that command by itself.

The panel closes while the game asks for a password.

## M\*st does not start

- **Windows shows a warning.** The programs are not code-signed. Compare the
  archive's SHA-256 checksum with the one on the release page before you go on.
- **No window on Windows.** Install the
  [WebView2 Evergreen Runtime](https://developer.microsoft.com/microsoft-edge/webview2/).
- **A missing library on Linux.** Install GTK 3, WebKitGTK 4.1, D-Bus
  (`libdbus-1.so.3`) and the PCRE2 8-bit library (`libpcre2-8.so.0`).
- **"GLIBC_2.39 not found" on Linux.** Your system is too old for the download. It needs
  Ubuntu 24.04, Debian 13, Fedora 40 or newer. On an older system, build M\*st yourself.
- **"Could not verify the portable folder."** Start `mist` (`mist.exe`), not a
  program inside `versions`. If you did, files are missing or changed: unpack the
  download again into a new folder and copy your `data` folder there.
- **It broke after an update.** Close M\*st and run `mist --rollback` to go back to
  the previous version.
- **The window is partly off the screen.** On Windows, select it with **Alt+Tab** and
  press **Win+Up**.

## The game does not connect

- **"Could not reach HOST:PORT".** Check the address and the port. The
  suggested ports 443, 23 and 22 are only common defaults; most games use their
  own, so look on the game's website. The game can also be down, or a firewall
  can block the port.
- **Connected, but nothing readable appears.** The transport is probably
  wrong. A TLS port needs **TLS** and a plain port needs **Telnet**.
- **"Trust this certificate?"** or **"could not be confirmed".** M\*st says why, for
  example that the certificate has expired or was made by the operator. Compare the
  fingerprint with the one the game publishes, then
  [trust it for this game](terminal.md#when-the-certificate-is-not-accepted) or cancel.
- **"The certificate … has changed".** The server has a new certificate, or someone is
  between you and the game. Ask the operator. If the change is real, open **Advanced
  connection settings** in the launcher, choose **Remove trusted certificate** and
  connect again.
- **An error that names the proxy.** M\*st reached no game because the
  [proxy](terminal.md#proxy) did not answer or refused. Check its address, port, user
  name and password. M\*st does not connect around it.
- **Letters show up wrong.** Choose the game's
  [character set](encodings.md) under **Options → Session → Server encoding**.
- **The connection dropped.** Press **Alt+R** or type `/reconnect`. In the desktop
  window F5 does nothing and Ctrl+R opens the command history.

## SSH

- **"unknown SSH host".** Compare the fingerprint with the one the game
  publishes, then [trust it](terminal.md#ssh).
- **"SSH host key changed".** The server has a new key, or someone is between you
  and the game. Ask the operator. If the change is real, delete the game's line
  from `mist/ssh/known_hosts` ([where it is](backup.md#ssh-hosts-and-certificates-you-trust))
  and connect again.
- **"Could not unlock the SSH key."** The passphrase is wrong. M\*st cannot
  recover a lost one. Make a new key and give its `.pub` file to the game.
- **"cannot connect to Windows OpenSSH agent".** Start the Windows service
  `ssh-agent`, or choose **Private key file** instead of **SSH agent**.
- **"The game refused the SSH subsystem … M\*st is using the plain SSH shell
  instead."** You can play, but GMCP may not work, so vitals and the map may not
  update, and the game cannot learn your window width. Check **SSH subsystem** in
  the connection's settings. For Tsunami it is `telnet@thebigwave.net`. A Tsunami
  connection with no subsystem shows a similar notice.

## Logging in

- **"Automatic login is off until you open this profile again."** The game closed
  the connection right after M\*st sent the saved login. Check the name and the
  password, then close the game window and open the profile again.
- **"No login is saved for this profile and server."** A saved login belongs to one
  profile, address, port and transport. After changing any of them, or on
  another computer, [save it again](../desktop/README.md#saved-passwords).
- **"Tsunami browser sign-in did not finish".** Try again and finish the sign-in in
  the browser page that opens.

## Profiles

- **"This profile is already open."** Use the window that has it open, or close it.
- **"This name already has profile data."** An earlier game with this name left its files.
  Choose another name, or select the game under **My games** if it is still there.
- **"The saved profiles did not match the changes."** Another launcher changed
  the list. Reload the list and make your change again.
- **"Your rules file is damaged." or "Your package list is damaged."** The game opened
  without it and kept a copy. See [a damaged file](backup.md#a-damaged-file).
- **"The game client stopped before opening the console."** Often a file in the
  profile is missing: a map, a script or a package. Check **Options**. To
  see the exact error, [start the profile in a terminal](terminal.md).

## Packages and scripts

- **A package or script stops the profile from opening, or freezes it at once.** Close the
  game, tick **Safe start** beside **Connect** and connect. Nothing of yours runs. Switch off
  the package or script and open the game again. See
  [safe start](automation-editor.md#safe-start). Packages that an older version added in the
  launcher have their own option: **Options → Session → Skip legacy startup packages**.
- **M\*st stops responding, or says "Scripts are busy".** A script is stuck or has a
  lot to do. If M\*st names it, choose
  [**Stop this script**](automation-editor.md#stop-one-script) to end that one and
  switch it off. Or press **Ctrl+Alt+S** for an
  [Emergency stop](automation-editor.md#emergency-stop) of all scripts. The window and
  its text stay. Correct the script, then turn it on again or resume. If the bar says
  that the script does not stop, a further Emergency stop
  [ends M\*st for this game](automation-editor.md#if-a-script-does-not-stop).
- **A script or package behaves differently from Mudlet.** The port is unfinished.
  See the [differences](script-conversion.md) and
  [community package results](catalogue-results.md).
- **"Could not save your rule changes."** The disk is full, or the profile folder cannot
  be written. Free some space or fix the folder. M\*st tries again every 30 seconds and
  when you close the game, and says when the rules are saved again.
- **"Another window or program changed your rules file."** Two windows of one profile
  were open and both changed rules. The later one keeps its rules in a second file, which
  the message names. The next start opens the first file. To use the second one instead,
  close the game and give it the first one's name.

## Maps

- **No rooms appear.** The game must send room data over GMCP, or a mapping
  package must read the room text. Without either, [load a map file](map-tools.md#load-a-map-and-walk-a-route).
- **The map lost its changes.** M\*st never saves over a **Map file** that you chose
  yourself. Use **Save map copy** in the map tools. Without a chosen file it
  [saves by itself](map-tools.md#keeping-the-map-between-sessions).

## The browser console on your own computer

- **The page does not open, or says it cannot read a file.** Some browsers may not
  read your home folder. Open the address printed in the terminal, or start
  with `--web --no-browser`. See [browser sandboxes](console-launch.md).

## Report a problem

Open an issue on [GitHub](https://github.com/rainearii/mist/issues) with:

- the release number, which `mist --portable-status` prints, and the source
  commit, which `mist --terminal --version` prints
- your system, for example Windows 11 or Fedora 43
- what you did, what you expected and what happened
- the exact text of any message

Remove passwords and private chat from logs, recordings and pictures first.
Report a security problem [privately](../SECURITY.md) instead.

On Windows you can turn on a [debug console](windows.md#live-debug-console)
that shows Lua errors and other messages.
