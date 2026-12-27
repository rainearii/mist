# Server text and Telnet events

Game text defaults to UTF-8. For an older game, pass `--encoding ISO-8859-1`
after the host and port. The option applies before startup scripts, to both
incoming text and outgoing game commands. In the desktop connection
manager, choose **Server encoding** under **Session**.
After connecting, open **Options → Preferences → Connection → Server
encoding** to change it for the current session or save an override for the
profile. A saved override takes precedence over
the launcher setting on startup. The server or a script can change it later.

Lua can change the selection at runtime. The setting survives reconnects
in the same process. Put it in a startup script to reuse it on later launches.

```lua
display(getServerEncodingsList())
assert(setServerEncoding("windows-1252"))
echo("Server encoding is " .. getServerEncoding() .. "\n")
```

Unsupported names return nil and a diagnostic, leaving the current selection
alone. Set the encoding before receiving game data when possible. Changing
it between bytes of a multibyte character can discard the partial character.
Commands already queued retain their original encoding. If a character cannot
be encoded, the client drops that command and reports an error without quoting
the command. ASCII and ISO-8859-1 use their literal character sets.

After CHARSET negotiation, the client prefers the current encoding when
the server offers it under any recognized name. Otherwise it selects the
first supported codec and echoes the spelling offered. A request with no
supported choice leaves the codec unchanged. The client never initiates
CHARSET. GMCP data remains UTF-8.

Use `setConfig("enableCHARSET", false)` before the offer to decline it.
The inverse option `specialForceCharsetNegotiationOff` also works.

## Compression

The client accepts MCCP2 and legacy MCCP1. It declines a new MCCP1 offer
after agreeing to MCCP2. If a game's text arrives garbled or late, turn
compression off: open **Options → Preferences → Connection → Telnet protocols**,
set **MCCP** to **Off** and choose **Save protocols**. It applies the next time
you start this profile, not to a reconnect. A script can do the same with
`setConfig("specialForceCompressionOff", true)`. That applies to the next offer
from the game, so put it in a startup script.
The decoder resumes ordinary Telnet after a compressed stream ends, even
within the same socket read. Recordings contain the inflated data.

## Terminal discovery

M\*st uses `Mist` in GMCP Core.Hello, ATCP hello and MSDP CLIENT_NAME.
TTYPE and NEW-ENVIRON use the uppercase spelling `MIST`.

When a game negotiates TTYPE, successive requests follow the
[Mud Terminal Type Standard](https://tintin.mudhalla.net/protocols/mtts/).
The first response identifies the client as `MIST`. The second reports
`ANSI-256COLOR`. The third describes the client's capabilities as a decimal
mask, by default `MTTS 2317` for UTF-8 or `MTTS 2313` for other encodings.
It reports ANSI colors, 256 colors, truecolor and TLS support. Enabling MNES adds 512 to the mask
when NEW-ENVIRON is enabled.
Enabling `advertiseScreenReader` adds 64 to the mask in both TTYPE and
NEW-ENVIRON replies. This disclosure is off by default. Disabling the TTYPE
cycle with `enableMTTS` does not suppress a separate NEW-ENVIRON request.
Check the connection indicator separately to see whether the current
connection is encrypted. The client repeats the final response until the
server disables and renegotiates TTYPE.

Use `setConfig("enableMTTS", false)` to repeat the client name on every
request. `setConfig("versionInTTYPE", true)` appends the actual build version.

NEW-ENVIRON (option 39) uses USERVAR by default. Disable negotiation with
`setConfig("enableNEWENVIRON", false)`. For games that request
[Mud New Environment Standard](https://tintin.mudhalla.net/protocols/mnes/)
fields using VAR, set `enableMNES` to true. Both modes support these fields.

| Field | Value |
| --- | --- |
| `CLIENT_NAME` | `MIST` |
| `CLIENT_VERSION` | Build version |
| `TERMINAL_TYPE` | `ANSI-256COLOR` |
| `MTTS` | Current capability mask in decimal |
| `CHARSET` | Current game encoding |

Standard USERVAR requests also support `ANSI`, `VT100`, `256_COLORS`, `UTF-8`,
`TRUECOLOR` and `TLS` as 1 or 0. A request for all variables returns the
supported fields for that mode. The client never
reads process environment variables for these requests or supplies a user
name, profile path or IP address. Following [RFC 1572](https://www.rfc-editor.org/info/rfc1572/),
unknown names are returned without a value. A query may combine individual
names and one unnamed request for all fields of the active type. The
client ignores malformed queries, repeated wildcards for that type, lists
over 64 names and requests over 4096 bytes.

If Lua changes the server encoding during play, the client sends a
NEW-ENVIRON INFO packet on the next output flush. Only changed values
of previously requested fields are included (`CHARSET`, `MTTS`, and
`UTF-8` in USERVAR mode). A change between two legacy encodings can
therefore update only `CHARSET`. Disabling NEW-ENVIRON, switching between
MNES and USERVAR, receiving DONT, or disconnecting clears the remembered
fields. The server must request them again to receive more updates.

## Server status

The client accepts MUD Server Status Protocol (MSSP, Telnet option 70)
by default. Use `setConfig("enableMSSP", false)` before the server offers
it to decline negotiation. Scripts receive `sysProtocolEnabled` and
`sysProtocolDisabled` with the protocol name `MSSP`. Disconnecting or
ending negotiation clears the tables after the shutdown handlers run.

```lua
registerAnonymousEventHandler("mssp.PLAYERS", function(event, token)
  echo("Players online " .. mssp.PLAYERS .. "\n")
end)
registerAnonymousEventHandler("mssp.PORT", function()
  echo("Advertised ports " .. table.concat(msspValues.PORT, ", ") .. "\n")
end)
```

Following [Mudlet's MSSP handler](https://github.com/Mudlet/Mudlet/blob/development/src/TLuaInterpreter.cpp),
each variable sets a flat, case-sensitive string key in `mssp`, then raises
its event with the same full name in both arguments. Use brackets for
keys like `mssp["CRAWL DELAY"]`. For multiple values under one variable,
the last value is the default. The additional `msspValues` table keeps
all those values in order, starting at index 1. A repeated variable
replaces its previous values and raises the event again. Advertised
addresses and port numbers never change connection settings automatically.

MSSP uses the selected server encoding with UTF-8 accepted in ASCII mode.
Carriage returns and outer line breaks are removed from values. Each packet
allows up to 1,024 variables and 4,096 values. Names must be nonempty and
at most 256 UTF-8 bytes without control characters. Malformed packets
are rejected before any variable changes.

## Binary messages

After channel 102 negotiation, a two-byte message updates
`channel102[firstByte]` and raises `channel102Message`. Both arguments are
unsigned integers. The table is cleared when the protocol stops. Watch for
`sysProtocolEnabled` and `sysProtocolDisabled` with the name `channel102`.
Use `sendTelnetChannel102(string.char(1, 2))` to send two raw bytes once
enabled. NUL and 255 are supported.

Register an extra remote option before the server offers it. This example
accepts WILL 150 and listens for its subnegotiations.

```lua
addSupportedTelnetOption(150)
registerAnonymousEventHandler("sysTelnetEvent", function(_, verb, option, bytes)
  if verb == 250 and option == 150 then
    echo("Received " .. #bytes .. " bytes\n")
  end
end)
```

For unhandled subnegotiations, Lua receives the unescaped payload without
framing. Other unhandled commands carry the entire command including IAC,
with option zero for commands without an option. Built-in protocols keep
their own negotiation rules. A script cannot enable MCCP1 this way.

## Testing with simulated input

Use `feedTriggers` to send text through the console parser and triggers
synchronously. It works both offline and during play. A trigger that calls
`send` while connected can send a real command.

```lua
local seen
tempRegexTrigger("^Health: ([0-9]+)$", function()
  seen = tonumber(matches[2])
end, 1)
assert(feedTriggers("Health: 35\n"))
assert(seen == 35)
```

Input is UTF-8 by default. Pass false as the second argument for bytes
already in the selected server encoding. NULs and internal carriage returns
are removed. A trailing carriage return flushes the line. Each call accepts
up to 1 MiB, with a limit of 16 nested feeds to stop recursive triggers.

Use `feedTelnet` **before connecting** to simulate a binary server stream.
The decoder keeps partial frames between calls. Protocol handlers and Lua
tables update immediately. Negotiation replies stay offline. Connecting
clears simulated protocol tables and partial input. Lua variables, installed
triggers and other script effects persist.

With GMCP enabled in the profile, `feedTelnet` also accepts a standalone
GMCP frame without WILL. This updates Lua data without negotiating GMCP
or enabling sends. Live connections and replay files still require the
handshake. The same private-message filters apply to offline frames.

```lua
assert(feedTelnet("<T_IAC><T_WILL><O_GMCP>"))
assert(feedTelnet('<T_IAC><T_SB><O_GMCP>Char.Vitals {"hp":35}<T_IAC><T_SE>'))
assert(gmcp.Char.Vitals.hp == 35)
```

The notation includes ASCII controls, Telnet commands, common options and
uppercase hex codes 00–1F and F0–FF. Double the angle brackets for literal
text such as `<<LF>>`. Unknown tags pass through.

## Live connections

`sendSocket(bytes)` queues raw bytes exactly as supplied, including NUL
and IAC, without aliases, encoding, automatic escaping or a line ending.
Pass true as the second argument to expand the same tags as `feedTelnet`.
A true result means the client queued the write.

`getNetworkLatency()` estimates seconds from the latest outgoing batch to
the next nonempty read. Unsolicited traffic and local delays can affect
the estimate. Samples of 30 seconds or more are ignored. The value starts
at zero on each connection.

`disconnect()` closes the current connection after queued output and stops
automatic retries. `reconnect()` requests a fresh connection to the same
endpoint using the existing retry budget and backoff, even without
`--reconnect`. Interactive SSH login cannot be repeated from Lua. Once
input has opened, SSH retries require an agent, an unencrypted key or a
key the launcher has already unlocked.
A top-level `disconnect()` runs before the initial connection is scheduled.
To cancel that attempt, call `disconnect()` from a `sysLoadEvent` handler.
A later `reconnect()` or accepted `connectToServer()` schedules it again.
An explicit pending reconnect blocks `feedTelnet()` until cancelled.

When the game closes the connection, web and desktop profiles keep their
last text and stay open. Terminal and piped runs exit.

Interactive terminal, web and desktop profiles stay open after cancellation.
Timers and local display updates continue. Type `/reconnect` in the command
field or interactive terminal to dial again. In a window, **Reconnect** above the
command line and **Games → Reconnect** (Alt+R) do the same. Other offline input is discarded.
Scripts can also request a new connection. A refusal returns the profile to idle.
Piped runs exit on cancellation. The first passkey sign-in and preconnected
desktop SSH handshakes happen before scripts start. Cancellation drops
those streams. For a passkey, reconnecting opens the browser again. After a
typed SSH password, restart the profile.

## Failed connections

A TCP failure displays “Unable to connect” and raises one `sysDisconnectionEvent`
with the profile disconnected. Its handlers can request a retry with
`reconnect()`, redirect it with `connectToServer()` or stop retries with
`disconnect()`. Timers can still cancel a retry during the wait.

Mist allows three consecutive automatic or scripted retries after 1, 2 and
4 seconds. Windows and interactive terminals opened with `--reconnect`
(**Retry dropped connections** in a desktop profile) go on after 8 and 15 seconds and then every
30 seconds, for about 15 minutes in all. A connection lasting at least five seconds or a typed `/reconnect`
resets that limit. Shorter connections keep the remaining retries, even if
a connection handler immediately requests another dial. A script requesting another retry after the last failure receives a
warning, and the main console explains the refusal without printing an address.
Interactive terminals, web and desktop profiles stay open after the last
retry or when a handler stops a failed dial. Type `/reconnect` to try again
with fresh retries. Piped runs exit after a failed initial attempt or an
exhausted retry sequence. A cancelled dial raises no disconnection event.
If a disconnection handler cancels a redial, interactive profiles stay idle.
Piped runs report a stream error or failed dial even when EOF cancels a retry.
A clean remote close or explicit quit exits successfully.

A failed TLS or SSH handshake raises one `sysDisconnectionEvent`. A handler
can stop an interrupted TLS retry with `disconnect()`. A rejected certificate,
host key, or login requires a manual retry. Scripts cannot redial or redirect
after that rejection. Timers can cancel or redirect a pending handshake
before login scripts run. Cancellation itself raises no failure event.
An SSH disconnect can happen during key verification or authentication.
Mist requires manual redial when it cannot distinguish these failures
from a transport interruption.
Interactive profiles return to idle after a TLS or SSH handshake fails.
With `--reconnect`, TLS timeouts and interrupted handshakes
consume the same retry slots as TCP failures. If the first connection of a
window or interactive terminal fails, it waits for `/reconnect` instead.
Certificate failures,
SSH host key changes and rejected credentials never trigger an automatic retry.
A [trusted certificate](terminal.md#when-the-certificate-is-not-accepted) applies only to its
own host and port. A `--tls-ca` bundle applies only to the original host, regardless of port.
Mudlet caps the automatic delay and continues retrying while enabled
(`ctelnet.cpp` 1176–1212 at `e78d5751`).

Damaged MCCP compression and a line longer than 1M characters end that
connection only. The profile sees a drop with the reason in the main console.
Such a connection must last a minute before it resets the retry limit.

## Switching servers

A trusted startup script can replace the command-line destination before
the first connection. During play the same API requests a switch after
queued output has been written. A true result means the request was accepted.
Wait for `sysConnectionEvent` to send commands to the new server.

```lua
tempAlias("^visit practice$", function()
  local ok, reason = connectToServer("practice.example", 4000)
  if not ok then echo(reason .. "\n") end
end)
```

- Supply an ASCII hostname, IPv4 address or unbracketed IPv6 address.
  The port defaults to 23. An explicit port must be between 1 and 65535.
  The client keeps the current transport and verifies TLS for the new host.
  A true third argument requests permanent storage and returns nil with
  a diagnostic. Use the desktop connection manager for permanent changes.
- For a link from game text, use `connectFromGameLink("telnets://game.example:443")`.
  The browser or desktop console shows a confirmation with the destination
  and transport. **Stay here** and Escape keep the original connection.
  Only the most recent offer can be accepted. The terminal has no confirmation
  dialog and refuses game links.
- Game links accept `telnet://` or `telnets://`, bracketed IPv6 and an optional
  port. Both default to port 23. Credentials, commands, paths, fragments and
  queries are rejected. A TLS connection cannot switch to plain Telnet.
  Neither API changes an SSH destination or opens a game during replay.
- Scripted switches share the retry slots and delays with reconnects.
  Confirming a game link dials immediately and allows three further
  attempts after a TCP refusal, even without `--reconnect`. After cancellation,
  a later scripted retry from idle does not inherit the link’s automatic retries. A failed connection
  handler cannot offer a game link because the dialog needs a live session.
  A failed switch can end the session. The old server disconnects first.
  The map, scripts, timers, scrollback and character settings stay loaded.
  Check any automatic login scripts before switching. Use separate profiles
  for unrelated games.
- Changing the destination clears the main field's draft and browser command
  history. It detaches the old history file for the rest of the session.
  Any recording continues in a separate file as for a reconnect.

## MXP formatted text

The client accepts Telnet option 91 in either direction by default.
To decline it, put `setConfig("enableMXP", false)` in a startup script.
For an already negotiated session this switch pauses markup processing.
It does not renegotiate the option. Watch `sysProtocolEnabled` and
`sysProtocolDisabled` with the protocol name `MXP`.

Formatting is applied after server character decoding and before Lua
triggers, logging and local display wrapping. For example the incoming
text `<B>Gold</B> &amp; <C red>gems</C>` gives triggers `Gold & gems`.
Local `feedTriggers` input stays literal.

- Supported tags include bold, italic, underline, strikeout, reset and
  foreground/background colours. Use `<C red black>` or
  `<COLOR FORE="#ffe080" BACK="navy">`. The client knows common colour
  names and three- or six-digit RGB hex. Formatting can nest 32 levels.
- `<BR>` and `&newline;` create separate trigger lines. Character references
  include decimal and hexadecimal Unicode, ampersands, angle brackets,
  quotes, nonbreaking spaces, copyright and registered symbols. Decoded
  text is never parsed as another tag or a terminal escape.
- CSI modes 0 and 1 select open and secure parsing for this line.
  Mode 2 locks markup, 3 resets and 4 allows one secure tag. Modes 5, 6
  and 7 make open, secure or literal text the default respectively.
  Secure formatting can carry across physical lines. Clickable targets and
  suggestions end at the physical boundary, including a joined newline.
- In secure mode `<FRAME>` opens a panel in the game window and `<DEST>` sends
  text to it, for up to 20 panels. See [MXP frame input](security-differences.md#mxp-frame-input).
- This subset does not execute commands, request credentials,
  download media or open URLs automatically. Unknown tags and unfinished tokens are kept
  as text. The parser bounds unfinished tags to 1,024 UTF-16 units and
  unfinished entities to 32.

### Server-defined text entities

In secure mode the server can define a name with `<!ENTITY port "Port Royal">`
or `<!EN port 'Port Royal'>`. Displaying `&port;` then emits the literal
text `Port Royal` in the current style. Values retain their case and can
contain Unicode. Names ignore ASCII case. A second definition updates
the value and `<!EN port DELETE>` removes it. CSI mode 3 and closing the
MXP session also clear the definitions. Open mode can read definitions
but cannot change them. Secure mode here is an MXP parser setting and
does not authenticate the server.

Names begin with an ASCII letter and allow up to 31 letters, digits,
periods, hyphens and underscores. Built-in references and `text` are
reserved. The client stores up to 128 names with 256 UTF-16 units per
value. Expansion is nonrecursive and limited to 4,096 units across a
joined line. Unknown or over-budget references remain literal.

A newline suppressed by `<NOBR>` leaves the expansion budget unchanged.
Once the pending text reaches 65,536 UTF-16 units, Mist consumes the
next `<NOBR>` request but commits the line at that newline. This limits
repeated joins. A single uninterrupted line can still exceed that size.

In secure mode, `<!EN crew "First Mate" ADD>` starts a list and
`<!EN crew Scout ADD>` makes `&crew;` display `First Mate|Scout`.
A pipe separates items even in an ordinary definition. Duplicate items
are allowed. Following [Mudlet's entity handler](https://github.com/Mudlet/Mudlet/blob/development/src/TMxpEntityTagHandler.cpp),
`<!EN crew Scout REMOVE>` removes the first exact, case-sensitive match.
Removing the last item leaves an empty entity. Removing an absent item
or adding an empty value does nothing. The full list including separators
must fit the 256-unit limit or the client keeps the previous value.

`<!EN crew>` clears the value. Quote literal words such as `"ADD"` or
`"DELETE"` when using them as values. A single `PRIVATE` flag keeps a
definition local. An empty PUBLISH declaration can seed a local list.
Mist never publishes entity values.

### Lua events

Secure FLAG elements can raise `mxp.<name>` with lowercase attribute keys.
A visible SEND caption can raise `mxp.send` with text and optional href
and hint fields. Mist processes completed lines before calling handlers.
These fields are untrusted server data. The actions table is always empty.
Concealed captions and password input cannot supply events. A group named
by EXPIRE has no active link or suggestion, even before expiry.

### Custom formatting elements

In secure mode a server can define a reusable style with
`<!ELEMENT alert '<B><C red>' OPEN>`. Then `<alert>Fire!</alert>`
displays **Fire!** in red and triggers see just the word and punctuation.
Closing the element restores the surrounding style. Without `OPEN`,
the opening tag requires secure mode. Only secure declarations can
replace or delete a style, for example `<!EL alert DELETE>`. Mode 3 and
ending MXP clear all definitions.

Each definition combines up to eight opening tags for bold, italic,
underline, strikeout and colours. This uses one level of the normal
formatting stack. The session stores up to 128 case-insensitive names
with the same spelling rules as text entities. Built-in tags keep their
meaning. Secure styles can refer to other formatting elements. Mist follows
at most eight definitions and never executes commands through a reference. For a secure SEND label
with formatting see [reusable suggestions](#reusable-suggestions).

A colour template can declare up to 16 attributes with `ATT`. For example,
`<!EL role '<B><C fore=&ink; back=&paper;>' ATT='ink=red paper=navy' OPEN>`
sets bold red on navy by default. Both `<role lime white>Scout</role>` and
`<role paper=white ink=lime>Scout</role>` change the colours for one label.
Names are case-insensitive. A missing or invalid colour uses its declared
default, or inherits the surrounding colour when no default was given.
Each reference must fill a whole colour value. The client never parses
the supplied values as markup or commands.

Servers can also send a separate [MXP attribute list](https://www.zuggsoft.com/page.php?file=zmud/mxp.htm)
in secure mode. For example, send `<!EL badge '<B><C &ink; &paper;>' OPEN>`
followed by `<!ATTLIST badge 'ink=red paper=navy'>`. With no inline
`ATT`, a template that references attributes waits for a complete list.
Until then, an existing definition stays active. The session keeps at most
one waiting template per name, within the same 128-name limit.

Use `<!AT badge paper=black ink=lime>` to replace the list. This changes
defaults and positional order for future uses. Text already inside an
open tag keeps its style. An incomplete list, duplicate name or invalid
colour default leaves the previous style unchanged. Deleting the element
or resetting MXP also discards any waiting template.

### Review commands suggested by the game

In the graphical main console, select an underlined MXP `SEND` label
to see the commands the server suggested. For example,
`<SEND href="Look Here|Take Key">Treasure</SEND>` offers two choices.
Choosing one fills the command line and replaces any draft. You can edit
it before submitting. Cancel leaves your draft alone. Review the whole
command, including any separators. Submitting uses normal alias handling.

Only a secure-mode opening tag can offer a suggestion. The label itself
supplies the command for `<SEND>North</SEND>`. A lower-case `&text;`
placeholder inserts the complete visible label from the same row. The
client ignores command hints and always shows the actual command text. All choices use the same review
step, including those without the `PROMPT` attribute.

The client keeps up to 256 suggestions per MXP session and eight choices
per tag. Choices are limited to 256 UTF-8 bytes each and 1,024 bytes in
total. Concealed text, hidden input, disconnected sessions and replay
cannot offer commands. The terminal displays labels as ordinary text.

#### Reusable suggestions

In secure mode, a server can define a reusable SEND suggestion and
supply values when using the tag. For example,

```text
<!EL item '<SEND HREF="Look &id;|Take &id;">' ATT='id'>
<item id="Blue Gem">Treasure</item>
```

Selecting Treasure offers **Look Blue Gem** and **Take Blue Gem** for
review. No command is sent automatically. Values can also be positional,
as in `<item 14>`. Both the declaration and invocation require secure mode.

The template can combine one SEND with up to eight built-in opening
tags for emphasis or fixed and dynamic colours, in any order. For example,

```text
<!EL loot '<B><SEND HREF="Take &id;|Look &text;"><C &ink;>' ATT='id ink=red'>
<loot 12>Gem</loot>
```

The bold red label offers **Take 12** and **Look Gem** for review. Closing
the label restores the surrounding style. The whole template uses one
formatting stack level. Use `<loot 12 blue>` to override the default ink.
Both foreground and background slots accept only supported colours.
Multiple SEND tags, nested custom tags and `OPEN` invalidate the definition.
Missing or invalid colour values and other invalid arguments disable
both the style and the suggestion.

The template must reference at least one of up to 16 attributes.
Declare them inline with `ATT='id=Blue'` or
separately in secure mode, for example

```
<!EL item '<SEND HREF="Take &id; from &bag;">'>
<!ATTLIST item 'id bag=Pack'>
<item Coin>Treasure</item>
```

This offers **Take Coin from Pack**. Defaults only apply to omitted
arguments. A replacement template awaiting ATTLIST leaves the previous
definition active until every referenced attribute is declared.

The special `&text;` placeholder can still insert the visible label.
Attribute names ignore case. Commands and values preserve case.
Missing required arguments, duplicate or unknown arguments and values
containing controls, angle brackets, ampersands or a vertical bar disable
the suggestion. Defaults follow the same value checks. The usual command
length and visibility limits apply. OPEN is unavailable for these templates.

### Review website addresses

In the live graphical main console, select an OSC 8 or secure MXP
`<A HREF="https://game.example/Guide">Guide</A>` label to review the
destination. The game chooses the label. Check the actual address before
using **Copy address** or, in a browser, **Open in new tab**. Hidden input,
disconnection and offline playback disable these actions.

MXP also accepts a positional URL. The client ignores HINT, decodes
`&amp;` in the target and does not substitute server-defined entities
or label text. Closing the tag, starting another link or command,
resetting markup, a line break or a prompt ends the label. Concealed and
silenced cells have no address. OSC 8 and MXP share the most recent 256
addresses. Targets are limited to HTTP or HTTPS with a valid host,
no credentials and at most 512 printable ASCII bytes without spaces.
