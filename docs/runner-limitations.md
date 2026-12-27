# What the offline runner can measure

The figures below are from an older run and are kept for their reasons. The current
ones are in the [latest results](api-behaviour.md#latest-results).

Mist `5974475` with Mudlet `e78d575`. The saved default run has 6,334 passes, 1,431 failures and 691 skips across 140 files. The failures include 857 A, 334 B, 121 C and 119 D. The review reconciled the class C and skip counts against every file in the saved classification and matched their titles privately to the optional run. This is a review of recorded results. No tests ran.

## Room symbols in exported maps

The offline PNG exporter draws decimal room IDs. It has no font rasterizer for room symbols. An image label can cover a room, but that says nothing about which glyph a selected font supplies. The six comparisons in `Mapper_spec.lua` (4352), `MapSymbolPrivateUse_spec.lua` (three cases) and `MapSymbolVariationSelector_spec.lua` (two cases) remain unverified. They require ordinary glyphs, a private-use glyph from Ubuntu Mono and checks for selectors and joiners across font settings and map reloads.

A font-derived asset would require a distribution decision and license review. No glyph atlas or font dependency has been added.

## Main mapper startup

Mist normally provides its own room view at startup. The isolated `BeforeMapWidget_spec.lua` run sets `MIST_DEFER_MAPPER=1` to model a host that creates the main mapper on the first successful widget open. The event pump still requires `--test-mode`. Creating a secondary camera leaves the main mapper absent. Closing an opened main widget hides it and retains its mapper. Other specs keep the built-in view.

## Lowest-cost next steps

1. **Report the two existing runs together.** Optional mode resolves 34 class C failures and 13 skips on matching cases. These 47 observations are measured in a different configuration. Avoid adding them to the default pass count. The optional run reports 6,442 passes, 1,901 failures and 572 skips across 8,915 observations.
2. **Correct attribution before extending the runner.** Review the seven unavailable encoding failures and the MMCP registration sentinel first. Inspect the empty install probe used by four KeyBinds cases. More waiting will not provide these capabilities. No historical labels were changed here.
3. **Add narrow controls.** Check the two DebugTools spy discrepancies with runner-only fixtures, then verify command echo using synthetic text. A decimal-comma locale and real link support are small environment checks. Neither promises a pass.
4. **Measure packages independently.** A reviewed package profile can test 32 skipped entries (IDs 8, 10, 40, 94–105 and 115) and five missing run-tests objects. Fresh profile state and explicit package approval matter. Use independent profiles to avoid cross-suite effects.
5. **Keep service and rendering checks separate.** Playback alone accounts for 155 skips, MMCP for 79 and HTTP for 73. The offline process cannot stand in for these hosts. Use isolated integrations with observed callbacks or rendering when available.

`tools/api-behaviour.py` uses a fresh home per file, minimal environment and a network filter. `crates/mud-lua/src/automation/pump.rs` advances profile timers. It cannot recursively run the host socket, task or native window loop. The optional column records matching cases by file and full title. A denotes compatibility, B an intentional boundary, C the test environment and D a graphical or audio host. Unmatched means the exact entry did not register in the second run. A skipped suite marker can expand into many cases. No private titles, diagnostics or paths are included.

## Class C by recorded reason

| Scope | Recorded reason | Default | Optional | What blocks measurement or resolves it |
| --- | --- | ---: | --- | --- |
| Alias | Requires command echo | 1 | 1 C | The fresh console lacks observed command echo. Check local echo with a synthetic command and verify the console delivery path. |
| BeforeMapWidget | Requires a profile without a mapper | 8 | 8 C | The profile already resolves a map area. Verify a real pre-widget lifecycle and the expected missing-map return before changing setup. |
| Nine files | Requires unavailable debug introspection | 22 | 22 C | Ten registry, eight upvalue and four hook calls are unavailable. Test behavior through public events and state in separate checks. Keep debug restrictions. |
| DebugTools | Stack metadata and spy observations | 2 | 2 C | One expected call missing and one extra. The pcall isolation fix did not resolve them. Compare source attribution and spy counts with an independent control. |
| GMCP | Restricted function introspection blocks registration | 1 | 1 C | Function-form debug.getinfo meets a numeric-frame API. Validate registration on a supported public path. One registration failure can obscure many cases. |
| KeyBinds | Requires host profile-save completion | 4 | 4 C | Three install probes return false and one waits for uninstall save. The empty-path probe also encounters install policy. Check the signal separately from host save completion. |
| Mapper | Full-map fixture requires lua-zip | 9 | 9 C | Nine setup failures need a real bounded archive reader. Preserve entry and room-count assertions when evaluating an approved fixture. |
| Miscallaneous | No run-tests package or connected outbound send observer | 13 | 13 C | Five need run-tests objects. One probes echo. Seven stop on missing ISO 8859-2 before send observation. Review those seven as compatibility work. Use synthetic data and retain command redaction. |
| MudletBusted | Helper functions require test mode | 15 | 15 pass | Default timer waits cannot advance. The existing optional mode resolves all fifteen. |
| MudletBusted | Runner treated Lua source locations as part of error messages | 1 | 1 pass | The historical label is suspect. Line 126 checks that an error occurs with no expected message. Test mode already resolves this case. |
| Networking | No socket completion or local service fixture | 4 | 4 C | One connection completion and two file URL callbacks need host progress. One sentinel deliberately fails because MMCP accept and deny already exist. Replace the sentinel upstream with real acceptance and refusal tests. |
| Other | Timer callback requires helper loop | 14 | 14 pass | The existing optional timer loop resolves all fourteen. Keep the default run separate. |
| ServerWrap | Helper loop disabled | 4 | 4 pass | Optional timer progress resolves all four at this revision. |
| Telnet | Event pump disabled | 12 | 12 B | All twelve reach a deliberate boundary in mode. Check negotiated data and installation consent separately before attributing payload behavior. |
| Trigger | Limited debug APIs or collector timing and No connected socket, deterministic finalizer timing or test hook | 11 | 1 A, 10 C | One requires an active connection, eight depend on finalizers or re-entry, one starts with nonempty captures and one hits a disabled lazy-global helper. The last becomes A in mode. Exercise real nested callbacks and compare capture ownership separately from collector scheduling. |
| **Total** | | **121** | **34 pass, 1 A, 12 B, 74 C** | |

The 22 restricted debug calls span UI (7), GeyserContainer (5), ConsoleClipboardByName (2), GUIUtils (2), MudletObjectsApi (2), ConsoleLinksByName (1), GeyserGauge (1), LuaApiContracts (1) and Trigger (1). The other eleven Trigger entries are separate. The previous two GeyserButton spy failures are absent from this revision.

## Skips by exact reason ID

IDs refer to the skip legend in `docs/api-behaviour.md` at the measured revision. All 106 observed reasons are listed. A matched skip can have a different blocker in optional mode.

| ID | Reason | Default | Optional | What the next measurement needs |
| ---: | --- | ---: | --- | --- |
| 1 | Package installation | 1 | 1 unmatched | Use a reviewed package with a host installer and capture registration after setup. |
| 2 | Fixture uninstall | 8 | 8 B | Test mode reaches installation consent. Exercise approved package setup and cleanup in a separate profile. |
| 3 | Alias timer | 1 | 1 pass | The optional profile timer loop already exercises this. |
| 4 | Fuzz guard | 7 | 7 skip | Each disabled file emits one marker. Keep outside this audit and do not count as executed. |
| 5 | Blink teardown | 1 | 1 pass | The optional profile timer loop already exercises this. |
| 6 | Console paint | 1 | 1 unmatched | Compare registered descendants under test mode. A native paint-completion signal measures actual painting. |
| 8 | deleteOldProfiles absent | 1 | 1 skip | Use reviewed package code and a throwaway profile tree with synthetic records only. |
| 9 | Discord capture unavailable | 62 | 62 skip | Use a fake local IPC capture host and a disposable identity in a separate integration run. |
| 10 | Generic mapper missing | 17 | 17 skip | Load the reviewed mapper in a clean test profile and check actual package registration. |
| 11 | Command selection | 1 | 1 skip | Inspect selection state after genuine editing or use a native widget selection test. |
| 12 | Command action | 1 | 1 skip | Generate an Enter event and observe the registered action. |
| 13 | No decimal-comma locale | 1 | 1 skip | Run with an installed decimal-comma locale and verify selection succeeds. |
| 14 | Label gallery | 1 | 1 skip | Run a separate visual comparison of the label layout. |
| 15 | Gauge gallery | 1 | 1 skip | Run a separate visual comparison at known gauge values. |
| 16 | Demo window | 1 | 1 skip | Drive resize and clicks in a native test and capture layout. |
| 17 | First demo callback | 1 | 1 skip | Launch the demo and exercise its label callback. |
| 18 | Second demo callback | 1 | 1 skip | Exercise the label callback and verify movement. |
| 19 | Identical bold width | 3 | 3 skip | Choose a pinned font with demonstrably different advances and measure both weights. |
| 20 | Movie scaling | 1 | 1 skip | Expose the scaled frame size or compare rendered dimensions. |
| 21 | Label input | 1 | 1 skip | Generate actual pointer events and observe callback dispatch. |
| 22 | Link appearance | 1 | 1 skip | Inspect the rendered link style or expose the applied value. |
| 23 | Mapper docking | 1 | 1 skip | Measure dock placement against a real main window. |
| 24 | Mapper stacking | 1 | 1 skip | Test occlusion or hit order under raise and lower. |
| 25 | Embedded mapper | 1 | 1 skip | Exercise the embedded widget in the native layout. |
| 26 | Command submission | 1 | 1 skip | Dispatch Enter via the widget and capture the action. |
| 27 | Scroll bar | 1 | 1 skip | Overflow the container and inspect actual scroll bar visibility. |
| 28 | Missing ScrollBox stylesheet method | 1 | 1 skip | Wait for an implemented upstream contract. A mock cannot measure it. |
| 29 | Text editor behavior | 1 | 1 skip | Use a real editor with key events, focus traversal and font checks. |
| 30 | User window docking | 1 | 1 skip | Inspect the native docking edge. |
| 31 | User window restore | 1 | 1 skip | Restart a disposable profile and compare restored geometry. |
| 32 | IDManager timer | 1 | 1 unmatched | Compare registered descendants after enabling the optional timer loop. |
| 33 | IDManager repeat flag | 1 | 1 unmatched | Inspect repeated callback delivery after registration in test mode. |
| 34 | Main window present | 3 | 3 skip | Use a genuine no-main-window host and verify initial state. |
| 35 | Second profile wait | 6 | 6 C | Mode reaches offline-profile refusal. Use two isolated profiles with real lifecycle events. |
| 36 | Symbolic links | 2 | 2 skip | Provide a real link-capable filesystem and Lua binding in a disposable tree. |
| 37 | Media playback unavailable | 155 | 155 skip | Use a working playback backend with local samples and observe start before timing. |
| 38 | Media HTTP service | 23 | 23 skip | Use a local fixture and genuine host download completion in a separate isolated run. |
| 39 | Footer layout | 2 | 2 pass | The optional loop already exercises both checks. |
| 40 | Starter UI or mapper absent | 1 | 1 skip | Load a pinned reviewed fixture and verify its hooks. |
| 41 | Dock layout | 7 | 3 pass, 4 skip | Test mode resolves three. Four remain skipped on unchanged map dimensions. Use a resizable native host. |
| 42 | Dock placement | 1 | 1 A | Mode reaches an actual size mismatch. Compare geometry after layout settles. |
| 43 | Map title bar close | 1 | 1 skip | Dispatch a native close and observe the widget lifecycle. |
| 44 | Map toolbar action | 1 | 1 skip | Use the toolbar to move the map into a dock. |
| 45 | No visible export loop | 1 | 1 skip | Run a visible export with a real event loop and observe completion. |
| 46 | Other profile wait | 8 | 1 skip, 7 C | Provide a second isolated profile and capture actual events. One remains skipped in mode. |
| 47 | Media seeking | 1 | 1 skip | Upstream marks the start-position behavior pending. Recheck when the assertion is active. |
| 48 | Mock speech backend unavailable | 22 | 22 skip | Use a dedicated host with a compatible mock speech engine and observed callbacks. |
| 49 | Command history pump | 2 | 2 B | Mode reaches history policy. Use explicit disposable opt-in storage and verify file outcomes. |
| 50 | Profile save wait | 1 | 1 A | Mode first finds a missing configuration option. Resolve that before testing save completion. |
| 51 | Path change | 1 | 1 C | Use a host file watcher and real change notifications. |
| 52 | Archive success | 4 | 4 C | Mode still lacks three completion events and one link fixture. Supply both. |
| 53 | Archive failure | 6 | 6 C | Mode still lacks four error events and two link fixtures. Test bounded failures through the host. |
| 54 | Profile shutdown | 1 | 1 C | Use coordinated profile teardown with a real close event. |
| 55 | Replay timer | 13 | 2 A, 11 B | Mode finds eleven single-replay restrictions and two other failures. Check the supported replay lifecycle separately. |
| 57 | Connection transitions | 2 | 2 skip | Observe real connect and disconnect events in an isolated transport fixture. |
| 59 | Networking HTTP server | 50 | 50 skip | Supply a local-only test service and host callbacks outside the offline runner. |
| 60 | MMCP service | 79 | 79 skip | Use a controlled chat peer, control directory and real peer progress in a separate integration run. |
| 61 | IRC dialog side effects | 1 | 1 skip | Use a disposable native profile and local service with controlled shutdown. |
| 62 | Telnet service | 10 | 10 skip | Run a local test peer and observe negotiated session traffic in a separate transport test. |
| 63 | Chat event loop | 1 | 1 C | Mode reaches a second-profile requirement. Use coordinated disposable profiles. |
| 64 | Delayed speedwalk | 1 | 1 unmatched | Inspect newly registered tests with the optional timer loop. |
| 65 | Trigger timeframe | 1 | 1 unmatched | Inspect newly registered tests with the optional timer loop. |
| 66 | Package suite | 1 | 1 unmatched | Mode expands registration. Check approved package operations and lifecycle events separately. |
| 71 | Speech recognition engine absent | 1 | 1 skip | Use a host with a compatible offline engine and model to test closure. |
| 72 | Speech recognition engine absent | 1 | 1 skip | Use an offline engine with replaceable models and observe replacement. |
| 73 | Child output | 5 | 5 B | Mode reaches process authorization. Exercise only a trusted test helper in an isolated host test. |
| 74 | Child completion | 13 | 8 B, 5 C | Mode finds eight process refusals and five profile setup failures. Separate these fixtures. |
| 75 | GB18030 astral code point | 1 | 1 skip | Upstream platform pending. Compare the supported codec on the target platform. |
| 76 | Posting timeout | 34 | 34 skip | Supply host posting timer progress and verify an actual timeout transition. |
| 78 | Injection debounce | 2 | 2 A | Mode exposes injection mismatches. Check the timer sequence and number of delivered lines. |
| 79 | Reveal timer | 5 | 2 pass, 3 A | Two pass in mode. Review the three remaining content mismatches after timer delivery. |
| 80 | Scalar JSON | 1 | 1 skip | Upstream pending. Test scalar conversion directly without pretending the pending case ran. |
| 81 | Discord disabled | 1 | 1 skip | Use an isolated host with fake IPC and explicit capability support. |
| 82 | Event wait | 1 | 1 pass | Optional timer mode already exercises this. |
| 83 | CP437 mapping | 1 | 1 skip | Upstream reserves glyph positions. Compare a reviewed byte mapping independently. |
| 84 | CP737 mapping | 1 | 1 skip | Upstream flags mapping conflicts. Check the affected byte range independently. |
| 85 | Worker parsing | 14 | 14 skip | Record genuine worker parse decisions. The mode flag alone supplies no observations. |
| 87 | Tree index | 28 | 28 B | Mode first encounters package refusal. A reviewed fixture plus actual index state is required. |
| 88 | Restore buffer limits | 2 | 2 B | Mode expects buffer settings in a snapshot. Check the supported snapshot representation separately. |
| 89 | Self-feed expiry | 1 | 1 skip | Upstream marks the accounting order pending. Verify dispatch and expiry with a focused case. |
| 90 | Filter tree setup | 1 | 1 unmatched | Inspect mode registration with an approved fixture and real trigger operations. |
| 91 | Trigger kinds setup | 2 | 2 unmatched | Inspect mode registration and verify supported kinds in an approved fixture. |
| 92 | Partial line announcements | 2 | 2 C | Mode has missing counters. Expose actual announcement counts to a test host. |
| 93 | Trigger prescan | 18 | 18 skip | Instrument real prescan visits and report actual counts. |
| 94 | BaseUI.parseVitalsLine | 1 | 1 skip | Load the reviewed starter package and verify the named entry point before exercising it. |
| 95 | BaseUI.onVitalsLine | 1 | 1 skip | Load the reviewed starter package and verify the named entry point before exercising it. |
| 96 | BaseUI.routeChatLine | 1 | 1 skip | Load the reviewed starter package and verify the named entry point before exercising it. |
| 97 | BaseUI.checkMapData | 1 | 1 skip | Load the reviewed starter package and verify the named entry point before exercising it. |
| 98 | BaseUI.fitWrap | 1 | 1 skip | Load the reviewed starter package and verify the named entry point before exercising it. |
| 99 | BaseUI.handleDisconnect | 1 | 1 skip | Load the reviewed starter package and verify the named entry point before exercising it. |
| 100 | BaseUI.readCondition | 1 | 1 skip | Load the reviewed starter package and verify the named entry point before exercising it. |
| 101 | BaseUI.updateVitals | 1 | 1 skip | Load the reviewed starter package and verify the named entry point before exercising it. |
| 102 | BaseUI.standAside | 1 | 1 skip | Load the reviewed starter package and verify the named entry point before exercising it. |
| 103 | BaseUI.announce | 1 | 1 skip | Load the reviewed starter package and verify the named entry point before exercising it. |
| 104 | BaseUI.setBackground | 1 | 1 skip | Load the reviewed starter package and verify the named entry point before exercising it. |
| 105 | BaseUI.build | 1 | 1 skip | Load the reviewed starter package and verify the named entry point before exercising it. |
| 106 | Layout settle | 1 | 1 pass | Optional timer mode already exercises this. |
| 107 | Movie without frames | 1 | 1 skip | Use a native movie state probe to distinguish rejection from playback. |
| 108 | No resize baseline | 3 | 2 pass, 1 skip | Two pass in mode. Establish real console dimensions before the remaining resize. |
| 109 | Dock geometry | 1 | 1 skip | Read the placed dock bounds from a native functional test. |
| 110 | Profile stylesheet | 1 | 1 skip | Compare rendering under a controlled stylesheet or expose the applied value. |
| 111 | Button package | 1 | 1 unmatched | Check registration in mode and exercise an approved package on a real host. |
| 112 | Typed Enter | 1 | 1 skip | Deliver a genuine key event and record callback invocation. |
| 113 | Command suggestions | 1 | 1 skip | Inspect actual suggestions through a getter or native completion menu. |
| 114 | Context menu | 1 | 1 skip | Dispatch a right-click and inspect the visible menu. |
| 115 | Drop manager absent | 1 | 1 skip | Load a pinned reviewed GUI drop fixture and verify its image handler. |
| | **Total** | **691** | **13 pass, 561 skip, 9 A, 64 B, 33 C, 11 unmatched** | |
