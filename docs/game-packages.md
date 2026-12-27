# Packages and maps a game offers, and making your own packages

## When a game offers a package

Some games offer a package with a map, health bars or buttons. M\*st asks first
and downloads nothing until you answer. The question shows the package's name,
its version, the site it comes from and the game's own description, if it sent one.
A package can change how M\*st looks and can run scripts on your computer. Install
one only if you trust the game.

| Answer | What happens |
|---|---|
| **Not this time** | Nothing is installed. The game may ask again next time you start M\*st. |
| **Never install this one** | Nothing is installed. This game cannot ask about this package again. |
| **Install this time** | Installs it now. You are asked again when a new version comes out. |
| **Always install from this game** | Installs it now, and later versions from the same place without asking. |

"Always" and "never" cover one package from one game. "Always" asks again if the
package comes from another address, has another name inside, would replace a package
you got elsewhere, even a disabled one, or if you removed it yourself. In the address, only a folder
named after the version may change. It is not offered for a plain
`http` download, because someone on the network could change the file.

The file can hold a package with another name than the game gave. M\*st then shows
the real name and asks again before anything in it runs, even if you chose "Always".
Names that differ only in upper and lower case count as the same package.

"Always" also asks again while your connection to the game is not encrypted,
because someone on the network could pose as the game. Use TLS or SSH if the game
has it.

You can keep playing while the question is open. What you type still goes to the
game and does not answer it.

To change an answer later, open **Toolbox → Package Manager → Game choices**. To
remove a package you installed, use **Installed**.

Your answers are in `mist/offers/packages.json`, beside the
[SSH hosts you trust](backup.md#ssh-hosts-and-certificates-you-trust) and outside the profile.

### In the terminal

M\*st prints the offer. Answer with one of these:

    /package install
    /package always
    /package later
    /package never

If the question appeared or changed just as you typed, M\*st asks you to type the
answer again.

If you use a proxy, `/package proxy off` ignores all offers while you do, and
`/package proxy on` allows them again.

`/package choices` lists what you chose for this game. `/package ask NAME`
forgets the choice for one package. Until a game has offered something, lines
that start with `/package` go to the game.

### What M\*st refuses

- Addresses that are not `http` or `https`, or that contain a login.
- Addresses on a private network, also after a redirect, unless the game itself
  is on that network. Through a proxy M\*st cannot tell, so it refuses them.
- A redirect from `https` to `http`.
- Files over 48 MiB and files the Package Manager would refuse.
- Too many offers: four can wait, and five questions or automatic installs fit in
  ten minutes.

If the game uses a [proxy](terminal.md#proxy), the question says that the download
does not, so the website sees your own address. It then has one more answer:
**Ignore all offers while I use a proxy**. That covers every game you reach through
a proxy and also stops packages you chose to always install. To allow offers again,
open **Package Manager → Game choices → Games through a proxy**.

An offer that arrives while you type a password waits until you are done.
Recordings and scripts cannot make an offer, and scripts and assistants cannot
answer one. The
[browser version](browser.md) cannot install packages from a game. It says so and
goes on.

### For game builders

M\*st reads the same messages as Mudlet. Over GMCP:

    Client.GUI {"version":"2.4","url":"https://play.example.com/harbour.mpackage","description":"Adds a map and health bars."}

The older form, a version and an address on two lines, also works over GMCP, and
over ATCP when GMCP is off. The file name becomes the package name. `description`
is an extra for M\*st: plain text, up to 600 characters. With `"upgrade":false`
a player who has the package is not asked about new versions. Scripts see the
usual `gmcp.Client.GUI` data and the `sysInstall` events.
`setConfig("acceptServerGUI", false)` turns offers off for a profile.

## When a game offers a map

Some games have a ready-made map of their world. M\*st shows where it comes from
and downloads nothing until you answer. You can keep playing while the question
is open.

| Answer | What happens |
|---|---|
| **Not this time** | Nothing is downloaded. The game may ask again next time you start M\*st. |
| **Never ask for this game** | Nothing is downloaded, and this game's map is not offered again. |
| **Download the map** | Downloads it and uses it. |

If you already have a map with rooms, the question says how many. The last answer
is then **Back up my map and replace it**. M\*st saves your map as
`map-before-download-1.dat` (then `-2`, and so on) in the profile's `map` folder
before it uses the new one. To go back, run this in a script:
`loadMap("map/map-before-download-1.dat")`.

Your map stays as it is if the download fails, stops halfway or is not a map that
M\*st can read, or if the backup cannot be saved.

You can also get the map yourself. Open the map and choose **Download map from the
game**. The button is there once the game has said where its map is, also after
"not this time" and "never". The same question opens first.

In the terminal, answer with `/map download`, `/map later` or `/map never`.
`/map download` also opens the question again. Until the game has offered a map,
these lines go to the game.

M\*st asks again on a later visit only if the game names another address or your
map is empty. Your answers are in `mist/offers/maps.json`, outside the profile.
Accepting a download takes back an earlier "never".

The rules for addresses, redirects, proxies and passwords are the same as for
[packages](#what-mst-refuses). A map can be up to 32 MiB. It is either Mudlet's
XML format (MMP) or a binary Mudlet map. M\*st goes by the content, not by the
file name. If you chose to ignore all offers while you use a proxy, maps are not
offered either. A package question always comes first.

For game builders: send this over GMCP, as for Mudlet.

    Client.Map {"url":"https://play.example.com/maps/map.xml"}

Scripts see `gmcp.Client.Map`. After a successful download they get
`sysMapLoaded`, `sysMapDownloadEvent` and `sysMapDownloaded`, without arguments.
`setConfig("acceptServerGUI", false)` is about packages and does not stop the map
question, as in Mudlet.

## Make a package

**Toolbox → Package Manager → Make a package** puts your own rules in a file that
M\*st and Mudlet can install.

1. Tick the triggers, aliases, timers, keys, scripts and buttons to include.
   Ticking a group takes everything in it.
2. Fill in the name. The title, version, author, description and icon are optional.
3. Add pictures, sounds or other files that your scripts use. Scripts find them
   in `getMudletHomeDir().."/PACKAGE NAME/"`.
4. Choose **Review** and read what is included. Scripts can contain passwords,
   character names or messages, and anyone who gets the package can read them.
   Items that mention a password or login are opened for you.
5. Tick the box and choose **Save package**.

The file is saved in `exported-packages` in the profile folder. You can also
download a copy. M\*st asks before it replaces a file.

Saved logins, settings, logs and known servers are never added, and files with
names like that are refused. Only rules you saved in the editor can be included,
not temporary ones that a script makes while it runs. Mudlet has no timer that
runs once or at a set time, so those are saved switched off. M\*st leaves out
switched-off rules when it installs a package.
