# Packages and modules

Once connected, open [Package Manager](../desktop/README.md#manage-startup-packages)
from **Toolbox** or press **Alt+O**. Use **Explore** to browse 242 pinned
packages or **Install from file** to review a local archive or XML export.
Check **Installed** for this profile’s packages and **Updates** for available
changes. A disabled package stays under **Installed**, marked Disabled.
Choose **Enable** to review it and turn it on again.
Installing a package with the same name replaces it, and the review says so. Upper and
lower case make no difference. Names with hidden characters, such as ones that reverse
the text, are refused. So are packages whose patterns would take
more than 16 MB of memory. A package that already has such a name shows them as codes, like
`[U+202E]`, and can be disabled.
Installing, disabling or enabling packages reloads the profile’s Lua on the
existing connection. The main console keeps its text. Startup scripts can run again.

A game can also offer a package. M\*st asks you first. To share your own rules, use
**Make a package**. See [packages a game offers, and making your own](game-packages.md).

To let Lua install a local archive during play, pass
`--allow-package-install PATH` for each approved file. See
[runtime packages](runtime-packages.md) and [downloads](script-io.md).

## Packages from the command line

In these examples `mist` is the program from the [download](../README.md#download):
`./mist` on Linux, `.\mist.exe` on Windows. Relative paths start in its `data` folder.
In a source build use `target/debug/mist-client` instead of `mist --terminal`.

Inspect a package without running its scripts or opening a connection.
The report lists counts for active scripts, aliases, triggers and timers.
It also identifies unsupported trigger and timer definitions.
Local archive inspection supports up to 768 MiB using the Package Manager’s
indexed PNG reader. For archives above 48 MiB, install through **Toolbox →
Package Manager**. The startup `--package` limit remains 48 MiB.

    mist --terminal --inspect-package GameUI.mpackage

Load trusted packages in command-line order before the startup script.

    mist --terminal localhost 4000 --home ./demo-profile --package GameMapper.mpackage --package GameUI.mpackage

**Only use trusted packages and profiles.** Lua can run local commands,
read files, make network requests and write settings. The client creates a directory per package
for generated files and serves archive resources to Lua on demand.
Active XML triggers can respond to game text and active timers start
automatically. Either can send commands. Use a separate test profile.
For command-line startup, specify packages individually or supply a list.
To remember local archives, use a trusted list file.

    mist --terminal localhost 4000 --package-list ./packages.json --package GameUI.mpackage
    mist --terminal localhost 4000 --package-list ./packages.json
    mist --terminal --package-list ./packages.json --forget-package GameUI

Keep the list private and under your control. It stores absolute paths and
SHA-256 digests. A missing or changed archive stops startup. After verifying
a replacement, pass it with `--package` and the same list to update its entry
by package name. Forgetting an entry leaves the archive and generated files
in place.

The terminal runs the widget code headlessly. Add `--web` or use the
desktop launcher to see the widgets. A trusted package can load a bundled
package, such as a mapper inside a UI package.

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

See the [catalogue test results](catalogue-results.md) for individual
package and module startup checks and the [offline test procedure](catalogue.md)
for their scope and limitations. The [optional copy tool](catalogue.md#optional-corrected-copies)
addresses known bugs in three specific versions. A separate
[arithmetic module](arithmetic.md) supplies `doMath` for profiles
missing an evaluator.

## Artwork and map data for a UI package

The client fetches no artwork over the network by default. Add one of these options
when loading a trusted package that lists its artwork.

- `--asset-dir DIR` reads .mpackage files from a local mirror. No network
  fallback is attempted.
- `--download-assets` lets the package fetch the HTTPS URLs listed in its
  asset-manifest.json. A large UI package can request several hundred MB on
  first use.

For example, with a local mirror you can run

    mist --terminal localhost 4000 --home ./demo-profile --package GameUI.mpackage --asset-dir ./assets

Each archive must match the trusted manifest's SHA-256 and byte count.
Verified data files are installed in a new directory under the profile.
Load the UI package on startup with `--package` or `--package-list`.
Already installed artwork can be reused offline. If the package downloads
a bundle again because files are missing, the new copy replaces the damaged
one. The old directory is kept in a `.mud-backup-` folder in the profile.
A directory without the bundle's own marker is never replaced.

## Check and repair installed artwork or maps

Close the client and list the bundles declared by the trusted UI package.
Replace `NAME` below with a bundle name from the first column. The list
checks installation markers only. Use `verify` to compare each declared
file with a verified local archive, even when file sizes still match.

    mist --terminal --asset list --home ./demo-profile --package GameUI.mpackage
    mist --terminal --asset verify NAME --home ./demo-profile --package GameUI.mpackage --asset-dir ./assets
    mist --terminal --asset repair NAME --home ./demo-profile --package GameUI.mpackage --asset-dir ./assets
    mist --terminal --asset remove NAME --home ./demo-profile --package GameUI.mpackage

These commands run offline without executing package Lua. Repair replaces
a damaged bundle. Removal takes a bundle out of service. Both print the
backup location under the profile and preserve the entire original directory,
including custom files. To undo removal, move the saved directory back to
its original location if that path is still absent. A matching
installation marker and filesystem support for atomic moves are required.
A package may request removed data again if an asset source is enabled.

## Packages that check the Mudlet version

Some packages check for Mudlet 5.1 before starting. M\*st
reports `5.1.0-compat-mud-client` to Lua automatically. Start a separate
profile for a UI package that migrates settings from another one or replaces it.

    mist --terminal localhost 4000 --web --home /path/to/new-profile --package /path/to/GameUI.mpackage

The [Lua compatibility version](diagnostics.md#client-and-encoding)
allows version-gated packages to start. Individual APIs can still differ
from Mudlet. The network handshake retains the actual client identity.
