# Mudlet Lua behaviour audit

## Latest results

Measured on 27 December 2026, on the code after 0.5.0, with all 140 spec files
from Mudlet `e78d575`: 7,245 passes, 514 failures and 696 skips.

| Failures | Count |
| --- | ---: |
| Deliberate differences | 387 |
| Limits of the test setup | 75 |
| Need a real window or sound | 48 |
| Real gaps, all about the built-in game list | 4 |

The other counts on this page and in the reviews it links are from older runs.
Each names the commit it measured. They are kept for their reasons.

## Reproduce the results

Run these commands from the repository root with a freshly built client
and a trusted Mudlet test checkout. The fixture option permits local
processes for the five listed suites in `tools/api-behaviour.py`.
The run uses the default virtual window. The runner models a pointer
and queues notifications in memory. It opens no desktop window and sends
no OS notifications. Use `--headless` in a separate run to exercise the
missing-window branches. Keep the two result sets separate because some
suites register different tests.

```sh
python3 tools/api-behaviour.py ../mudlet target/debug/mist-client --allow-spawn-fixtures --virtual-window > cases.tsv
python3 tools/spec-classes.py cases.tsv > classes.tsv
```

New failures count as real compatibility gaps. Each exception in
`tools/spec-exceptions.tsv` identifies the file, full case name, class
and reason. Review it when an assertion or its first failure changes.
A missing zip function, GMCP field or MXP event can fail before the test
reaches a deliberate restriction. MCCP exceptions require evidence of a
nested or corrupt stream. A traceback alone is insufficient. The
`denyCurrentSend` cases inspect a warning for the original private command.
The session tests check the bytes sent without requiring that disclosure.

## Optional local fixture run

Use a trusted checkout with Mudlet's CI scripts and HTTP assets present.
In sparse trees the runner can read tracked objects already stored locally.
Keep fixture runs separate from the offline run.

```sh
MUDLET_SOURCE=../mudlet python3 -B tools/test_spec_fixtures.py
python3 -B tools/api-behaviour.py ../mudlet target/debug/mist-client Networking_spec.lua --loopback-fixtures --allow-spawn-fixtures > networking-local.tsv
```

The first command runs a fixed client script against the upstream HTTP,
Telnet and MMCP peers. It checks the HTTP body and MMCP peer name and
verifies completion markers in the Telnet capture. All peers listen on
ephemeral IPv4 loopback ports and run in temporary directories.

The second command provides peer addresses and capture files to the
upstream specs. It preserves the child process's seccomp filter and the
startup script still exits before the normal network event loop. Cases
requiring live socket operations can therefore fail after fixture discovery.
Use the first command to verify connected behavior.

With client `020204c`, the seven fixture-aware suites went from 576 passes,
238 failures and 434 skips to 578 passes, 379 failures and 291 skips.
No previously passing case failed. The two new passes check unchanged
console borders and profile settings. Run the second command for each of
Networking, MSP, Media, Telnet, Miscallaneous, MxpParsing and TBufferEncoding
to reproduce this comparison. The switch does not provide Qt Multimedia,
a speech plugin, a Discord IPC service or the generic mapper package.

### Fixture failure triage

These are the 141 additional failures in the optional seven-suite run
at `020204c` against Mudlet `e78d575`. The table groups each case by the
first blocker observed. Line numbers refer to the upstream Lua specs.

| Cause | Cases | Evidence |
| --- | ---: | --- |
| Offline child blocks MMCP sockets | 78 | Networking 1735, 1875, 1907 and 1928 report operation not permitted. |
| HTTP completions need the running client | 50 | Networking 642–1267. The startup queue holds eight requests. Later calls can fail before receiving an ID. |
| Telnet connection needs the running client | 8 | Networking 3796, 3820, 3831, 3846, 3869, 3978, 3994 and 4008 wait for a connection or handler. |
| Permanent destination requires the connection manager | 1 | Networking 3949 requests a permanent switch. See [the privacy rule](security-differences.md#optional-loopback-fixtures). |
| Remote media unavailable | 4 | Media 1292, 1314, 1346 and 1366 reach the URL refusal in `mud-lua/src/automation/media.rs`. |

Running each HTTP case in a fresh process removed the queue failures.
All 50 then reached a wait for an event or an assertion about its result.
Enabling test mode in the combined Networking suite gave 134 passes,
164 failures and one skip. Its timer pump cannot run the host network
loop. The connected smoke test covers one normal exchange per peer.
The blocked cases still need connected-client coverage before drawing
conclusions about protocol compatibility.

## Historical audit

Mist `993e409` ran all 140 upstream spec files from Mudlet `e78d575` on
Linux. The job 8 rerun reproduced its original counts. The same binary ran both
harness changes, so their effects can be separated from client changes.

| Run | Pass | Fail | Skip |
| --- | ---: | ---: | ---: |
| Before the job 8 client changes, `2e8da34` | 5,915 | 1,870 | 673 |
| Job 8, original runner | 6,001 | 1,766 | 689 |
| Corrected default | 6,035 | 1,732 | 689 |
| Optional `--test-mode` | 6,134 | 2,215 | 566 |

A Lua error may include a source filename and line number. Removing
one such prefix before an exact comparison resolved 34 failures. A
separate check confirmed that a different message, a suffix match and
a call that never errors still fail. Test mode took
`MudletBusted_spec.lua` from 4 to 20 passes. It also exposes cases hidden
behind suite-level skips. Those cases change the denominator.

## Changed Mist behaviour

The following comparisons use the corrected default runner with Mudlet
`e78d575`. Each triple counts passes, failures and skips, in that order.
Each comparison starts at the preceding run for the same file. The opening
table preserves the baseline before these client changes.

### Triggers added during a line

Mist used to wait until the next line. It now offers the current line to
new root triggers after the surviving existing roots, in creation order.
Trigger_spec pins this in “offers a new trigger the current line after the
existing ones” and “a trigger killed earlier in a line’s pass does not fire
on that line”. Disabling prevents firing until re-enabled. A regression
also disables a newly created trigger before its turn.

“Stops a trigger that re-creates itself” limits a chain to 1,000 new
generations. Mist retires the runaway chain, preserving siblings. A separate
20,000-root budget per outer line defers excess roots until the next line
and reports a script error. Nested feeds share this budget.

- `Trigger_spec.lua` went from 256 / 165 / 9 to 277 / 144 / 9.
- `Alias_spec.lua` went from 48 / 27 / 7 to 48 / 27 / 7.

### Capture ownership and the last expanded command

Mist reused the outer multimatches table and left command at the outer
alias after expansion. Trigger_spec “should hand each fire its own capture
tables” gives each fire independent tables. Nested calls still restore
the caller’s captures. Alias_spec “leaves command holding the last command
expanded once the alias pass is over” keeps the outer command visible
inside its alias, then exposes the last expansion. An explicit assignment
by the script wins.

- `Trigger_spec.lua` went from 277 / 144 / 9 to 281 / 140 / 9.
- `Alias_spec.lua` went from 48 / 27 / 7 to 67 / 8 / 7.

### Patterns, highlights and nested input

Trigger_spec “hands the matchers a line that still ends in its newline”
adds the missing LF to the matcher subject, including for empty console
rows. The global line and painted cells keep their original lengths.
Highlights now follow edits before or inside a capture. Empty permanent
patterns no longer shift captures, and colour tests keep legacy and ANSI
rules distinct. Alias_spec “refuses a pattern that fails to compile” and
Trigger_spec “refuses a perl pattern that fails to compile” determine the
new diagnostics, including the byte offset.

A runaway feed used to block independent triggers on the outer line.
Trigger_spec “still lets another trigger on the same line feed after a
runaway is stopped” lets those triggers run while keeping the depth limit.
Alias_spec “still sends what another alias on the same command expands
after a runaway is stopped” likewise allows an independent alias after
50 nested calls.

- `Trigger_spec.lua` went from 281 / 140 / 9 to 312 / 109 / 9.
- `Alias_spec.lua` went from 67 / 8 / 7 to 71 / 4 / 7.

### Profile configuration

Other_spec round-trip checks now have map font, scale and colour settings,
server encoding, accessibility flags and a shared IRC preference store.
The previous API rejected those keys. Changes to IRC host, port or TLS
clear stored credentials. Scripts cannot fetch the password or use
configuration to grant network access. Map preferences here cover Lua
state only. Rendering and persistence were not measured.

- `Other_spec.lua` went from 314 / 97 / 4 to 337 / 74 / 4.

### Map changes and profile queries

Mapper_spec “does not rebuild the graph for exit weight filter edits that
change nothing” replaces the previous expectation of 14 filter callbacks
with seven for an unchanged room weight. A real change still gives 14.
Identical hash writes and clears are idempotent. Invalid direction names
return a refusal. XML import distinguishes a missing file, invalid document
and incorrect root without replacing a working map. Zoom follows the
displayed area and preserves other open views.

Miscallaneous_spec checks now resolve case variants of the current
profile name to the same description file. No other profile becomes
accessible. Automation queries check argument order and negative IDs
before looking up the selected item.

- `Mapper_spec.lua` went from 550 / 64 / 12 to 562 / 52 / 12.
- `Miscallaneous_spec.lua` went from 142 / 82 / 33 to 152 / 72 / 33.

### Counts during deferred cleanup

Mist used to subtract a killed alias or trigger from every count at once.
The Trigger_spec and Alias_spec second-kill cases distinguish lookup from
profile statistics. Items vanish from lookup immediately. Statistics retain
only numeric counts until the outer line finishes, so callbacks can still
be collected immediately. Miscallaneous_spec “reports a count for every
kind of item” now includes GIF labels and their actual playback state.

- `Trigger_spec.lua` went from 312 / 109 / 9 to 314 / 107 / 9.
- `Alias_spec.lua` went from 71 / 4 / 7 to 72 / 3 / 7.
- `Miscallaneous_spec.lua` went from 152 / 72 / 33 to 153 / 71 / 33.

### Live console and encoding settings

Other_spec round trips and ServerEncoding_spec now preserve Lua’s
explicit spelling of encoding aliases and leave the wire codec unchanged
on rejection. Previously some names changed spelling after a read.
The console and Lua palette now share edits and preserve existing alpha.
Blank-line handling reaches the parser. Snapshot restoration checks
read-only values and updates the actual command separator.

- `Other_spec.lua` went from 337 / 74 / 4 to 342 / 69 / 4.
- `ServerEncoding_spec.lua` went from 15 / 4 / 0 to 18 / 1 / 0.

### An explicit capture table

The first capture fix also replaced a fresh table supplied by a script.
Trigger_spec “hands a single-line fire the multimatches a script left in
place” requires preserving it for that fire. Weak keys track tables already
handed out, so a later fire still gets its own table. Reassigning a table
already seen by another fire does not reset its identity.

- `Trigger_spec.lua` went from 314 / 107 / 9 to 315 / 106 / 9.
- `Alias_spec.lua` went from 72 / 3 / 7 to 72 / 3 / 7.

### Lua startup, directories and translations

LuaGlobal_spec now gets a replaceable onConnect hook and errors for a
closed directory handle. Other_spec gains map-load summaries, direction
translation and explicit JSON catalogues with locale overrides. Each
catalogue is limited to 4 MiB. GeyserAdjustableContainer_spec can use
profile overrides. Built-in menu labels cover English and Russian, with
English fallback. Profile search paths and file access rules are unchanged.

- `LuaGlobal_spec.lua` went from 9 / 25 / 2 to 11 / 23 / 2.
- `Other_spec.lua` went from 342 / 69 / 4 to 359 / 52 / 4.
- `GeyserAdjustableContainer_spec.lua` went from 271 / 9 / 0 to 273 / 7 / 0.

### Scrolling and missing widgets

GUIUtils_spec expects negative scroll positions to count back from
the last line. Previously Mist ignored them. A position past the last line
now resumes following output. Missing labels, windows and command lines
return control-specific diagnostics.

- `GUIUtils_spec.lua` went from 371 / 17 / 0 to 380 / 8 / 0.

### Offline input and encoding

ServerWrap_spec now uses the server paragraph joiner for offline Telnet
data, including timeout flushes. Script text stays local. TBufferOSC_spec
and TBufferEncoding_spec distinguish a complete script invocation from
a network fragment. Escape sequences no longer cross these sources.
Truncated local characters produce a replacement while network sequences
can continue across packets. CP850 and BIG5-HKSCS are available.
ServerEncoding_spec checks the diagnostic for unrepresentable input,
which still fails before transmission. No Telnet rejection was relaxed.

- `ServerEncoding_spec.lua` went from 18 / 1 / 0 to 19 / 0 / 0.
- `TBufferEncoding_spec.lua` went from 50 / 28 / 33 to 55 / 23 / 33.
- `TBufferOSC_spec.lua` went from 60 / 25 / 7 to 65 / 20 / 7.
- `ServerWrap_spec.lua` went from 7 / 24 / 0 to 11 / 20 / 0.
- `LuaApiContracts_spec.lua` went from 176 / 23 / 1 to 178 / 21 / 1.

### Chat client diagnostics

MMCP checks argument positions and port ranges before looking up a peer
or opening a connection. Empty client lists and missing targets now
produce distinct messages. An empty group with connected peers has
its own diagnostic. An empty name restores the default. The
client list announces a local legend. Requests to share contacts,
relay data or snoop are still refused, including on a connected peer.

- `Networking_spec.lua` went from 66 / 92 / 141 to 108 / 50 / 141.

### Map style selection

Profiles now retain the seven case-sensitive mapStyle choices across
widget recreation and include the selection in JSON snapshots. Unknown
names leave the old setting unchanged. Visual presets and Mudlet XML
profile export remain separate work.

- `MapStyle_spec.lua` went from 6 / 12 / 0 to 18 / 0 / 0.

### Child window creation

An invalid parent returns false and a diagnostic before any widget
changes. A mixed-case spelling of main selects the main window, even
if a user window has the same spelling. Use a distinct name for a dock.

- `ParentWindowChildren_spec.lua` went from 13 / 11 / 0 to 24 / 0 / 0.

### Nested paragraphs

A trigger can supply the next row via feedTelnet while the outer stream
still has a paragraph pending. Deferred rows now share the stream and
the recursion limit. A list marker flushes the preceding row once.
The new regression exercises nested callbacks outside the upstream suite.

- `ServerWrap_spec.lua` remained at 23 / 8 / 0.

### Counting application calls

The runner captures pcall before installing spies. Calls used for test
isolation no longer inflate a spy count or hide a missing application
call. The negative fixture checks zero, duplicate and missing calls.

- `GeyserButton_spec.lua` went from 31 / 3 / 0 to 33 / 1 / 0.

### Media argument checks

Ordered calls now report the position and option name. Table calls
validate keys and values before looking up files or changing tracks.
A missing name in a table raises a Lua error. An explicit nil filename
returns a warning in the ordered form. The client still refuses remote
playback. Actual device playback remains outside this headless check.

- `Media_spec.lua` went from 14 / 87 / 171 to 86 / 15 / 171.

### HTTP refusals

Invalid header names and values identify the parameter that failed.
Upload errors omit directories, and URL errors omit embedded credentials,
query strings and request bodies. The HTTP API still refuses local file
copies and network shares.

- `Networking_spec.lua` went from 108 / 50 / 141 to 132 / 26 / 141.

### Telnet line mode and option changes

A peer's WILL SGA now receives DONT, matching Mudlet in line mode.
LINEMODE is refused in both directions. Repeated offers respect disabled
profile settings. Channel 102 keeps the last table until disconnection
but cannot send or receive after withdrawal. This change leaves payload
negotiation and decoder rejection checks in force.

- `Telnet_spec.lua` went from 77 / 130 / 24 to 83 / 124 / 24.

### Capture ownership during dispatch

Top-level input keeps the most recent line and finishes a capture scope
with empty tables. Nested input restores the caller's tables by reference.
An empty trigger script can still filter and expire without replacing
the tables. This differs from an anonymous function with an empty body,
which runs with its own captures.

- `Trigger_spec.lua` went from 315 / 106 / 9 to 339 / 82 / 9.

### Movie labels

Replacing the label text releases the visible movie while retaining
the registration used by profile statistics. The check exercises Lua
state and error reporting. It does not verify rendered animation.

- `UI_spec.lua` went from 550 / 125 / 25 to 564 / 111 / 25.
- `GeyserLabel_spec.lua` went from 324 / 28 / 6 to 325 / 27 / 6.

### MXP line breaks

NOBR suppresses one network line break. Mode changes, prompts and
secure action boundaries still end when required. SBR adds a styled
space. Local markup uses separate state and cannot consume a break in
the server stream. Server actions remain subject to command review.

- `MxpParsing_spec.lua` went from 8 / 38 / 1 to 16 / 30 / 1.
- `MXPTags_spec.lua` went from 16 / 42 / 0 to 22 / 36 / 0.

## Per-file run at 219f0f1

Mist `219f0f1` ran the same 140 files from Mudlet `e78d575`.
The [historical audit](#historical-audit) has the runs before it.

| Run | Pass | Fail | Skip |
| --- | ---: | ---: | ---: |
| Corrected default | 6,612 | 1,153 | 691 |
| Optional `--test-mode` | 6,723 | 1,620 | 572 |

### Changes from 5974475 to 219f0f1

Of the same 8,456 default cases, 278 moved from failure to pass.
The other outcomes stayed the same. The last 121 gains came after
the priority review at `63f2750`. Each column lists passes, failures
and skips. The comparison counts repeated titles separately.

| File | `5974475` | `63f2750` | `219f0f1` |
| --- | ---: | ---: | ---: |
| CommandLine_spec.lua | 49 / 13 / 0 | 49 / 13 / 0 | 50 / 12 / 0 |
| ConsoleClipboardByName_spec.lua | 37 / 7 / 0 | 37 / 7 / 0 | 40 / 4 / 0 |
| GeyserLabel_spec.lua | 324 / 28 / 6 | 325 / 27 / 6 | 339 / 13 / 6 |
| LuaApiContracts_spec.lua | 178 / 21 / 1 | 178 / 21 / 1 | 196 / 3 / 1 |
| MXPLinks_spec.lua | 0 / 194 / 0 | 2 / 192 / 0 | 2 / 192 / 0 |
| MXPTags_spec.lua | 16 / 42 / 0 | 22 / 36 / 0 | 22 / 36 / 0 |
| MXP_spec.lua | 11 / 39 / 0 | 11 / 39 / 0 | 16 / 34 / 0 |
| Mapper_spec.lua | 564 / 50 / 12 | 564 / 50 / 12 | 571 / 43 / 12 |
| Media_spec.lua | 14 / 87 / 171 | 86 / 15 / 171 | 86 / 15 / 171 |
| Miscallaneous_spec.lua | 153 / 71 / 33 | 153 / 71 / 33 | 160 / 64 / 33 |
| MxpParsing_spec.lua | 8 / 38 / 1 | 16 / 30 / 1 | 19 / 27 / 1 |
| Networking_spec.lua | 108 / 50 / 141 | 132 / 26 / 141 | 132 / 26 / 141 |
| Other_spec.lua | 359 / 52 / 4 | 359 / 52 / 4 | 365 / 46 / 4 |
| TBufferEncoding_spec.lua | 55 / 23 / 33 | 55 / 23 / 33 | 72 / 6 / 33 |
| TBufferOSC_spec.lua | 65 / 20 / 7 | 66 / 19 / 7 | 66 / 19 / 7 |
| Telnet_spec.lua | 77 / 130 / 24 | 83 / 124 / 24 | 89 / 118 / 24 |
| Trigger_spec.lua | 315 / 106 / 9 | 338 / 83 / 9 | 350 / 71 / 9 |
| UI_spec.lua | 550 / 125 / 25 | 564 / 111 / 25 | 586 / 89 / 25 |

A saved history limit of zero takes precedence over command line lookup
and setter argument checks. When the host provides no history file,
Mist still checks setter arguments. Valid calls report that history is
disabled and cannot enable persistence.

### Largest compatibility gaps at 63f2750

The default run recorded 6,491 passes, 1,274 failures and 691 skips.
Of those failures, 678 were class A. The remaining classes were 358 B,
119 C and 119 D. The ten largest class A counts are below. The named
capture after an earlier line edit failed in the full Trigger run and
passed on a separate rerun. The table retains the full-run failure.

| Upstream file | Class A failures |
| --- | ---: |
| UI_spec.lua | 96 |
| Trigger_spec.lua | 71 |
| Miscallaneous_spec.lua | 43 |
| MXP_spec.lua | 38 |
| Other_spec.lua | 37 |
| Mapper_spec.lua | 34 |
| Telnet_spec.lua | 28 |
| TBufferEncoding_spec.lua | 23 |
| GeyserLabel_spec.lua | 22 |
| LuaApiContracts_spec.lua | 20 |

See [Chromium checks](chromium-parity.md) for the graphical cases.

### Changes from 17da28b to 5974475

Across the same 8,456 cases, 100 failures became passes. No case moved
to a failure or skip. The comparison counts repeated titles separately.
Rerunning all 14 affected files with the runner from `17da28b` and
the client from `5974475` preserved 91 gains. The remaining nine
depend on runner corrections. Literal matching accounts for seven
(GUIUtils 2, IDManager 3 and Mapper 2), and isolating spy calls accounts
for two (GeyserButton). Each column gives passes, failures and skips
in that order.

| File | `17da28b` | `5974475` |
| --- | ---: | ---: |
| ConsoleEdges_spec.lua | 22 / 17 / 0 | 23 / 16 / 0 |
| GUIUtils_spec.lua | 380 / 8 / 0 | 382 / 6 / 0 |
| GeyserButton_spec.lua | 31 / 3 / 0 | 33 / 1 / 0 |
| IDManager_spec.lua | 127 / 3 / 2 | 130 / 0 / 2 |
| MapAreaHierarchy_spec.lua | 16 / 5 / 0 | 21 / 0 / 0 |
| MapEvents_spec.lua | 1 / 5 / 0 | 6 / 0 / 0 |
| MapStyle_spec.lua | 6 / 12 / 0 | 18 / 0 / 0 |
| Mapper_spec.lua | 562 / 52 / 12 | 564 / 50 / 12 |
| Miscallaneous_spec.lua | 152 / 72 / 33 | 153 / 71 / 33 |
| Networking_spec.lua | 66 / 92 / 141 | 108 / 50 / 141 |
| ParentWindowChildren_spec.lua | 13 / 11 / 0 | 24 / 0 / 0 |
| ServerWrap_spec.lua | 11 / 20 / 0 | 23 / 8 / 0 |
| UI_spec.lua | 549 / 126 / 25 | 550 / 125 / 25 |
| zz_Mapper3DView_spec.lua | 5 / 1 / 0 | 6 / 0 / 0 |

### Wrap boundaries

ServerWrap_spec “turns the join on where the continuation’s first word
would have ended” uses a 15-unit candidate window and 8-unit fit tolerance
in UTF-16, replacing 10 and 2. At width 78 the first line can change from
66 to 67 units and flip the decision. At width 20 the existing short cat
example now joins. Idle flush follows the upstream 300 ms timer.

- `ServerWrap_spec.lua` went from 11 / 20 / 0 to 23 / 8 / 0.

### Encoding report

The full run at 17da28b found one regression after adding Lua aliases.
The getMudletInfo case in Miscallaneous_spec now reports the current
spelling and the same list of names as getServerEncodingsList.

- `Miscallaneous_spec.lua` went from 152 / 72 / 33 to 153 / 71 / 33.

### Literal error matching in the runner

GUIUtils_spec supplies a start position and a literal flag for getRGB
errors. The runner had ignored both arguments. It now forwards them to
string.find. Negative fixtures check literal and position mismatches.
This correction changes runner results only.

- `GUIUtils_spec.lua` went from 380 / 8 / 0 to 382 / 6 / 0.

## Supporting reviews

The [ranked differences](real-differences.tsv) group the original 914
class A failures from 62 files into 243 groups. Each group gives the
number of affected cases, upstream and client references and the
relevant safety constraints. Ranking divides that count by an estimated
effort weight of 1, 3 or 8 for small, medium or large changes. The
weights express relative effort, not elapsed time.

These reviews refer to Mist `17da28b` and the results at `8c61091`.
They preserve that baseline as fixes land and classifications change.

- [Converting scripts](script-conversion.md)
- [Runner limitations and host requirements](runner-coverage.md)
- [What test mode exposes](test-mode.md)

The next two reviews use the full run at `5974475`.

- [Security and privacy boundaries by reason](security-differences.md)
- [Runner coverage for each failure and skip reason](runner-limitations.md)

## Failure triage

| Run | A · Script compatibility | B · Deliberate boundary | C · Test environment | D · Graphical or audio host |
| --- | ---: | ---: | ---: | ---: |
| Job 8 | 1,106 | 368 | 166 | 126 |
| Corrected default | 557 | 358 | 119 | 119 |
| Test mode | 656 | 735 | 110 | 119 |
| Failures unique to test mode | 103 | 365 | 38 | 0 |

Each failure has one primary classification. Class A includes Lua-visible
argument validation, return values, events and state, including widget and
media methods that can be checked without rendering. Treat A as a work
queue. Several failing cases can share a cause. Class B covers a deliberate
security or privacy rule for the reviewed default cases. The [summary TSV](../results/spec-files.tsv) gives the
rule and conversion for every B group. Class C includes missing fixtures,
restricted debugging, runner assumptions and asynchronous host callbacks.
Class D depends on actual geometry, native rendering or audio hardware.
Use the earliest blocking condition, so an unavailable debug hook is C
even in a widget test. A protocol payload that never negotiated its option
is B and provides no evidence about decoding after negotiation.

The summary has one row per file. Unprefixed fields describe the corrected
default. The `job8_` fields classify the original 1,766 failures, `mode_`
counts include every case in test mode, and `mode_new_` counts include only
failures absent from the corrected default. Match cases by filename and full
suite and case name. Brackets before each reason or conversion give the
original, default and test-mode counts in that order. Read rules and
conversions in matching order within a row.

Of 1,620 test-mode failures, 1,114 also failed by default.
Among the remaining 506, 398 had no corresponding default case,
103 were skipped and 5 passed in the default run.
Keep manual command review, Telnet negotiation and input
limits, and restricted Lua debugging in place when addressing these results.

## Deliberate differences

The review moved 41 failures from B to A in the default run at
`17da28b`. These covered lazy capture globals (15), MXP formatting and
captions (11), media refusal events (4), profile and history queries (4),
process argument checks (4) and archive diagnostics (3). The same cases
use the revised classification in test mode when they fail. The review
left pass, fail and skip outcomes and the Job 8 classifications unchanged.
Process launch, archive extraction and remote downloads retain their
existing restrictions.

Some denyCurrentSend checks infer delivery by searching an encoding
warning for the command itself. Mist keeps potentially private command
arguments out of warnings. Use a synthetic loopback peer to check delivery.
A test that fails first on an unsupported encoding remains a separate gap.

`getIrcChannels()` returns an empty list, and `getConfig("ircChannels")` an
empty string, until a player or script names a channel. Mudlet returns
`#mudlet`, its own help channel, and Networking_spec expects at least one.
Mist's players and problems don't belong in that channel.

Two runaway alias cases in Alias_spec expect the client to forward the
unexpanded command after hitting the recursion limit. The command can
contain private arguments. Mist drops it, reports the depth without the
text and suppresses further sends through expansion in the same runaway
branch. Bound the recursion in the script and explicitly send only the
reviewed final command. The loopback test
`alias_recursion_never_forwards_private_expansions_to_the_socket` checks
the outgoing bytes through connection close.

## Open design questions

Should scripts that inspect MXP command strings have a data-only
alternative? A possible adapter would return a copy of each action's
kind, display label, plain command text or URL, and prompt flag. Scripts
could compare or display those fields without parsing Lua. Opening an
action would still require a user gesture and the existing review flow.
Do not generate Lua source, execute a callback or submit text on a
script's behalf. This is a proposal. No adapter was added.

## Reproduce

Use a trusted copy of the Mudlet source tree, Linux with libseccomp.so.2,
Python 3 and an on-disk temporary directory. From the Mist root run

```sh
cargo build --locked -p mud-client --bin mist-client
python3 tools/api-behaviour.py ../mudlet target/debug/mist-client --allow-spawn-fixtures > cases.tsv
python3 tools/api-behaviour.py ../mudlet target/debug/mist-client --test-mode --allow-spawn-fixtures > mode.tsv
awk -F '\t' '{n[$2]++} END {for (key in n) print key, n[key]}' cases.tsv
```

The audit uses `--allow-spawn-fixtures` with the reviewed Mudlet checkout.
This gives the entire named file permission to launch processes. Leave it
off for other sources. All remaining files run with process calls disabled.

| Upstream file | Reason for `--allow-spawn` |
| --- | --- |
| Mapper_spec.lua | Set file permissions for read-only fixtures with chmod |
| Media_spec.lua | Change permissions on a locked directory with chmod |
| Miscallaneous_spec.lua | Read the machine architecture with io.popen and uname |
| Networking_spec.lua | Restore permissions with chmod during cleanup |
| Package_spec.lua | Create zip archives for installation tests |

Run `python3 tools/test_api_behaviour.py` to check that a known failure,
a pass following cleanup, a spy assertion and a pending case are recorded
correctly. The optional third argument is a filename glob such as
`'Telnet_spec.lua'`. The tab-separated fields are filename, status,
case name and failure or skip reason. The runner completes the audit
even if cases fail. Check the status column for results.

Each file starts a new Mist process in a disposable
`profiles/Mudlet self-test` directory, with no installed player packages.
The startup script exits before connecting. A seccomp filter blocks
network connections, binds and datagram sends. This is still **trusted
code** with filesystem access. The address space limit is 2 GiB and
the timeout is ten minutes per file. No live servers, GUI, external
fixtures or speech models were enabled. The optional run enables
`MUDLET_TEST_MODE=1` in the child. It can pump profile timers, but the
host cannot run a second network, file or GUI event loop inside Lua.

`tools/spec.lua` implements the Busted subset used here, including nested
suites, setup and cleanup, assertions, spies, stubs and pending cases.
Counts include dynamically generated cases. A failed setup counts against
each affected case. A registration or teardown failure is one failure
and later cases within an aborted registration cannot be counted.
Files that return immediately under the upstream fuzz flag guard count as
one skipped file each. Two registration groups rely on debug access that Mist limits.
The runner compares the whole expected error, allowing one Lua source
location prefix. It uses simple table equality. Available debug
functions and call stacks can affect results. Counts describe this
specific test configuration. They include missing fixtures and
harness limitations alongside real differences in behaviour.

## Findings and fixes

- Most `MXPLinks_spec.lua` failures involve executable Lua links.
  Mist stores actions as data and requires command review. Spoiler masking,
  underlines and decoded visible captions can be tested independently.
  Forced MXP processing keeps local formatting separate from partial
  server tags.
- Offline Telnet injection resets a broken decoder on error, allowing
  later independent input to be read. Live decoder rejection rules are
  unchanged. Upstream accepts some unsolicited subnegotiations and larger
  scripted feeds that Mist rejects.
- Trigger capture tables exist before the first dispatch. Single-line
  triggers no longer inherit previous multiline captures. Mist
  builds the tables when a script first reads them, as Mudlet does. Turning off
  `lazyCaptureGlobals` builds them at once.
- The speech recognition API now exposes the disabled-engine state and
  reports errors without recursively calling the same error handler.
  Mist does not record audio or load models.
- Named command lines gained missing-name and argument diagnostics.
  History settings still require separate checks for unknown input names.
  Profile-level command history policy remains in force.
- Further failures include GUI geometry, multimedia, profile management,
  partial configuration support, transport fixtures and assertions that
  assume full Lua debug access. This is an open compatibility list.

## Per-file results

Each class column gives A / B / C / D. The middle column gives
pass / fail / skip for the corrected default. The last column references
skip reasons for the default and optional test mode respectively, with
multiplicity per file. See the TSV for all test-mode counts.

| Spec file | Job 8 classes | Default P / F / S | Default classes | Skips, default → test mode |
| --- | ---: | ---: | ---: | --- |
| `AFreshProfile_spec.lua` | 0 / 0 / 0 / 0 | 1 / 0 / 0 | 0 / 0 / 0 / 0 | — → — |
| `AProfileStyleSheetReach_spec.lua` | 0 / 0 / 0 / 14 | 2 / 14 / 0 | 0 / 0 / 0 / 14 | — → — |
| `Actions_spec.lua` | 1 / 0 / 0 / 0 | 2 / 1 / 1 | 1 / 0 / 0 / 0 | 1 → — |
| `AddonCommand_spec.lua` | 19 / 0 / 0 / 0 | 28 / 19 / 0 | 19 / 0 / 0 / 0 | — → — |
| `Alias_spec.lua` | 26 / 0 / 1 / 0 | 72 / 3 / 7 | 0 / 2 / 1 / 0 | 2 ×6, 3 → — |
| `ApiArgFuzz_spec.lua` | 0 / 0 / 0 / 0 | 0 / 0 / 1 | 0 / 0 / 0 / 0 | 4 → 4 |
| `BeforeMapWidget_spec.lua` | 0 / 0 / 8 / 0 | 0 / 8 / 0 | 0 / 0 / 8 / 0 | — → — |
| `BlinkTextTeardown_spec.lua` | 0 / 0 / 0 / 0 | 0 / 0 / 1 | 0 / 0 / 0 / 0 | 5 → — |
| `BufferManipFuzz_spec.lua` | 0 / 0 / 0 / 0 | 0 / 0 / 1 | 0 / 0 / 0 / 0 | 4 → 4 |
| `BufferTrimCursor_spec.lua` | 4 / 0 / 0 / 0 | 0 / 4 / 0 | 4 / 0 / 0 / 0 | — → — |
| `CommandLine_spec.lua` | 11 / 2 / 0 / 0 | 50 / 12 / 0 | 10 / 2 / 0 / 0 | — → — |
| `ConsoleClearByName_spec.lua` | 5 / 0 / 0 / 0 | 14 / 5 / 0 | 5 / 0 / 0 / 0 | — → — |
| `ConsoleClipboardByName_spec.lua` | 5 / 0 / 2 / 0 | 40 / 4 / 0 | 2 / 0 / 2 / 0 | — → — |
| `ConsoleCursorByName_spec.lua` | 6 / 0 / 0 / 0 | 22 / 6 / 0 | 6 / 0 / 0 / 0 | — → — |
| `ConsoleCursorPastLineEnd_spec.lua` | 2 / 0 / 0 / 0 | 3 / 2 / 0 | 2 / 0 / 0 / 0 | — → — |
| `ConsoleEdges_spec.lua` | 17 / 0 / 0 / 0 | 23 / 16 / 0 | 16 / 0 / 0 / 0 | — → — |
| `ConsoleFontsByName_spec.lua` | 17 / 0 / 0 / 7 | 11 / 24 / 0 | 17 / 0 / 0 / 7 | — → — |
| `ConsoleHorizontalScroll_spec.lua` | 0 / 0 / 0 / 0 | 0 / 0 / 1 | 0 / 0 / 0 / 0 | 6 → 7 |
| `ConsoleLinksByName_spec.lua` | 0 / 0 / 1 / 0 | 0 / 1 / 0 | 0 / 0 / 1 / 0 | — → — |
| `ConsoleScrollByName_spec.lua` | 9 / 0 / 0 / 3 | 15 / 12 / 0 | 9 / 0 / 0 / 3 | — → — |
| `ConsoleSelectionByName_spec.lua` | 0 / 0 / 0 / 0 | 22 / 0 / 0 | 0 / 0 / 0 / 0 | — → — |
| `ConsoleSelectionStyle_spec.lua` | 0 / 0 / 0 / 0 | 5 / 0 / 0 | 0 / 0 / 0 / 0 | — → — |
| `ConsoleSizeEvent_spec.lua` | 0 / 0 / 0 / 9 | 3 / 9 / 0 | 0 / 0 / 0 / 9 | — → — |
| `ConsoleWrap_spec.lua` | 3 / 0 / 0 / 0 | 56 / 3 / 0 | 3 / 0 / 0 / 0 | — → — |
| `ConsoleWrapByName_spec.lua` | 10 / 0 / 0 / 0 | 23 / 10 / 0 | 10 / 0 / 0 / 0 | — → — |
| `CursorShapes_spec.lua` | 0 / 0 / 0 / 0 | 5 / 0 / 0 | 0 / 0 / 0 / 0 | — → — |
| `DB_spec.lua` | 2 / 0 / 1 / 0 | 460 / 2 / 0 | 2 / 0 / 0 / 0 | — → — |
| `DateTime_spec.lua` | 0 / 0 / 0 / 0 | 48 / 0 / 0 | 0 / 0 / 0 / 0 | — → — |
| `DebugTools_spec.lua` | 0 / 0 / 2 / 0 | 30 / 2 / 0 | 0 / 0 / 2 / 0 | — → — |
| `DeleteOldProfiles_spec.lua` | 0 / 0 / 0 / 0 | 0 / 0 / 1 | 0 / 0 / 0 / 0 | 8 → 8 |
| `Discord_spec.lua` | 0 / 0 / 0 / 0 | 0 / 0 / 62 | 0 / 0 / 0 / 0 | 9 ×62 → 9 ×62 |
| `EchoLineFeeds_spec.lua` | 5 / 0 / 0 / 0 | 4 / 5 / 0 | 5 / 0 / 0 / 0 | — → — |
| `EditorFont_spec.lua` | 0 / 0 / 0 / 10 | 0 / 10 / 0 | 0 / 0 / 0 / 10 | — → — |
| `EmptyBufferOps_spec.lua` | 0 / 0 / 0 / 0 | 38 / 0 / 0 | 0 / 0 / 0 / 0 | — → — |
| `EnableDisableByName_spec.lua` | 1 / 0 / 0 / 0 | 5 / 1 / 0 | 1 / 0 / 0 / 0 | — → — |
| `GMCP_spec.lua` | 6 / 0 / 1 / 0 | 24 / 7 / 0 | 6 / 0 / 1 / 0 | — → — |
| `GUIUtils_spec.lua` | 15 / 0 / 4 / 0 | 382 / 6 / 0 | 4 / 0 / 2 / 0 | — → — |
| `GenericMapperEditGate_spec.lua` | 0 / 0 / 0 / 0 | 0 / 0 / 2 | 0 / 0 / 0 / 0 | 10 ×2 → 10 ×2 |
| `GenericMapperHelp_spec.lua` | 0 / 0 / 0 / 0 | 0 / 0 / 1 | 0 / 0 / 0 / 0 | 10 → 10 |
| `GenericMapperLabels_spec.lua` | 0 / 0 / 0 / 0 | 0 / 0 / 1 | 0 / 0 / 0 / 0 | 10 → 10 |
| `GenericMapperLines_spec.lua` | 0 / 0 / 0 / 0 | 0 / 0 / 1 | 0 / 0 / 0 / 0 | 10 → 10 |
| `GenericMapperMapLoad_spec.lua` | 0 / 0 / 0 / 0 | 0 / 0 / 1 | 0 / 0 / 0 / 0 | 10 → 10 |
| `GenericMapperMapWindow_spec.lua` | 0 / 0 / 0 / 0 | 0 / 0 / 1 | 0 / 0 / 0 / 0 | 10 → 10 |
| `GenericMapperMoves_spec.lua` | 0 / 0 / 0 / 0 | 0 / 0 / 4 | 0 / 0 / 0 / 0 | 10 ×4 → 10 ×4 |
| `GenericMapperPath_spec.lua` | 0 / 0 / 0 / 0 | 0 / 0 / 1 | 0 / 0 / 0 / 0 | 10 → 10 |
| `GenericMapperPrompt_spec.lua` | 0 / 0 / 0 / 0 | 0 / 0 / 1 | 0 / 0 / 0 / 0 | 10 → 10 |
| `GenericMapperSpeedwalk_spec.lua` | 0 / 0 / 0 / 0 | 0 / 0 / 1 | 0 / 0 / 0 / 0 | 10 → 10 |
| `GenericMapperStartMapping_spec.lua` | 0 / 0 / 0 / 0 | 0 / 0 / 1 | 0 / 0 / 0 / 0 | 10 → 10 |
| `GenericMapperSwedish_spec.lua` | 0 / 0 / 0 / 0 | 0 / 0 / 1 | 0 / 0 / 0 / 0 | 10 → 10 |
| `GenericMapperUtf8_spec.lua` | 0 / 0 / 0 / 0 | 0 / 0 / 1 | 0 / 0 / 0 / 0 | 10 → 10 |
| `GeyserAdjustableContainer_spec.lua` | 2 / 0 / 0 / 7 | 273 / 7 / 0 | 0 / 0 / 0 / 7 | — → — |
| `GeyserButton_spec.lua` | 1 / 0 / 2 / 0 | 33 / 1 / 0 | 1 / 0 / 0 / 0 | — → — |
| `GeyserColor_spec.lua` | 0 / 0 / 0 / 0 | 29 / 0 / 0 | 0 / 0 / 0 / 0 | — → — |
| `GeyserCommandLine_spec.lua` | 1 / 0 / 0 / 0 | 24 / 1 / 2 | 1 / 0 / 0 / 0 | 11, 12 → 11, 12 |
| `GeyserContainer_spec.lua` | 0 / 0 / 5 / 0 | 129 / 5 / 6 | 0 / 0 / 5 / 0 | 13, 14, 15, 16, 17, 18 → 13, 14, 15, 16, 17, 18 |
| `GeyserGauge_spec.lua` | 0 / 0 / 2 / 0 | 261 / 1 / 0 | 0 / 0 / 1 / 0 | — → — |
| `GeyserHBox_spec.lua` | 0 / 0 / 0 / 0 | 31 / 0 / 0 | 0 / 0 / 0 / 0 | — → — |
| `GeyserLabel_spec.lua` | 23 / 0 / 4 / 5 | 339 / 13 / 6 | 8 / 0 / 0 / 5 | 19 ×3, 20, 21, 22 → 19 ×3, 20, 21, 22 |
| `GeyserList_spec.lua` | 0 / 0 / 0 / 0 | 61 / 0 / 0 | 0 / 0 / 0 / 0 | — → — |
| `GeyserListItem_spec.lua` | 1 / 0 / 0 / 0 | 25 / 1 / 0 | 1 / 0 / 0 / 0 | — → — |
| `GeyserMapper_spec.lua` | 0 / 0 / 0 / 0 | 24 / 0 / 3 | 0 / 0 / 0 / 0 | 23, 24, 25 → 23, 24, 25 |
| `GeyserMiniConsole_spec.lua` | 0 / 0 / 0 / 3 | 77 / 3 / 1 | 0 / 0 / 0 / 3 | 26 → 26 |
| `GeyserScrollBox_spec.lua` | 1 / 0 / 0 / 0 | 49 / 1 / 2 | 1 / 0 / 0 / 0 | 27, 28 → 27, 28 |
| `GeyserStyleSheet_spec.lua` | 0 / 0 / 0 / 0 | 28 / 0 / 0 | 0 / 0 / 0 / 0 | — → — |
| `GeyserTextEdit_spec.lua` | 0 / 0 / 0 / 0 | 21 / 0 / 1 | 0 / 0 / 0 / 0 | 29 → 29 |
| `GeyserUserWindow_spec.lua` | 0 / 0 / 0 / 4 | 57 / 4 / 2 | 0 / 0 / 0 / 4 | 30, 31 → 30, 31 |
| `GeyserVBox_spec.lua` | 0 / 0 / 0 / 0 | 26 / 0 / 0 | 0 / 0 / 0 / 0 | — → — |
| `GeyserWindow_spec.lua` | 0 / 0 / 0 / 0 | 20 / 0 / 0 | 0 / 0 / 0 / 0 | — → — |
| `HostApi_spec.lua` | 6 / 0 / 0 / 0 | 9 / 6 / 0 | 6 / 0 / 0 / 0 | — → — |
| `IDManager_spec.lua` | 3 / 0 / 0 / 0 | 130 / 0 / 2 | 0 / 0 / 0 / 0 | 32, 33 → — |
| `IngestSgrFuzz_spec.lua` | 0 / 0 / 0 / 0 | 0 / 0 / 1 | 0 / 0 / 0 / 0 | 4 → 4 |
| `InsertTextNewline_spec.lua` | 1 / 0 / 0 / 0 | 9 / 1 / 0 | 1 / 0 / 0 / 0 | — → — |
| `KeyBinds_spec.lua` | 3 / 0 / 4 / 0 | 33 / 7 / 0 | 3 / 0 / 4 / 0 | — → — |
| `LegacyEncodingFuzz_spec.lua` | 0 / 0 / 0 / 0 | 0 / 0 / 1 | 0 / 0 / 0 / 0 | 4 → 4 |
| `LuaApiContracts_spec.lua` | 22 / 0 / 1 / 0 | 196 / 3 / 1 | 2 / 0 / 1 / 0 | 34 → 34 |
| `LuaErrorObjects_spec.lua` | 0 / 0 / 0 / 0 | 0 / 0 / 1 | 0 / 0 / 0 / 0 | 35 → — |
| `LuaGlobal_spec.lua` | 4 / 21 / 0 / 0 | 11 / 23 / 2 | 6 / 17 / 0 / 0 | 36 ×2 → 36 ×2 |
| `MSP_spec.lua` | 0 / 0 / 0 / 0 | 0 / 0 / 31 | 0 / 0 / 0 / 0 | 37 ×30, 38 → 37 ×30, 38 |
| `MXP_spec.lua` | 38 / 0 / 0 / 1 | 16 / 34 / 0 | 33 / 0 / 0 / 1 | — → — |
| `MXPLinks_spec.lua` | 0 / 194 / 0 / 0 | 2 / 192 / 0 | 9 / 183 / 0 / 0 | — → — |
| `MXPTags_spec.lua` | 21 / 21 / 0 / 0 | 22 / 36 / 0 | 11 / 25 / 0 / 0 | — → — |
| `MainCommandLineGeometry_spec.lua` | 0 / 0 / 0 / 5 | 17 / 5 / 2 | 0 / 0 / 0 / 5 | 39 ×2 → — |
| `MainConsoleEcho_spec.lua` | 2 / 0 / 0 / 0 | 8 / 2 / 0 | 2 / 0 / 0 / 0 | — → — |
| `MainWindowInfo_spec.lua` | 0 / 0 / 0 / 0 | 9 / 0 / 0 | 0 / 0 / 0 / 0 | — → — |
| `MapAreaHierarchy_spec.lua` | 5 / 0 / 0 / 0 | 21 / 0 / 0 | 0 / 0 / 0 / 0 | — → — |
| `MapEmptinessChecks_spec.lua` | 0 / 0 / 0 / 0 | 0 / 0 / 1 | 0 / 0 / 0 / 0 | 40 → 40 |
| `MapEnvironmentKit_spec.lua` | 0 / 0 / 0 / 0 | 19 / 0 / 0 | 0 / 0 / 0 / 0 | — → — |
| `MapEvents_spec.lua` | 5 / 0 / 0 / 0 | 6 / 0 / 0 | 0 / 0 / 0 / 0 | — → — |
| `MapFileAudit_spec.lua` | 5 / 0 / 0 / 0 | 24 / 5 / 0 | 5 / 0 / 0 / 0 | — → — |
| `MapFileFuzz_spec.lua` | 0 / 0 / 0 / 0 | 0 / 0 / 1 | 0 / 0 / 0 / 0 | 4 → 4 |
| `MapRoomTables_spec.lua` | 2 / 0 / 0 / 0 | 7 / 2 / 0 | 2 / 0 / 0 / 0 | — → — |
| `MapStyle_spec.lua` | 12 / 0 / 0 / 0 | 18 / 0 / 0 | 0 / 0 / 0 / 0 | — → — |
| `MapSymbolPrivateUse_spec.lua` | 0 / 0 / 0 / 3 | 0 / 3 / 0 | 0 / 0 / 0 / 3 | — → — |
| `MapSymbolVariationSelector_spec.lua` | 0 / 0 / 0 / 2 | 0 / 2 / 0 | 0 / 0 / 0 / 2 | — → — |
| `MapViewportLimits_spec.lua` | 0 / 0 / 0 / 2 | 6 / 2 / 0 | 0 / 0 / 0 / 2 | — → — |
| `Mapper_spec.lua` | 48 / 0 / 9 / 7 | 571 / 43 / 12 | 27 / 0 / 9 / 7 | 41 ×7, 42, 43, 44, 45, 46 → 117, 118 ×3, 43, 44, 45 |
| `MatchesUnsetGroups_spec.lua` | 6 / 0 / 0 / 0 | 2 / 6 / 0 | 6 / 0 / 0 / 0 | — → — |
| `Media_spec.lua` | 79 / 5 / 0 / 3 | 86 / 15 / 171 | 11 / 1 / 0 / 3 | 34, 37 ×125, 38 ×22, 47, 48 ×22 → 34, 37 ×125, 38 ×22, 47, 48 ×22 |
| `Miscallaneous_spec.lua` | 42 / 18 / 22 / 0 | 160 / 64 / 33 | 36 / 15 / 13 / 0 | 49 ×2, 50, 51, 52 ×4, 53 ×6, 54, 55 ×11, 46 ×7 → 56 |
| `MoveCursorPastEnd_spec.lua` | 1 / 0 / 0 / 0 | 9 / 1 / 0 | 1 / 0 / 0 / 0 | — → — |
| `MudletBusted_spec.lua` | 0 / 0 / 16 / 0 | 4 / 16 / 0 | 0 / 0 / 16 / 0 | — → — |
| `MudletObjectsApi_spec.lua` | 0 / 0 / 2 / 0 | 62 / 2 / 0 | 0 / 0 / 2 / 0 | — → — |
| `MxpParsing_spec.lua` | 37 / 1 / 0 / 0 | 19 / 27 / 1 | 14 / 13 / 0 / 0 | 57 → 58 |
| `Networking_spec.lua` | 85 / 4 / 4 / 0 | 132 / 26 / 141 | 14 / 10 / 2 / 0 | 59 ×50, 60 ×79, 61, 62 ×10, 63 → 59 ×50, 60 ×79, 61, 62 ×10 |
| `Other_spec.lua` | 82 / 1 / 26 / 0 | 365 / 46 / 4 | 31 / 1 / 14 / 0 | 64, 65, 35, 2 → — |
| `Package_spec.lua` | 0 / 0 / 0 / 0 | 0 / 0 / 1 | 0 / 0 / 0 / 0 | 66 → 67, 68 ×2, 69, 70 ×6 |
| `ParentWindowChildren_spec.lua` | 11 / 0 / 0 / 0 | 24 / 0 / 0 | 0 / 0 / 0 / 0 | — → — |
| `ProfileFocus_spec.lua` | 0 / 0 / 0 / 0 | 0 / 0 / 4 | 0 / 0 / 0 / 0 | 35 ×4 → — |
| `Regex_spec.lua` | 3 / 0 / 0 / 0 | 49 / 3 / 0 | 3 / 0 / 0 / 0 | — → — |
| `ReversedSelection_spec.lua` | 0 / 0 / 0 / 0 | 4 / 0 / 0 | 0 / 0 / 0 / 0 | — → — |
| `RoomDB_spec.lua` | 1 / 0 / 0 / 0 | 41 / 1 / 0 | 1 / 0 / 0 / 0 | — → — |
| `STT_spec.lua` | 0 / 0 / 0 / 0 | 36 / 0 / 2 | 0 / 0 / 0 / 0 | 71, 72 → 71, 72 |
| `ServerEncoding_spec.lua` | 4 / 0 / 0 / 0 | 19 / 0 / 0 | 0 / 0 / 0 / 0 | — → — |
| `ServerWrap_spec.lua` | 20 / 0 / 4 / 0 | 23 / 8 / 0 | 4 / 0 / 4 / 0 | — → — |
| `Spawn_spec.lua` | 0 / 7 / 0 / 0 | 0 / 7 / 18 | 4 / 3 / 0 / 0 | 73 ×5, 74 ×13 → — |
| `StarterUiChatWelcome_spec.lua` | 0 / 2 / 0 / 0 | 0 / 2 / 0 | 0 / 2 / 0 / 0 | — → — |
| `StringUtils_spec.lua` | 4 / 0 / 4 / 0 | 110 / 4 / 0 | 4 / 0 / 0 / 0 | — → — |
| `SubConsoleEcho_spec.lua` | 1 / 0 / 0 / 0 | 24 / 1 / 0 | 1 / 0 / 0 / 0 | — → — |
| `SubConsoleGeometry_spec.lua` | 0 / 0 / 0 / 0 | 8 / 0 / 0 | 0 / 0 / 0 / 0 | — → — |
| `TBufferEncoding_spec.lua` | 28 / 0 / 0 / 0 | 72 / 6 / 33 | 6 / 0 / 0 / 0 | 75, 55, 76 ×31 → 75, 77 ×31 |
| `TBufferOSC_spec.lua` | 25 / 0 / 0 / 0 | 66 / 19 / 7 | 19 / 0 / 0 / 0 | 78 ×2, 79 ×5 → — |
| `TableUtils_spec.lua` | 1 / 0 / 10 / 0 | 140 / 1 / 0 | 1 / 0 / 0 / 0 | — → — |
| `Telnet_spec.lua` | 47 / 74 / 12 / 0 | 89 / 118 / 24 | 22 / 84 / 12 / 0 | 80, 81, 82, 55, 83, 84, 76 ×3, 57, 85 ×14 → 80, 81, 83, 84, 86, 58 ×3, 85 ×14 |
| `TelnetTriggerFuzz_spec.lua` | 0 / 0 / 0 / 0 | 0 / 0 / 1 | 0 / 0 / 0 / 0 | 4 → 4 |
| `TempItemOrder_spec.lua` | 0 / 0 / 0 / 0 | 2 / 0 / 0 | 0 / 0 / 0 / 0 | — → — |
| `TextEdit_spec.lua` | 2 / 0 / 0 / 0 | 33 / 2 / 0 | 2 / 0 / 0 / 0 | — → — |
| `TextEditSelection_spec.lua` | 1 / 0 / 0 / 0 | 14 / 1 / 0 | 1 / 0 / 0 / 0 | — → — |
| `TreeIndex_spec.lua` | 0 / 0 / 0 / 0 | 0 / 0 / 28 | 0 / 0 / 0 / 0 | 87 ×28 → — |
| `TreeLinkage_spec.lua` | 1 / 0 / 0 / 0 | 4 / 1 / 0 | 1 / 0 / 0 / 0 | — → — |
| `Trigger_spec.lua` | 137 / 16 / 12 / 0 | 350 / 71 / 9 | 59 / 0 / 12 / 0 | 88 ×2, 2, 89, 90, 91 ×2, 92 ×2 → 89 |
| `TriggerFlood_spec.lua` | 1 / 0 / 0 / 0 | 0 / 1 / 18 | 1 / 0 / 0 / 0 | 93 ×18 → 93 ×18 |
| `UI_spec.lua` | 116 / 2 / 7 / 15 | 586 / 89 / 25 | 74 / 0 / 7 / 8 | 94, 95, 96, 97, 98, 99, 100, 101, 102, 103, 104, 105, 106, 107, 34, 108 ×3, 109, 110, 111, 112, 113, 114, 115 → 94, 95, 96, 97, 98, 99, 100, 101, 102, 103, 104, 105, 107, 34, 116, 109, 110, 112, 113, 114, 115 |
| `WindowGeometry_spec.lua` | 0 / 0 / 0 / 11 | 8 / 11 / 0 | 0 / 0 / 0 / 11 | — → — |
| `WindowSize_spec.lua` | 0 / 0 / 0 / 3 | 2 / 3 / 0 | 0 / 0 / 0 / 3 | — → — |
| `WindowVisible_spec.lua` | 0 / 0 / 0 / 10 | 9 / 10 / 0 | 0 / 0 / 0 / 10 | — → — |
| `WrapIndentBounds_spec.lua` | 0 / 0 / 0 / 0 | 4 / 0 / 0 | 0 / 0 / 0 / 0 | — → — |
| `WrapWidth_spec.lua` | 0 / 0 / 0 / 0 | 3 / 0 / 0 | 0 / 0 / 0 / 0 | — → — |
| `XmlImportFuzz_spec.lua` | 0 / 0 / 0 / 0 | 0 / 0 / 1 | 0 / 0 / 0 / 0 | 4 → 4 |
| `zz_Mapper3DView_spec.lua` | 1 / 0 / 0 / 0 | 6 / 0 / 0 | 0 / 0 / 0 / 0 | — → — |
| `zz_MapperAreaGraph_spec.lua` | 0 / 0 / 0 / 2 | 18 / 2 / 0 | 0 / 0 / 0 / 2 | — → — |

## Skip reasons

1. these specs install a package, which needs pumpEvents()
2. uninstalling the fixture needs pumpEvents(), which does nothing outside MUDLET_TEST_MODE
3. waiting for a timer needs pumpEvents(), which does nothing outside MUDLET_TEST_MODE
4. MUDLET_FUZZ disabled
5. needs pumpEvents(), which only test mode offers
6. these specs wait for a console to paint, which needs pumpEvents()
7. no font size showed the scroll bar's height in the row count
8. the deleteOldProfiles package is not installed in this profile
9. MUDLET_TEST_DISCORD_CAPTURE_FILE is not set (fake Discord IPC server not running)
10. the generic mapper is not installed in this profile
11. Geyser.CommandLine:selectText selects every character - the selection itself is not readable from Lua and needs a getCmdLineSelection getter
12. Geyser.CommandLine:setAction runs the action when the command line sends its text - no Lua API submits input to a command line, so this needs a functional test
13. no numeric locale that writes a decimal comma on this machine
14. Geyser.testLabels builds 101 labels for a person to look at - leaves labelTestContainer behind
15. Geyser.testGauges builds 100 gauges for a person to look at - leaves gaugeTestContainer behind
16. Geyser.demo1 builds a demo UI for a person to resize and click - leaves geyserDemoContainer behind
17. demoCallback1 only runs from Geyser.demo1's label, off that demo's own gauges and consoles
18. demoCallback2 only runs from Geyser.demo1's label, and moves that demo's own container
19. this platform's label font draws plain bold text no wider
20. the movie following the label's size needs a getter for the scaled size
21. the label callbacks firing on a real mouse event needs GUI automation
22. Geyser.Label:setLinkStyle reporting whether the styling reached the label - the three wrappers discard the nil and error message their global answers with, and Mudlet has no link style getter
23. Geyser.Mapper:setDockPosition docks the map widget against the edge it names - which edge it ended up on is not readable from Lua
24. Geyser.Mapper:raise/lower stack the map against the other windows - Mudlet exposes no z-order readback
25. Geyser.Mapper embedded in the main console - an embedded mapper cannot be undone, so it cannot be created inside this suite
26. a command line action running on a real return keypress needs GUI automation
27. Geyser.ScrollBox shows Qt's own scroll bar once a child overflows it - a scroll box is not a console, so no console scroll bar getter can report it; this needs a scroll box specific getter
28. Geyser.ScrollBox:setStyleSheet - the method is commented out in GeyserScrollBox.lua because Mudlet has no setScrollBoxStyleSheet primitive to call
29. Geyser.TextEdit read-only, placeholder, font and tab focus taking effect on the widget - Mudlet reports none of them back, so this needs text edit getters
30. Geyser.UserWindow:setDockPosition docking the window against the edge it names - which edge a user window ended up docked to, and whether it docks by itself when dragged, are not readable from Lua
31. Geyser.UserWindow restoreLayout reopens the window where it was last left
32. Should run the function it was given exactly once - needs MUDLET_TEST_MODE for waitForEvent
33. Should hand the fourth argument to tempTimer as its repeating flag - needs MUDLET_TEST_MODE for waitForEvent
34. there is a main window
35. waiting for the other profile needs pumpEvents(), which is refused outside MUDLET_TEST_MODE
36. needs symbolic links
37. Qt Multimedia did not start playback in this environment
38. no local HTTP fixture server (set MUDLET_TEST_HTTP_PORT)
39. the line goes back to the footer after Qt has hidden its window, which needs pumpEvents()
40. neither the starter UI nor the generic mapper is installed in this profile
41. the dock is only laid out once pumpEvents() runs
42. the dock is only placed once pumpEvents() runs
43. the map dock's title bar close button leaves the map window functions reporting no map window - needs GUI automation
44. the map toolbar button handing the map to a main window dock leaves the map window functions reporting no map window - needs GUI automation
45. with no main window a JSON export runs no event loop, so nothing can load a map during it
46. waiting for the other profile needs pumpEvents()
47. Client.Media.Play and playSoundFile both ignore a start position (#10459)
48. mock TTS engine unavailable (run with MUDLET_TEST_MODE and Qt's mock plugin)
49. only test mode can pump the event loop
50. only test mode can wait out this test's save, so the save putting Mudlet.ini back would be refused
51. waiting for sysPathChanged needs MUDLET_TEST_MODE
52. waiting for sysUnzipDone needs MUDLET_TEST_MODE
53. waiting for sysUnzipError needs MUDLET_TEST_MODE
54. pumping events after closing the other profile needs MUDLET_TEST_MODE
55. letting the replay timer run needs MUDLET_TEST_MODE
56. needs the telnet fixture (CI/telnet-fixture-server.py with MUDLET_TEST_TELNET_DIR set)
57. waiting for the connection to come and go needs MUDLET_TEST_MODE (pumpEvents() does nothing without it)
58. needs the telnet fixture (run CI/telnet-fixture-server.py with MUDLET_TEST_TELNET_DIR set)
59. MUDLET_TEST_HTTP_PORT is not set (fixture HTTP server not running)
60. MMCP peer fixture not running (run CI/mmcp-peer.py with MUDLET_TEST_MMCP_DIR set)
61. openIRC creates the profile's IRC dialog and nothing in the Lua API closes it again. From then on the getters answer out of the copy the dialog read when it was constructed - a setIrcNick() while it is open is not seen by getIrcNick() until restartIrc() - so the round trips above would stop working for the rest of the run, and the dialog dials the configured server and raises a window over the specs that follow
62. telnet fixture not running (run CI/telnet-fixture-server.py with MUDLET_TEST_TELNET_DIR set)
63. waiting for the chat traffic needs pumpEvents(), which is refused outside MUDLET_TEST_MODE
64. the specs that wait for a delayed speedwalk's timers - need MUDLET_TEST_MODE for waitForEvent
65. the specs that wait for timeframe's timers - need MUDLET_TEST_MODE for pumpEvents
66. the package specs need MUDLET_TEST_MODE (pumpEvents() does nothing without it)
67. needs a /dev/shm on another filesystem than the profile
68. the zip command is not available
69. this file system tells LOG from log, so a package of that name has a folder of its own
70. gui-drop is not installed in this profile
71. no speech engine is installed here, so no model can be loaded to be closed under
72. no speech engine is installed here, so no model can be loaded to be replaced
73. waiting for the child's output needs pumpEvents(), which is refused outside MUDLET_TEST_MODE
74. waiting for the child needs pumpEvents(), which is refused outside MUDLET_TEST_MODE
75. a GB18030 sequence above the BMP vanishes on macOS
76. waiting out the posting timeout needs MUDLET_TEST_MODE (pumpEvents() does nothing without it)
77. an earlier spec stopped cTelnet's posting timer and the telnet fixture is not running to restart it (run CI/telnet-fixture-server.py with MUDLET_TEST_TELNET_DIR set)
78. waiting out the injection debounce needs MUDLET_TEST_MODE
79. waiting for the reveal timer needs MUDLET_TEST_MODE
80. json_to_value returns a function rather than a number for a bare JSON number, so gmcp.X ends up holding a function (#10362)
81. the Discord API is unavailable: Discord is disabled in settings
82. waitForEvent needs MUDLET_TEST_MODE
83. TTextCodec_437's table holds Medievia's map glyphs from 0x80 to 0xAF, so CP437 can neither send nor read Ç, ü, é or Ü (#10395)
84. both CP737 tables hold CP437's characters from 0x98 to 0xAF, so bytes for α to ψ come out as ÿ, Ö, á and friends (#10395)
85. telling whether the worker parsed the read needs MUDLET_TEST_MODE
86. cTelnet's posting timer is not running in this session
87. telling whether the index is armed needs MUDLET_TEST_MODE and the index on
88. restoring the buffer limits this changes needs MUDLET_TEST_MODE (pumpEvents() does nothing without it)
89. expiry is accounted after execute(), so a self-refeeding trigger overshoots expireAfter
90. installing the filter-tree fixture needs MUDLET_TEST_MODE (pumpEvents() does nothing without it)
91. installing the trigger-kinds fixture needs MUDLET_TEST_MODE (pumpEvents() does nothing without it)
92. counting announcements to a line in progress needs MUDLET_TEST_MODE
93. counting what reaches the prescan needs MUDLET_TEST_MODE
94. BaseUI.parseVitalsLine is unavailable in this profile
95. BaseUI.onVitalsLine is unavailable in this profile
96. BaseUI.routeChatLine is unavailable in this profile
97. BaseUI.checkMapData is unavailable in this profile
98. BaseUI.fitWrap is unavailable in this profile
99. BaseUI.handleDisconnect is unavailable in this profile
100. BaseUI.readCondition is unavailable in this profile
101. BaseUI.updateVitals is unavailable in this profile
102. BaseUI.standAside is unavailable in this profile
103. BaseUI.announce is unavailable in this profile
104. BaseUI.setBackground is unavailable in this profile
105. BaseUI.build is unavailable in this profile
106. the layout only settles once pumpEvents() has run
107. a label driving a movie with no frames in it answers every movie getter the same way as one that works - LabelMovieRefusalTest reads the QMovie itself
108. the console reports no size to measure a resize against
109. dock widget geometry is not readable from Lua - needs a functional test
110. there is no getProfileStyleSheet, and the effect is only visible in a screenshot
111. the button specs install a package for a push-down button, which needs pumpEvents()
112. the callback only fires on a typed Enter - needs a functional test
113. there is no getCmdLineSuggestions to read the list back with
114. the menu only opens on a real right-click - needs a functional test
115. GUIDropManager.ImageDrop is unavailable in this profile
116. this display would only narrow the main window by 0 columns, too few to measure against   wide:   1600x700 px, 80x24 cells, font Bitstream Vera Sans Mono 14 (11x22 px per cell), borders left 0 right 0 top 0 bottom 0, attached containers: none   narrow: 300x700 px, 80x24 cells, font Bitstream Vera Sans Mono 14 (11x22 px per cell), borders left 0 right 0 top 0 bottom 0, attached containers: none
117. The map stayed 900 pixels tall, so the vertical resize case could not run.
118. The map stayed 1280 pixels wide, so the horizontal resize case could not run.
