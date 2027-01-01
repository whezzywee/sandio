# Architecture

Sandio 0.11 connects rooms over the internet without a server run by anyone in particular.
The exact message formats are in [CONTRACTS.md](CONTRACTS.md). This page explains the shape and the reasons.

## Two programs

```
Sandio.exe  (Rust, GPUI)                      Sandio-Peer.exe  (JavaScript on Bare, peer/)
  interface, settings, identity                 finding and connecting to people
  screen capture, video and audio     stdin     joining, roles, channels, history
  files, pictures, updates          <------->   storage and replication
  one thread per connected person     stdout    local network fallback
```

`Sandio.exe` starts the engine as a hidden child process and talks to it over its standard input and
output. No local port is opened between them, and Windows ends the engine if the app ends. If the engine
stops, the app restarts it, waiting longer after each quick failure, up to 30 seconds.

## How two people meet

1. The room code is hashed into a topic. Online members announce themselves on that topic in the public
   HyperDHT, and a newcomer looks it up. The topic does not reveal the code.
2. Hyperswarm connects the two PCs directly, using UDP hole punching. The connection is encrypted and
   each side proves its device key.
3. Both sides prove they know the code, then agree on the numbers shown on both screens.
4. Both people press **Numbers match**. A moderator, admin or the owner must be the one letting them in.
5. The approver writes the newcomer into the room's log and sends them the room's keys. Every other
   member learns about them from the log, so nobody approves the same person twice.

On the same network the engine also finds PCs by broadcast and connects over TCP. This works with no
internet at all. If several routes exist, it prefers LAN, then direct, then relayed.

## What is stored and shared

Each room is an append-only log with one feed per member (Autobase). Every PC merges the feeds into the
same order and applies the same rules, so everyone reaches the same members, roles, channels and messages.
A message from someone without permission is ignored on every PC, whatever their own app shows.

Members pass the log on to each other. If Ana writes while Ben is offline, Ben can later get the message
from Cara, even if Ana has gone.

| Data | Travels through | Kept |
|---|---|---|
| Messages, members, roles, channels, small picture previews | The room log | On every member's PC, encrypted |
| Full pictures, videos, files | Straight from the sender | Only where someone saves them |
| Voice, screen sharing, remote control, profiles, calls | The live connection | Not stored |

Voice, screen and files use the same connection as chat. Group voice sends one copy to each listener in the
same voice channel, so there is no media server.

## On disk

Everything is in `%LOCALAPPDATA%\Sandio`, or the folder given with `--home`.

| Item | Contents |
|---|---|
| `identity` | Device secret, protected by Windows for this account |
| `config.json` | Settings. Room codes and keys inside it are protected the same way |
| `communities\` | One encrypted log store per room |
| `Inbox\` | Received files |
| `peer.log` | Engine errors, at most 1 MiB |

## Rooms from 0.10

Settings load unchanged. An old room has no log yet, so one person chooses **Upgrade room** and becomes the
owner. PCs that were already paired in 0.10 prove their old key and join without comparing numbers again.
Versions 0.10 and 0.11 cannot talk to each other.

## Updates

A signed release covers both programs. Every copy looks for it in the releases of the GitHub repository
(`src/updates/web.rs`, `Update.kt`), at start and every 6 hours. Fixed file names under `releases/latest/download`
say what is newest, so no GitHub account or API is involved. Members also offer newer signed versions to each other over LAN and
direct connections, never through a relay. The app checks the signature and both files before swapping,
and restores the old pair if the swap fails. 0.10 cannot receive this update, so everyone installs 0.11 once.

## Decisions

| Question | Decision | Why |
|---|---|---|
| Rewrite in Electron or Pear's desktop template? | No | The interface, capture, decoding and audio are native and work. |
| Hyperswarm, HyperDHT, Protomux | Used | Discovery, hole punching, encryption and several channels on one connection. |
| Corestore, Autobase, Hyperbee | Used | Several writers with one agreed order, which is what makes roles enforceable. |
| Hyperdrive | Not used | It would copy every file into local storage first. Files already stream and resume by range. |
| blind-pairing | Not used | It has no human check. Sandio keeps its numbers and its 16 character code. |
| WebRTC | Not used | It needs a second connection attempt that can fail when chat works, plus STUN and TURN servers. |
| Pear's updater | Not used | It needs a drive that somebody always keeps online. Members already pass signed updates on. |
| LAN without internet | Kept | The old app worked offline, and HyperDHT alone does not. |
