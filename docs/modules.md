# Local Mudlet modules

Use a module to edit a local script or automation set and reload it without
disconnecting. Only load files you trust. Module scripts run with the same
file, network and command access as other profile scripts.

In these examples `mist` is the program from the [download](../README.md#download):
`./mist` on Linux, `.\mist.exe` on Windows. Relative paths start in its `data` folder.
In a source build use `target/debug/mist-client` instead of `mist --terminal`.

    mist --terminal game.example 443 --tls --module ./Travel.xml --module ./Chat.mpackage

The terminal, browser and desktop executable accept repeated `--module`
arguments. Modules start in command-line order after packages and before
saved scripts and `--script`. By default, supply them again on the next launch.

If a package needs a library during startup, load that module first with
`--preload-module`. Each group runs in its own argument order. Preloaded
modules run before packages even when their flags follow a package flag.
They remain ordinary modules for inspection, reloading and removal.

    mist --terminal game.example 443 --tls --preload-module ./Library.xml --package ./Panel.mpackage

Use `mist --terminal --inspect-module ./Library.xml` to list active definitions
and skipped rules without running the scripts. This accepts both module
formats. For standalone XML with active automation, `--inspect-package`
and `--package` also work. Choose `--module` to enable live reloads.

For an XML file the name is the filename without its extension. A ZIP or
mpackage archive uses the package loader's name and metadata rules. Names
must be unique across packages and modules. A standalone XML file can be
up to 16 MiB. Archives use the usual package limits. Use regular files.

## Remembering startup modules

Give the client a dedicated, trusted JSON file with `--module-list`. The first
command saves a library, a regular module and their SHA-256 digests. The
second restores both. Packages have a separate list, so this example
continues to supply the package on each launch.

    mist --terminal game.example 443 --tls --module-list modules.json --preload-module Library.xml --package Panel.mpackage --module Travel.xml
    mist --terminal game.example 443 --tls --module-list modules.json --package Panel.mpackage

Check the file digests and print startup order offline without running Lua.
This checks the module files and list format. It cannot detect script errors
or dependencies on a particular package.

    mist --terminal --module-list modules.json --verify-modules

All saved modules are verified before the first preload runs. The client
runs the verified copies even if a script edits another file during startup.
A changed, missing or invalid module stops startup. To approve a replacement
after reviewing it, give the same module name again with the desired flag.
This preserves its list position and sets its phase. New names append.
Within each phase the client follows list order. The list is saved after
file verification and parsing, before Lua activation. A Lua error can leave
a saved module that needs fixing.

    mist --terminal game.example 443 --tls --module-list modules.json --module new/Travel.xml --package Panel.mpackage
    mist --terminal --module-list modules.json --forget-module Travel

Forgetting a name works offline, even if its source file disappeared.
It leaves the source untouched. Lists support 128 modules and a combined
256 MiB limit counting the larger of each file's raw and expanded sizes.
Paths inside portable data are saved relative to that directory.

Protect the list itself. Anyone who can edit it can choose the next startup
scripts. The digests cover module files only. Lua installs, removals and
live reloads, including `enableModuleSync`, remain session operations and
never update the list. Reloading trusts the current file on disk. The next
launch, profile reset or replay rewind checks the saved digests again.

## Loading from Lua

```lua
local path = getMudletHomeDir() .. "/Travel.xml"
assert(installModule(path))
assert(getModulePath("Travel") == path)
setModulePriority("Travel", -1)
assert(setModuleInfo("Travel", "author", "Robin"))
for _, name in ipairs(getModules()) do
  echo(name .. " " .. getModuleInfo(name, "author") .. "\n")
end
tempAlias("^refresh travel$", function()
  local ok, reason = reloadModule("Travel")
  if not ok then echo(reason .. "\n") end
end)
```

- `getModules()` returns a sorted snapshot. `getModulePath(name)` returns the
  absolute source path. Reload reads that file again.
- `getModuleInfo(name)` returns a fresh table. Asking for an unknown field
  returns an empty string. `setModuleInfo` cannot rename a module. Metadata
  edits are in memory and reload restores the source metadata.
- `getModulePriority(name)` defaults to zero. A value set with
  `setModulePriority` survives reload. It does not reorder live rules or
  change command-line startup order. Writing changes
  back to the source file is unavailable.
- `uninstallModule(name)` returns false for an unknown module. Uninstall
  removes XML actions, buttons, scripts, named handlers and the module's
  mounted resources. The source file stays. M\*st deletes the module's folder in the
  profile, `getMudletHomeDir()/<module name>`, with the files scripts saved there, if an
  install made that folder. See [the package folder](runtime-packages.md#the-package-folder).
- Installation raises `sysInstall` with the name, then `sysLuaInstallModule`
  with the name and path. Removal raises `sysUninstall` and
  `sysLuaUninstallModule` with the name before detaching the module.
  Recursive module changes return a diagnostic.

## Reload behavior

The client checks the replacement name, parses the XML and compiles Lua
and regexes before removing the current version. A parse or compilation
error leaves that version running. After removal, a runtime failure cleans
up the new XML definitions but cannot restore the previous version or undo
script side effects. Use an uninstall handler to release Lua-created timers,
anonymous handlers, globals and widgets. These have no XML owner.

## Following changes to a shared module

Call `enableModuleSync("Travel")` in each profile that should follow edits
to the same trusted module file. Check the switch with `getModuleSync` and
turn it off with `disableModuleSync`. The switch defaults to false, survives
reloads and resets on uninstall or exit. An unknown module returns nil and
a diagnostic.

Each profile watches up to 128 module paths separately from Lua file
watches. A worker checks file metadata every half second. On a change,
the session runs the normal reload procedure, including the module's Lua
startup code. Use this only for files and directories you trust. Saving
through a temporary file and renaming it into place works. Invalid XML
leaves the previous definitions live and the watcher keeps running.
Edits in memory never overwrite the source. This implements the receiving
side of module synchronization, with an external editor as the writer.
