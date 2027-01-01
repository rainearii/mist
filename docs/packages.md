# Packages and modules

Once connected, open [Package Manager](../desktop/README.md#manage-startup-packages) from
**Toolbox** or press **Alt+O**.

- **Explore** has 242 pinned packages.
- **Install from file** reviews a local archive or XML export. A `.zip` or `.mpackage` can be up to 2 GiB,
  and up to 4 GiB unpacked, with 12,000 files of 16 MiB at most. Everything in it that is not a PNG
  picture can take 64 MiB in all. The browser version takes files of up to 768 MiB, or 1 GiB unpacked.
- **Installed** lists this profile’s packages, also disabled ones, marked Disabled.
  **Enable** reviews one and turns it on again.
- **Updates** lists available changes.

A package replaces one with the same name, and the review says so. Upper and lower case
make no difference. Names with hidden characters, such as ones that reverse the text, are
refused, and so are packages whose patterns would take more than 16 MB of memory. A
package that already has such a name shows them as codes, like `[U+202E]`, and can be
disabled.

Installing, disabling or enabling packages reloads the profile’s Lua on the existing
connection. The main console keeps its text. Startup scripts can run again.

A game can also offer a package. M\*st asks you first. To share your own rules, use
**Make a package**. See [packages a game offers, and making your own](game-packages.md).

To let Lua install a local archive during play, pass
`--allow-package-install PATH` for each approved file. See
[runtime packages](runtime-packages.md) and [downloads](script-io.md).

## Packages from the command line

In these examples `mist` is the program from the [download](../README.md#download):
`./mist` on Linux, `.\mist.exe` on Windows. Relative paths start in its `data` folder.
In a source build use `target/debug/mist-client` instead of `mist --terminal`.

Inspect a package without running its scripts or opening a connection. The report counts
active scripts, aliases, triggers and timers, and identifies unsupported trigger and timer
definitions. It reads local archives up to 2 GiB with the Package Manager’s indexed PNG
reader. Startup `--package` stops at 48 MiB. Install larger archives through **Toolbox →
Package Manager**.

    mist --terminal --inspect-package GameUI.mpackage

Load trusted packages in command-line order before the startup script.

    mist --terminal localhost 4000 --home ./demo-profile --package GameMapper.mpackage --package GameUI.mpackage

**Only use trusted packages and profiles.** Lua can run local commands, read files, make
network requests and write settings. Active XML triggers can respond to game text and
active timers start automatically. Either can send commands. Use a separate test profile.
Each package gets a directory for generated files. Lua reads archive resources on demand.

At startup, name each package or supply a list. To remember local archives, use a trusted
list file.

    mist --terminal localhost 4000 --package-list ./packages.json --package GameUI.mpackage
    mist --terminal localhost 4000 --package-list ./packages.json
    mist --terminal --package-list ./packages.json --forget-package GameUI

Keep the list private and under your control. It stores absolute paths and SHA-256
digests. A missing or changed archive stops startup. After verifying a replacement, pass
it with `--package` and the same list to update its entry by package name. Forgetting an
entry leaves the archive and generated files in place.

The terminal runs widget code without showing the widgets. Add `--web` or use the desktop
launcher to see them. A trusted package can load a bundled package, such as a mapper
inside a UI package.

## Modules

Use `--module ./Travel.xml` or `--module ./Travel.mpackage` to load a
trusted [local module](modules.md). Run `reloadModule("Travel")` in
Lua to refresh definitions while connected. Use `enableModuleSync("Travel")`
to follow edits to the trusted file automatically.

Add `--module-list modules.json` to remember trusted modules, their startup
order and their file digests. Use the same list on later launches. To check
the files offline without running scripts, use
`mist --terminal --module-list modules.json --verify-modules`.

## Community packages

**Explore** in the Package Manager lists the packages in
[Mudlet's public repository](https://github.com/Mudlet/mudlet-package-repository). M\*st asks GitHub for
the current list when you open Explore, once a day at most. GitHub then sees your network address.
Games opened from the connection manager share one saved list, `explore-packages.json`. Without a
connection manager each profile has its own. If GitHub cannot be reached, you see the last saved list or the one that
came with M\*st, and M\*st asks again after an hour at the earliest.

M\*st knows the checksum of the packages it was tested with and refuses a download that differs.
A package that is new or has changed since is marked "Not tested with M\*st". Mudlet's list has no
checksums, so M\*st cannot tell whether such a download is what its author published. **Review**
shows what is in a package before you install it. Sixteen packages that [did not start by themselves](catalogue-results.md)
are left out until they have a new version.

The browser version shows the list that came with it and cannot download packages from it yet.

See the [catalogue test results](catalogue-results.md) for individual
package and module startup checks and the [offline test procedure](catalogue.md)
for their scope and limitations. The [optional copy tool](catalogue.md#optional-corrected-copies)
addresses known bugs in three specific versions. A separate
[arithmetic module](arithmetic.md) supplies `doMath` for profiles
missing an evaluator.

## Artwork and map data for a UI package

By default the client fetches no artwork over the network. Add one of these options when
loading a trusted package that lists its artwork.

- `--asset-dir DIR` reads .mpackage files from a local mirror, never from the network.
- `--download-assets` lets the package fetch the HTTPS URLs listed in its
  asset-manifest.json. A large UI package can request several hundred MB on first use.

For example, with a local mirror you can run

    mist --terminal localhost 4000 --home ./demo-profile --package GameUI.mpackage --asset-dir ./assets

Each archive must match the trusted manifest's SHA-256 and byte count. Verified files go
in a new directory under the profile. Load the UI package on startup with `--package` or
`--package-list`. Installed artwork can be reused offline.

If the package downloads a bundle again because files are missing, the new copy replaces
the damaged one. The old directory is kept in a `.mud-backup-` folder in the profile. A
directory without the bundle's own marker is never replaced.

## Check and repair installed artwork or maps

Close the client and list the bundles declared by the trusted UI package. Replace `NAME`
below with a bundle name from the first column. The list checks installation markers only.
`verify` compares each declared file with a verified local archive, even when file sizes
still match.

    mist --terminal --asset list --home ./demo-profile --package GameUI.mpackage
    mist --terminal --asset verify NAME --home ./demo-profile --package GameUI.mpackage --asset-dir ./assets
    mist --terminal --asset repair NAME --home ./demo-profile --package GameUI.mpackage --asset-dir ./assets
    mist --terminal --asset remove NAME --home ./demo-profile --package GameUI.mpackage

These commands run offline without executing package Lua. Repair replaces a damaged
bundle. Removal takes one out of service. Both print the backup location under the profile
and keep the entire original directory, including custom files. To undo removal, move the
saved directory back to its original path, if that is still absent. A matching
installation marker and a file system with atomic moves are required. A package may
request removed data again if an asset source is enabled.

## Packages that check the Mudlet version

Some packages check for Mudlet 5.1 before starting. M\*st reports
`5.1.0-compat-mud-client` to Lua automatically. Start a separate profile for a UI package
that migrates settings from another one or replaces it.

    mist --terminal localhost 4000 --web --home /path/to/new-profile --package /path/to/GameUI.mpackage

The [Lua compatibility version](diagnostics.md#client-and-encoding) lets these packages
start, but individual APIs can still differ from Mudlet. The network handshake keeps the
actual client identity.
