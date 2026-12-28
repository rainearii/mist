#!/bin/sh
# Type-check both workspaces. A successful cross-check does not exercise Windows.
set -eu
cd "$(dirname "$0")/.."
target=x86_64-pc-windows-gnu
command -v x86_64-w64-mingw32-gcc >/dev/null || {
    echo "Install the x86_64 MinGW-w64 compiler first" >&2
    exit 1
}
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc
for manifest in Cargo.toml desktop/Cargo.toml; do
    RUSTFLAGS="${RUSTFLAGS:-} -D warnings" cargo check --locked --workspace --all-targets --target "$target" --manifest-path "$manifest"
done
