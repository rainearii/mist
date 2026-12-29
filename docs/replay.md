# Recording and playing Mudlet replays

Choose where to record, or which replay to open, with the launcher’s file pickers on Linux
and Windows, or enter the path on any platform. Paths inside portable data stay relative
to that directory.

## Save a transcript during play

Open **Log → Record** in the connected game window. Choose **Plain text** or **Styled
HTML**, optionally turn on UTC timestamps, then choose **Start transcript**. Each start
creates a new private file in the profile’s `logs` folder. Reopen **Record** to see its
path or stop it, also if it was started at launch or by Lua.

The transcript contains incoming console text and the commands shown with it, and may
include private conversations. It can run alongside a replay recording. Stopping one
leaves the other running.

When a trigger calls `deleteLine()` on the incoming row, the transcript omits it. Deleting
an older row leaves its saved text in the file. Scripts can still write text with
`appendLog()` or `echo()`. A replay records data before triggers run, so it may include
lines the transcript omitted.

## Record a game

In the connected graphical console, choose **Log → Record**, review the privacy warning
and choose **Start recording**. This creates `replay-<timestamp>-<random>.dat` in the
profile directory. **● Record** shows the path, and **Stop recording** finishes without
disconnecting. Open **Record** again to see the last path.

A recording started this way ends on disconnect. It can begin in the middle of a line,
character or protocol exchange. For a complete stream including initial negotiation, start
recording before connecting.

In the desktop launcher, select a game you have opened before, open **Options → Replay**
and expand **Record from connection start**. Enter the absolute path of a new file under
**Record this connection**, then choose **Connect**. Saving or switching profiles clears
the field. You can also record from the terminal or browser.

    mist --terminal game.example 443 --tls --record session.dat

Here `mist` means `./mist` on Linux and `.\mist.exe` on Windows. Relative paths start in
its `data` folder. In a source build use `target/debug/mist-client` instead of
`mist --terminal`.

**Keep recordings private.** They contain the decrypted server stream, including private
conversations, server echoes and protocol data such as GMCP, but not outbound messages or
local echoes. On Unix, only the owner has file access by default. Use an existing
directory and a new filename. A failed connection or silent server can leave an empty
file.

Packet timing is kept in milliseconds, after MCCP inflation and before triggers run. For
recordings requested at launch, each reconnect starts a new file with the suffix `.1`,
`.2` and so on, until you choose **Stop recording**. Existing files are never overwritten.
The recorder stops at the reader limits below or on write errors, and says so on standard
error and in the graphical console. The game can continue.

You can also use a recording to
[test a trigger](automation-editor.md#test-a-trigger-on-a-recording) before you save it.

## Play a recording

In the desktop connection manager, select a game and open **Options → Replay**. A new game
has no **Scripts**, **Map** or **Replay** tab until you have opened it once. Enter the
absolute path to a Mudlet replay in **Offline replay** and choose **Open replay**. It must
be a replay recording: a Mudlet map can have the same extension.

The replay can use the game's map, packages and automation. The launcher does not save the
replay path or use the host, transport or history file.

To play a recording in the browser or terminal, use

    mist --terminal --replay session.dat --web
    mist --terminal --replay session.dat --speed 4

The desktop executable also accepts `--replay session.dat`.

The graphical console starts paused. **Play** follows the recorded delays, **Pause**
freezes playback, and **Step** advances one packet and stays paused. A packet may contain
several lines or part of a single character. The speed selector changes the rate.

To move to a time, type its position from the start of the recording and choose **Jump
to** or press Enter. Enter seconds (`95`), minutes and seconds (`1:35`) or hours, minutes
and seconds (`0:01:35`), with up to three fractional digits, for example `1:35.250`. The
time must be within the recording. The paused clock shows milliseconds when needed. Pause
first if playback might pass your target while you type.

**+10s** and **+1m** move ahead from the current position. Forward jumps keep the speed
and the playing or paused state. Every packet up to the target still passes through the
parser and Lua triggers in order. Lua timers continue on wall time. Dense recordings may
show **Advancing** meanwhile. **Stop skip** pauses at the last processed packet.

To go back, enter an earlier time and confirm **Restart replay**. A new offline session
processes the original recording through that time and pauses at your chosen speed.
**Restart** or a jump to zero pauses before the first packet, even when it has no delay.
Both also work at the end of the recording.

**Confirm only if you trust the startup files and recording.** Restarting discards unsaved
session changes and reloads the profile, packages and scripts from disk. Triggers and
scripts run again, which can repeat file writes, requests and other actions. These effects
can persist even if startup fails. If it fails or the automation file has changed, the
previous session stays open and paused.

The final frame stays visible until you choose **Close**. The terminal starts immediately
and exits at the end. `--speed` accepts factors from 0.25 through 32.

## Shorten long pauses

In the graphical viewer, open **Original gaps** beside the speed selector. Choose a
maximum delay of 1, 2, 5 or 10 seconds, or **Skip all waits**. **Original gaps** restores
the recorded timing. Changing this does not end a pause. The choice lasts through restarts
of the current recording.

On the command line, add `--replay-idle-cap` followed by the longest gap in recorded
seconds. Fractions work. This example for the Windows portable folder plays at twice
normal speed and waits at most one second between packets.

    .\mist.exe --terminal --replay session.dat --speed 2 --replay-idle-cap 2

The cap applies before speed scaling, including the wait before the first packet. Zero
removes all recorded delays. Without the option the original timing stays. It requires
`--replay` and also works with `--web`.

The playback clock jumps over the unused part of each gap. All packets still run in order.
**Jump to**, **Step**, **Restart** and the duration display use the original timestamps.
Jumping into a gap past its cap while paused keeps that position until you resume. Lua
timers still use wall time, so they can behave differently during shortened pauses.

## Lua startup

A startup script can select one recording with `loadReplay(path)` or the
legacy alias `loadRawFile(path)`. A relative Lua path resolves inside the
profile's `log` directory. Both calls return true on success or nil and a
diagnostic. A second request is refused. Playback begins after startup
scripts complete, in place of connecting to the supplied game host.
Use `assert(loadReplay("session.dat"))` to stop startup if loading fails.
The explicit CLI option avoids supplying a game endpoint altogether.

Recorded bytes pass through the console, protocol handlers and triggers.
Game commands and negotiation replies are discarded. No game connection
opens and connection events do not fire. **Use trusted scripts and data.**
Offline playback still runs Lua, including file access and HTTP requests.
Lua timers use wall time even when playback is paused. To avoid changing
your usual profile, use a separate `--home` and omit `--automation`.

## File format and limits

The reader validates the complete file before dispatching any packet. It
accepts Mudlet's big-endian signed 32-bit millisecond intervals followed
by 32-bit lengths and raw bytes. If that validation fails, the reader
tries the older 64-bit interval format. Recorded MCCP payloads are already
inflated. The reader accepts regular files up to 128 MiB, one million
packets and 1 MiB per packet. Negative intervals, lengths outside the
bounds and truncated frames are rejected.

Loading a replay over a live game connection is unsupported.
