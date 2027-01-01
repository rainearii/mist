# Portable M\*st

Run `mist` (or `mist.exe` on Windows) from a folder you can write to. With no arguments it
opens the desktop connection manager. To move to another machine with the same OS and
architecture, close all game windows and copy the whole folder. The file system must
support executables, file locking and renames.

The Linux build needs a system with glibc 2.39 or newer (Ubuntu 24.04, Debian 13, Fedora
40), GTK 3, WebKitGTK 4.1, D-Bus (`libdbus-1.so.3`) and the PCRE2 8-bit runtime
(`libpcre2-8.so.0`).

For the Windows x64 test build, see [Windows startup and the live debug
console](windows.md). Its launcher can also open a diagnostics window, which is off until
you turn it on under **Troubleshooting** in the connection window.

## What moves

- `data/connections.json` and `data/profiles/` hold the connection list and profile files.
  The game's working directory is `data/`. Keep your own files there, never in the version
  directories.
- In the launcher, paths such as `maps/coast.dat` start in `data/`. Saving a profile makes
  paths under it relative. Pinned lists do the same for local archives when saved
  explicitly. Absolute paths outside the folder still point to the original location.
  Existing home-directory profiles are not imported.
- WebView data and the application's home, cache, configuration and temporary directories
  are under `data/` too. The OS, installed libraries, SSH agent, Discord client and
  trusted Lua code can still use external resources. Portable mode is not a sandbox or a
  guarantee of no traces. Web pages open in your usual browser with its own profile, not one
  in `data/`. The optional [web links
  setting](../desktop/README.md#open-telnet-links-from-web-sites) adds an entry to your
  user account outside the folder.
- `versions/N/` contains `mist-client` and `mist-desktop` (with `.exe` on Windows). The
  `mist` launcher, release selector `active.json` and optional update settings
  `updates.json` stay beside `data/`.

To manage a profile's packages, connect and press **Alt+O** or open **Toolbox → Package
Manager**. Editing a connection keeps its package and asset paths. If a moved legacy
package blocks startup, choose **Options → Session → Skip legacy startup packages** and
save the connection to unlink those paths. The files stay in place.

For the terminal, pass `--terminal` followed by the usual game arguments.
For example, `./mist --terminal game.example 443 --tls --profile Harbour`.
Use `./mist --portable-status` to see the release and data directory.

## Build a portable folder

Build on the target platform using Python 3 and the desktop prerequisites listed
in the source tree at `desktop/README.md`.
Use a new output directory. The packer refuses to overwrite existing profiles.

```sh
export CARGO_TARGET_DIR="$PWD/target/portable-build"
export SOURCE_COMMIT="$(git rev-parse HEAD)"
cargo build --locked --release -p mud-portable -p mud-client
cargo build --manifest-path desktop/Cargo.toml --locked --release -j 2
python3 tools/portable.py pack --bin "$CARGO_TARGET_DIR/release" \
  --output target/Portable --sequence 1
target/Portable/mist
```

`SOURCE_COMMIT` goes into the program, `SOURCE.txt` and the MCP diagnostics, so that
a report can name the exact source. Without it they say `unknown`.
Builds from the releases page name a commit of the development repository, which
is not on GitHub. Their source is the tag of that release, such as `build-147`.

Windows packaging and feed signing reject common build paths under user
home directories in the EXEs and WebView2 loader. Rust can retain these
in panic messages even after stripping symbols. Before both Cargo builds,
map the actual paths used by the compiler, including any home aliases.

```sh
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$HOME=/builder --remap-path-prefix=$PWD=/src/mist"
```

For MinGW dependencies, pass `-ffile-prefix-map=$HOME=/builder` in the
target C and C++ flags as needed. The scan looks for common source and
debug paths in byte strings and Windows UTF-16LE. Review other bundled
content separately.

## Package a clean release

Create a distribution from the directory of native binaries. Use a new
output directory for each release. The command builds a fresh installation
with an empty data directory and writes an archive and SHA-256 checksum.
It never copies an existing player's profiles, logs or updater state.

```sh
python3 tools/portable.py archive --bin "$CARGO_TARGET_DIR/release" \
  --output target/distribution-1 --sequence 1
```

The default format is ZIP on Windows and tar.gz elsewhere. Use
`--format zip` or `--format tar.gz` to override it. Prefer tar.gz on
Unix to preserve executable permissions. By default the packer uses the host
platform. To cross-package Windows x64 programs, add
`--target windows-x86_64` to `pack`, `archive` or `publish`. This checks
the PE headers and uses Windows filenames and feed metadata. For a dynamically
linked WebView2 build, place the matching x64 WebView2Loader.dll beside
the input executables or pass `--webview-loader PATH`. The loader travels
with each version and its digest is included in the signed feed. The checksum
detects accidental corruption. Obtain the initial archive from a trusted
source. The same public update options as `pack` are available.

## Build the Windows installer

The installer is made from the finished Windows ZIP. It needs
[NSIS 3](https://nsis.sourceforge.io/) (`makensis`), on Linux or Windows.
Make the ZIP with `--feed` and `--public-key`: without them it has no
`updates.json`, and this command stops. The build number (`--sequence`) must be
below 65536.

```sh
python3 tools/windows_installer.py target/dist-129/mist-windows-x86_64-129.zip target/setup-129
```

It installs for one user, in a folder that works like the portable one, so updates
work the same way. It keeps `data` and `updates.json`, never replaces a newer build
and stops while M\*st is open. With `/S` it asks nothing.

| Exit code | Meaning |
| --- | --- |
| 0 | Done |
| 2 | Not 64-bit Windows, or a file could not be written |
| 3 | M\*st is open, or an AI assistant is connected to it |
| 4 | The folder has a newer build |
| 5 | The new build could not be selected |

`tools/check_windows_installer.py OLD-setup.exe NEW-setup.exe NEW-FOLDER` tests two
installers on a Windows PC without an installed M\*st.

## Connect an existing copy to updates

Get the feed address and the 64 hexadecimal digits of the raw Ed25519 public key from a
publisher you trust. Verify the key independently first. Then run these commands from the
portable directory with the publisher's values.

```sh
./mist --configure-updates "$FEED" "$PUBLIC_KEY_HEX"
./mist --check-update
./mist --enable-auto-update
```

This starts in manual mode and refuses to replace existing settings. The feed can be an
HTTPS base URL ending in a slash or an absolute directory. To turn automatic installation
on or off, open **Updates** in the desktop launcher. In a terminal,
`./mist --disable-auto-update` turns it off.

## Signed updates

A default pack works offline. There is no built-in production feed or
signing key. To distribute updates, keep one Ed25519 signing key **outside
the repository, feed and portable folder**. Only the public key goes into
the pack. Use OpenSSL 3 for the publishing commands. These shell examples
assume a private directory chosen by the publisher.

```sh
umask 077
keys=$(mktemp -d "$HOME/mud-signing.XXXXXXXX")
openssl genpkey -algorithm ED25519 -out "$keys/private.pem"
openssl pkey -in "$keys/private.pem" -pubout -out "$keys/public.pem"
python3 tools/portable.py pack --bin "$CARGO_TARGET_DIR/release" \
  --output target/PortableSigned --sequence 1 \
  --feed https://updates.example.org/linux-x86_64/ \
  --public-key "$keys/public.pem" --automatic
```

Replace the example URL with an HTTPS directory you control, including
the final slash. For local tests use an absolute directory path. Keep
the same key and use a strictly increasing release sequence for each
platform. After rebuilding the two programs, publish a new sequence.

```sh
python3 tools/portable.py publish --bin "$CARGO_TARGET_DIR/release" \
  --output target/feed --sequence 2 --signing-key "$keys/private.pem"
```

Serve only the feed directory. Copy the numbered directory first and
`latest.json` and `latest.sig` last. The updater uses fixed paths under the
feed, rejects redirects (except for [GitHub](#updates-from-github)) and
checks the signature of the original manifest bytes, OS, CPU architecture,
byte counts and SHA-256 digests. Each program is limited to 512 MiB.
Protect the portable directory and the original distribution. Anyone able
to replace the launcher or its trusted public key can change which updates
it accepts.

The launcher built from this source retries a partially downloaded program
once from the beginning. The same signed size and digest apply to the retry.
A full-length file with a wrong digest or an oversized file fails immediately.
Local feeds do not retry. Launchers through Windows build 93 require a manual
retry after an interrupted download. Updating the client leaves the launcher
itself in place.

With `--automatic`, opening the connection manager checks for updates in the background.
The current release opens at once, and a new one is used at the next start. If a check or
download fails, the current release stays. After you close the client, the launcher waits
up to five seconds for a running download, then stops it. The next start tries again. If
the client fails to start, the launcher waits up to two minutes, so that a newer release
can repair it.

Without that switch you update by hand. Terminal and direct game launches skip automatic
checks. Use these commands from the pack.

| Command | Result |
| --- | --- |
| `./mist --check-update` | Check signed metadata without installing |
| `./mist --update` | Install a newer matching release |
| `./mist --rollback` | Select the previous pair and skip the rolled-back sequence |

The selection changes only after both programs verify and are staged.
Running games keep their original binaries.

After a rollback, the connection manager offers the next earlier version, so
you can go back further. In a terminal, `--rollback` works again only once
the connection manager has been open.

After an update has opened its connection manager, M*st removes older version directories.
It keeps the active version, the three before it and every version that a game still runs
from. To keep them all, clear **Updates → Remove old versions after each update**, or
create `keep-old-versions.txt` next to the launcher. **Remove old versions** does it at
once. If you use only the terminal, close all windows and delete them yourself.

An update that stops halfway, for example on a full disk, is tried again. What it left
behind is moved to a folder such as `versions/N.leftover`, which you can delete.

Updates do not replace the `mist` program itself. To get a newer one, run the newer Setup
on Windows, or copy `mist` (`mist.exe`) from a newer download over yours while M\*st is
closed. The one from 0.6.1 or earlier does not try a failed update again: it
waits for the next release.

## Updates from GitHub

The feed `https://github.com/OWNER/REPO/releases/` reads the newest full
release of that repository. Write the owner and name exactly as on GitHub.
It needs no account or token and does not use the GitHub API. GitHub answers
a download with a redirect. The launcher follows at most two: to the release
download of the same repository, then to GitHub's file server
(`release-assets.githubusercontent.com` or `objects.githubusercontent.com`),
always over HTTPS. Any other address stops the update. The signature, size and
SHA-256 checks are the same as for every other feed.

GitHub keeps all files of a release in one list, so one release holds every
platform. Publish each platform to its own feed directory with the same
release number, then collect the files.

```sh
python3 tools/github_release.py --feed target/windows-feed --feed target/linux-feed \
  --output target/github-129 target/dist-129/* target/setup-129/* target/linux-dist-129/*
```

The Android app has a feed of its own. Put the signed app into a folder as
`mist-android-129.apk`, run `tools/portable.py publish --target android` with that folder as
`--bin`, and add the result as another `--feed`. Build the app with `--updates`
[first](../mobile/android/README.md#build), and give it the release number as `--version`.

This checks every signature, size, hash and builder path and copies the
files under their release names. It uploads nothing. Create a draft release
with the tag `build-129`, attach all the files and publish it when the upload
is complete. Drafts and prereleases are not offered to players. A release
without files for a platform stops updates on that platform until the next
one that has them, so include every platform each time. Renaming the
repository stops updates in existing installations.

After publishing, check the real download:

```sh
MIST_GITHUB_FEED=https://github.com/OWNER/REPO/releases/ MUD_UPDATE_PUBLIC_KEY=... \
  cargo test --locked -p mud-portable github_windows_download -- --ignored
```
