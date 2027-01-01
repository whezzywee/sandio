# Limits

## What Sandio depends on

| Needed for | Dependency | Run by | Without it |
|---|---|---|---|
| Finding people over the internet | Public HyperDHT bootstrap nodes and other DHT users | Holepunch and the public | Same-network rooms still work |
| Connecting | Each other's PCs being on at the same time | You | Messages wait until two members overlap |
| New versions | The releases on GitHub | GitHub | Friends with a newer version pass it on between PCs |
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
- If the owner loses their PC and has no backup, nobody can take over. Make a backup or hand ownership over before.
- The owner and admins confirm the order of the log. More than half of them have to come online for that. When
  a room has an owner and one admin, that means both. If the owner bans that only admin, new entries are
  never confirmed again. The room keeps working and stays quick (0.3 instead of 0.2 seconds to reopen 2,000
  messages), but the order of messages written at the same moment on different PCs may still shift.
- Do not restore an old copy of the `communities` folder. It makes your PC contradict what it already
  sent, and others may then ignore your messages.

## Backups

- **Everyone in a room needs 0.15 before someone in it restores a backup.** Older versions do not know the entry that lets the
  restored copy write, and would no longer agree with the others about the room.
- A backup has what was there when you made it. Newer messages come back from friends who have them. Messages that only the
  old device had are gone, and so are rooms joined later.
- A restored room is read-only until someone else from it is online. In a room with nobody else you can go on at once.
- The old device becomes read-only too, once it hears about it. Messages written there in the meantime are not delivered.
- Vault files, sent and received files and full-size pictures are not in the file.

## Phones

- The phone can share its whole screen or one app, as Android lets you choose. Its sound is only shared for apps that allow it.
- Control only works while the PC shares its whole main display.

- Everyone in a room needs 0.12 or newer. Older versions ignore linked phones, so they would not show their messages.
- A person can link at most four devices. Rooms are created, joined and left on the main device.
- The main device changes only by restoring its backup on another one. Without it no device can be added or removed.
- There is no push server. Notifications only arrive while Sandio stays connected in the background. Android
  may delay them while the phone sleeps, and may stop the app to save battery. It does not start by itself
  after the phone restarts.
- A picture or video sent from the phone needs the phone online to open in full. The app keeps a copy of it until you
  clear it in the phone's settings.
- A phone on a network that lets nothing in finds a PC that was off when it looks again. It does that every 15 seconds
  at first, then once a minute while someone is missing and the app is open.
- Relay keys cannot be set on the phone.

## Profiles, roles and accounts

- Statuses, voice channel statuses and custom roles need 0.16. Older versions stay in the room and ignore them.
- A name you give a friend is saved on that device only, and nobody else sees it.
- Only the open account gets messages and calls. The others catch up when you switch to them.
- Deleting an account cannot be undone without a backup. Do it while friends are online, so a room you own gets a new owner.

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
| Backup and restore | Yes | Yes, PC to PC, PC to phone and phone to PC | **No** |
| Room emojis, same picture on all devices | Yes | Yes | **No** |
| Phone: calls, sharing its screen | Partly | Yes, in the emulator | **No** |
| Profiles, statuses, custom roles, several accounts | Engine part | Yes, PC and emulator | **No** |
| Phone: controlling a PC | Typing and packets | Clicks and keys arrived. They were logged, not carried out | **No** |
| Phone: a real one (ARM) | Signature and contents only | **No** | **No** |
| 0.11 signed package | Signature and update logic | Yes, from the ZIP | Does not apply |
| 0.11 installer | Contents only | **No** | Does not apply |
