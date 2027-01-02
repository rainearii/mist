![Mist. Live your next adventure word by word. An open-source client for online text games.](docs/banner.png)

# M\*st

M\*st is a client for online text games. Pick a game from the list or type in an address,
and start playing.

It started from [Mudlet](https://github.com/Mudlet/Mudlet) and owes a lot to the people who
made it. If you already play with Mudlet, many of your scripts, packages and maps will work
here too. The [porting notes](PORTING.md) list what doesn't yet.

![A made-up game with the chat panel and the map open](docs/desktop.png)

## Download

[Releases](https://github.com/rainearii/mist/releases) has builds for 64-bit
Windows, Linux and Android.

- **Windows:** run the file that ends in `-setup.exe`. It installs M\*st for you alone, adds
  it to the Start menu and needs no administrator rights. Windows may show a warning the
  first time, because the programs are not code-signed. M\*st needs the Microsoft Edge
  WebView2 Runtime, which most PCs already have. See the [Windows guide](docs/windows.md).
- **Windows without installing:** unpack the archive to a folder you can write to and run
  `mist.exe`.
- **Linux:** unpack the archive to a folder you can write to and run `mist`. You need a
  64-bit x86 system with glibc 2.39 or newer, such as Ubuntu 24.04, Debian 13 or Fedora 40,
  plus GTK 3, WebKitGTK 4.1, D-Bus and the PCRE2 8-bit library.
- **Android:** open the `.apk` file and let Android install it. See
  [M\*st for Android](mobile/android/README.md).
- **macOS** and iPhone have no build yet.

Before you open the file, compare its SHA-256 checksum with the one on the release page.

There's also a [browser version](docs/browser.md) that a game can put on its website, so its
players don't have to install anything.

On Windows and Linux, your games and settings stay in the `data` folder beside the program.
There, M\*st also looks for a newer version when the connection manager opens, checks its
signature and uses it at the next start.
[Updates](docs/portable.md#updates-from-github) explains how to turn this off.

## Start playing

Run `mist` and pick a game under **Find games**, or enter a game's address and port and choose
TLS, SSH or Telnet. Then choose **Connect**. [Playing in the desktop window](docs/getting-started.md) shows the rest.

![The list under Find games, with a game selected](docs/find-games.png)

## Getting help

[When something goes wrong](docs/troubleshooting.md) covers common problems. For
anything else, [open an issue](https://github.com/rainearii/mist/issues).
Report security problems privately, as [SECURITY.md](SECURITY.md) explains.

## Guides for players

- [Playing in the desktop window](docs/getting-started.md)
- [Back up, move or restore your games](docs/backup.md)
- [Settings, fonts and command history](docs/preferences.md)
- [Maps](docs/map-tools.md) and [exploring areas](docs/atlas.md)
- [Aliases, triggers, timers and keys](docs/automation-editor.md)
- [Highlights](docs/highlights.md), [shortcuts](docs/action-search.md) and [earlier output](docs/scroll.md)
- [The chat panel](docs/chat-panel.md)
- [Notes for each game](docs/notepad.md)
- [Files of a game](docs/files.md), and [how a game can offer them](docs/game-editing.md)
- [Colors for color-blind players](docs/color-vision.md)
- [Playing with a screen reader](docs/screen-reader.md)
- [Recordings and replay](docs/replay.md)
- [Connection manager: SSH keys, tabs and saved passwords](desktop/README.md)
- [The portable folder and updates](docs/portable.md)
- [Windows](docs/windows.md)
- [Playing in a terminal](docs/terminal.md) or in
  [a browser on your own computer](docs/local-browser.md)
- [Coming from MUSHclient](docs/mushclient-world.md)
- [Sign in with a passkey](docs/passkey.md)
- [Let an AI assistant read or test a live profile (MCP)](docs/mcp.md), off by default

## Packages and scripts

- [Packages and modules](docs/packages.md)
- [Startup scripts and examples](docs/lua-examples.md)
- [Script functions](docs/api.md)
- [Named scripts and events](docs/scripts.md)
- [Differences from Mudlet for scripts](docs/script-conversion.md)
- [Which community packages work](docs/catalogue-results.md), tested with build 115,
  most of them only at startup

## For game owners

You can [host M\*st for your players](server/README.md) and
[allow only your game](server/README.md#allow-only-your-game).
Your players can [sign in with a passkey](docs/passkey-gateway.md) if your website uses them.
You can also [ask to have your game listed](games/README.md) and put a
[badge](games/README.md#badges-for-your-website) on your website.

## For developers

- [Contributing](CONTRIBUTING.md)
- [How the code is organized](docs/code-overview.md)
- [Testing](docs/testing.md)
- [Porting notes](PORTING.md)
- [Security review](docs/security-audit.md)
- [Changes](CHANGELOG.md)

Two plans are not finished: [OpenID Connect sign-in](docs/oidc.md) and
[Steam](docs/steam.md).

## Licence and credit

The code is GPL-3.0-or-later, see `COPYING`.

The M\*st icon is not covered by the GPL. You may copy and share it unchanged as
part of Mist, or to refer to it. A changed version of Mist must use its own icon.
[brand/README.md](brand/README.md) lists the files.

This is a derived work of [Mudlet](https://www.mudlet.org), copyright by Heiko
Koehn, Vadim Peretokin, Stephen Lyons, Ahmed Charles and the other Mudlet authors,
used under the GNU GPL version 2 or later. Ported from Mudlet commit
[`e78d575`](https://github.com/Mudlet/Mudlet/tree/e78d575159428c54c6b283ccdb7ce25d8a5ecd93). The original Lua library is under `crates/mud-lua/vendor/mudlet-lua/lua`. M\*st is a separate
project, not affiliated with or endorsed by Mudlet.

The [bundled Hack fonts](crates/mud-client/fonts/Hack.zip) are unmodified
[Hack v3.003](https://github.com/source-foundry/Hack/tree/v3.003) typefaces.
The archive includes the original [MIT and Bitstream Vera notices](https://github.com/source-foundry/Hack/blob/v3.003/LICENSE.md).
Optional Google Fonts downloads retain their own SIL Open Font License
and copyright notices. See the [font manifest](crates/mud-client/fonts/packs.json)
for the exact source files and hashes.

Most games under **Find games** on the desktop and on Android come from [MUIndex](https://mu-index.com)
([source](https://github.com/SharpMUSH/MUIndex)), licensed under
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). M\*st loads that list when you
open the tab, and shows a selection of the games and their details. MUIndex connects to the games to see whether
they answer. Descriptions, genres and many player counts are what the games say about themselves, or come from
other lists. Neither MUIndex nor M\*st verifies those. MUIndex does not endorse M\*st.
