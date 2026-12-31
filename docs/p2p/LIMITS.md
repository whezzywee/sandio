# Limits

## What Sandio depends on

| Needed for | Dependency | Run by | Without it |
|---|---|---|---|
| Finding people over the internet | Public HyperDHT bootstrap nodes and other DHT users | Holepunch and the public | Same-network rooms still work |
| Connecting | Each other's PCs being on at the same time | You | Messages wait until two members overlap |
| Difficult networks | A relay | Someone you choose | Those two people cannot connect directly |

There is no Sandio server, database or storage. An account is a key on your main device and nowhere else.

## Connections

What to expect, read from the source of the installed HyperDHT 6.37.0. It has **not** been measured on real routers.

| One side | Other side | Result |
|---|---|---|
| Normal home router | Normal home router | Direct |
| Normal home router | Mobile, carrier-shared or company network that changes ports | Direct, slower to connect |
| Network that changes ports | Network that changes ports | Needs a relay |
| Network that blocks UDP | Any | No internet connection. Same-network rooms still work |

- **Sandio does not include a relay.** It accepts relay keys in the connection settings, and a relay is only
  tried after a direct attempt fails. Someone would have to run a separate program built on Holepunch's
  `blind-relay` library, on a PC with an open UDP port. This has not been tested end to end.
- Chat can still arrive through another member both people can reach. Voice, screen sharing and full files
  need a connection between the two people.
- At most 64 people can be connected at once. A room can have 256 members and 50 channels.
- Group voice and screen sharing upload one copy per listener or viewer, so your upload speed sets the limit.

## History and files

- A new message only spreads while at least one member who has it is online with someone who does not.
- Full pictures, videos and files need the sender online. After the sender restarts Sandio they show
  **No longer shared**, and only the small preview remains.
- Messages that arrived while Sandio was closed are not marked unread at the next start.
- Deleting a message hides its text in the app. The original entry stays in everyone's encrypted log.
- Leaving a room keeps its encrypted log on your PC.
- The log only grows. Reopening a room with 2,000 messages took about 0.2 seconds on the test PC.

## Vaults

- **Everyone in a room that has a vault needs 0.14.** Older versions do not know this kind of channel and would no longer agree
  with the others about the room.
- A file can only be opened or saved while the people online have all its pieces. That is certain when someone who added or saved it
  is there. People who only streamed it pass on the pieces they still have, up to 1 GB per PC.
- Files are sent by every online device that has them, so many viewers are no problem once a few people saved a copy. With only
  one source, its upload speed is shared by everyone who watches.
- One vault holds up to 50,000 files and folders, and one file up to 128 GB.
- A file you add from the PC stays where it is. If you move, change or delete it, the vault can no longer send it from your PC.
- Removing a file takes it out of the vault. Copies that people saved stay with them.
- Only pictures, GIFs and MP4 videos open while streaming.

## Owners and admins

- The approver must have that room open. If no moderator, admin or owner is online, nobody new can join.
- If the owner loses their PC, nobody can take over. Hand ownership over before replacing a PC, because each
  PC is its own identity and there is no account to restore.
- The owner and admins confirm the order of the log. More than half of them have to come online for that. When
  a room has an owner and one admin, that means both. If the owner bans that only admin, new entries are
  never confirmed again. The room keeps working and stays quick (0.3 instead of 0.2 seconds to reopen 2,000
  messages), but the order of messages written at the same moment on different PCs may still shift.
- Do not restore an old copy of the `communities` folder. It makes your PC contradict what it already
  sent, and others may then ignore your messages.

## Phones

- Everyone in a room needs 0.12 or newer. Older versions ignore linked phones, so they would not show their messages.
- A person can link at most four devices. Rooms are created, joined and left on the main device.
- The main device cannot be changed later. Without it no device can be added or removed.
- There is no push server. Notifications only arrive while Sandio stays connected in the background. Android
  may delay them while the phone sleeps, and may stop the app to save battery. It does not start by itself
  after the phone restarts.
- A picture or video sent from the phone needs the phone online to open in full. The app keeps a copy of it until you
  clear it in the phone's settings.
- A phone on a network that lets nothing in can take up to 10 minutes to find a PC that was off. Opening the app searches again at once.
- Relay keys cannot be set on the phone.

## Platform

- Windows 10 or 11, x64. Phones need Android 10 or newer and a 64-bit ARM processor.
- Only one copy of Sandio can use local discovery on a PC. A second copy needs its own `--home` and `--port`.
- VPN adapters are skipped for local discovery. Internet connections may still use them.

## Tested and not tested

Tested on one Windows PC. "Real app" means the finished program with separate profiles.

| Feature | Automated | Real app | Two real networks |
|---|---|---|---|
| Create, join, approve, upgrade from 0.10 | Yes | Yes, found through the public DHT | **No** |
| Chat, edit, delete, channels, roles, bans | Yes | Yes | **No** |
| Offline messages, restart, reconnect | Yes | Yes | **No** |
| Pictures and files | Yes | Pictures | **No** |
| Screen sharing | Yes | Yes, one viewer | **No** |
| Voice | Packets delivered | Joining only. Nobody has listened to it | **No** |
| Same network, two PCs | Loopback only | **No** | Does not apply |
| Relay | Settings only | **No** | **No** |
| Sign in on another PC with a code | Yes | Yes | **No** |
| Room pictures and vaults | Yes | Yes | **No** |
| Phone: link, chat, history, pictures, files, approve, unlink | Engine part | Yes, in the Android 16 emulator | **No** |
| Phone: voice | Sound format | Emulator, sound crossed both ways. Nobody has listened to it | **No** |
| Phone: watch a screen | No | Yes, in the emulator with H.264. The JPEG fallback was not tried | **No** |
| Phone: a real one (ARM) | Signature and contents only | **No** | **No** |
| 0.11 signed package | Signature and update logic | Yes, from the ZIP | Does not apply |
| 0.11 installer | Contents only | **No** | Does not apply |
