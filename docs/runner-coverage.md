# Runner and host coverage review

The figures below are from an older run and are kept for their reasons. The current
ones are in the [latest results](api-behaviour.md#latest-results).

Mist `17da28b` against Mudlet `e78d575`. The default run recorded
6,234 passes, 1,531 failures and 691 skips. The review matched all 8,456 observations
to the 140 per-file totals at `8c61091` and checked the private failure
assignments. The 123 harness and 119 headless failures are included in
the 1,531. The tables below retain the recorded classifications, including
suspect assignments. This review used saved results only.

## What the runner can change

Ranked by evidence and how little extra access is needed. Counts describe
affected observations. They overlap across proposals and cannot be summed
as projected passes.

1. **Publish the existing optional mode beside the default.** The recorded
   `--test-mode` run had 6,337 passes, 2,006 failures and 572 skips
   across 8,915 observations. MudletBusted went from 4 to 20 passes.
   The mode exposed 509 failures absent in the default, including 398
   newly registered cases, 106 former skips and five former passes. A
   single suite marker can hide hundreds of cases. Preserve both denominators.
   Compare by file and full case path, and record missing registrations.
2. **Isolate runner calls from spies.** Capture the original `pcall`
   before loading the spec and use it for runner infrastructure.
   GeyserButton lines 29–37 spy on the global in a before hook.
   At `8c61091`, `tools/spec.lua` then calls that global to run the test,
   inflating two one-call checks to two calls. Add positive and negative
   runner tests with zero, one and two application calls. Preserve argument
   matching, failures and cleanup. Recheck the two DebugTools observations
   separately. Their cause is less certain.
3. **Add explicit package profiles.** The 32 package skips and five
   missing run-tests objects are candidates. The reference tree contains
   generic_mapper, mudlet-base-ui, gui-drop, deleteOldProfiles and run-tests
   under `src/packages`. Use pinned, reviewed fixtures with the existing
   `--package` option per file. Keep fresh homes, avoid bootstraps that
   run a second test suite and inspect destructive or network behavior
   before loading. Never enable arbitrary installs or change the baseline.
4. **Supply the actual map fixture through a bounded read-only reader.**
   Nine Mapper failures share one setup. The upstream archive is present
   under `tests/fixtures/maps/achaea-map.zip`. Isolate a runner-only
   reader for this reviewed archive and its real XML entry. Preserve
   chunked reads, close behavior, extraction, load and room-count checks.
   Label this profile explicitly so the result cannot imply Mist ships
   Lua ZIP support. Never expose general extraction or fake a map.
5. **Probe the environment before counting coverage.** Check a real
   comma-decimal locale and requested fonts where installed. If support
   is absent, preserve the skip or failure. A package change cannot stand
   in for a real system font, locale or symbolic-link function.

`tools/api-behaviour.py` creates a clean home per file, supplies a minimal
environment and blocks socket operations including connect and bind.
`mud-lua/src/automation/pump.rs` runs profile timers only. A peer, port
or mock IPC filename alone cannot deliver host events. Keep the offline
lane intact. Separate host integration tests would need genuine
completions, private fixtures and isolation from external services.
No synthetic pass events, debug escalation, blanket spawn grants or
fuzz execution are part of this proposal.

## Skips

The 106 distinct skip messages are grouped by blocking condition.
`tools/spec.lua` records both registered pending markers and pending
calls inside tests. `tools/api-behaviour.py` also emits a single marker
for an empty fuzz file. Skip counts measure reported entries.

| Condition | Count | Explanation |
| --- | ---: | --- |
| Playback | 155 | Qt playback never started in Media (125) and MSP (30). Needs a playback-capable host. |
| MMCP | 79 | Networking requires a peer, its control directory and real protocol progress. |
| HTTP | 73 | Networking (50), Media (22) and MSP (1) require a local HTTP fixture. No fixture port or host network in this lane. |
| Discord | 63 | 62 fake IPC capture cases lack their fixture. One Telnet case detects that Discord is disabled. Keep real accounts out. |
| Instrumentation | 62 | 28 tree index, 18 prescan, 14 worker parsing and 2 partial-line announcement checks need genuine counters or dispatch hooks. |
| Buffer timers and replay | 54 | 34 posting timeout, 13 replay timer, 5 reveal timer and 2 injection debounce skips. Test mode alone cannot drive all of these. |
| Package fixtures | 32 | 17 generic mapper, 12 BaseUI, one GUI drop, one joint mapper or starter check and one deleteOldProfiles check. Use fresh isolated profiles per fixture. |
| Visual and interactive checks | 27 | Geyser demos, user actions, docking, menus, label and movie state, IRC dialog and missing inspection APIs. Upstream lacks automated observations here. |
| Speech | 24 | 22 need the Qt mock synthesizer and two require a recognition engine and model. |
| Process callback | 18 | 13 child completion and 5 child output checks wait for a host pump. Never grant spawn to the default runner. |
| Multi-profile | 16 | Second profiles, chat and shutdown require a coordinator and host events. |
| Package lifecycle | 14 | Install, remove or await package state. Includes whole-suite markers. Test mode exposes consent and lifecycle requirements. |
| Layout waits | 12 | Map docks, hidden footer, resize and painting need layout completion after event pumping. |
| Host file events | 12 | Six failure and four success events for unzip, a profile save and a path change. Timer waits cannot substitute for host completions. |
| Timer helpers | 11 | Event waits, buffer teardown or restore, IDManager, speedwalk, timeframe and alias timers. Check in the optional mode. |
| Telnet fixture | 10 | Networking needs a local test server and real session progress. |
| Environment-dependent window checks | 10 | Three resize baselines, three require no main window, three lack distinct bold metrics and one needs a visible export event loop. |
| Upstream pending behavior | 7 | Media seeking, absent ScrollBox method, legacy codecs, macOS GB18030, trigger expiration and scalar JSON. Preserve pending markers. |
| Fuzz entry points | 7 | Seven disabled files, each counted once because no cases registered. No fuzz executions are implied. |
| Local capabilities | 3 | Two symbolic-link cases and one decimal-comma locale. Verify the real Lua filesystem and installed locale first. |
| Connection timing | 2 | Connect and disconnect events require a real session transition. |

## Harness failures

| Spec | Count | Explanation |
| --- | ---: | --- |
| ConsoleClipboardByName (2), ConsoleLinksByName (1), GUIUtils (2), GeyserContainer (5), GeyserGauge (1), LuaApiContracts (1), MudletObjectsApi (2), UI (7) | 21 | Unavailable debug registry, upvalue and hook access. Preserve restrictions. Exercising equivalent public paths separately leaves these upstream checks unresolved. |
| MudletBusted | 16 | Timer and event helpers are disabled by default. All 20 file cases passed in the recorded test-mode run. |
| Other | 14 | Fourteen timer or wait checks. Compare the optional mode and keep failures that survive as compatibility work. |
| Miscallaneous | 13 | Five assume run-tests package objects, one probes command echo and seven first fail because ISO 8859-2 is unavailable. Move the seven to compatibility review before interpreting send behavior. Keep warning text private. |
| Trigger | 12 | One needs a connected socket, eight concern garbage collection or reentrant callbacks, one sees nonempty matches before its metatable test, one calls a disabled lazy-capture helper and one needs debug.getregistry. Never manufacture finalizer timing. |
| Telnet | 12 | Twelve package lifecycle tests first fail on disabled event pumping. The optional run can expose later approval requirements. |
| Mapper | 9 | Nine full-map cases share one setup failure on the missing zip module. Preserve entry reads and room-count checks. |
| BeforeMapWidget | 8 | A fresh profile already answers getMapZoom. mud-lua/src/map_view.rs resolves a default area without a separate missing-widget sentinel. Verify host lifecycle before promising a profile fix. |
| ServerWrap | 4 | Four calls require an active event pump. The optional run still had wrap failures at this revision. |
| Networking | 4 | One connection completion, two file-URL event waits and one upstream sentinel that fails when MMCP accept or deny already exists. The sentinel is a surface difference, independent of any peer. |
| KeyBinds | 4 | Setup waits for installPackage("") to indicate profile-save completion. The default installer returns false for every path, including empty, in mud-client/src/packages.rs 469–478. More waiting cannot change this. Package consent still applies. |
| GeyserButton | 2 | Two spy-on-pcall tests count the runner's protected call as well as the button's callback. Use a captured local pcall for harness work. |
| DebugTools | 2 | Spies see a missing call and an extra call. Check stack and spy isolation with independent runner controls before attributing both to Mist. |
| GMCP | 1 | Spec line 335 inspects a decoder function using debug.getinfo, while Mist expects a numeric frame. Registration stops, so this is one failed registration rather than a count of blocked descendants. |
| Alias | 1 | The echo probe sees no command. Check console delivery and echo policy instead of manufacturing a log line. |

## Headless failures

| Spec | Count | Explanation |
| --- | ---: | --- |
| ConsoleSizeEvent (9), MainCommandLineGeometry (5), WindowGeometry (11), WindowSize (3) | 28 | Geometry, resize notifications and main input layout. Missing values and events deserve API checks before assuming a display is necessary. |
| GeyserAdjustableContainer (7), GeyserUserWindow (4), WindowVisible (10) | 21 | Attachment, dock titles, resize propagation, visibility and stacking. Several WindowVisible cases report a missing window or type. Check the object registry independently of painting. |
| MapSymbolPrivateUse (3), MapSymbolVariationSelector (2), MapViewportLimits (2), Mapper (7), zz_MapperAreaGraph (2) | 16 | Missing paint callbacks, exported PNG differences, glyphs, labels and graph layout. Deterministic image exports and graph data can be tested headlessly where supported. |
| ConsoleFontsByName (7), GeyserLabel (5), GeyserMiniConsole (3), MXP (1) | 16 | Family availability, case, dimensions and font changes. Separate missing installed fonts from Lua getters and normalization. |
| AProfileStyleSheetReach | 14 | Stylesheet propagation and dimensions need a matching layout engine. |
| EditorFont | 10 | Seven first fail on absent editor settings. Two reject invalid values with different diagnostics and one compares state. Review all ten as Lua-visible compatibility work, starting with config registration. |
| UI | 8 | Five font or main-window lookups and three load, layout or callback expectations. Verify public getters and event order before requiring a GUI. |
| Media | 3 | A graphical media requirement, an MSP observation and a decoder-list mismatch. Check the latter two against local media policy and configuration independently. |
| ConsoleScrollByName | 3 | Scrollbar visibility and viewport position. |
