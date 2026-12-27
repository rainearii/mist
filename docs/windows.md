# M\*st for Windows x64

There are two downloads with the same programs.

- **Setup** (`mist-windows-x86_64-N-setup.exe`) installs M\*st for your Windows
  account in `%LOCALAPPDATA%\Programs\Mist` and adds it to the Start menu. You can
  choose another folder. Run a newer Setup to update. To remove M\*st, use
  **Settings → Apps**. Your games and settings stay in the `data` folder there.
- **ZIP**: extract all of it to a new folder you can write to, such as a subfolder of
  Documents, and run mist.exe. Keep the versions folder and its DLLs in place. It
  adds nothing to Windows.

To move from the ZIP to Setup, close M\*st and copy the contents of your old `data`
folder into the new one.

The build is unsigned, so Windows may show a warning. The desktop uses the Microsoft
Edge WebView2 Runtime. If it is missing, install the Evergreen Runtime from
https://developer.microsoft.com/microsoft-edge/webview2/

## Bringing your rules from MUSHclient

To create a connection, choose **More → MUSHclient world…** in the
launcher. Check the host and port, choose the transport, then save a new
profile. Login details stay in the original file.

Connect to your game, then choose Toolbox → Script editor (Alt+E) →
Import XML. Select a trusted .MCL file and review one section at a time.
Check “Only skipped rules and warnings” for anything that needs manual
attention. Choose “Keep original groups” to retain named folders.

Imported rules are on unless they are off in the file. Review each command
and shortcut, then click “Save and apply” to use them. An Insert macro
edits your command line. A Send now macro sends its command immediately.

Both downloads include docs/automation-editor.md with examples, supported
formats and limits. Open it in a text editor and search for
“Import MUSHclient XML”. Automatic updates only replace the versioned programs
and runtime files, so older installations may lack these guides.

## Packages

After connecting, open Toolbox → Package Manager or press Alt+O.
Choose Explore to browse the catalogue, or Install from file to select
a local .mpackage, .zip or Mudlet .xml file. Review it before confirming.
Packages can run Lua with access to your files. Installing or removing
a package reloads profile Lua while keeping the game connection open.

If a package from an older launcher blocks startup, select that profile
and choose Options → Session → Skip legacy startup packages. Connect to
try it once, or Save to unlink the old references without deleting files.

## Live debug console

The debug console is a second window for finding problems. It is off at
first. To turn it on, open **Troubleshooting** in the connection window,
select "Open the debug console with M\*st" and restart M\*st. The choice is
kept as an empty file next to mist.exe, `enable-debug.txt` for on and
`disable-debug.txt` for off. To decide for one start only, set
`MUD_DEBUG_CONSOLE` to 1 or 0 before starting mist.exe.

Up to release 132 the console opened by itself. Updates do not replace
mist.exe, so an older folder keeps doing that until you clear the
Troubleshooting box or replace mist.exe with the one from a newer ZIP.

On Windows 11 24H2 or later, mist.exe opens no console window when started
from Explorer or a shortcut. Older Windows versions, and a mist.exe from
release 137 or earlier, show one for a moment before the connection window.

Each line starts with the time in UTC. FS1 shows changes anywhere under
the portable directory, including profiles, packages, maps, logs and
WebView2 caches. File names are relative to the displayed root. When you
supply an external --home directory to the portable graphical launcher,
the console also monitors that directory if it exists. It never scans
file contents. Files outside these roots are outside the watch.

APP lines show launcher and game diagnostics, including Lua errors,
debugc and printDebug. Only share the lines you need. Paths and script
messages can contain personal information. This console does not write
a log file.

Save a profile or change a setting to try it. An atomic save can produce
several messages including a temporary file and two parts of a rename.
Windows can combine or delay notifications and also reports writes by
other programs. An overflow means some changes could not be listed.
Lines marked rescan come from a second check of file sizes and write times
roughly once a second. It skips junctions and symbolic links, and stops at
50,000 entries. Files created and removed between checks can go unseen if
Windows misses both events.

You can close the console at any time. The game keeps running.

## Quick checks in PowerShell

Run these commands from the extracted folder.

    .\mist.exe --portable-status
    .\mist.exe --terminal --help

To check the interactive terminal see windows-terminal.md. If the desktop
cannot start, report the Windows version, any error dialog and the last
few relevant console lines. Avoid sharing passwords or private URLs.

## Windows updates

The launcher asks the address in updates.json, beside mist.exe, for a newer
version. It needs no account. Before it activates a version it verifies the
manifest signature, platform, release number, sizes and SHA-256 hashes.

The launcher checks for new Windows releases when opened without
arguments. Failed checks leave the current build in place. Use the Updates
panel to disable checks or run .\mist.exe --disable-auto-update.
For a manual check use .\mist.exe --check-update. To restore the
previous version after an update, close the client and run
.\mist.exe --rollback.

## Live MCP testing

See MCP.md for the optional local bridge and Tailscale launch instructions.
Add --profile "Tsunami" --mcp-mode read-only after the assistant IP to skip
both prompts. Use LUA only to grant code execution on your account.
MCP is off by default. For an assistant on the same PC, choose
Options → Preferences → AI access (MCP) after connecting. Read only is
the default. Tick Start automatically for this profile and server on
this PC to keep it on. Each start generates a new Windows-protected key, which the
command from Preferences finds by itself. If you set up MCP-Bridge.ps1
instead, restart it after each start. Stop MCP to revoke local access.

## Window opens partly off-screen

Mist checks the visible launcher and game window once after startup.
It moves a clipped frame into the current monitor's work area and shrinks
it only when the entire frame is too large. It skips minimized, maximized
and fullscreen windows.

If the title bar is out of reach, select the game with **Alt+Tab** and
press **Win+Up** to maximize. When reporting a recurring issue, include
the build number, monitor resolution, Windows display scaling and whether
the launcher or game window was affected.
