<p align="center"><img src=".github/images/hero.png" alt="Sandio on a PC and a phone: a room with chat, a shared photo and a voice call"></p>

<p align="center"><b>Chat, voice, screen sharing and shared folders, straight between your devices.</b><br>No Sandio account on a server, no subscription, no company in the middle.</p>

<p align="center">
  <a href="https://github.com/whezzywee/sandio/releases/latest"><img src=".github/images/windows.svg" alt="Download for Windows"></a>
  <a href="https://github.com/whezzywee/sandio/releases/latest/download/Sandio.apk"><img src=".github/images/android.svg" alt="Download for Android"></a>
</p>

<p align="center">Windows 10 and 11 · Android 10 and newer · <a href="docs/GUIDE.md">Guide</a> · <a href="CHANGELOG.md">What’s new</a></p>

Sandio is a home for small groups of friends. You make a room, give your friends a code, and your devices find each other and talk directly. What you send is encrypted on the way, and your chat is saved on your own devices.

## What it does

<table>
  <tr valign="top">
    <td width="50%"><img src=".github/images/call.png" alt="Four friends in a voice channel"><br><b>Voice channels</b><br>Drop in and out, or ring everyone. Noise suppression, a volume for each person and 3D sound for headphones.</td>
    <td width="50%"><img src=".github/images/screen.png" alt="Watching a friend’s shared screen"><br><b>Screen sharing</b><br>Share a window or a whole screen, up to 4K or 60 FPS, with its sound. You can hand a friend the mouse too.</td>
  </tr>
  <tr valign="top">
    <td><img src=".github/images/vault.png" alt="A vault full of trip photos"><br><b>Vaults</b><br>Folders the whole room shares. Pictures and videos open right away, without saving them first.</td>
    <td><img src=".github/images/profile.png" alt="A profile card with its own colors"><br><b>Profiles of your own</b><br>Pictures, moving banners and a status. Or design the whole page with HTML and CSS.</td>
  </tr>
</table>

There is more: several rooms and accounts, roles, your own emojis, a small call window over your game, chat beside the call, and encrypted backups of your account.

## On your phone

<p align="center"><img src=".github/images/phone.png" alt="Rooms, chat, a shared screen and a vault on Android"></p>

Be the same person on your PC and your phone. Scan a code once, and your rooms, messages and name are on both. The phone also works when the PC is off.

## Get started

1. **Install it.** Run `Sandio-Setup` on a PC, or open `Sandio.apk` on a phone. Windows and Android may warn you, because Sandio does not come from a store.
2. **Create a room** and send the code to your friends privately.
3. **Compare the numbers.** Both of you see the same ones? Press **Numbers match** and you are in. You do this once for each friend.

Sandio looks for new versions by itself and asks with **Update**, **Later** or **Skip**.

## How it connects

```mermaid
flowchart LR
  A["Your PC"] <-->|encrypted| B["Mia’s PC"]
  A <-->|encrypted| C["Leo’s phone"]
  B <-->|encrypted| C
  D(["Public network that helps devices find each other"]) -.-> A
  D -.-> B
  D -.-> C
```

- **Finding each other** uses HyperDHT, a public network from the [Holepunch](https://holepunch.to) project. It never gets your messages. On a home network Sandio also works without internet.
- **Joining needs a person.** The code alone is not enough. Someone in the room has to approve each newcomer.
- **Friends see each other’s internet address**, because devices connect directly.
- **Someone has to be online.** A message reaches you as soon as any member who has it is online together with you.

Some mobile and company networks block direct connections, and Sandio does not include a relay. It has not had an independent security review. Please read [what is protected](docs/p2p/SECURITY.md) and [what has and has not been tested](docs/p2p/LIMITS.md) before you rely on it.

## Build it yourself

The PC app is written in Rust with GPUI, the phone app in Kotlin with Compose, and both use the same engine built on Holepunch’s libraries.

```powershell
cargo build --release --locked
cargo test --release --locked
```

[BUILD.md](docs/p2p/BUILD.md) has the full steps for the engine, the installer and the phone app. [ARCHITECTURE.md](docs/p2p/ARCHITECTURE.md) shows how the parts fit.

## License

[GPL-3.0](LICENSE). Sandio builds on the work of others, listed in [THIRD-PARTY.md](THIRD-PARTY.md). The people and rooms in the pictures are made up.
