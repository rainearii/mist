# Client security review

## Review before 0.6.3

On 29 December 2026 an AI reviewer read and tested the changes since 0.6.2, mostly the saved
passwords on Linux and Android, without seeing earlier reviews. It found three small problems, all
fixed in 0.6.3:

- On Linux, a script could read the memory of the running game window, including a password. The
  window now closes that off on Linux and Android, and keeps passwords out of crash dumps.
- When the keyring failed while a profile was changed, the login of its proxy was left
  behind under the old name.
- Android deleted a saved login when its key store failed for a moment.

It did not test on real phones, on Windows or with a real GNOME Keyring or KWallet.

## Review before 0.6.2

On 28 December 2026 two AI reviewers read and tested the changes since 25 December,
without seeing earlier reviews. They sent random hostile text through real sessions and odd requests to
the browser gateway, and found no crash there. They found three problems, all
fixed in 0.6.2:

- A tiny package could use gigabytes of memory while M\*st only showed what was in
  it. The patterns of one package may now take 16 MB.
- An update that could not be saved was skipped until the next release.
- Uninstalling a package named `AdjustableContainer`, `AdjustableTabWindow` or `speech`
  deleted files that other scripts had saved in the folder of that name.

They did not test on Windows, on real phones or with encrypted connections. The signed
update list has no expiry date, so someone who controls the feed can hold an update back
but cannot forge one.

## Build 95 login filters

The synthetic login test includes a PIN command after a semicolon and
nested GMCP passphrase and recovery code fields. The protocol filter
also recognizes backup codes, client assertions, X-API-Key and Set-Cookie.
The read-only MCP test checks both whole tables and direct field requests.
Trusted Lua can still read live protocol data.

Opening a command history now filters recognized login commands before
recall. The next successful history write omits them from the saved file.
Opening a profile alone does not rewrite it. Old recordings, transcripts
and backup copies may still contain private data.

## Build 77 regression checks

On Linux, the loopback login test sent fake credentials through a hidden
prompt, Telnet echo negotiation, a visible login command and GMCP.
It checked the visible console, diagnostics, saved history and profile
files, text and HTML logs and reassembled replay packets. No test
credential appeared in those outputs.

The new history limit tests covered a restart at zero, a Lua request
to turn saving back on, stale writes, hidden input and cancelling a
reduction. Setting the limit to zero clears the saved command list.
It leaves in-memory recall and existing transcripts alone. Commands
the game accepts as ordinary visible text can still contain sensitive
information. See [profile settings](preferences.md).

The portable packaging tests and UI dependency audit passed. This
round did not exercise a live identity provider or Windows Hello.

## Build 70 regression checks

On Linux, the synthetic login test checked transient console output, history,
text and HTML transcripts, diagnostics, saved profile files and reassembled
replay data. The MCP, portable packaging and database checks passed.
A redacted Gitleaks check of the preceding history reported no matches.
The UI npm audit reported no advisories at the time of this run.

The Tsunami [passkey sign-in](passkey.md) connects
to a fixed gateway. It requires explicit approval in a separate browser,
a matching one-time callback and a game acknowledgment before starting
the session. Tests against a local gateway with synthetic credentials
covered acceptance and refusal. A successful live sign-in was confirmed later.
Refusal, timeout, disconnect and Windows Hello remain unverified live.
These checks do not repeat the dependency review below.

## Build 43 review

This review used isolated profiles, synthetic credentials and a loopback
game. It covers the first-party login and recording paths, MCP, update
delivery, selected transport and browser controls, repository history and
locked dependencies. It does not certify third-party packages, remote game
servers, Windows itself or every possible combination of server extensions.

## Before sharing a file

Treat recordings, transcripts, backups, command histories and debug output
as private. Earlier builds could record authentication subnegotiations and
server text during hidden input. Build 43 filters playback in memory. The
original files and existing command histories remain unchanged. A recording
that begins midway through a private exchange may lack its opening marker.
If you shared a file with a password or reusable token, change that password
or revoke that token. Review any other copies, including backups.

## Findings and changes

- **Replay data.** The recorder now tracks Telnet framing across reads and
  recording toggles after decompression. It excludes WILL ECHO through WONT
  ECHO, authentication messages, unrecognized or oversize subnegotiations
  and gameplay payloads containing recognized credential fields. Filtering
  also precedes legacy playback. Scripts depending on omitted frames may
  behave differently during replay.
- **Login input.** Hidden input bypasses aliases and history. After submission
  the client discards reflected text until the server ends hidden mode.
  A server that keeps ECHO enabled may consequently hide useful messages.
  Common English prompts such as “Account Password:” also hide one submission
  when the server omits ECHO. Recognized commands such as “connect name
  password” bypass command processing and recall, though they remain visible
  while typed in a normal command field. A command containing one of these
  verbs after a separator is treated as a single private line.
- **Diagnostics and MCP.** Decoder errors omit raw GMCP input. Diagnostic
  filters suppress common credential labels. READ omits raw Lua errors,
  pending error details and recognized private protocol branches, including
  direct requests and descendants. The pairing secret is masked in tool
  results. A paired peer can still read private game text. LUA access can
  run code. See [MCP access](mcp.md).
- **Database.** The previous bundled SQLite was in the affected range of
  [RUSTSEC-2026-0459](https://rustsec.org/advisories/RUSTSEC-2026-0459.html).
  Updated rusqlite to 0.41.1 and libsqlite3-sys to 0.39.1. Only open trusted
  profile databases and companion files.
- **Distribution.** Packaging checks for recognizable builder home paths.
  The updater uses no credentials and refuses redirects. Only a GitHub feed may
  follow at most two, within its repository and to GitHub's file server.
  Verify the initial ZIP through a trusted channel. An attacker able to
  change the installed launcher or its trusted key can compromise updates.
  See [Windows setup](windows.md). A version update leaves the existing
  launcher in place.

## What the checks establish

Run the following from the repository root with the UI dependencies
installed. Set CHROMIUM to a local Chromium executable and MUD_CLIENT to
the newly built mist-client executable when using a custom target directory.

```sh
cargo build --locked -p mud-client -p mud-portable
cargo test --locked -p mud-client -p mud-net -p mud-portable
cargo test --locked -p mud-lua --test database
node ui/login-privacy-test.mjs
node ui/history-test.mjs
python3 tools/test_mcp.py
python3 tools/test_portable.py
python3 tools/test_windows_pack.py
```

The login test confirms that the local game received each input, checks
visible and transient console output, recall, diagnostics and profile files,
then joins saved replay payloads to catch secrets split across packets.
It checks for ordinary output as a positive control with text and HTML logs.
Separate tests cover split protocol frames, compression, playback, browser
authorization, SSH host key handling, MCP and signed updates.

The browser console uses a loopback endpoint and a bearer secret in the
URL fragment. Anyone with the complete URL can control the session.
Prefer verified TLS or SSH. Plain Telnet provides no transport privacy.
Verify unfamiliar SSH fingerprints independently before accepting them.

Credential detection has limits. Custom prompts, localized verbs, opaque
data in ordinary fields, and server reflections outside hidden mode can
reach normal output. Trusted Lua can access protocol data and write its
own files. Keep recording and logging off for unusual login flows and
check that the input is hidden before entering a password. This review
did not inspect real credentials, historical data on players' machines,
process memory, crash dumps or clipboard history.

## Repository state before publication

A redacted Gitleaks scan of the 232 preceding commits found no matches.
The UI npm audit reported no advisories. A local comparison of both Cargo
lockfiles with published RustSec version ranges found no outstanding
matches after the SQLite update. These are point-in-time checks.

This describes the private repository before the first public release. The
source and the releases are now on [GitHub](https://github.com/rainearii/mist),
which started from a clean copy without the earlier history.

## Windows 92 regression checks

Local tests exercised hidden login input and replay filtering, including
sensitive GMCP fields, with synthetic data. Five offline passkey tests passed.
The browser MCP test covered access status, confirmation, hidden input,
port validation and stopping access. The Windows packaging and portable
updater suites passed eight tests each using temporary files. The UI npm
audit reported zero vulnerabilities at the time of the run.

The standalone Workshop preflight suite passed nine tests. This tool reviews
structure only. Passing review does not establish trust in a package's Lua.
These checks cover specific regressions. They do not certify the entire
client or exercise a deployed identity provider.
