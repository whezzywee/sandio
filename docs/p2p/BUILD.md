# Build and run

## You need

- Windows 10 or 11, x64
- Rust with the MSVC toolchain, and the Visual Studio C++ build tools. Tested with Rust 1.100.0
- Node.js with npm. Tested with 26.15.1. Only for building, not for running Sandio

Run everything from the project folder. The first build downloads the pinned packages in `Cargo.lock` and
`peer/package-lock.json`.

## Build

The engine:

```powershell
Push-Location peer
npm.cmd ci
node node_modules/bare-build/bin.js --host win32-x64 --format executable --base . --name Sandio-Peer --out dist index.js
Pop-Location
```

The app, with the engine beside it:

```powershell
cargo build --release --locked
Copy-Item peer/dist/win32-x64/Sandio-Peer.exe target/release/ -Force
```

## Run

```powershell
./target/release/sandio-desktop.exe
```

| Option | Use |
|---|---|
| `--home <folder>` | Separate identity, settings and rooms |
| `--port <number>` | Different local discovery port. The default is 42638 |
| `--connect <ip:port>` | Connect to a PC on the same network that broadcast cannot find |

To try two people on one PC without touching your own rooms:

```powershell
./target/release/sandio-desktop.exe --home "$env:LOCALAPPDATA\Sandio-Test"
./target/release/sandio-desktop.exe --home "$env:LOCALAPPDATA\Sandio-Test-2" --port 47899
```

## Test

```powershell
cargo test --release --locked
cargo clippy --release --all-targets --locked -- -D warnings
Push-Location peer
npm.cmd test
npm.cmd run test:bare
Pop-Location
```

These run without the internet. They create a small DHT on this PC. [TESTING.md](TESTING.md) covers the tests
that start the real engine from Rust.

## Android app

You need JDK 17, Gradle 8.14.3 and the Android SDK with platform 36 and build tools 36. Set `JAVA_HOME` and
`ANDROID_HOME`. Build the engine first. It goes into the app as `libsandio-peer.so`:

```powershell
Push-Location peer
node android.js ../android/app/engine
Pop-Location
Push-Location android
gradle testDebugUnitTest assembleRelease "-Pabi=arm64-v8a"
Pop-Location
```

The result is `android/app/build/outputs/apk/release/app-release.apk`. Leave `-Pabi` out to include x86_64 for
the emulator.

- It is signed with this PC's Android debug key (`debug.keystore` in `ANDROID_USER_HOME`, otherwise `~/.android`).
  Published versions use it, and Android only updates an app signed with the same key. Keep a private backup of it and
  never put it in the repository.
- Raise `versionCode` and `versionName` in `android/app/build.gradle.kts` with the other versions.
- Debug builds accept `--es bootstrap <json array>` when started with `adb`, to use a private DHT.

## Release

`package.ps1` builds both programs, checks that the engine starts, signs the pair and writes
`dist\Sandio-0.17` and its zip. `package.ps1 -Installer` makes the installer instead.

- Signing uses the key `Sandio.LanRelease.v1` in your Windows account. Without it the package still works,
  but nobody can install it as an update.
- Raise the version in `Cargo.toml`, `package.ps1`, `installer/Sandio.iss` and `peer/package.json` together.
- Write what is new in `RELEASE.txt`, one thing per line and at most 12. People see it before they update.
- `publish.ps1` then puts the PC and phone versions on GitHub, and every installed copy finds them within 6 hours.
  It refuses unsigned or mismatched files. `-DryRun` only collects them in `dist`.
- `Sandio-Peer.exe` may not exceed 96 MiB, or installed copies will refuse the update.

`DEPENDENCIES.txt` gets the licences of the Rust crates and of everything in the engine.
[licenses.js](../../peer/licenses.js) reads the names out of the finished engine and stops packaging if one
has no notice. Libraries that ship without a licence file are in
[NATIVE-LICENSES.txt](../../peer/NATIVE-LICENSES.txt). Check that list when `bare-build`, `rocksdb-native`,
`sodium-native` or `bare-dns` changes version.
