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

## Release

`package.ps1` builds both programs, checks that the engine starts, signs the pair and writes
`dist\Sandio-0.11` and its zip. `package.ps1 -Installer` makes the installer instead.

- Signing uses the key `Sandio.LanRelease.v1` in your Windows account. Without it the package still works,
  but members cannot pass it on as an update.
- Raise the version in `Cargo.toml`, `package.ps1`, `installer/Sandio.iss` and `peer/package.json` together.
- `Sandio-Peer.exe` may not exceed 96 MiB, or installed copies will refuse the update.

`DEPENDENCIES.txt` gets the licences of the Rust crates and of everything in the engine.
[licenses.js](../../peer/licenses.js) reads the names out of the finished engine and stops packaging if one
has no notice. Libraries that ship without a licence file are in
[NATIVE-LICENSES.txt](../../peer/NATIVE-LICENSES.txt). Check that list when `bare-build`, `rocksdb-native`,
`sodium-native` or `bare-dns` changes version.
