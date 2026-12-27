# Security and privacy review of the 334 default differences

Like Mudlet, Mist trusts profiles in the profile folder. When you start a copied profile, its saved scripts, timers and packages run without a separate approval prompt. Only copy profiles from sources you trust.

Mist saves history only when the host supplies a history path. Mudlet
defaults new command lines to saving. Mist requires a separate opt-in
for each named line because existing profiles may use those fields for
private input. See [command history](preferences.md#what-gets-saved).

The figures below are from an older run and are kept for their reasons. The current
ones are in the [latest results](api-behaviour.md#latest-results).

The table describes `5974475`. Since then `unzip` extracts synchronously and `saveProfile` writes XML.

At `5974475`, **326 cases retain B and eight move to A** under a definition of B restricted to security and privacy. This changes the default failure split from 857 A and 334 B to 865 A and 326 B. C stays at 121 and D at 119. All 1,431 failures remain failures.

The private classifications match the published counts for all 140 files in both runs. Each reviewed failure also appears once in test mode with the same classification and reason. Applying only these changes there gives 967 A, 703 B, 112 C and 119 D. Additional test-mode cases are outside this review. Job 8 stays historical.

Count each case at the earliest relevant restriction. Retaining B does not establish compatibility after consent or negotiation. Moving to A identifies work to evaluate and grants no additional permissions. Source references use C for `crates/mud-client/src`, L for `crates/mud-lua/src`, M for `crates/mud-core/src` and N for `crates/mud-net/src`. Spec names omit `_spec.lua`.

| Spec | Cases | Class | Rule or compatibility gap and evidence |
| --- | ---: | --- | --- |
| Alias | 2 | B | Alias recursion must not send unexpanded private input. L `automation.rs` consumes over-limit calls to avoid sending raw alias arguments. |
| CommandLine 2, Miscallaneous 6 | 8 | B | Scripts cannot enable history without host consent. C `preferences.rs` refuses persistence when the limit is zero. The host must opt in before named-line behavior can be evaluated. |
| LuaGlobal | 17 | B | Extract into a fresh directory without partial publication or replacement. C `script_io/unzip.rs` stages bounded files with exclusive creation to prevent overwrites and link traversal. These cases expect work inside a pre-existing tree, including partial recovery and replacement. The synchronous API is absent. |
| LuaGlobal | 1 | A | Missing zip interface and archive close error reporting. LuaGlobal lines 448–484 stub a close failure and expect no file. A read error can be reported without publishing any output. |
| MXPLinks 183, MXPTags 13 | 196 | B | Server links cannot produce executable Lua. M `mxp_send.rs` and `mxp.rs` keep server text out of executable actions. Even denied targets are tested by running a returned action. |
| MXPTags 8, MxpParsing 1 | 9 | B | MXP tags cannot solicit automatic identity or capability disclosures. M `mxp.rs` reserves both tags. Negative replies also reveal capability information. |
| Media 1, Telnet 57 | 58 | B | Ignore unnegotiated protocol data before it reaches scripts or download handlers. N `telnet.rs` gates 36 MSDP, 4 MSSP and 18 GMCP cases. GMCP includes 11 payloads, six GUI offers and one media request. The first refusal precedes package or media policy. |
| Miscallaneous | 3 | A | Profile save directory and XML filename compatibility. C `profile_save.rs` selects snapshots and JSON. Directory and serialization conventions are compatibility choices. |
| Miscallaneous | 9 | B | Failed sends must not disclose private command arguments. L `automation.rs` emits a generic encoding warning. These assertions infer delivery from command text in that warning. |
| Miscallaneous | 1 | A | Discovery of an unloaded profile directory. C `destinations.rs` lists saved connections and the active profile. The test asks for an empty directory entry without opening a connection or reading secrets. |
| Networking | 3 | B | IRC passwords require TLS and single-line input. C `script_io/irc.rs` refuses plaintext credential setup before later mutation checks. |
| Networking | 1 | B | IRC passwords must stay out of generic configuration access. C `script_io/irc.rs` keeps credentials separate. Networking line 3471 fails at setConfig before checking file permissions. |
| Other 1, StarterUiChatWelcome 2 | 3 | B | Installing executable packages requires explicit trust. C `packages.rs` refuses unapproved installers before timer or chat assertions. |
| Spawn | 3 | B | The host requires `--allow-spawn` for `spawn`, `io.popen` and `os.execute`. The session installs the standard library checks before loading any scripts. C `script_io/process.rs` rejects launches before binary lookup. All three require a start attempt, including the numeric argument test. |
| Telnet | 1 | B | Limit each offline feed to 1 MiB to bound resource use. C `feed.rs` rejects a single input over 1 MiB before parsing. |
| Telnet | 7 | B | Reject nested or corrupt compressed streams. N `lib.rs` aborts two nested and five broken streams to avoid recursive expansion or interpreting damaged bytes as plain commands. |
| Telnet | 9 | B | Unnegotiated text must not activate MXP. C `lib.rs` prevents an escape sequence alone from turning plain text into active markup. |
| Trigger | 1 | A | Missing Lua write barrier capability report. L uses vendored Lua 5.1. Trigger lines 7878–7886 accept an honest absent capability as pending. Keep the measured failure until retested. |
| UI | 2 | A | Shared window layout path and write failure handling. L `geyser/layout.rs` saves profile-local geometry. UI lines 9348–9378 manipulate a different file. No console content or credentials are required. Preserve profile separation when testing compatibility. |

## Additional classifications from focused reviews

Reviewing the HTTP, Telnet and MXP groups separately identified 32
more cases where the first failing check requires bypassing a security
or privacy rule. These cases were outside the original 334. Thirty were
in A and two in C. Applying both reviews to the same `5974475` results
gives 835 A, 358 B, 119 C and 119 D. No test outcome changes as a result
of reclassification. The latest run is listed in [the behavior report](api-behaviour.md).

| Spec | Cases | Rule |
| --- | ---: | --- |
| MXPTags | 1 | Server SEND tags may supply reviewable data but never executable Lua action strings |
| MXPTags | 3 | Server links cannot publish executable openUrl actions through a probe element |
| MxpParsing | 1 | An MXP VERSION tag cannot trigger unsolicited client identification |
| MxpParsing | 3 | An empty MXP subnegotiation cannot enable unnegotiated markup after withdrawal |
| MxpParsing | 1 | Server PROMPT tags cannot generate executable printCmdLine actions |
| MxpParsing | 6 | Server SEND tags may supply reviewable data but never executable Lua action strings |
| MxpParsing | 1 | Unnegotiated server escapes cannot switch on forced MXP in a profile |
| Networking | 5 | Download URLs must not read local files or network shares |
| Networking | 1 | IRC passwords must stay out of generic configuration access |
| Telnet | 1 | Drop interrupted Telnet subnegotiations before dispatching script events |
| Telnet | 9 | Ignore unnegotiated protocol data before it reaches scripts or download handlers |


## Protected metatables

Mudlet’s TableUtils.lua at lines 260–262, 733 and 780 uses `debug.getmetatable` to copy a locked metatable. Mist keeps this debug API private. With a string lock, `table.deepcopy` receives the lock string and Lua rejects it as a metatable.

## Trigger test environment

| Cases | Policy | Effect |
| --- | --- | --- |
| Trigger_spec.lua 7045, 7508 and 7962 | Keep `debug.setmetatable` and `debug.getregistry` unavailable | The tests require replacing a metatable through the debug library or inspecting the registry. At 7498 the callback stops before recording the expected value at 7508. These count as deliberate, like every other case that stops on a debug function Mist withholds. |

In the focused rerun at `b3ee11e`, enabling test mode made 12 additional
default failures pass. Line 4537 needs the timer pump. Lines 7702, 7718,
7816 and eight cases at 8770 need `rearmLazyGlobals`, which Mudlet also
gates on test mode. Line 7884 became pending because the Lua build has
no write barrier. The classifier checks the observed diagnostics so a
later failure in the same case remains visible.

## Subsequent negotiation checks

| Case | Policy | Reason |
| --- | --- | --- |
| Telnet_spec.lua, ISO 8859-2 (line 2669) | Require negotiated MSSP before exposing status variables to Lua | The encoding lookup now succeeds. The fixture then sends raw MSSP without an offer, as at lines 2629 and 2638. |

## Optional loopback fixtures

| Case | Policy | Reason |
| --- | --- | --- |
| Networking_spec.lua, saves the host and port to the profile when asked to (line 3949) | `connectToServer(host, port, true)` returns nil and a diagnostic | Save permanent destinations in the connection manager. A script may request a temporary switch but cannot redirect future launches with the player's saved settings. |

This case skips in the default run. See the [fixture comparison](api-behaviour.md#fixture-failure-triage).

## MXP frame input

The secure MXP processor accepts up to 20 frames, matching Mudlet.
Only ASCII letters, digits, underscores and hyphens are valid in a
nonempty frame name. Mist bounds the entire tag token at 1,024 UTF-16
units. A redirected line retains at most 65,536 units. On each server
write a frame keeps at most 1,000 rows and 65,536 text units, trimming
old rows first. Frame output discards main-console link and SEND indices.
A script window cannot be claimed by an incoming frame, even if it was
created under a former frame name. Protocol withdrawal or disconnect
removes only server-owned frames.

Frame dimensions are clamped to the available area and 4,096 pixels per
axis. External frames use in-client panels so a server cannot open a native
window. Titles use plain text tooltips. Tab selection follows frame focus
requests, without native tab controls. The MXP specs exercise Lua geometry,
visibility and ownership. They do not require a separate native window.
Character measurements use the client font estimate, including for
Bitstream Vera Sans. Browsers fall back when that family is unavailable.
Scrolled-back frame row counts approximate a half-height split.

## Trusting scripts

Without `--allow-spawn`, Mist blocks ordinary process calls through
`spawn`, `io.popen` and `os.execute`. The switch does not protect against
hostile Lua. Lua 5.1 still accepts executable bytecode through `loadstring`,
including the output of `string.dump`. Scripts also retain file access
with the user's permissions. Only run scripts and packages you trust.

## MXP events and limits

| Suite | Cases | Reason |
| --- | ---: | --- |
| MxpParsing, MXPTags | 7 | SEND events contain text and attributes. No server string becomes Lua code. |
| MXPTags | 1 | A link probe cannot return executable openUrl code. |
| MxpParsing | 1 | Mist caps custom definitions at 128 and follows eight style references to bound server-controlled work. |
| MxpParsing | 1 | Local feedTriggers input stays literal unless the profile explicitly forces MXP. Server negotiation alone cannot change local parsing. |
| MXP | 1 | The built-in lt reference stays reserved so a server cannot redefine it through ADD. |

## Media and speech

| Suite | Cases | Reason |
| --- | ---: | --- |
| Media | 1 | The cache purge releases idle clips in memory. Deleting files under media could destroy the user’s own assets. |
| Media | 1 | MSP cannot use a server-supplied URL to start a download. This also suppresses the download error a refused URL would have produced. |
| Media | 1 | The upstream test locates Other.lua through function introspection. Mist keeps debug access restricted and checks its bundled fallback list in a host-side Rust test. |
| Miscallaneous | 3 | A new HTML log uses an exclusive file. Reusing a prepared file could mix untrusted markup with a private session or overwrite earlier content. |
| Miscallaneous | 2 | Profile icons must decode as bounded static PNG images before Mist stores them. |
| Other | 1 | A script cannot disable TLS certificate validation, including expiry checks, or trust a certificate for the player. |
| Other | 1 | A script cannot disable password masking. |
| StringUtils | 1 | The split test replaces a debug hook as a timeout guard. Scripts cannot inspect or change host debug hooks. |
