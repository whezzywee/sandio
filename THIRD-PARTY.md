# Credits and licensing

Sandio is distributed under GPL-3.0-only. See LICENSE. Source and build inputs are included with the Windows package.

## Rubylight

The Rubylight contributors, [v7.9.7](https://github.com/RamazanKara/Rubylight/tree/v7.9.7), GPL-3.0-only. Sandio adapted the following code on December 19, 2026, in src/rubylight.rs.

- [Desktop duplication](https://github.com/RamazanKara/Rubylight/blob/v7.9.7/rust/windows/graphics/src/capture/duplication.rs) supplies frame acquisition, release, initial-frame filtering, rotation checks and cleanup.
- [Capture pool](https://github.com/RamazanKara/Rubylight/blob/v7.9.7/rust/windows/graphics/src/capture/pool.rs) supplies staging texture reuse and row-pitch-aware CPU readback.
- [Device](https://github.com/RamazanKara/Rubylight/blob/v7.9.7/rust/windows/graphics/src/capture/device.rs) supplies the D3D11 initialization pattern.
- [Keyboard and mouse](https://github.com/RamazanKara/Rubylight/blob/v7.9.7/rust/windows/io/src/input/keyboard_mouse.rs) supplies Windows input constructors, button mapping and extended key handling.

Sandio limits these paths to one primary SDR display and the regular Windows desktop. It adds its own permission state, F8 emergency stop, JPEG transport, minimal input mapping, GPUI rendering and network protocol. No Rubylight installation, browser console, service or drivers are included.

## Audio and updates

Microphone filtering uses nnnoiseless, a Rust port of RNNoise. Release checks use ring. See DEPENDENCIES.txt for the crate notices, including the nnnoiseless COPYING file.

## Connections

Sandio-Peer.exe runs on [Bare](https://github.com/holepunchto/bare) and uses [Hyperswarm](https://github.com/holepunchto/hyperswarm), [HyperDHT](https://github.com/holepunchto/hyperdht), [Autobase](https://github.com/holepunchto/autobase), [Hyperbee](https://github.com/holepunchto/hyperbee), [Corestore](https://github.com/holepunchto/corestore) and [Protomux](https://github.com/holepunchto/protomux) by Holepunch and contributors, under MIT and Apache-2.0. It also contains V8, ICU, libuv, c-ares, libsodium and RocksDB. DEPENDENCIES.txt has the notices for every package and library in it. peer/package-lock.json records the exact versions.

## Android app

The phone app contains these besides the engine above:

- [AndroidX and Jetpack Compose](https://developer.android.com/jetpack), Kotlin, kotlinx, JSpecify and Guava's listenablefuture, Apache-2.0.
- [Bouncy Castle](https://www.bouncycastle.org/) bcprov 1.87, Bouncy Castle Licence (MIT style). Copyright (c) 2000-2026 The Legion of the Bouncy Castle Inc.
- [ZXing](https://github.com/zxing/zxing) core 3.5.3, reads QR codes. Apache-2.0. Copyright 2007 ZXing authors.
- libc++ from the Android NDK, as packaged by [fbjni](https://github.com/facebookincubator/fbjni) 0.7.0. libc++ is under Apache-2.0 with LLVM exceptions, fbjni under Apache-2.0.

## GPUI

The text input in src/input.rs adapts the GPUI 0.3.0 input example from Zed Industries and contributors under Apache-2.0. Sandio changes layout, colors, shortcuts, scrolling and integration. See GPUI-LICENSE.txt. Cargo.lock records the exact dependency versions. The packaged dependency notices include the licenses available in the Windows runtime crates.

Sandio uses original interface artwork, including the landscape, lettermark and icons. The layout draws inspiration from [Root](https://www.rootapp.com/).

## Video

The [NVIDIA Video Codec header](https://github.com/FFmpeg/nv-codec-headers/blob/n12.2.72.0/include/ffnvcodec/nvEncodeAPI.h) in src/native/nvEncodeAPI.h contains its original permissive license. Sandio uses the NVENC API provided by the installed display driver. Video decoding and local MP4 import use Windows Media Foundation.

## Windows setup

The offline installer is built with [Inno Setup](https://jrsoftware.org/) by Jordan Russell and Martijn Laan. It includes Microsoft's x64 Visual C++ runtime (vcruntime140.dll and vcruntime140_1.dll) for use with Sandio. The runtime is distributed under its own Microsoft terms.
