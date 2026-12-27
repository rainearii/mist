# What test mode exposes

Mist `17da28b` ran 140 Mudlet `e78d575` files. The counts below come
from the per-file results and the behavior report at `8c61091`. They
describe the same client with different test settings. These are historical
counts. The [per-file results](../results/spec-files.tsv) are from a later run, and the
[latest results](api-behaviour.md#latest-results) are newer still.

| Run | Pass | Fail | Skip | Total entries |
| --- | ---: | ---: | ---: | ---: |
| Default | 6,234 | 1,531 | 691 | 8,456 |
| With `--test-mode` | 6,337 | 2,006 | 572 | 8,915 |
| Change | +103 | +475 | −119 | +459 |

**The 475 additional failures are the net result of 509 newly failing
entries and 34 that leave the failure set.** Both modes failed 1,497
of the same cases. Of the 509, 398 have no default case with that name,
106 were skipped and five were reported as passing. Those five are
MapStyle checks whose default body returns before the first assertion.
Leaving the failure set does not by itself establish a pass.

The runner sets `MUDLET_TEST_MODE`. This enables profile timers, event
waits and guarded registration. It does not start a GUI, install fixtures,
grant process or package permissions or pump the host socket loop.
For example, the Package file returns after one pending marker by default.
Test mode registers 385 observations there, with 47 passes, 328 failures
and 10 skips. That single registration change adds 384 entries.

## Files with a change in failure membership

The two failure columns are totals. A through D count only failures
absent from the default failure set. A is real behavior, B deliberate
differences, C harness limits and D headless limits. Left counts default
failures absent in test mode. The notes describe the recorded first
blocker or likely cause, with evidence limits below.

| Spec | Default failures | Mode failures | A | B | C | D | Left | Explanation |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| Package | 0 | 328 | 92 | 231 | 5 | 0 | 0 | Package and module suite now registered. See breakdown below. |
| Trigger | 106 | 141 | 0 | 34 | 2 | 0 | 1 | 32 package approvals, two JSON snapshot differences and two unavailable matching counters. One previous failure clears. |
| Miscallaneous | 72 | 104 | 1 | 13 | 18 | 0 | 0 | One application setting, 11 startup replay limits, two history restrictions, three link fixtures, seven missing profiles and eight host file events. |
| UI | 126 | 155 | 0 | 29 | 0 | 0 | 0 | Package approval. |
| TreeIndex | 0 | 28 | 0 | 28 | 0 | 0 | 0 | Package consent blocks the index fixture. |
| Spawn | 7 | 25 | 0 | 13 | 5 | 0 | 0 | Thirteen require process permission and five require another profile or recording. |
| Actions | 1 | 11 | 0 | 10 | 0 | 0 | 0 | Package approval. |
| Alias | 3 | 9 | 0 | 6 | 0 | 0 | 0 | Package approval. |
| MapStyle | 12 | 17 | 5 | 0 | 0 | 0 | 0 | Five guarded map-style save checks now exercise configuration. |
| TBufferOSC | 20 | 25 | 5 | 0 | 0 | 0 | 0 | Two example-injection checks and three concealed-link checks in the older trace. |
| ProfileFocus | 0 | 4 | 0 | 0 | 4 | 0 | 0 | Second profile or recording unavailable. |
| Mapper | 52 | 54 | 1 | 0 | 1 | 0 | 0 | One newly failing dock case and one missing profile or recording. |
| Other | 52 | 40 | 0 | 1 | 1 | 0 | 14 | Package approval and a second profile. Fourteen timer failures leave the failure set. |
| LuaErrorObjects | 0 | 1 | 0 | 0 | 1 | 0 | 0 | Second profile or recording unavailable. |
| Networking | 92 | 93 | 0 | 0 | 1 | 0 | 0 | Second profile or recording unavailable. |
| TBufferEncoding | 23 | 24 | 1 | 0 | 0 | 0 | 0 | Replay spanning an encoding change. |
| Telnet | 130 | 131 | 1 | 0 | 0 | 0 | 0 | Replay of a binary subnegotiation. Twelve shared failures move from harness to deliberate on balance. |
| MudletBusted | 16 | 0 | 0 | 0 | 0 | 0 | 16 | All 16 disabled-helper failures clear. |
| ServerWrap | 20 | 17 | 0 | 0 | 0 | 0 | 3 | Three prior failures clear. One shared failure moves from harness to real on balance. |

The newly failing entries split into **106 real, 365 deliberate, 38
harness and zero headless**. The total real count rises from 914 to
1,021 because of one additional net reclassification among shared
ServerWrap failures. The deliberate count rises from 375 to 752,
including a net 12 shared Telnet failures. The harness count falls from
123 to 114 after adding 38, removing 34 and transferring 13 on balance.
The 119 headless failures are unchanged.

## Where the 106 real differences come from

The retained mode results for this revision are per-file aggregates.
The subgroups below use the upstream tests and, where stated, the
earlier `993e409` mode trace as leads. Only the totals per file are
measured at `17da28b`. The classifier matches case names to older
diagnostics, so a changed failure can inherit a stale explanation.

- **Package (92).** The earlier trace also had 92 real differences.
  At Package_spec.lua line 261, 28 expected a nil result from a refused
  install but received false. Ten reached the shared installer checks
  at lines 252–253, where setup failed or the reported install left
  nothing installed. Fifteen encountered absent helper functions,
  including verbose installers, drop handling and saved helper references.
  The other 39 included argument errors, install and reload timing,
  malformed archive reporting, module persistence, event ordering and
  cleanup. These are historical diagnostic groups. Recheck return shapes
  and missing helpers first, then verify state and events with reviewed
  local fixtures. A different refusal value must never authorize a write.
- **MapStyle (5).** Lines 139–144 skip the assertion body by returning
  outside test mode. `mapStyle` was missing when this was recorded and is
  supported now. Each style must survive a real profile save.
- **TBufferOSC (5).** Older failures concern worked-example injection
  after debounce and concealed links whose text was already visible
  before the reveal timer. Check the initial masked buffer, then timer
  delivery and stale line identity after deletion or clearing.
- **Mapper (1).** The summary attributes this to `mapperPanelVisible`.
  That setting exists in `mud-lua/src/config.rs` at the measured revision.
  Eight earlier cases failed at Mapper_spec.lua line 4805 and only one
  new real failure remains here. Capture the current dock assertion
  before changing any configuration.
- **Miscallaneous (1).** The earlier application-settings check stopped
  at `showTabConnectionIndicators` on line 1072. Verify the preference
  contract separately from the expected Mudlet.ini file format.
- **TBufferEncoding (1) and Telnet (1).** Earlier replay checks observed
  GBK instead of BIG5 at line 555 and a missing binary event at line 1793.
  `mud-client/src/replay.rs` selects a recording during startup and
  `mud-lua/src/automation/pump.rs` runs profile timers only. Verify the
  host actually advanced the replay before diagnosing either decoder.
  Retain all negotiation and input limits.

## Remaining mode-only groups

Of the 365 deliberate differences, 306 carry the explicit package-trust
reason across Actions, Alias, Other, Package, TreeIndex, Trigger and UI.
The other 31 Package cases cover unattended URL installation (18),
broken scripts (4), malformed XML (4), duplicate names (3) and JSON
snapshots (2). The remaining 28 are 13 process permissions, 11 replay
limits, two history restrictions and two Trigger snapshot checks.

The 38 harness failures consist of 24 missing profile or recording
fixtures, eight file event waits, four symbolic-link fixtures and two
matching counters. Test mode alone cannot supply those prerequisites.
Preserve the default run and compare a fresh pair by full case name and
first diagnostic before updating these classifications.
