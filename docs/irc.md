# Scripted IRC

Add `--irc` to allow trusted Lua to start a separate IRC connection. The
flag alone opens no connection. This is a script interface without a
separate chat window. Script changes last for the session.

With `--irc`, **Options → Preferences → Privacy and sharing** shows the IRC
defaults for scripts. Without it they are hidden. They set the server, port, TLS, nickname and channels. Apply updates the defaults for this session.
Save also restores them before startup scripts on subsequent graphical launches.
Use a bare hostname or IP address and up to 32 comma-separated channels.
A blank nickname generates a name and blank channels skip joining.

Changing these defaults discards any script-provided IRC password and
replaces overrides for the next IRC connection. It leaves an active IRC
connection alone. Other preference edits preserve script overrides.
The form cannot store passwords or grant scripts permission to connect.

```lua
assert(setIrcServer("irc.example.org", 6697, true))
assert(setIrcNick("Wayfarer"))
assert(setIrcChannels({"#party"}))
registerAnonymousEventHandler("sysIrcMessage", function(_, sender, target, text)
  echo(target .. " " .. sender .. " > " .. text .. "\n")
end)
registerAnonymousEventHandler("sysIrcDisconnected", function(_, reason)
  echo("IRC disconnected. " .. reason .. "\n")
end)
assert(openIRC())
```

The initial configuration uses irc.libera.chat with verified TLS on 6697,
a generated nickname and no automatic channel joins. Calling
`setIrcServer(host)` uses Mudlet's defaults of port 6667 and plain TCP.
Supply both the port and true for TLS. An optional fourth argument sets
a server password for TLS. Changing endpoints clears previous credentials.
The connection uses public trust roots independently of the game server.

Use `getIrcServer()` for host, port and TLS, `getIrcNick()` for the configured
nickname and `getIrcChannels()` for a copy of the configured join list.
Changes take effect on the next connection. Call `restartIrc()` to replace
an existing client. It returns false before the first open.

After the welcome and join requests, `sysIrcConnected` supplies the host.
Check `getIrcConnectedHost()` for a boolean and host or diagnostic.
`sendIrc("#party", "Ready")` queues one plain message. A first send can
start a connection but returns a warning until ready. Join requests do
not guarantee membership. PRIVMSG and NOTICE go to `sysIrcMessage`.
Treat incoming messages as untrusted text. No commands, automatic
reconnects, SASL or history are provided.

The client permits 32 channels and 16 pending outgoing messages. Targets
must be single names. Outgoing lines are limited to 512 bytes including
framing. Incoming lines above 8192 bytes terminate the IRC connection.
