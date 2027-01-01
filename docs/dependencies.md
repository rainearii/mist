# Dependency review

On 26 December 2026, `cargo audit` 0.23.0 checked these three Rust lockfiles
against the same RustSec snapshot (`3efcfee55d81`, 1,691 advisories).
Counts include local packages, build tools and platform-specific entries.
Each row counts repeated names within that lockfile only.

| Lockfile | Packages | Registry entries | Names with multiple versions | Known vulnerabilities | Maintenance warnings |
| --- | ---: | ---: | ---: | ---: | --- |
| `Cargo.lock` | 372 | 366 | 7 | 0 | None |
| `desktop/Cargo.lock` | 426 | 425 | 11 | 0 | None |
| `tools/properties/Cargo.lock` | 165 | 160 | 4 | 0 | None |

The client's `Cargo.lock` was counted and checked again on 27 December 2026, after
[jsonwebtoken 12.0.0](https://docs.rs/crate/jsonwebtoken/12.0.0/source/Cargo.toml) was
added for `--oidc`. It is the only new package. It checks signatures with aws-lc-rs,
which M\*st already uses for TLS.

`npm audit` reported zero known vulnerabilities across the two UI
development dependencies. Both declare Apache-2.0. TypeScript 5.9.3
reads local project sources and writes JavaScript on build.
playwright-core 1.66.1 drives Chromium in the UI tests, including local
files and loopback services. The Rust source scan and RustSec maintenance
check below exclude these JavaScript tools. The UI lockfile has no
runtime dependencies.

The [browser server](../server/README.md) has its own lockfile with one runtime
dependency, `ws`. This review did not cover it.

## Policy checks

On the same day, cargo-deny 0.22.3 passed the advisory,
licence, source and ban checks on all three manifests. No advisories
were ignored. No yanked packages were reported. Only the database
cache path differed from the checked-in policy. Version duplicates
are warnings. Lockfiles can contain additional platform-specific
packages outside the active graph.

## Local calendar timers

Mist switched from chrono 0.4.46 to [Jiff 1.1.1](https://docs.rs/crate/jiff/1.1.1/source/Cargo.toml)
on 21 December 2026. [RUSTSEC-2026-0543](https://rustsec.org/advisories/RUSTSEC-2026-0543.html)
marks chrono unmaintained across all versions. Jiff is licensed under
MIT or the Unlicense and requires Rust 1.85. The selected 1.x release is
stable. Earlier 0.2 releases had a different API.

mud-core, mud-client and mud-lua use Jiff directly. Default features are off. The
`tz-system` feature enables the clock and system zone lookup, including
the standard library. Linux and macOS use the local TZif file and
system zoneinfo through `tzdb-zoneinfo`. Windows maps the system zone
to an IANA name and uses bundled rules from `tzdb-bundle-platform`.
Update the Windows bundle when civil time rules change. System discovery
can cache the zone for five minutes. If lookup fails, the process warns
once on standard error and uses UTC for that scheduling attempt.

Daily timers use milliseconds from local midnight. The scheduler checks
today and the next two calendar days, skips nonexistent times, and
considers only the earlier instant of a repeated time. The default
gap adjustment would move an alarm to a different hour. Mist explicitly
skips that day instead. The stored `at` and `onceAt` values remain unchanged.

The calendar tests use explicit 2026 US Eastern transition rules and a
fixed +05:30 offset. They cover the spring gap, both sides of the first
fall occurrence, leap-day rollover and millisecond boundaries. A separate
test injects wall-clock changes and verifies that interval timers stay
on their monotonic schedule.

## Duplicate versions

Each lockfile resolves miniz_oxide 0.8.9 through png and 0.9.1 through
flate2. All three also carry syn 2 and 3 for different procedural macros.
In the main workspace, ring uses getrandom 0.2 while mud-client uses
0.4. In the desktop graph, Tauri uses 0.3 while mud-desktop uses 0.4.
Desktop also carries three windows-sys lines through jni, mud-desktop
and dirs-sys. These are distinct compatibility lines. Recheck them when
updating the parent crates. Forcing one version across these edges
would require checking each parent's API requirements.

## Licence scope

All registry entries had a local manifest with a licence declaration.
Mist declares GPL-3.0-or-later. The review includes alternatives such
as MIT or Apache-2.0 and combined terms such as MIT and BSD-3-Clause.
Check every required component of a combined expression when preparing
release notices. Review MPL-2.0 source availability and the Unicode-3.0
and CDLA-Permissive-2.0 data terms for the files actually distributed.
This inventory covers lockfile metadata. A release review must also
cover bundled native libraries, vendored Lua and shipped assets.

## Direct Rust dependencies

Rows include target-specific, build and test dependencies. The users
column groups direct parents by letter. A is mud-client, C mud-core,
D mud-desktop, F mud-feed, L mud-lua, N mud-net, P mud-package, T mist-properties
and U mud-portable.

Maintenance shows the saved RustSec unmaintained warnings. Clear means
none reported for that release. Local crates are maintained in this tree.
The check does not measure upstream activity.

A hit marks an explicit `unsafe` block or declaration found by a text
scan of the crate's Rust sources under `src/` and its root `build.rs`.
A dash means no match. The scan includes platform and test code, can
match examples and misses generated code, native libraries and transitive
dependencies. Reach describes Mist's use of the crate, including I/O
through callers. Neither column establishes runtime safety.

| Crate and version | Users | Declared licence | Unsafe | Maintenance | Role and I/O reach |
| --- | --- | --- | --- | --- | --- |
| `axum` 0.8.9 | A | MIT | – | Clear | Loopback Console HTTP routes over a supplied listener. |
| `base64` 0.23.1 | A | MIT or Apache-2.0 | hit | Clear | Encodes and decodes byte buffers. |
| `bitflags` 2.13.2 | C | MIT or Apache-2.0 | hit | Clear | Flag sets for core state. |
| `dirs` 7.0.0 | A | MIT or Apache-2.0 | – | Clear | Resolves user directories from system settings. |
| `ed25519-dalek` 3.0.0 | AFU | BSD-3-Clause | – | Clear | Verifies update signatures in memory. |
| `embed-resource` 3.0.12 | U | MIT | – | Clear | Build only. Invokes Windows resource tools on local files. |
| `encoding_rs` 0.8.44 | C | (Apache-2.0 OR MIT) AND BSD-3-Clause | hit | Clear | Converts server bytes and text in memory. |
| `flate2` 1.1.11 | ANPT | MIT or Apache-2.0 | hit | Clear | Compression streams for wire traffic, archives and tests. |
| `futures-util` 0.3.34 | A | MIT or Apache-2.0 | hit | Clear | Composes asynchronous tasks and streams over supplied transports. |
| `getrandom` 0.4.4 | ADT | MIT or Apache-2.0 | hit | Clear | Reads OS randomness. |
| `gif` 0.14.2 | L | MIT or Apache-2.0 | – | Clear | Decodes movie frames from supplied data. |
| `gtk` 0.19.0 | D | MIT | hit | Clear | Linux file chooser dialogs enumerate local files. |
| `hmac` 0.13.0 | A | MIT or Apache-2.0 | – | Clear | Computes MCP authentication tags over supplied bytes. |
| `icu_casemap` 2.4.0 | L | Unicode-3.0 | hit | Clear | Unicode case conversion with compiled data. |
| `icu_properties` 2.4.0 | C | Unicode-3.0 | – | Clear | Unicode property lookup with compiled data. |
| `imagesize` 0.15.0 | AL | MIT | – | Clear | Parses dimensions from image bytes. |
| `jiff` 1.1.1 | ACL | MIT or Unlicense | hit | Clear | OS clock, system zone files and Windows time-zone lookup. |
| `jsonwebtoken` 12.0.0 | A | MIT | – | Clear | Checks the signature and expiry of ID tokens for `--oidc`, in memory. |
| `mio` 1.2.6 | L | MIT | hit | Clear | Connects and polls TCP streams for Lua sockets. |
| `mlua` 0.12.3 | ALT | MIT | hit | Clear | Embeds Lua 5.1. File and socket access depend on exposed libraries and host callbacks. |
| `mud-core` 0.7.3 | ALPT | GPL-3.0-or-later | – | Local | Text, automation and maps, including reading and writing map files. |
| `mud-feed` 0.7.3 | AU | GPL-3.0-or-later | – | Local | Fetches and checks the signed release list and its downloads. |
| `mud-lua` 0.7.3 | AT | GPL-3.0-or-later | hit | Local | Script bindings, profile files, SQLite and Lua sockets. |
| `mud-net` 0.7.3 | ALT | GPL-3.0-or-later | – | Local | Processes Telnet and compressed bytes supplied by the host. |
| `mud-package` 0.7.3 | AT | GPL-3.0-or-later | – | Local | Reads local archives and buffers without extracting entries. |
| `pcre2` 0.2.11 | C | Unlicense OR MIT | hit | Clear | Native regular expression matching on supplied text. |
| `pcre2-sys` 0.2.10 | L | Unlicense OR MIT | hit | Clear | Native PCRE2 bindings for Lua patterns. |
| `png` 0.18.1 | CDT | MIT or Apache-2.0 | – | Clear | Decodes images and writes map exports to supplied streams. |
| `proptest` 1.12.0 | T | MIT or Apache-2.0 | hit | Clear | Test input generation. No server required. |
| `rcgen` 0.14.12 | A | MIT or Apache-2.0 | – | Clear | Test only. Generates local TLS certificates. |
| `reqwest` 0.13.5 | AF | MIT or Apache-2.0 | hit | Clear | HTTP downloads for the client and the updaters. |
| `roxmltree` 0.21.3 | CLP | MIT or Apache-2.0 | – | Clear | Parses supplied XML text. |
| `rpassword` 7.5.5 | A | Apache-2.0 | hit | Clear | Reads SSH credentials from a terminal. |
| `rusqlite` 0.41.1 | L | MIT | hit | Clear | Bundled SQLite opens local database files. |
| `russh` 0.66.2 | A | Apache-2.0 | – | Clear | SSH sessions over TCP, using host and client key material. |
| `rustix` 1.1.6 | AD | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | hit | Clear | Unix file descriptors, terminal controls and process APIs. |
| `serde` 1.0.230 | ACDFLTU | MIT or Apache-2.0 | hit | Clear | Converts typed values through supplied serializers. |
| `serde_json` 1.0.157 | ACDLPTU | MIT or Apache-2.0 | hit | Clear | Parses and writes JSON buffers and streams. |
| `sha2` 0.11.3 | ADFTU | MIT or Apache-2.0 | hit | Clear | Hashes supplied data, including update payloads. |
| `spellbook` 0.4.2 | A | MPL-2.0 | hit | Clear | Checks text using dictionaries loaded by the client. |
| `ssh-key` 0.7.0 | D | MIT or Apache-2.0 | – | Clear | Generates and serializes desktop SSH keys. The launcher writes key files. |
| `subtle` 2.6.1 | A | BSD-3-Clause | hit | Clear | Compares secrets in constant time. |
| `tar` 0.4.47 | PT | MIT or Apache-2.0 | hit | Clear | Reads archive entries from a supplied stream. |
| `tauri` 2.13.1 | D | MIT or Apache-2.0 | hit | Clear | Desktop webview, local assets and native command bridge. |
| `tauri-build` 2.8.1 | D | MIT or Apache-2.0 | hit | Clear | Build only. Reads desktop configuration and prepares resources. |
| `tempfile` 3.27.0 | ACDFLTU | MIT or Apache-2.0 | hit | Clear | Creates temporary files and directories. |
| `time` 0.3.55 | L | MIT or Apache-2.0 | hit | Clear | Date and time conversions for Lua. |
| `tokio` 1.54.2 | A | MIT | hit | Clear | Asynchronous sockets, local files and subprocesses. |
| `tokio-rustls` 0.26.6 | A | MIT or Apache-2.0 | – | Clear | TLS over supplied streams. |
| `tokio-tungstenite` 0.30.0 | A | MIT | – | Clear | WebSocket handshake and frames over the passkey TLS connection. |
| `tower` 0.5.3 | A | MIT | – | Clear | Browser version only. Passes requests to the HTTP routes. |
| `unicode-linebreak` 0.1.5 | C | Apache-2.0 | – | Clear | Line breaking in memory. |
| `unicode-normalization` 0.1.26 | L | (MIT OR Apache-2.0) AND Unicode-3.0 | hit | Clear | Normalizes Lua text in memory. |
| `unicode-segmentation` 1.14.0 | ACL | MIT or Apache-2.0 | – | Clear | Grapheme and word boundaries in memory. |
| `unicode-width` 0.2.3 | ACL | MIT or Apache-2.0 | – | Clear | Display width lookup in memory. |
| `url` 2.5.9 | A | MIT or Apache-2.0 | hit | Clear | Parses addresses and form fields in memory. |
| `webkit2gtk` 3.1.0 | D | MIT | hit | Clear | Linux web view settings and events. |
| `webpki-roots` 1.0.12 | A | CDLA-Permissive-2.0 | – | Clear | Embedded TLS trust anchors. |
| `webview2-com` 0.39.1 | D | MIT | hit | Clear | Windows web view settings and events. |
| `windows` 0.62.2 | AD | MIT or Apache-2.0 | hit | Clear | Windows COM and shell dialogs for local file selection. |
| `windows-sys` 0.61.2 | ADLU | MIT or Apache-2.0 | hit | Clear | Native console, credential, file, shell and graphics APIs. |
| `zeroize` 1.9.2 | AD | MIT or Apache-2.0 | hit | Clear | Clears sensitive buffers in memory. |
| `zip` 9.10.0 | APT | MIT | hit | Clear | Reads package entries. The client also writes extracted files for Lua. |

## Recheck from the repository root

```sh
for root in . desktop tools/properties
do
    cargo audit --file "$root/Cargo.lock"
    cargo deny --manifest-path "$root/Cargo.toml" --locked --config deny.toml check
    cargo tree --manifest-path "$root/Cargo.toml" --locked --target all --duplicates
done
npm audit --prefix ui
npm audit --prefix server
```

The tree command shows resolved edges for enabled features. To reproduce
the table's duplicate counts, group all lockfile package entries by name
and count names with more than one distinct version.
