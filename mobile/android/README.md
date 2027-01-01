# M\*st for Android

The app runs the same `mist-client` program as the desktop window and shows its
console page in a WebView. The Java code keeps the list of games, asks SSH
questions and keeps the connection open while the player uses another app.
It uses no libraries and no Gradle.

It runs on Android 8 or later, on 64-bit ARM (phones) and x86-64 (emulators).

## Install

Download the `.apk` file from the [releases](https://github.com/rainearii/mist/releases)
and open it on the phone. Android asks whether your browser or file manager may install
apps. The app is not in a store.

## Updates

The app asks GitHub at most once a day, when you open it, whether there is a newer
release. **My games** then shows it, and you choose **Update** or **Later**. The first time, Android
asks you to allow M\*st to install apps. Your games stay.

Under **My games → Updates** you can turn this off, or let updates install by
themselves. They then download only on a connection without a data limit, and install when
no game is open and you have left the app. Before Android 12, Android asks you to
confirm each one.

The app checks the signature, size and SHA-256 of every download, and Android refuses an
app with another key. Releases up to 0.7.2 do not look for updates: install a newer
`.apk` over them once.

An app that you built yourself has another key. Remove it first, which also removes its
games, scripts and maps.

## Build

You need:

- the Rust targets `aarch64-linux-android` and `x86_64-linux-android`
- the Android SDK with NDK 28, build-tools and platform 36
- JDK 17
- Python 3

Compile the client. For x86-64, use that name in place of `aarch64`:

    NDK=$ANDROID_HOME/ndk/28.1.13356709
    BIN=$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin
    export ANDROID_NDK_HOME=$NDK ANDROID_NDK_ROOT=$NDK
    export CC_aarch64_linux_android=$BIN/aarch64-linux-android26-clang
    export CXX_aarch64_linux_android=$BIN/aarch64-linux-android26-clang++
    export AR_aarch64_linux_android=$BIN/llvm-ar
    export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=$CC_aarch64_linux_android
    export RUSTFLAGS="--remap-path-prefix=$HOME=/builder" CFLAGS="-ffile-prefix-map=$HOME=/builder" CXXFLAGS="-ffile-prefix-map=$HOME=/builder"
    cargo build --locked --release -p mud-client --bin mist-client --target aarch64-linux-android
    $BIN/llvm-strip -o mist-arm64 target/aarch64-linux-android/release/mist-client

Then make the app:

    python3 mobile/android/build.py mist.apk --version 1 --client arm64-v8a=mist-arm64

Repeat `--client` to put both processors in one file. Raise `--version` for every
build that players should be able to install as an update.

This app does not look for updates and cannot install anything, which is what a store
wants. `--updates tools/updates.json` adds the updater and its permissions. The
file names the feed and its public key, see
[Updates from GitHub](../../docs/portable.md#updates-from-github).

Without `--keystore`, the app is signed with a test key. A published app needs a
release key, whose password `build.py` reads from standard input. Players can only
update to an app signed with the same key, so keep that key safe.

Check the build script itself with `python3 mobile/android/test_build.py`.
`python3 mobile/android/test_device.py` runs the checks of imported files, addresses and MUIndex
answers on a device or emulator: set `ANDROID_SERIAL` to its name in `adb devices`, or it skips them.

## Games

**My games** lists the games the player has added. **Find games** shows the
[games whose owners asked to be listed](../../games/README.md) and, below them, games from
[MUIndex](https://mu-index.com) ([CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)),
as on the desktop: see [Adding a game](../../desktop/README.md#adding-a-game) for the languages
and for what MUIndex sees. The app contacts it only after the player opens **Find games**,
and keeps each list for an hour, or until Android ends the app.

Choosing a game opens its page. **Play** also adds it to **My games**. Saving a login is
optional: it is under **Sign in by itself**.

**Screen reader mode** under **My games** is one choice for all games. A game takes it over when you
open it. See [Playing with a screen reader](../../docs/screen-reader.md).

For another game, **Add a game** asks for a name, an address and a port. **Import from
MUSHclient** takes these three from a world file (`.mcl`) and nothing else.

**Licences** under **My games** credits the code and fonts in the app, with their full texts.

For SSH the form also asks for a user, a private key file and, if the game has one, an
**SSH subsystem**. For Tsunami enter `telnet@thebigwave.net`; without it vitals, the
map and the window width do not work over SSH.

For Telnet and TLS games you can enter a login name and password. The app encrypts
them with a key that Android's key store does not give out, and enters them when the
game asks. If you change the server, remove the game or move to another phone, enter
them again.

A game that drops connects again by itself. After a command such as `quit` or
`logout` it stays disconnected.

## What the app does not do yet

- One game can be open at a time.
- It cannot create an SSH key. Choose an existing private key file; the app copies
  it into its own files.
- Passkeys are not available.
- The highlights export does not save a file.
- If Android ends the app while you choose a key file, the form is empty again.

Backups of the app are off, because its files hold private keys. Moving to a new phone
can copy your games, scripts and maps, but never the SSH keys and saved logins. Removing the app
also removes its scripts, maps and history.
