# Steam listing and Workshop roadmap

Planned work. The standalone client, portable updater and local package
installation should continue to work without Steam. A store launch can
precede Workshop support. Only advertise features available in the build
submitted for review.

## 1. Confirm eligibility and distribution rights

- [ ] Ask Valve whether this third-party MUD client fits **Player Tools**.
  Describe connections to independent servers, automation and downloadable
  Lua explicitly. Confirm what kinds of scripted content Valve will allow
  before committing to a Workshop format. See [Steamworks onboarding](https://partner.steamgames.com/doc/gettingstarted/onboarding).
- [ ] Decide who publishes and supports the client, which platforms to
  launch on and whether it will be free or paid. Review the Steam agreements,
  GPL-3.0-or-later obligations, SDK integration options and redistribution
  rights for all bundled assets and dependencies. Document the approved
  architecture, notices and how users obtain matching source and build files.
  Keep third-party UI packages out of the distribution unless licensed for it.
- [ ] Complete partner identity, bank and tax verification, accept the
  agreements, pay the [Steam Direct fee](https://partner.steamgames.com/doc/gettingstarted/appfee)
  (currently USD 100 per app or local equivalent) and assign the App ID.
  Check the dashboard for the earliest permitted release date.

## 2. Prepare the store page and builds

- [ ] Prepare descriptions, capsule art, screenshots, trailer, platform
  requirements, support and privacy information, pricing and content survey.
  Explain which features need a server account and which can run offline.
  Provide reviewers with a reproducible demo and permission to use its assets.
- [ ] Configure [SteamPipe](https://partner.steamgames.com/doc/sdk/uploading)
  depots, launch options, dependencies and a private test branch. Package the
  launcher and matching client together. Let Steam update that installation.
  Keep writable profiles, credentials, logs and maps outside managed files.
- [ ] Test clean install, launch, connection, offline replay, update,
  rollback, file verification and uninstall on every advertised OS. Confirm
  that existing profiles survive updates and the portable client still runs
  independently. Test Steam Deck separately before claiming support.
- [ ] Follow the [release checklists](https://partner.steamgames.com/doc/store/releasing).
  Submit the store page before the build, allow time for corrections and
  keep the approved Coming Soon page public for at least two weeks. Verify
  the default branch and all release gates before manually releasing.

## 3. Install Workshop content safely

- [ ] Start with a private [Workshop](https://partner.steamgames.com/doc/features/workshop/implementation).
  Enable ISteamUGC file transfer, configure Steam Cloud preview quotas and
  grant tester access. Keep Workshop behind an optional integration so a
  Steam outage cannot prevent local startup.
- [ ] Define a versioned manifest for interface packages (`.mpackage`),
  Lua scripts, XML automation, themes, maps and artwork. Include a content
  type, entry point, supported client versions, dependencies and licence.
  Reject unsupported formats, unsafe paths, links, oversized expansion,
  conflicting names and dependency cycles.
- [ ] Enumerate subscriptions by Workshop item ID. Wait for completed
  downloads, check the App ID and item ID, then stage a private copy.
  Validate and hash the entire staged revision before offering it for review.
  Never execute directly from Steam's mutable download folder.
- [ ] Reuse the launcher's package and script review flow. Show the author,
  files, dependencies, executable content and changes since approval.
  Treat UI bundles and XML containing automation as code. Lua runs with
  [the user's permissions](runtime-packages.md). Require explicit approval
  per profile and revision, including dependencies. A subscription or
  download alone must never enable code.
- [ ] Keep the last approved revision available for rollback. On unsubscribe,
  disable future loading, explain when a restart is necessary and offer
  separate removal of cached files. Preserve user data. Provide a startup
  option that skips community code to recover from a broken package.

### Offline creator preflight

The repository includes a local check for **one standalone interface
package**. This is a proposed M*st format. Steam integration and
publishing are still pending. Use a private, stationary folder containing
only the package and a UTF-8 `workshop.json` file like this one.

```json
{
  "schema": 1,
  "type": "mpackage",
  "entry": "Harbour.mpackage",
  "title": "Harbour",
  "author": "Example author",
  "license": "MIT",
  "min_client_build": 91,
  "dependencies": []
}
```

Use your own attribution, actual licence and earliest tested build.
Start the filename with an ASCII letter or digit. Use only letters,
digits, underscores and hyphens before `.mpackage`. The manifest is
limited to 16 KiB. All keys are required and dependencies must be empty.

Run `python3 tools/workshop_preflight.py /path/to/item` from this
repository. Success prints JSON containing both SHA-256 hashes and the
package file inventory. Failure exits with status 1. Save reports outside
the item folder. To run the disposable tests, use
`python3 tools/test_workshop_preflight.py`.

This check accepts stored or deflated ZIP packages with a single
root-level `.xml` file. Limits are 48 MiB on disk, 4,096 entries,
16 MiB per file and 64 MiB expanded. The checker rejects links,
unlisted files beside the package, conflicting and unsafe paths,
encrypted entries and nested `.zip` and `.mpackage` files. It reads
members in memory without installation, extraction, Lua execution,
network access or Steam credentials.

**Passing only confirms the checked structure.** Review the file list
for private content, examine XML and Lua, verify rights and test with
the indicated client build separately. The checker does not approve
items, authenticate authors, validate XML or protect against concurrent
folder changes. Recheck the final staged copy before distribution.

## 4. Publish and operate the Workshop

- [ ] Build a creator workflow to validate and preview an explicit list of
  files before upload. Exclude credentials, tokens, histories, private logs
  and unrelated profile data. Collect title, tags, preview, licence,
  visibility and change notes. Support creating an item and updating the
  same item ID, upload progress, errors and Workshop agreement acceptance.
- [ ] Define rules for redistribution, attribution, server automation policies,
  reporting, moderation and takedowns. Assign maintainers. Complete the
  Workshop branding and visibility checklist with an authorized sample item.
- [ ] Test with separate publisher and subscriber accounts. Publish a sample
  UI and script, subscribe, approve in one profile, update, reject the update,
  roll back and unsubscribe. Verify a second profile stays untouched. Repeat
  with interrupted downloads, malformed archives, missing dependencies,
  offline startup and a removed item before opening public access.
