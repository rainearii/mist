# Testing M\*st

    cargo test --workspace --locked
    cargo test -p mud-client --test loopback --test encrypted

The loopback test launches the executable against a temporary local server.
It exercises stdin, Lua callbacks, Telnet negotiation, GMCP, compression,
prompts, timers and disconnects. Encrypted transport tests use temporary
certificates and SSH keys. The Unix agent test creates its own local socket.

To check startup against your own trusted copies of the game's UI and
mapper packages, point the tests at a directory containing both .mpackage files
and the corresponding assets/ directory.

    TSUNAMI_PACKAGE_DIR=/path/to/packages cargo test -p mud-client --test loopback -- --ignored

For an offline session check of the UI package, use a trusted
copy (tested with v35) and a Mudlet recording that ends
at the Account Name prompt before login. Keep both outside the
repository. This test runs the
package's Lua in a disposable profile, replays the greeting, and feeds
synthetic GMCP through the in-memory session. It checks widget layout
after resize, HP and SP gauges, chat routing, reconnect and panel
position after restart. It creates no game transport and needs no
credentials or artwork downloads. It checks the widget model without
opening a graphical window.

    TSUNAMI_PACKAGE_DIR=/path/to/packages TSUNAMI_PRELOGIN=/path/to/prelogin.dat \
        cargo test -p mud-client --bin mist-client tsunami_ui_offline -- --ignored

These checks use your own trusted copy of a second UI package. No package,
updater credentials or game account are included.

    export DISDAIN_UI_PACKAGE=/absolute/path/to/package.mpackage
    export DISDAIN_UI_VERSION=VERSION  # the version of that copy
    cargo test -p mud-client --test loopback disdain_ui -- --ignored
    node ui/disdain-test.mjs
    xvfb-run -a python3 desktop/smoke.py /path/to/mist-desktop

They send character vitals and visit two rooms through GMCP. They verify
that the bundled TsunamiMapper resolves a pending exit when its
destination appears, adds the return exit and moves the player marker.

## Frontend development

The compiled script in `ui/dist` is checked in and embedded by Cargo.
After changing any `ui/*.ts` file, rebuild the scripts before rebuilding the client.
Each browser test uses a disposable local server and profile.

    npm ci --prefix ui
    npm run build --prefix ui
    cargo build --locked -p mud-client
    export CHROMIUM=/path/to/chromium
    for suite in browser multiline highlights attention window own-window dock-size walk editor key graph toolbar svg mapinfo format speech history scroll scroll-rows views anchors buttons button-editor media replay reset server sharing style package-offer map-offer discord-note launcher-updates silence variables health last-location emergency-stop retry stuck; do
        node "ui/$suite-test.mjs" || break
    done

Every pull request runs all of `ui/*-test.mjs`. Name a new test that way and it is
included. A test that needs a file the repository does not have, such as a
package, prints what is missing and skips.

The tests use Node 22+ and a local Chromium executable. Set `MUD_CLIENT`
to override the default debug binary path.

`node ui/screenshots.mjs docs` redraws the pictures in the
guides, using the same two variables.

## Measuring Lua compatibility

After building the client, run `python3 tools/api-coverage.py`. It checks a
fresh profile and a temporary profile with a package and asset source.
It uses the 645 global names extracted from Mudlet revision `e78d575` and
the 86 names a large game UI package uses. Add `--json` for missing names. The script exits
with a failure if one of those 86 is missing. Registration includes partial
implementations. Use the behavior tests to check what functions do.

On network-mounted workspaces, point Cargo at a local directory to keep
compilation and test artifacts off the share. Set these before building
and testing. Both the desktop and main workspace honor the same target
directory.

    export CARGO_TARGET_DIR="$(mktemp -d)"
    export CARGO_PROFILE_DEV_DEBUG=0
    export MUD_CLIENT="$CARGO_TARGET_DIR/debug/mist-client"
    cargo build --locked -j 2 -p mud-client
    python3 tools/api-coverage.py
    cargo build --locked --manifest-path desktop/Cargo.toml -j 1
    "$CARGO_TARGET_DIR/debug/mist-desktop"

Keep the directory for subsequent builds. A new directory starts a cold build.

## Other checks and measurements

- [Decoder property tests](fuzzing.md) and the [dependency review](dependencies.md)
- [Terminal checks on Windows](windows-terminal.md)
- [Mudlet's own test files](test-mode.md) and the [behaviour audit](api-behaviour.md)
- [Map drawing times](canvas-measurements.md),
  [scrollback cost](scrollback-measurements.md) and [link memory](link-memory.md)
