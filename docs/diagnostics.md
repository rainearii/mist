# Lua diagnostics

```lua
echo(getMudletVersion("string") .. "\n")
getMudletInfo()
local stats = getSubsystemMemoryStats()
echo(string.format("Lua %.2f MiB, %d triggers, %d rooms\n",
  stats.lua_heap_mb, stats.triggers_total, stats.map_rooms))
```

## Client and encoding

- `getMudletVersion()` returns the numeric `major`, `minor`, and `revision`
  fields plus the `build` string in a fresh table. M\*st reports Lua API
  compatibility as `5.1.0-compat-mud-client` by default in desktop sessions,
  terminal sessions and replays. Older saved profiles work without edits.
  Use the field name as an argument to retrieve one field. The `"table"`
  selector returns all four as separate Lua results, matching Mudlet.
- The vendored `mudletOlderThan(major, minor, patch)` compares those numbers.
  Test `type(functionName) == "function"` to detect individual ported APIs.
- `getMudletInfo()` prints the current encoding and all supported server
  encodings to the main console. It returns no values.
- `getWindowsCodepage()` returns the active ANSI code page as a string
  on Windows. Other systems return nil and an explanatory message.

To troubleshoot version checks, set `MUD_CLIENT_LUA_COMPAT=native` before
starting the launcher or CLI. This makes `getMudletVersion` report the Cargo
version with a `-mud-client` suffix. Unset the variable to restore the default.
The earlier value `5.1` still works. These settings only affect Lua version
checks. Network handshakes and MCP still identify the running client.

## Memory and object counts

`getProcessMemoryUsage()` reads the client process's resident set size in
KiB from `/proc/self/status` on Linux and Android. It returns nil if the
measurement is unavailable, including on other systems. The graphical
shell and web renderer run in separate processes.

`getSubsystemMemoryStats()` takes a snapshot of the current profile.

- `lua_heap_kb` and `lua_heap_mb` measure the Lua heap in KiB and MiB.
- `triggers_total`, `timers_total` and `aliases_total` count all items,
  including groups. The matching `_temp` fields count temporary items.
- `event_handlers` counts native registrations, including script bindings.
  A Lua dispatcher handling multiple callbacks counts as one registration.
- `map_rooms`, `map_areas` and `console_buffer_lines` count stored objects.
- `media_sound_players` and `media_music_players` count live tracks,
  including paused tracks. Stopped players are discarded immediately,
  so `media_stopped_players` is zero.

The snapshot omits platform-specific allocator statistics.

## Live script messages

When the host sets `MUD_DEBUG_CONSOLE_ACTIVE=1`, `debugc("ready")` and
`printDebug("ready", true)` write immediately to the client's standard
error stream. Each entry starts with `Lua debug:`. The second example
includes Lua source information and a traceback. Control characters
are escaped, and long entries are shortened at about 16 KiB.

The client keeps game text separate. Scripts can still include private
data in their own messages, so inspect diagnostics before sharing them.
With debug forwarding off, ordinary Lua errors still reach standard error.
