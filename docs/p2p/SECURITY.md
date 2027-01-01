# Security

Reviewed 2026-12-31 against the 0.11 code by reading the network code and attacking test rooms.
This was a review by the AI that did much of the work, not an independent audit.

## What protects a room

| Protection | How |
|---|---|
| Nobody in between can read or change traffic | Every connection is encrypted and tied to both device keys (Noise). Relays only see encrypted data. |
| The code alone is not enough to get in | A moderator, admin or the owner must approve each newcomer after comparing numbers. |
| Roles are enforced | Every PC checks every entry in the log against the same rules. The author is the feed's owner, never a name in the message. |
| Removed people lose access | Members drop their connection and stop sharing the log with them at once. |
| History on disk is encrypted | The room key is stored in settings protected by Windows for your account. |
| Remote control needs your consent | Only the viewer you allow can control, on the regular desktop only. F8 stops it. |
| Received files are contained | Names are checked, existing files are never replaced, and Windows marks them as downloaded. |
| Updates are signed | Both PC programs must match a signature made with the release key, wherever they come from. Android only accepts an app signed with the same key. |

## Linked phones

Added in 0.12, after the review above. Tested, but not reviewed separately.

- A phone has its own key. The PC's key never leaves the PC.
- Linking needs a one-time code that lasts 10 minutes, and shows the same numbers on both devices. Your main device always has to confirm. A PC that is signing in shows the numbers and the account name, and does not ask again.
- Every PC checks the link in the log. Only the person can add a device, and a device cannot add others.
- A linked phone can do what you can in your rooms, including approving, removing and banning people if your
  role allows it. It cannot leave a room for you.
- Unlinking on the PC removes the phone's access in every room and erases the phone when it next connects. A phone
  that never connects again keeps what it already had.
- On the phone, keys and room list are encrypted with the Android Keystore and left out of backups.
- Location data is removed from JPEG pictures before they are sent. Videos and other files are sent unchanged.

## Pictures in chat

Changed in 0.13, after the review above.

- Pictures from people in the room load by themselves, so the sender can tell that you opened the channel. On the
  PC they are decoded in Rust with size and memory limits. The phone uses Android's own decoder, up to 24 MB.
- Videos and other files still load only when you choose them. So do GIFs on the PC. The phone shows their first picture.
- Sharp copies of the pictures you saw are kept unencrypted in `Previews`, up to 400. `sent.json` lists the paths of
  files you shared, so they stay available after a restart. Leaving a room deletes its entries in both. The phone
  keeps its copies in private app storage and unlinking deletes them.

## Signing in, room pictures and vaults

Added in 0.14, after the review above. Tested, but not reviewed separately.

- The first device of an account is its main device, a PC or a phone. Only the main device can add others. It always
  asks and shows the numbers, also after a QR code was scanned.
- A QR code holds the one-time code and the public key of the device that shows it. A device that scanned it only
  talks to that key, so a stranger who saw the typed code cannot step in between. The code lasts 10 minutes and works once.
  Never scan a code that someone sends you, and never confirm a sign-in you did not start.
- Signing out on a PC removes its rooms, its key and saved previews at the next start. Received files in `Inbox` stay.
- Only the owner and admins set the room picture and banner. Each is signed, at most 512 KB, and checked for its size in
  memory before it is shown.
- Every part of a vault file is checked against a hash that the person who added it signed in the log. A device that
  sends something else is no longer asked. File names are checked again on every device before anything is saved.
- Pictures and videos in a vault open in Sandio. Other files must be saved first, and Sandio never starts them by itself.
  Check who added a program before you open it.
- Room pictures, vault thumbnails and recently streamed parts are kept unencrypted in Sandio's folder.
- Someone who streams or saves a vault file can be seen doing so by the people whose devices send it.

## Backups and emojis

Added in 0.15, after the review above. Tested, but not reviewed separately.

- A backup is sealed with XChaCha20-Poly1305 in ordered pieces. Argon2id (128 MiB, 4 passes) turns the password into the key.
  Both come from libsodium. A changed, shuffled or cut file is refused, and nothing in it is readable without the password.
- The file holds the account's private key. Whoever has it and the password can be you, so a weak password is the main risk.
  A new password does not change files made before.
- The password is not stored. The phone keeps its password page out of screenshots and shared screens.
- A restored account writes in a new log that its own key signed. The first member who hears it confirms it. Nobody can do
  that for someone else. All other copies of the account then stop writing and can no longer be reached.
- Room emojis are signed by who added them, at most 512 KB each and 150 in a room, and checked before they are shown.
- Your picture and banner only travel between your own devices over the device link, and to members as before.

## What others can see

- **GitHub** sees your internet address when Sandio looks for updates, and nothing about your account or
  rooms. Settings has a switch for it.
- **Anyone with the room code** can find the internet addresses and device keys of members who are online,
  and can ask to join. They cannot read messages.
- **Members** see each other's internet addresses, as in any direct connection.
- **HyperDHT nodes** see that some address uses an opaque topic, not the room's name or contents.
- **Anyone who connects to your PC** can see opaque ids for your other rooms. With such an id they can find
  who is online there, but not enter or read anything.
- **People on your local network** can see that you use Sandio and an opaque id per room.
- **Someone using your Windows account** can read everything Sandio can.

## Found and fixed in this review

| Problem | Effect | Fix |
|---|---|---|
| The approval numbers came straight from the connection's handshake | Someone holding the code could sit between two people and search for a pair of handshakes with equal numbers. At the measured hashing speed that takes about a second, so comparing numbers would not have caught them | Both sides now commit to a random value before showing it, so there is nothing to search |
| One specially made log entry from a member ended the engine with an error | Every member's engine would stop, and stop again after each restart, for all their rooms | The faulty member's feed is ignored from that entry on. The room works and they can be banned |

Both have permanent tests in [community.test.js](../../peer/test/community.test.js). The first problem was
calculated from the design. The second was reproduced: the old engine stopped, the fixed one did not.

## Attacks tried that did no harm

- Undecodable, empty, random, very deeply nested or wrongly typed log entries, and a future format version
- Entries pointing at feeds that do not exist, impossible batch sizes, and false confirmations from an admin
- 24 rounds of random data from a stranger who knows the code
- A wrong code, a random value that differs from the one committed to, and ordinary members trying to admit people or change roles

## Known and accepted

| Risk | Who could do it | What to do |
|---|---|---|
| Filling the 64 connection slots or the approval list, so others cannot join | Anyone with the code | Reset the invite |
| Rejoining after a ban with a new device key | A banned person who has the code | Reset the invite after a ban. They still need approval |
| Making the log very large | A member | Ban them. The log does not shrink |
| Hiding a message by reusing its id with an older-looking entry. Found by reading, not reproduced | A member with a modified app | Ban them. They cannot fake who wrote a message |
| Claiming a false time on their own message | A member with a modified app | Order in the room does not depend on it |
| Keeping what they already received | A removed member | Nothing can take it back. The room key does not change after a removal |
| Stopping the log from being confirmed, see [LIMITS.md](LIMITS.md) | An admin | Only make people you trust admins |
| Copying a member's name or picture | A member | Check the role and the member list |

## If something goes wrong

- **The code leaked:** open **Invite people** and choose **Reset invite code**.
- **Someone unwanted joined:** remove and ban them, then reset the invite.
- **A phone was lost:** unlink it on your main device under **Your devices**. If it was the main device itself, treat it like a stolen PC.
- **A PC was stolen:** ban that device from every room and reset the invites. If it was the owner's PC, its
  role cannot be taken away, so start a new room.
- **The release key leaked:** stop using updates from other members and install a build with a new key.
