# MudMaster chat

Use the [Mudlet chat API](https://wiki.mudlet.org/w/Manual:Technical_Manual/en#MMCP)
from Lua to call another client that accepts MMCP connections. Set a chat
name and replace the example address with the peer's address.

```lua
mmcp.chatName("Sailor")
registerAnonymousEventHandler("sysMMCPPeerUpdateEvent", function(_, peer)
  echo("Peer list changed for " .. peer .. "\n")
  mmcp.displayClientList()
end)
mmcp.call("192.0.2.1", 4050)
```

A successful call starts the connection attempt. After acceptance,
`mmcp.getClientList()` returns an array with id, name, host, port and
version. It returns nil when empty. IDs change on disconnect.

```lua
mmcp.chatTo("Friend", "Hello!")
mmcp.setGroup("Friend", "crew")
mmcp.chatGroup("crew", "Ready?")
mmcp.chatAll("Hi everyone")
mmcp.emoteAll("waves")
mmcp.ping("Friend")
mmcp.sendSideChannel("status", "ready")
mmcp.disconnect("Friend")
```

Use `ignore` to toggle incoming chat and side-channel delivery for a peer.
`getClientFlags` reports privacy and ignore state. Incoming chat fires
`sysMMCPChatMessage` with the peer name and message. The client list also
emits a local legend with the name `System`. A remote peer can choose
the same name. Side channels fire
`sysMMCPSideChannelMessage` with peer, channel and message. Treat peer
names and payloads as untrusted data. Never execute them as Lua or game
commands. In the console, every line of a chat message starts with
`<CHAT>` and the peer's name, so a message cannot imitate other output.
The event passes the text as it was sent. This protocol uses plaintext and does not authenticate names.
A peer sees your network address. Avoid sending private data.

## Receiving calls

Incoming chat is off by default. For a local test, add
`--mmcp-listen 127.0.0.1:4050` to the game launch command. On another
machine, use the listener machine's specific LAN or private VPN address
in place of 127.0.0.1. Wildcards, hostnames, port zero and replay
sessions are rejected. The permission lasts for this launch, including
profile reloads. Any trusted Lua script in the session can use it.

1. Run `mmcp.startServer()` in Lua. An optional port must match the
   authorized port. The command line alone opens no port.
2. A caller appears in `mmcp.getClientList()` with `pending=true`.
   Check the name and host. The host comes from the TCP connection.
   The advertised callback port is provided by the caller.
3. Run `mmcp.accept("Friend")` or `mmcp.deny("Friend")` within 30 seconds.
   Use the current name or ID. Pending callers receive no broadcasts
   and cannot send chat. Data received while awaiting approval ends the call.
4. Toggle `mmcp.doNotDisturb()` to refuse new calls. Use `mmcp.stopServer()`
   to stop listening. Existing chats stay open until disconnected.

## Limits

M*st never shares contacts, dials suggested addresses, sends game output
or accepts files through MMCP. Relaying, snooping, discovery and automatic
acceptance are unavailable. The P flag stays set. `setPrivate`, `serve`,
`snoop` and `allowSnoop` validate the target and return `nil` with a
reason. They never change flags or send data.

Profile reload closes connections. Polling follows the script
timer pump, including emergency pause. Hostname resolution can block.
Up to 16 peers can connect. Handshakes time out after 15 seconds.
Messages use Latin-1 with byte 255 reserved for framing, a 16 KiB payload
limit, and 64 KiB of queued output per peer. Side channels go to peers
advertising Mudlet or M*st.

## Interoperability check

Run `cargo test -p mud-lua --test mmcp` for local framing tests.
For the optional upstream check, run Mudlet revision e78d575's
[CI peer](https://github.com/Mudlet/Mudlet/blob/e78d575/CI/mmcp-peer.py)
with MUDLET_TEST_MMCP_DIR pointing to an empty temporary directory.
Set MMCP_TEST_PORT to the number written to its port file and run
`cargo test -p mud-lua --test mmcp upstream_peer -- --ignored`.
The peer's capture.json should show version, broadcast, private chat,
side channel and ping in order. Stop the peer after testing.
