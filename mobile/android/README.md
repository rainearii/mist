# M\*st for Android

The app runs the same `mist-client` program as the desktop window and shows its
console page in a WebView. The Java code keeps the list of games, asks SSH
questions and keeps the connection open while the player uses another app.
It uses no libraries and no Gradle.

It runs on Android 8 or later, on 64-bit ARM (phones) and x86-64 (emulators).

## Install

Download the `.apk` file from the [releases](https://github.com/rainearii/mist/releases)
and open it on the phone. Android asks whether your browser or file manager may install
apps. The app is not in a store, and it does not look for updates: install the `.apk` of
a newer release over the old one. Your games stay.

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
    cargo build --locked --release -p mud-client --bin mist-client --target aarch64-linux-android
    $BIN/llvm-strip -o mist-arm64 target/aarch64-linux-android/release/mist-client

Then make the app:

    python3 mobile/android/build.py mist.apk --version 1 --client arm64-v8a=mist-arm64

Repeat `--client` to put both processors in one file. Raise `--version` for every
build that players should be able to install as an update.

Without `--keystore`, the app is signed with a test key. A published app needs a
release key, whose password `build.py` reads from standard input. Players can only
update to an app signed with the same key, so keep that key safe.

Check the build script itself with `python3 mobile/android/test_build.py`.

## Games

The first screen lists the games the player has added, under **Your games**. The
app comes with none: **Add a game** asks for an address and port.

For SSH it also asks for a user, a private key file and, if the game has one, an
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
