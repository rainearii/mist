# Inspect a live profile over MCP

MCP is off by default. Access begins only after the game connects.
A replay does not serve MCP. Treat game text and installed packages as
untrusted input.

Loopback MCP assumes a trusted local machine. Authentication protects
request contents, but a hostile local process can occupy all eight
handshake slots repeatedly despite the one-second deadline. This can
prevent a legitimate bridge from connecting. Avoid enabling MCP on
shared machines with untrusted local users.

## Turn it on in Preferences

This works on Windows and Linux after an ordinary start of M*st.

1. Open a saved game from the launcher. Connect and finish login.
2. Choose **Options → Preferences → AI access (MCP)**.
3. Under **Where the assistant runs**, choose **On this computer** or a
   [paired device](#use-an-assistant-on-another-device).
4. Choose **Read only** for inspection. To let the assistant execute
   commands and scripts with your permissions, select **Run Lua** and type
   **LUA**.
5. For an assistant on this computer, choose a free local port.
6. Click **Start MCP**. The MCP buttons act immediately, separately from
   display preferences.
7. Under **Connect an assistant**, choose your assistant, click **Copy** and
   paste it where the page says. For a paired device, do this on that device.

You do step 7 once. The command contains no key and stays the same after
updates.

| Assistant | What you copy |
| --- | --- |
| Claude Code, Codex | One command for a terminal. On Windows, use PowerShell. |
| Claude Desktop | An entry for its settings file. Restart Claude Desktop after you save it. |
| Other | The command of a stdio server. |

If you moved the M*st folder or changed the port, copy it again. Claude Code
refuses a second server with the same name, so first run
`claude mcp remove --scope user mist`.

MCP is off again after the next start of the game, unless you select
**Start automatically**. That choice counts only for this profile, home path,
server, port, transport and assistant. Select it only if you trust the other
programs running under your account.

**Stop MCP** disconnects the assistant and clears the automatic start.

### Where the keys are

Each start for an assistant on this computer creates a fresh random key.
The command from Preferences finds the current one for every request, so you
never copy a key and a new start needs no restart of the assistant. Start
MCP before you open the assistant, and restart the assistant if you change
the access level: it reads the list of tools only once. Programs running as
you can read the key.

| System | Folder | Protection |
| --- | --- | --- |
| Windows | `MudClient\MCP` under Local AppData | Files are encrypted for your Windows account (DPAPI). |
| Linux | `~/.mist-mcp` | The folder has mode 0700 and the keys 0600. |

A portable copy uses the same folder, so keys and automatic starts do not
travel with it. M*st refuses a home folder inside the portable copy. On
Linux it also refuses links, files of another user and looser modes.

The automatic start is a separate file. On Linux its mode is 0400. A game
script can write files as you but cannot create one with that mode, so it
cannot turn MCP on. This does not hold for scripts that may start programs
(`--allow-spawn`) or if you run M*st as root.

## Use an assistant on another device

Both devices need Tailscale running, with TCP 47652 allowed from the player
to the assistant in the tailnet policy. No SSH, LAN listener or port forwarding
is required. On Windows, use the Tailscale desktop install in Program Files.
On Linux, the `tailscale` command must be on your PATH.
Update both ends first. Older bridges cannot authenticate. Pair only with
a trusted account and device. Close old sessions before changing keys.

In a private terminal on the player, generate a key for the assistant.

    .\mist.exe --terminal --mcp-pair ASSISTANT_IP generate

On Linux, use `./mist` in place of `.\mist.exe`.

Transfer the displayed key over a separate secure channel, such as a
password manager. Keep it out of chat, logs and command arguments.
On the assistant, run this once and paste the key at the hidden prompt.

    mist-client --mcp-pair PLAYER_IP import

The key goes into the [folder above](#where-the-keys-are) as
`tailnet-PEER_IP.key`. Anyone running as you can use it. A portable copy on
Unix takes `MUD_MCP_HOME`, an absolute path, in place of your home folder.
Repeat both steps to rotate. To revoke, stop both programs and run
`--mcp-pair PEER_IP forget` on each side with the other device's IP.
Pairing alone grants no access. Choose the device under **Where the
assistant runs** in Preferences to give it access to the open profile.

### Give access from the command line

You can also start M*st with access for one saved game. In PowerShell in the
portable folder, substitute the **assistant** device's Tailscale IPv4 address
for ASSISTANT_IP.

    .\mist.exe --terminal --mcp-launch ASSISTANT_IP

Check the displayed device name. Enter the saved connection name and type READ
for inspection. Type LUA only if you want the assistant to execute code on
your account. The new launcher opens that game. If the game is already open,
close it first. Keep the launcher open while testing. The game makes an
outbound connection through Tailscale and retries while waiting. On Windows
the [debug console](windows.md#live-debug-console), if you turned it on, shows
the chosen access mode.

Once you have verified the device, you can supply either or both answers
on the command line. Quote the exact saved name if it contains spaces.

    .\mist.exe --terminal --mcp-launch ASSISTANT_IP --profile "Tsunami" --mcp-mode read-only
    .\mist.exe --terminal --mcp-launch ASSISTANT_IP --profile "Tsunami" --mcp-mode LUA

Only omitted values prompt. READ and read-only mean the same thing. Mode names
ignore case. Invalid or duplicate options stop the launch. LUA grants code
execution without another confirmation. These options apply only to this
launch and the named game. Other games keep their own choice in Preferences.
In the named game, Preferences can only stop this access. It then stays off
until you start M*st again or turn it on in Preferences.

### Connect the assistant

Preferences shows what to paste on the assistant device under **Connect an
assistant**. It is this command, with the **player** device's Tailscale IPv4
address for PLAYER_IP. If `mist-client` is not on the PATH there, use its full
path. In a portable Windows folder that is `mist.exe --terminal --mcp-bridge`
with the same arguments.

    mist-client --mcp-bridge --tailscale PLAYER_IP

The bridge listens on its own Tailscale address only and accepts the named
player IP. This is a single-profile, single-bridge test connection. The
reverse transport uses Tailscale encryption. For each call the game and
bridge exchange fresh random challenges. The game proves it holds the key
before the bridge sends a request. Each side verifies an HMAC-SHA256 tag
over the message, its direction and both challenges before using the data.
A missing or mismatched key stops the exchange. There is no legacy mode.
A different local listener can still prevent a connection. If
the launcher reports an unknown peer check both devices in Tailscale. If
a tool times out, confirm the game is connected, restart the bridge and
check the access policy. Verify the game state before repeating a Lua call.

## Start from PowerShell or the environment

You don't need this if you use Preferences. The full Windows ZIP includes
optional PowerShell helpers. Run Start-MCP.ps1 in the portable directory with
the exact name of a saved game, and the launcher opens it. Press Enter for
read-only access. Set your local MCP client's stdio command to powershell.exe
with arguments -NoProfile, -NonInteractive, -File and the absolute path to
MCP-Bridge.ps1. Use the same Windows account. A fresh random token is
protected using Windows DPAPI in the user's local application data. Local mode
listens only on 127.0.0.1. The pairing file is outside the portable folder.
Restart MCP-Bridge.ps1 after each start of MCP: it reads the key only once.

`mist-client --mcp-bridge` finds the key that Preferences saved. Add
`--port PORT` if you changed the port. For development, you can instead give the
game and the stdio command `mist-client --mcp-bridge` the same MUD_MCP_TOKEN
(32 random bytes encoded as 64 hex digits) and MUD_MCP_PORT (default 47652).
Set MUD_MCP_PROFILE on the game and optionally MUD_MCP_LUA=1. Keep the
environment private. Only load trusted code in the profile.

## Tools

| Tool | Returns |
| --- | --- |
| read_console | Last 50 main console lines by default. Set lines from 1 to 200. |
| get_errors | Up to 32 recent Lua error notices. Only LUA mode includes the messages. |
| get_diagnostics | Profile, transport, GMCP status, loaded packages, modules, counters, source commit and running portable directory number (null outside a versioned install). |
| get_gmcp | Filtered GMCP tree or case-sensitive dotted path such as Char.Vitals. |
| get_map | Room and area totals, current mapped room, coordinates, linked exits and unexplored directions in `current.stubs`. |
| get_layout | Viewport and grid sizes, borders, embedded map and visible widget geometry. Optional case-sensitive name prefix and zero-based offset. |
| get_automation | Trigger, alias and timer summaries plus script count. |
| execute_lua | Return values from trusted Lua source supplied in code. Requires LUA access. |

The GMCP inspector replaces known authentication, login, account and
session fields with null and rejects direct requests for those paths.
Diagnostics count pending errors without returning their text. Local
pairing tokens are masked in tool responses. Console inspection hides lines
with recognized labels such as `Password:`. These checks cannot identify
secrets in arbitrary game-specific fields or free-form messages.

All tool calls pause during server-requested hidden input. This cannot
remove secrets already printed by a game or package. Inspection can expose
private messages and account data. Lua has the privileges of the game
process and can send commands, change files and access the network. The
two-second instruction hook cannot interrupt a blocking native call.
MCP does not provide a sandbox.

## Inspect a package layout

Call `get_layout` with `{"prefix":"TacticalUI."}` to narrow the results to
matching widget names. Use the returned `next` as `offset` with the same
prefix until `next` is null. Each call reads current state. A layout change
between calls can change which items appear on a page.

The viewport is width and height in pixels, the grid is columns and rows,
and borders run clockwise from the top. Each item includes its parent,
parent-relative pixel position, size and click callback availability.
For an embedded map, `mapBox.parent` is `main` or the user window it is in,
and `mapBox.layer` counts the widgets of that parent behind the map,
excluding user windows and nested children. The count
always uses the full layout, even on filtered pages. In the
[map window](embedded-map.md#the-map-window) the map fills its parent, and
`mapBox.fill` is true.
This is the host layout sent to the renderer. It cannot confirm that an
image decoded or a widget is unobscured on screen. The tool omits widget
text, editor drafts, styles and image paths. It works in read-only mode
and pauses during hidden input.
