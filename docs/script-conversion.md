# Differences from Mudlet and how scripts are converted

Mist `17da28b` recorded 375 class B failures in the
default run and 752 with `--test-mode` against Mudlet `e78d575`. Counts in
the first column use that order. The same case can appear in both runs.
A zero can mean a suite was skipped. Test mode changes event processing
and registration without granting additional permissions.

The [per-file results](../results/spec-files.tsv) are from a later run. In the
measured revision, `8c61091`, read the middle and last
counts in each `b_rule` bracket. The first is an earlier baseline.
The tables group cases by their recorded first blocker. For example,
the 194 MXPLinks failures include four formatting checks and seven
caption checks that require no executable action. Some media and
process cases check refusal diagnostics alone. Some server offers
stop at Telnet negotiation before reaching an installer. Those cases
need separate compatibility checks even when the safeguard stays.

The middle column describes current behavior.
The last column suggests manual changes. Mist does not automatically
rewrite Lua scripts.

### Game links, protocols and input

| Historical failure group (default / test mode) | Available today | How to convert the script |
| --- | --- | --- |
| MXP links, captions and formatting (194 / 194) | The [graphical console](telnet.md#review-commands-suggested-by-the-game) displays eligible SEND choices. Choosing one fills an editable command line. The terminal shows the label. | Check label text and styling separately. Remove code that inspects or runs generated Lua. Leave action selection and submission to the player. A script that must inspect the exact action text has no direct replacement. |
| MXP tag actions and capability queries (21 / 21) | Mist keeps commands and URLs as data. Tags cannot automatically execute commands, open URLs or prompt VERSION and SUPPORT replies. | Keep formatting separate from actions. Handle missing capabilities gracefully and use the client's review controls for supported links. |
| Capability replies during MXP parsing (1 / 1) | Recognizing markup does not imply that the client sends a capability response. | Test the rendered result separately. Do not wait indefinitely for a reply or impersonate unsupported capabilities. |
| Payloads before Telnet negotiation (51 / 51) | Mist consumes option data after successful negotiation. Supported protocols expose enable and disable events. | Gate handlers on the protocol's active state. In offline fixtures, include the appropriate WILL or DO exchange before the first payload. Clear state on disable and reconnect. |
| Unnegotiated text treated as MXP (9 / 9) | A game cannot turn ordinary text into active markup by sending tags. The profile can explicitly enable `specialForceMXPProcessorOn` for trusted markup, including local feeds. | Expect plain text until MXP is active. Test negotiation and trusted local formatting separately. Keep command review in both paths. |
| Damaged or nested MCCP streams (7 / 7) | Mist ends the stream on invalid compression. | Discard partial parser state. Start a fresh recording or connection, then renegotiate. |
| Oversized offline feeds (1 / 1) | A feed accepts up to 1 MiB. `feedTelnet` is offline only. | Split oversized input into bounded chunks and keep each symbolic Telnet code intact. Keep local text feeds self-contained and check each result. |
| Runaway aliases (2 / 2) | Mist drops the unfinished expansion and suppresses further expansion sends in that runaway branch. | Give recursive aliases a terminating condition and a depth bound. Send only the intended final command. Do not fall back to forwarding the original arguments. |
| Send warnings used as delivery receipts (9 / 9) | Warnings omit private command arguments. A send request can still be denied. | Test delivery with synthetic input and a loopback peer that checks outgoing bytes. Never scrape warnings or log real commands. |
| Eager captures and missing lazy-global behavior (16 / 16) | Mist fills `matches`, `multimatches` and `line` when a script first reads them, as Mudlet does. A script that installs its own `__index` or `__newindex` on `_G` gets ordinary tables instead. | Read captures during the callback. Copy the needed values before a nested call or deferred task. Remove dependencies on global metatables, raw absence and table reuse. |

A proposed read-only link API would let scripts inspect copies of the
action kind, label, text or URL, and prompt flag. Activation would still
require a user gesture and the existing review flow.

### Packages, files and external services

| Historical failure group (default / test mode) | Available today | How to convert the script |
| --- | --- | --- |
| Local packages and server offers (9 / 327) | The launcher supports [reviewed local archives](runtime-packages.md). `--package PATH` loads a selected package at startup. `--allow-package-install PATH` authorizes a specific local file for installation during play. The player answers each [package the game offers](game-packages.md). | Separate installation from initialization. Have the player review the dependency first. Detect missing packages and explain which one is required. |
| Unattended installation from URLs (0 / 18) | A URL cannot approve an installation. A [package the game offers](game-packages.md) is installed only if the player agrees, or chose to always install it. | Replace the automatic install with instructions to obtain, verify and review a local archive. |
| Partial import of malformed XML (0 / 4) | The importer rejects malformed packages. | Repair and validate the entire export before retrying. Do not rely on objects that precede the parse error. |
| Broken module scripts (0 / 4) | An invalid script can prevent the module from being installed. | Fix the failing script and verify initialization before distributing the module. |
| Package and module name collisions (0 / 3) | Installed components require distinct names. | Assign unique names and update references, lookups and uninstall actions together. |
| Synchronous ZIP extraction (21 / 21) | `unzip` extracts right away into an existing directory. [`unzipAsync`](script-io.md#zip-extraction) queues extraction of a trusted local archive into a new directory. | Register `sysUnzipDone` and `sysUnzipError` first, handle a refused queue request and continue only on success. Match the original source and the destination with a trailing slash. |
| Remote media and refusal events (5 / 5) | [Media playback](media.md) uses local assets. Remote URLs do not populate a cache. | Install reviewed files under the profile's `media` directory. Use relative names, omit the URL and handle missing files locally. |
| Process launch and argument checks (7 / 20) | [Child processes](script-io.md#child-processes) via `spawn`, `io.popen` and `os.execute` require host opt-in with `--allow-spawn` for trusted scripts. Lua itself is not sandboxed. | Make the feature optional. Use an explicit executable and separate arguments, handle launch failure and avoid constructing shell commands from game text. |
| IRC password readback or reuse (4 / 4) | [IRC](irc.md) requires `--irc` to connect. Passwords are write-only and require TLS. Changing the endpoint clears credentials. | Read back only non-secret settings. Require an explicitly chosen TLS endpoint, and let the trusted operator provide credentials separately. Never put secrets in a package or snapshot. |

### Profiles, history and replay

| Historical failure group (default / test mode) | Available today | How to convert the script |
| --- | --- | --- |
| Profile lookup, history and save paths (14 / 14) | Each process owns its active profile. Desktop [`loadProfile(name)`](preferences.md#events-between-desktop-profiles) can queue a request for a saved profile. `saveProfile()` returns a result and the actual snapshot path on success. | Work in the active profile. Wait for the user to open another game. Use the returned path instead of assuming another profile is loaded or constructing an XML filename. |
| Reading or editing profile XML (0 / 4) | [Portable snapshots](preferences.md#portable-profile-snapshots) store supported settings and permanent automation in JSON. | Use the profile APIs to read settings. Replace XML selectors with a reader for the supported snapshot fields. Renaming XML to JSON cannot convert the data. |
| Lua enabling command history (2 / 2) | The host must supply a [history file](preferences.md#search-and-manage-history) and a positive saved limit. Lua can then toggle future saves with `setSaveCommandHistory`. | Only use `--history PATH` with the player’s consent. Check `getSaveCommandHistory()` and avoid storing sensitive input. |
| Persistence of secondary input history (0 / 2) | Only opted-in main-line recall is persisted. | Keep non-sensitive secondary recall in memory. Discard it when the session ends. |
| Shared Qt window layout files (2 / 2) | `saveWindowLayout()` and `loadWindowLayout()` operate on the active Mist profile. | Use those calls and check their results. Recreate unsupported Qt-specific arrangements using supported window APIs. |
| Switching recordings in a running session (0 / 11) | Use [`--replay PATH`](replay.md#play-a-recording) or [`loadReplay(path)`](replay.md#lua-startup) once during startup. Rewind keeps the original recording. | Start a separate offline session for each recording. Keep setup and cleanup local to that session. |
