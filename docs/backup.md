# Back up, move or restore your games

Close every M\*st window before you copy anything. An open game still writes to its
files.

## The downloaded version

Everything you made is in the `data` folder beside `mist`. The Windows Setup puts it in
`%LOCALAPPDATA%\Programs\Mist\data`, and removing M\*st leaves it there. Copy that folder to
make a backup. To move to another computer, copy the whole M\*st folder. For
another system, such as Windows to Linux, unpack that system's download and copy
only `data` into it. The list of trusted SSH hosts is in a different place on each
system, so [move that file too](#ssh-hosts-and-certificates-you-trust).

To restore, close M\*st, rename the current `data` folder and put the copy in its place.

## A version you built yourself

The files are in `.mud-client` in your home folder, unless you started M\*st with `--home`.

## What is in it

| File or folder | Contents |
|---|---|
| `connections.json` | your list of games |
| `theme` | Light, Dark or Auto |
| `profiles/NAME/` | everything that belongs to one game |
| `profiles/NAME/mist-automation.json` | aliases, triggers, timers, keys and scripts |
| `profiles/NAME/SavedVariables.lua` | saved [variables](variables.md) |
| `profiles/NAME/variables.json` | which variables you chose to save or hide |
| `profiles/NAME/map/` | the map, saved by itself after changes |
| `profiles/NAME/logs/` | transcripts, if you turned them on |
| `profiles/NAME/replay-*.dat` | recordings, if you made any |
| `profiles/NAME/snapshots/`, `current/` | copies made by [`saveProfile()`](preferences.md#portable-profile-snapshots) |
| `profiles/NAME/.mist-packages/` | the packages you installed, and the list of them in `manifest.json` |
| `profiles/NAME/.mist-backups/` | [dated copies](#go-back-to-earlier-rules) of the rules and the package list |
| `profiles/NAME/*.damaged-DATE.json` | copies of [damaged files](#a-damaged-file) |
| `profiles/NAME/.mud-backup-*` | files that a repair or a removal set aside |

Packages keep their own files in the profile folder too.

Transcripts, recordings and command history can contain private chat.
Keep a backup as safe as the original.

## What is not in it

- **Saved passwords,** for games and for proxies. Windows keeps them in Credential Manager for your Windows
  account. Enter them again on another Windows PC. M\*st cannot save passwords on Linux or macOS.
- **SSH private keys.** M\*st only remembers where the file is. Back up the key
  itself, and choose it again if its location changes.
- **Files you chose from other folders,** such as a map, a script or a package.
  M\*st remembers their location only.

## SSH hosts and certificates you trust

M\*st keeps the keys of the SSH servers you trust in `mist/ssh/known_hosts`, and the
[certificates you trust](terminal.md#when-the-certificate-is-not-accepted) in
`mist/ssh/trusted_certificates`, outside the profiles:

| Version | Location |
|---|---|
| Download, Windows | `data\home\AppData\Local\mist\ssh` |
| Download, Linux | `data/config/mist/ssh` |
| Own build, Windows | `%LOCALAPPDATA%\mist\ssh` |
| Own build, Linux | `~/.config/mist/ssh` |
| Own build, macOS | `~/Library/Application Support/mist/ssh` |

Both files are the same on every system. After moving from Windows to Linux, copy them from
the Windows location to the Linux one. Without them, M\*st asks you to check each server's
fingerprint again.

## Copy one game

Copy its folder from `profiles`. On the other computer add a game with the same name
in M\*st and choose **Save**. Close M\*st, then put your copy in that computer's `profiles` folder.

To give somebody only the address and settings of a server, [export a
preset](../desktop/README.md#share-a-server-preset). It has no login or scripts.

## Go back to earlier rules

M\*st copies your rules (aliases, triggers, timers, keys, buttons and scripts) and your
package list before your first change of a day. It keeps the last ten copies of each and
makes none when nothing changed. Edits in the launcher are copied too.

To go back, connect to the game, open **Toolbox → Backups**, choose a copy and select **Restore…**.
M\*st copies what you have now first, so you can undo it: restore the newest copy.

- Restored rules replace all present ones at once. Changed scripts run, unless the game is in
  [safe start](automation-editor.md#safe-start). If a game breaks when it opens, use safe start first.
- A restored package list reloads the profile. A copy lists packages but does not contain them.
  M\*st refuses it if one of the packages is no longer in the profile folder.

If a copy cannot be made, for example on a full disk, M\*st warns you and saves your change
anyway. A restore stops instead. The copies do not contain the map, saved variables,
transcripts, recordings or passwords. They are on the same disk, so make your own
backups too.

You can also make a copy yourself while you play. Make an [alias](automation-editor.md)
whose script is `saveProfile()`. Each use saves the settings and automation, but not the
map, packages, history or passwords. To try one, open **Options → Scripts →
Restore a snapshot** in the launcher and choose **Recent snapshots…**. It applies to
[one connection only](../desktop/README.md#restore-a-profile-snapshot-for-one-connection).
Your usual rules return the next time you connect.

## A damaged file

If `mist-automation.json` or `.mist-packages/manifest.json` cannot be read, the game still
opens. The game window names the file. M\*st first copies it to a new name in the same
folder, such as `mist-automation.damaged-2026-12-25.json`, and never writes over a copy.

- Without its rules file, the game starts without your aliases, triggers, timers, keys,
  buttons and scripts. [Restore a backup](#go-back-to-earlier-rules), or close the game, repair
  the copy and give it the old name.
- Without its package list, the game starts without packages. Restore a backup of the list, or
  install them again in the Package Manager. Packages from the launcher or the command line are listed there as
  disabled, because you may have disabled them before.

If the copy cannot be made, the original stays as it is and nothing is saved over it
while you play.

A file from a newer M\*st is not damaged. It is not copied or changed. The game starts
without its rules or packages, and you need to update M\*st to use or change them.

## Rename or remove a game

Neither one moves or deletes the files. After renaming a game M\*st uses a folder with
the new name, and the old folder stays. Delete an old folder yourself when
you are sure that you do not need it.
