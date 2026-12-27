# Installing a package from Lua

Use `--allow-package-install PATH` for each local package a script may
install during this run. Review the package first. Its Lua code runs with
your account's permissions. A script can install the package during startup
or later, for example in response to an alias.

In these examples `mist` is the program from the [download](../README.md#download):
`./mist` on Linux, `.\mist.exe` on Windows. Relative paths start in its `data` folder.
In a source build use `target/debug/mist-client` instead of `mist --terminal`.

```sh
mist --terminal game.example 443 --tls --allow-package-install extras/Charts.mpackage --script setup.lua
```

In `setup.lua` you could define these aliases.

```lua
tempAlias("^charts on$", function()
  local ok, reason = installPackage("extras/Charts.mpackage")
  if not ok then echo((reason or "Charts did not load") .. "\n") end
end)
tempAlias("^charts off$", function()
  uninstallPackage("Charts")
end)
```

- The file must exist before launch. Use the same path string passed on
  the command line or its absolute form. The client requires a regular
  file and rejects a symlink at the package path. ZIP and mpackage archives
  may be up to 48 MiB. Standalone Mudlet XML files may be up to 16 MiB.
  Package and file names that Windows treats as devices (`NUL`, `con.txt`,
  `COM1`, `CONIN$`, `CONOUT$` and similar) or that end in a dot or space are refused on every
  platform.
- For standalone XML, the filename without its extension supplies the
  package name. For example, `installPackage("extras/Travel.xml")` adds
  `Travel` to `getPackages()`. The same XML parser supports
  `--inspect-package`, `--package` and the persistent package list.
  At least one supported active definition is required. Host settings and
  credentials in a profile export are ignored.
- The client pins the file's SHA-256 before scripts run. Each call
  checks the digest again and parses those same bytes. A replaced file
  fails the check even after a profile reset. To use a changed archive,
  review it and start a new run.
- `installPackage` returns true on success. Unknown paths, URLs, duplicate
  names, recursive installs and load failures return false with a reason.
  A fresh profile has this function even without any approved files.
  Downloading a file grants no permission to run it. A package
  [offered by the game](game-packages.md) is separate: only the player can accept it.
- Installed packages register their scripts and automation and raise
  `sysInstall` followed by `sysInstallPackage`. The latter includes the
  package name and source path. Uninstalling removes package automation,
  mounted files and [the package's folder](#the-package-folder). It leaves the
  source archive and other Lua side effects alone.
- Scripts may write to files their package ships, such as a settings file.
  The archive itself never changes. The first write, touch, rename or
  removal puts that file in the profile folder, under the package name,
  and the copy is used from then on, also after a restart. It goes when a
  script uninstalls the package.
  A package update that ships a different version of the file takes the place
  of the copy. The copy stays beside it with `.before-` and the date in its
  name. Delete the copy to go back to the shipped file. A shipped file that
  a script removes comes back at the next start. Pictures, models, shaders,
  asset lists and nested packages stay read-only, because they are reviewed
  with the archive. `.mist-package-files.json` in the profile folder lists
  the copies. Other files placed there never replace a shipped file.
- Runtime installation lasts for this profile instance. Use `--package`
  for automatic startup or `--package-list` for a persistent list.
  Resetting a profile reruns startup scripts under the same approvals.

The existing first-level bundles inside trusted startup archives remain
available by their exact virtual paths until the parent is uninstalled.
Removing a parent revokes its bundled archives. A child already installed
remains installed until removed separately. Manifest-verified assets are
installed only during their matching `sysDownloadDone` callback. That
callback takes precedence over a local archive approval with the same
filename. Runtime packages do not register extra asset manifests or
authorize additional nested archives.

## Uninstall and reload

`uninstallPackage` works on every package, not only on those a script installed.
A package you installed yourself stays uninstalled at the next start. M\*st keeps
its file and prints a line in the game window. To use it again, open the
Package Manager and choose **Enable** under **Installed**. In a terminal, a package
named on the command line is installed again at the next start.

If the change cannot be saved, the package keeps running. The function then
returns nil and the reason.

If a package requests its own removal from a startup script or install
event, removal runs when that callback returns, even on error. Repeated
requests during that callback count once. Remaining startup steps are
skipped and the caller of `installPackage` receives false and a reason.
This keeps temporary registrations made after the request in the same
callback eligible for cleanup.

The client tracks temporary aliases, triggers, timers, keys and anonymous
event handlers registered directly by an XML startup script or by a Lua
file read from the package mount. This includes later calls from functions
defined in those files. Uninstall, module replacement and failed runtime
startup remove these registrations along with the imported XML rules.
Registering an existing string event handler keeps its original owner.

The bundled ID manager also tracks named timers, event handlers, substring
triggers and regex triggers. Removal forgets stopped registrations, so they
cannot be resumed after uninstall. Stop and resume preserve the original
owner. Scripts can share a manager namespace without transferring ownership
of other entries. This also applies to managers created by `getNewIDManager()`.

Ownership uses the immediate calling script's source name. It does not
follow registrations made through arbitrary shared libraries, generated code or
unrelated event handlers. For these, keep the returned IDs and clean up
in a `sysUninstall` handler. Permanent rules created by Lua, globals,
widgets and files written to disk may also survive removal. Only install
code you trust.

### The package folder

Scripts can save files in `getMudletHomeDir()/<package name>`. When a script calls
`uninstallPackage` or `uninstallModule`, M\*st deletes that folder after the uninstall
events, as Mudlet does, and says so in the game window if it held any files. Save
anything that must outlive the package somewhere else in the profile. Disabling a package
in the Package Manager, reloading a module and replays keep the folder.

M\*st deletes a folder only if an install made it or found it empty.
`.mist-package-folders.json` in the profile lists those. It never deletes:

- a folder that already held files when the package was first installed, or that could not
  be read then, including package folders from version 0.5.0 and earlier
- a folder you made yourself after deleting the package's own
- a folder with a file in it that this package or another one was installed from
- a link, or anything a link inside the folder points to
- a folder with a name the profile uses itself, such as `log`, `map` or `media`
- a folder that another installed package or module shares, because only upper and lower
  case differ

The list knows each folder by its number and creation time on the disk. Package folders in
a profile that was copied or restored therefore stay.

If a file in the folder is open in Windows, the whole folder stays and M\*st says why.
Do not play one profile in two windows while a script uninstalls packages: they share the
folder.

### Package metadata

`setPackageInfo` writes the package's details to `config.lua` in its folder, also for a
package that came as a plain XML file. If that fails, it returns nil and the reason, and
nothing changes. For a package that a script installed, the details are read back at its next
installation, as long as its archive ships the same `config.lua`.

For packages loaded at startup by the profile package manager, Lua
`setPackageInfo` saves changed fields under the profile's
`.mist-packages` directory. The files contain plain JSON, so keep secrets
out of these fields. The limit per package is 256 fields and 64 KiB encoded.
An unreadable file or conflicting write returns a Lua warning and leaves
the current value unchanged.

The name and archive digest identify the saved fields. Reinstalling an
identical package restores them before startup scripts run. Changing the
archive starts fresh. The original package and the details shown for
trust review stay unchanged. Replays keep changes in memory.
