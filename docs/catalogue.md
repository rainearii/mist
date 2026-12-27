# Community package compatibility

[Per-item results](catalogue-results.md) cover the 258 files listed in
[Mudlet's public catalogue](https://packages.mudlet.org/packages) at
[repository revision f2715c2](https://github.com/Mudlet/mudlet-package-repository/tree/f2715c28a05324840d8a300457d0f4cc395e4d9e/packages).
Five more downloadable add-ons come from the
[older wiki listing](https://wiki.mudlet.org/w/Category:Mudlet_Package_Listing).
The wiki supplement excludes duplicates, dead downloads, code snippets
and forum discussions without an accessible release. The latest full run used an
optimized Linux x86-64 build of the build 115 source (`f70bd49`).
The test executable used `CARGO_PROFILE_RELEASE_OPT_LEVEL=2` and had SHA-256
`2f1d28e4eb444058d29dc98cc13826cec9e5332eeb986a450bd2064dd0cceaf8`.
The manifest pins
the version and SHA-256 of every input. Third-party code stays outside Git.

## What the tests cover

Each file gets three separate checks against the Rust client.

1. **Inspect** lists active definitions without executing scripts. ZIP files
   use `--inspect-package` and standalone XML uses `--inspect-module`. Partial
   means the importer explicitly reported one or more skipped definitions.
2. **Package** launches the archive with `--package` in a fresh profile.
3. **Module** repeats the launch using `--module` in another fresh profile.

Both startup checks select Lua compatibility mode 5.1, check the corresponding
registration list during a fresh profile load, play a synthetic line from
a Mudlet recording, observe its trigger and require the exit handler to
report completion. A nonzero process exit, timeout, Lua error or missing
completion marker fails that check. A package can pass startup even when
inspection reports skipped rules. The XML-only mapper now runs directly in both startup modes.
The harness retains module inspection for comparison with release 16.

These checks exercise startup and basic dispatch. They cannot establish
correct rendering, functionality on a live game, remote downloads, login
flows, optional dependencies or all aliases and triggers. A failure can
also reflect a package that needs a particular server, other packages or
a configured profile. Never treat the results as a security review.

## Package-specific checks

Twenty-two standalone examples passed as both packages and modules on this build.
Each exercises a specific behavior after the simulated game line.

| Package | What the probe checks |
| --- | --- |
| AchaeaChatTabs | Resolve its bundled EMCO library, call its chat echo helper and check its configuration table |
| Achaean Time Tracker | Check the lunar day, phase order, duration and full moon icon |
| ArkadiaInstaller | Check existing and missing directories and restore the session working directory |
| Caffeine | Start a named timer, inspect its remaining time and stop it |
| Chatter | Format an RGB value for Mudlet text and a stylesheet |
| Emojis | Check Unicode entries and search for a single emoji by name |
| Haven Colour Copy | Convert RGB triples to the game’s hexadecimal colour codes |
| LusterniaChatTabs | Save the list of muted creatures, clear it and reload it |
| MudletBusted | Confirm the bundled test framework initialized, check the subscription API and call both clocks |
| MumeSpellTimers | Initialize spell data and match a sanctuary activation line against its own pattern |
| Myhaven browser | Remove colour tags and verify both the resulting text and substitution count |
| achaea-iron-realms-map-downloader | Cancel a pending map and remove it from the queue using an unconnected TCP client |
| arkadia | Wait for the deferred downloader initialization, check the script state and confirm a timer fired before the replay line |
| convert-arbitrary-string-to-color-consistently | Produce a repeatable, in-range RGB triplet for a string |
| cron-daemon | Add a scheduled command, inspect the job list and remove the job |
| cssman | Read two style properties, change one and parse the resulting stylesheet again |
| dice | Check minimum, maximum and random roll bounds with a modifier |
| i18n-support-for-mudlet-scripts | Switch between French and English and interpolate a name in each language |
| ire-map-display | Cancel a pending map and remove it from the queue using an unconnected TCP client |
| moving-label-demo | Read pointer coordinates and verify the script created its movable label |
| oo-wrapper-for-mudlet-trigger-objects | Load its returned module, disable and enable a trigger, then verify garbage collection removes it |
| table-save-load-helper | Write a nested table to the profile, clear the global and restore its contents |

Six more examples passed in both modes after loading a pinned companion
first. XML companions use `--preload-module` so they initialize before the
target. Each example checks that the target appears in the requested
registration list and initializes its own Lua state.

| Target | Companion | Additional check |
| --- | --- | --- |
| Achaean System | mudlet-mapper.xml | Check the target extends the mapper with formatSearchResults |
| akayan-gui-creator | Vyzor | Transparent and semitransparent backgrounds |
| akayan-ui | Vyzor | Fishing state table |
| car-animation | Vyzor | Numeric horizontal position |
| cleftofdimensions | generic_mapper | Mapper and Cleft variables |
| materia-magica-gui | Vyzor | The drawing routine completes and constructs a map and top frame |

Materia Magica GUI hard-codes the author's local image directory. This
probe does not verify that the artwork appears.

The ASCII compass example needs a populated map. With the synthetic Harbour XML map
and the player in room 1, asciiexitcompass redraws its miniconsole and
prints the compass footer in both modes.

Standalone probes allow 20 seconds per launch. The examples allow 60
seconds for package actions under software emulation, including map setup.

The remaining examples exercise existing profiles. Each test creates
temporary data and discards it after the run.

| Target | Profile data | What the probe checks |
| --- | --- | --- |
| cofudlet | A separate client process creates a version 2 configuration database | Migration advances the stored version to 3 |
| darmirs-speech-type-package | spType.save | Load the speech intensity and command, save a changed intensity and read it back |
| earthshaker-aetolian-curing-system | earthshaker.settings | Load and change the highlight colour, then check the saved value |
| mp3-player-playlist-manager | mp3.songPlaylist.lua | Remove a playlist entry, save and reload the remaining entry |
| text-map-tile-map | mapper.options.lua | Load slow walking, disable it and verify the persisted setting |

These examples do not affect the standalone results. The client does not
install dependencies or create these fixtures automatically.

## Preparing all four startup exceptions

With the pinned downloads in `$archives`, run the following from the repository
root. Choose a new output directory. The tool verifies all four hashes before
writing anything and leaves the original files alone.

```sh
python3 tools/catalogue_startup.py "$archives" ./prepared
```

Use one row at a time in a fresh profile after reviewing the code. Replace
`--package` with `--module` for module registration.

| Add-on | Startup arguments |
| --- | --- |
| CK | `--package prepared/CK.mpackage` |
| ProgressDisplayinator | `--package prepared/ProgressDisplayinator.mpackage` |
| PRS | `--map prepared/harbour.xml --room 1 --package prepared/PRS.mpackage` |
| Arithmetic | `--module prepared/arithmetic.xml` |

Harbour is the small test map used by the PRS startup check. The last row
uses the [independent arithmetic example](arithmetic.md). The original
archive lacks Lua code and the tool leaves its DLL out of the output.
These files do not change the original catalogue results.

## Optional corrected copies

The [copy tool](../tools/catalogue_repairs.py) accepts exactly the pinned
versions below. Run it once per archive, for example

```sh
python3 tools/catalogue_repairs.py "$archives/CK.mpackage" ./corrected
```

The tool checks the name and SHA-256, rewrites the affected XML in memory
and creates a new archive with the same name. It refuses to overwrite any
file. It never runs package scripts. Review third-party code before loading
a copy. These edits address specific bugs and provide no safety guarantee.

| File | Change | Separate VM check |
| --- | --- | --- |
| CK 25.01.27 | Correct the constants schema reference on exit | Build the database exclusion condition and complete shutdown |
| ProgressDisplayinator 1.0.0 | Show zero rates until time has elapsed in both script copies | Check the initial display and gold rates after a simulated minute |
| PRS 1.8.0 | Initialize the GUI before chat and correct three bundled EMCO calls | Load the synthetic map in room 1, check chat migration, triggers and zoom |

The VM creates these copies inside the guest. The results have their own
log type and cannot be promoted into the original archive results.

## Reproduce the run

Use a trusted Linux x86-64 Rust build. The helper targets Ubuntu 24.04 with
Python 3.12, a readable Linux kernel with initramfs support, `qemu-system-x86`,
`busybox-static`, `cpio`, `ca-certificates` and the client runtime libraries.
Run the following from the repository root. Substitute the path to the
kernel on your machine. The downloader requires internet access.

```sh
CARGO_PROFILE_RELEASE_OPT_LEVEL=2 cargo build --locked --release -p mud-client
archives=$(mktemp -d)
python3 tools/fetch_catalogue.py "$archives"
python3 tools/check_catalogue.py target/release/mist-client "$archives" /path/to/vmlinuz "$archives/private-run"
```

Use a new directory outside version control for the private logs. The
runner starts one VM at a time by default. Add `--jobs 2` or `--jobs 3`
to run multiple isolated guests concurrently if memory permits. Each guest has 1,400 MiB
of RAM plus emulator overhead. Use the optimized binary for timing
comparisons. Large archives can time out in an unoptimized build.
The runner checks three startup groups, the examples and corrected copies
against the same client binary. If a guest fails, inspect its diagnostic log
and repeat the command with `--resume` to reuse completed stages. Use only
your own trusted logs from the same build, test code and input set.
Start a new directory when any of those changes. The runner records a
checksum of the guest scripts and inventory in `suite.sha256`. It refuses
to resume if that checksum is missing or stale.

For individual runs, call the VM helper directly.

```sh
tools/catalogue-vm.sh target/release/mist-client "$archives" /path/to/vmlinuz
CATALOGUE_EXAMPLES=1 tools/catalogue-vm.sh target/release/mist-client "$archives" /path/to/vmlinuz
CATALOGUE_REPAIRS=1 tools/catalogue-vm.sh target/release/mist-client "$archives" /path/to/vmlinuz
```

The VM helper uses software emulation with no network interface, shared
folders or writable host disk attached. It copies only the pinned inputs,
client, tests and required runtime files into a temporary guest image.
Within that guest each process has its own temporary home and unprivileged
user ID. Run the helper as a regular host user. **Do not run the guest
script directly on your workstation.** Package Lua can access files and
launch commands with the current user's privileges.

The optional last two arguments select a zero-based shard and shard count.
For example, use `0 3`, `1 3` and `2 3` to split the list into three jobs.
Each RESULT line contains the zero-based manifest index and the observed
outcomes. Keep the diagnostic logs private. All checks marked `required`
in [the manifest](../tools/catalogue.json) must pass. Missing or changed
archives abort the run. A newly passing check should be added to the
manifest after review. Investigate failures before changing expectations.

Capture each startup run's standard output in a separate private log.
Save the examples and corrected copy runs in separate logs. Check all three sets using

```sh
python3 tools/catalogue_results.py --binary target/release/mist-client --examples-log examples.log --repairs-log repairs.log run-0.log run-1.log run-2.log
```

The comparison requires a successful guest exit for every log, matching
client and input digests, exactly one result per item and all prior passes.
The optional `--examples-log` requires a complete set of passing examples
for the same binary and inventory. The optional `--repairs-log` does the same for corrected copies. Repeat each flag for multiple shards.
The totals count each download once, including when it passes both
standalone and with a configured profile. Corrected copies appear in
a separate combined total and never raise the original pass count.
After reviewing the new standalone passes, repeat the command with `--promote` to
require them on subsequent runs.

The harness itself can be tested without running any downloaded code.

```sh
python3 -m unittest discover -s tools -p 'test_catalogue*.py'
```
