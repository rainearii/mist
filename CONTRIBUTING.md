# Working on M\*st

Bug reports are welcome as GitHub issues. Say which build and system you use,
what you did, what you expected and what happened. If Mudlet behaves differently
with the same script, include that script. Security problems go through
[SECURITY.md](SECURITY.md).

Do you run a game? [List your game](games/README.md) has the steps and a pull
request form for that. The rest of this page is about code.

## Build

You need a current stable Rust (tested with 1.100), a C and C++ compiler, CMake
and Python 3. The desktop window on Linux also needs the development packages of
GTK 3 and WebKitGTK 4.1. On Windows use the MSVC toolchain and the Windows SDK.
The [desktop guide](desktop/README.md) has the commands.

`ui/dist` is compiled from `ui/*.ts` and is checked in. After a change there run
`npm ci --prefix ui && npm run build --prefix ui`, then build the client again.

## Before a pull request

    cargo fmt --check
    cargo clippy --locked --workspace --all-targets -- -D warnings
    cargo test --locked --workspace

For a change in `desktop/`, also run

    cargo fmt --check --manifest-path desktop/Cargo.toml
    cargo test --locked --manifest-path desktop/Cargo.toml -- --test-threads=1

and for one in `server/`

    npm ci --prefix server && npm test --prefix server

For a change in `ui/`, also run the browser tests that cover it. The
[testing guide](docs/testing.md#frontend-development) shows how.

- Keep one change per pull request and say why it is needed.
- A fixed bug gets a test that fails without the fix.
- Mudlet scripts must keep working. If a script could see a difference from
  Mudlet, write it down in [PORTING.md](PORTING.md).
- Code taken from Mudlet or another project keeps its copyright notice. Name the
  file it came from at the top.
- Do not add game artwork, maps or packages without permission from their authors.

Your contribution is licensed under GPL-3.0-or-later, like the rest of M\*st.
