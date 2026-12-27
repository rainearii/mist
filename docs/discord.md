# Discord Rich Presence

Presence is off by default. To use it, open **Preferences → Privacy and
sharing** and turn on **Let scripts show what you are playing in
Discord**. The application ID is optional: a script can supply its own
with `setDiscordApplicationID`. Changes apply at once, and turning it off
clears the status. Run Discord on the same desktop.

`--discord APPLICATION_ID` on the `mist-client` host turns presence on for
one session and takes priority over Preferences. This allows **all trusted Lua code in this
session** to set visible activity on the signed-in Discord account and
switch the application ID. Only enable it with scripts and packages you
trust. Do not put passwords or private game information in activity fields.

```lua
local ok, why = setDiscordGame("Demo")
if ok then
    setDiscordState("Exploring the coast")
    setDiscordElapsedStartTime(os.time())
    setDiscordParty(2, 4)
else
    echo(why)
end
```

The host publishes only fields set by scripts. It never automatically
forwards GMCP, server names, characters, or game output. No Discord token
or network connection to Discord is required by the host. Discord itself
controls visibility and delivery to other people.

## Lua behavior

Successful setters return true when accepted locally. Getters read the
requested local state even while Discord is unavailable. Disabled
presence or invalid values return nil and an explanation. Wrong argument
types can raise Lua errors.

* `setDiscordApplicationID(id)` overrides the ID from Preferences or the command line. Omit the
  argument or pass an empty string to restore it. `usingMudletsDiscordID()`
  compares the effective ID with Mudlet's application ID. There is no
  implicit application ID.
* `setDiscordGame(name)` sets the detail to “Playing name” and the large
  icon to the lowercased name. Supply matching assets in your Discord app.
* The `setDiscord` and `getDiscord` pairs for `Detail`, `State`,
  `LargeIcon`, `SmallIcon`, `LargeIconText`, and `SmallIconText`
  store individual fields. Empty strings clear fields. Keys are lowercased.
  Text is limited to 128 bytes, with 120 available for game names.
* `setDiscordParty(current[, maximum])` raises the maximum to fit the
  current size. A zero maximum clears both. `getDiscordParty()` returns both.
* `setDiscordElapsedStartTime(seconds)` and
  `setDiscordRemainingEndTime(seconds)` take nonnegative 32-bit signed
  Unix timestamps. Each clears the other. `getDiscordTimeStamps()` returns
  the start and end, using zero for absent values.
* `resetDiscordData()` clears presence and the application override.
* `setDiscordGameUrl(url[, game])` offers an invite for manual review in
  the web UI's Share dialog, independently of presence. Use an HTTPS link
  to `discord.gg/CODE`, `discord.com/invite/CODE`, or
  `discordapp.com/invite/CODE` without query or fragment. Omit the URL
  to remove the offer. Scripts cannot use this function to open a browser.
  The host withholds the invite during secret input.

## Transport and limits

The worker starts for live connections only and waits for nonempty
activity before opening [Discord RPC](https://docs.discord.com/developers/topics/rpc).
It probes local `discord-ipc-0` through `discord-ipc-9`. Unix uses the
first absolute directory among XDG_RUNTIME_DIR, TMPDIR, TMP and TEMP,
falling back to /tmp, and checks the peer UID. Windows uses named pipes.
RPC setup and writes have five-second deadlines, and incoming frames
are capped at 64 KiB. Updates on one connection coalesce over four
seconds. Connection failures retry after 15 seconds while active.

Game disconnect closes the IPC connection. Reconnecting can republish
the latest values. Changing the destination or TLS mode clears them and
the invite. Playback never starts the worker. Tests use a temporary Unix socket and an in-memory
Discord peer. Live Discord and Windows behavior still need manual checks.
