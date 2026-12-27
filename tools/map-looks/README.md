# Map look compatibility checks

These Linux helpers exercise the Rust and Lua map looks branch. The native check needs Python 3, libseccomp.so.2, a Mist debug client built from this branch, and an unpacked Mudlet 5.1.2 executable. Run each step separately. Keep the native round trips separate from Cargo and browser runs.

From the repository root, build and test the Rust side with the workspace dependencies cached.

```sh
cargo test --offline --locked -p mud-lua --test mapper_looks
cargo build --offline --locked -p mud-client --bin mist-client
python3 tools/map-looks/mutate-core.py
```

The mutation helper builds an isolated archive of HEAD with deliberate faults in validation, reset, precedence and binary persistence. Expect all five tests to fail twice. It deletes its temporary source and build directory on exit.

Set `MUDLET` to the absolute path of the unpacked executable. Mudlet needs the Qt offscreen platform plugin. If the bundle ships only xcb, set `QT_QPA_PLATFORM_PLUGIN_PATH` to a directory containing a matching `libqoffscreen.so`. The original run used Qt 6.11.3 and the plugin from the matching PySide6 Essentials Linux wheel. No binary dependencies are included here.

```sh
python3 tools/map-looks/check-look-roundtrip.py target/debug/mist-client "$MUDLET"
python3 tools/map-looks/mutate-roundtrip.py target/debug/mist-client "$MUDLET"
```

The fixture creates a fresh directory under `/var/tmp` and prints its path. Each process has its own home and XDG directories. Mudlet opens a generated profile offline with Qt offscreen. A process-local filter denies IPv4 and IPv6 sockets to the runner and its children. Mist exits from its startup script before opening a transport.

Mist writes a v20 binary and a JSON map. Mudlet loads each, checks all three scopes and unrelated user data, then saves both formats. Mist reopens each and compares the look values. The mutation helper deliberately clears the room look after loading at each read stage, twice per format. Its eight child failures are expected. Each failure must come from the intended stage. Test directories contain maps, logs, generated profiles and cached fonts. Remove those directories after reviewing the evidence.

## Renderer handoff

Create `mud_core::map::look::Resolver::new(&map)` once per survey. For each included room, `resolver.resolve(room, Look::new)` gives the merged explicit overrides or `None`. A defaults closure can supply additional base fields and is skipped for rooms without overrides. The page can receive a sparse map keyed by room ID alongside the existing points, plus `Target::Area(viewed).get(&map)` when nonempty. Keep raw user data out of the page.

The Lua getters return the stored overrides for one scope. Setters merge whole fields. Triples are positional arrays. Rooms and areas use `mist.look` in their own user data. Environment keys are `mist.envLook.<id>` in map user data. Invalid stored looks are ignored on read.
