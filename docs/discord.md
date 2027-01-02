# Discord Rich Presence

While you are connected to a game and Discord runs on the same computer, your Discord status
shows M\*st and how long you have been connected. This is on by default. The first time Discord
shows it, a note in the game says so, with a button to turn it off.

You can change it under **Preferences → Privacy and sharing → Show in Discord**:

| Choice | What your friends see |
|---|---|
| Nothing | No status from M\*st |
| Only M\*st and the time | That you use M\*st, and for how long. Nothing names the game |
| M\*st and what the game shares (default) | Also what the game, your scripts and your packages set |

**Save for profile** keeps the choice for all your games. Other open games follow within seconds,
except one where you used **Apply for session**: that changes only this game, until you close it.
The browser version and Android have no Discord status.

M\*st itself never sends Discord your character, commands or game text. A name, room or address
can show if the game or a script puts it there. Discord decides who can see your status.

If nothing shows, look in Discord under **Settings → Activity Privacy**: **Share my activity** must
be on. Discord also shows no games while your status is Invisible.

## What a game can share

M\*st uses the same GMCP messages as Mudlet. With the last choice it tells the game about
`External.Discord 1` and sends `External.Discord.Hello` and `External.Discord.Get`.

* `External.Discord.Info`: `applicationid` and `inviteurl`. With its own application ID, the game's
  name and pictures replace those of M\*st. The invite appears in the Share dialog.
* `External.Discord.Status`: `game`, `details`, `state`, `largeimage`, `largeimagetext`,
  `smallimage`, `smallimagetext`, `starttime`, `endtime`, `partysize` and `partymax`.

A message changes only the fields it names. Without an application ID of its own, a game has no
pictures: the status keeps that of M\*st and says "Playing" and the game's name. If the game sends
its name, pointing at the picture also shows the address you connected to, unless that is a
plain IP address. What scripts set goes before what the game sends. What the game sent ends
with the connection.

## For scripts

Scripts can set the status with the last choice. An application ID in Preferences replaces that of
M\*st in this game, and a script can supply another with `setDiscordApplicationID`.

A client started without the connection manager shows nothing until you turn it on in
Preferences. `--discord APPLICATION_ID` on the `mist-client` host turns it on for one session
and takes priority over Preferences. All Lua code in the session can then set the status
and switch the application ID. Only use scripts and packages you trust, and do not
put passwords or private information in the fields.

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

No Discord token is needed: M\*st talks only to the Discord program on this computer.

## Lua behavior

Successful setters return true when accepted locally. Getters read the
requested local state even while Discord is unavailable. Disabled
presence or invalid values return nil and an explanation. Wrong argument
types can raise Lua errors.

* `setDiscordApplicationID(id)` overrides the ID from Preferences or the command line. Omit the
  argument or pass an empty string to restore it. `usingMudletsDiscordID()`
  compares the effective ID with Mudlet's application ID.
* `setDiscordGame(name)` sets the detail to “Playing name” and the large
  icon to the lowercased name. Supply matching assets in your Discord app.
  Without an application ID of your own, the picture stays that of M\*st.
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
* `resetDiscordData()` clears everything that scripts and the game set.
* `setDiscordGameUrl(url[, game])` offers an invite for manual review in
  the web UI's Share dialog, independently of presence. Use an HTTPS link
  to `discord.gg/CODE`, `discord.com/invite/CODE`, or
  `discordapp.com/invite/CODE` without query or fragment. Omit the URL
  to remove the offer. Scripts cannot use this function to open a browser.
  The host withholds the invite during secret input.

## Transport and limits

The worker starts for live connections only and waits until there is
something to show before opening [Discord RPC](https://docs.discord.com/developers/topics/rpc).
It probes local `discord-ipc-0` through `discord-ipc-9`. Unix uses the
first absolute directory among XDG_RUNTIME_DIR, TMPDIR, TMP and TEMP,
falling back to /tmp, and checks the peer UID. Windows uses named pipes.
Discord can take a while to answer when several games connect at once,
so M\*st waits for it as long as Discord runs. Other steps have
five-second deadlines, and incoming frames are capped at 64 KiB. Updates on
one connection coalesce over four seconds. Without Discord, M\*st looks
for it again after 15 seconds and then once a minute.

Game disconnect closes the IPC connection. Reconnecting can republish
the latest values. Changing the destination or TLS mode clears them and
the invite. Playback never starts the worker. Tests use a temporary Unix socket and an in-memory
Discord peer.
