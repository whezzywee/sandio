# Sandio P2P contracts

Shared interfaces for the Pear migration. Change this file first, then the code.

## 1. Shape

```
Sandio.exe (Rust, GPUI)                 Sandio-Peer.exe (Bare, peer/)
  UI, capture, codecs, audio, files  <-stdio->  Hyperswarm / HyperDHT, Autobase,
  mesh.rs: one thread per live link           Hyperbee, Corestore, membership, LAN fallback
```

- The UI, capture, codecs, audio, spatial mixer and file code stay in Rust.
- `peer/` is a JavaScript engine that runs on Bare and is shipped as one executable.
  It opens no listening IPC port. The parent owns its stdin and stdout.
- Media does not use WebRTC. Voice, screen and files travel over the same
  encrypted Hyperswarm connection that carries chat, so a peer that connects
  can always carry media. There is no second NAT traversal step.
- Nothing requires a server run by the developer. The public HyperDHT bootstrap
  nodes are the only default outside dependency, and they are overridable.

## 2. Identity

- The existing 32 byte secret in `<home>/identity` (DPAPI protected) stays the root.
- `seed = BLAKE2s-256("sandio/p2p-identity/v1" || secret)`, computed in Rust and
  passed to the engine over stdin only. Never on the command line, in the
  environment, or in a log.
- `hypercore-crypto.keyPair(seed)` (Ed25519) is the device identity. Its public
  key is the Hyperswarm key, the community member key, and `Key` in Rust.
- `PeerId` = first 8 bytes of the public key, little endian u64 (unchanged rule).

### Linked devices (0.12)

A person may use up to four more devices, such as a phone. A device is never a copy of the PC:
two programs must not share a Hyperswarm key or write the same feed. Each device has its own
random seed and its own writer, and the log attaches that writer to the person.

- `members[].devices = [{key, writer, name}]`. An operation from any of a person's writers counts as
  that person: same author, role and name. `key` of the member stays the PC's key.
- Devices are never indexers. Removing or banning a person removes every device at once.
- 0.11 ignores `device.*`, so its view would differ from 0.12. **Everyone in a room needs 0.12.**
- The PC keeps its own list of trusted devices (in `identity`, DPAPI protected), and the device keeps
  its owner's key. Room keys are only ever sent to a device on that list. The shared log is not
  enough: its indexers belong to other people.

Linking, on Protomux protocol `sandio/link/1`:

1. The PC shows a one-time code (10 random bytes, same letters as a room code). Both sides meet on
   `blake2b("sandio/link-topic/v1", code)`, prove `blake2b("sandio/link-psk/v1", code)` and derive check
   numbers with the same commit and reveal as joining a room.
2. The person compares the numbers and confirms on both screens. Refusing ends the code.
3. The PC saves the device and sends `welcome {topic, name}`. `topic = blake2b(key=PC secret, "sandio/devices/v1")`
   is where the two meet from then on. The code stops working.

Since 0.14 the main device ("PC" above and below) may also be a phone, and the linked one a PC. Either side can show the
code. As a QR code it reads `SANDIO:1:<code, 20 hex>:<public key, 64 hex>:<J|I>` in capitals: `J` is shown by a device that
wants to join, `I` by the main device. The one who scans passes the key as `peer`, and only that key is accepted.

Own devices keep protocol `sandio/devices/1` open on every connection. The PC sends its room list. For each room
the device does not have, it answers with a writer and `sig = sign(device, "sandio/device/v1" || context || writer || memberKey)`,
the PC appends `device.add`, and the device opens the room. Rooms added on the PC later arrive the same way.
A room missing from the list is removed from the device. `unlinked` ends the link from either side.

## 3. Rooms are communities

A Rust `Room` keeps `name` and `secret` (10 bytes, 16 character Crockford code) and gains
optional fields, all `#[serde(default)]` so 0.10 settings load unchanged:

| field | type | meaning |
|---|---|---|
| `key` | hex 32 bytes | Autobase key |
| `enc` | hex 32 bytes | Autobase encryption key, random per community |
| `invite` | 10 bytes | Current invite secret when it was reset |
| `joining` | bool | Added by code in 0.11 and not admitted yet. Without it a room with no `key` is a 0.10 room |

`Room::code()` shows `invite` when present, else `secret`. `Room::tag()` keeps using `secret`
and stays a local identifier. Room id on IPC = hex of `tag()`.

Topics, 32 bytes, keyed BLAKE2b through `hypercore-crypto`/sodium:

- `inviteTopic = blake2b("sandio/invite-topic/v1", inviteSecret)`; joined by candidates and by online members.
- `memberTopic = blake2b("sandio/member-topic/v1", enc)`; joined by members only.

`invitePsk = blake2b("sandio/invite-psk/v1", inviteSecret)`. The topic never reveals the psk.

### Joining

1. Candidate finds a member on `inviteTopic`. Both sides open Protomux protocol `sandio/join/1`,
   id = `inviteTopic`, and exchange `proof = blake2b(key=invitePsk, role || handshakeHash)`.
   `role` differs per side so a proof cannot be reflected. A wrong proof closes the channel.
   The same 64 byte handshake carries `commit = blake2b(key=nonce, "sandio/check-commit/v1" || role || handshakeHash)`.
   `hello` then reveals the 32 byte `nonce`. A nonce that does not fit its commitment closes the channel.
2. The engine opens a link to Rust with `member: false`. Rust runs the existing
   "Numbers match" approval over that link. `check` = first 6 bytes of
   `blake2b(key=handshakeHash, "sandio/check/v1" || initiatorNonce || responderNonce)`. It must never come from
   the handshake hash alone: whoever holds the code could search for two handshakes with equal numbers.
3. Only a member whose role may admit (moderator or higher) and who has the room open offers to
   admit, because a candidate accepts one offer at a time.
   Other members answer `cannot-admit` and the candidate keeps looking.
4. When both people approve, Rust sends `admit`. The engine appends the member record,
   then sends `welcome { key, enc, name }` on the join channel. The candidate sent its
   writer core key plus `sign(identity, "sandio/writer/v1" || communityContext || writerKey)` in step 1.
5. After this every other member recognises the new person from the replicated log.
   Nobody has to approve each pair of PCs again.

### Rooms saved by 0.10

They have no `key`. The engine joins `inviteTopic` and reports `state: "legacy"`.
If an upgraded member is found, the PC joins through the steps above. PCs that were
paired in 0.10 are approved without a prompt (below). If nobody has upgraded it, the UI
offers **Upgrade room**, which creates the community with this PC as owner. If two PCs
upgraded separately and one community still has a single member, that one adopts the
other. If both do, the lexicographically smaller key wins. Two communities with several
members each are never merged; the UI says so.

### Recognising PCs paired in 0.10

The saved list holds X25519 keys and the new identity is Ed25519, so the two cannot be compared.
Rust proves the old key over the pre-approval link. The engine has no part in it and no shortcut.

1. Both sides send `[8, 3, oldPublic(32)]` as the first packet of a `member: false` link.
2. Both answer `[8, 4, tag(32)]`, `tag = BLAKE2s-256("sandio/old-pair/v1" || X25519(oldSecret, theirOldPublic) || side || hash || senderNewKey || receiverNewKey)`,
   where `side` is 1 for the initiator and 0 for the other, and `hash` is the full handshake hash from `link.open`.
   An all-zero shared secret is refused. A wrong tag closes the link.
3. If the proven old key is saved for this room and not blocked, this side approves without asking.
   If it is saved as blocked, this side closes the link. If it is unknown, the "Numbers match" prompt appears as usual.
4. After admission the new key is saved and the old entry for that PC is removed. Blocked old entries stay.

## 4. Community log

Autobase, encrypted, Hyperbee view, `valueEncoding: 'json'`. Owner and admins are indexers.
`apply` is deterministic: no clock, no randomness, no I/O outside the view.
The author of an operation is always the member who owns `node.from.key`. A payload never names its author.

Operations (`t`):

| t | fields | who |
|---|---|---|
| `init` | name, owner, writer, name of owner, sig | first node only |
| `member.add` | key, writer, name, sig | moderator+ ; refused for banned keys |
| `member.role` | key, role | owner: any; giving `owner` away makes the giver an admin in the same step. admin: moderator, member |
| `member.remove` | key, ban | moderator+, only on a lower role |
| `member.unban` | key | moderator+ |
| `member.leave` | | self, from the PC, not the owner. An owner who is alone just forgets the room; otherwise ownership is handed over first |
| `member.name` | name | self |
| `device.add` | key, writer, name, sig | self, from the PC only; at most 4; refused for banned or known keys |
| `device.remove` | key | self, from the PC or from that device |
| `room.name` | name | admin+ |
| `room.invite` | invite (hex 10) | admin+ |
| `channel.add` | id, name, kind (`text`/`voice`), locked | admin+ |
| `channel.edit` | id, name, locked | admin+ |
| `channel.remove` | id | admin+, at least one text channel stays |
| `msg` | id, channel, body, ts, media?, reply? | member; `locked` channels need moderator+ |
| `msg.edit` | id, body, ts | author |
| `msg.delete` | id | author, or moderator+ on a lower role |

Roles: `owner` > `admin` > `moderator` > `member`. Invalid operations are ignored, never thrown.
Limits: body 8192 bytes, name 32 characters, channel name 32, 50 channels, 256 members,
poster 20000 characters. Message `id` is 16 random bytes hex; a repeated id is ignored, which makes sends idempotent.
Default channels: text `general` ("General") and voice `voice` ("Voice").

View keys: `meta`, `member!<key>`, `writer!<writerKey>`, `ban!<key>`, `channel!<id>`,
`msg!<channel>!<seq 16 hex>`, `id!<messageId>`.

## 5. IPC

Frame: `u32 LE length` of the rest, `u8 kind`, body. Maximum length 1 MiB.

| kind | body | use |
|---|---|---|
| 0 | UTF-8 JSON | control |
| 1 | `u32 LE link`, packet | ordered link packet, up to 64 KiB, boundaries preserved |
| 2 | `u32 LE link`, packet | voice datagram, up to 1100 bytes, may be lost or reordered |
| 3 | `u32 LE link`, `u32 LE bytes` | flow control credit |

Each direction of a link starts with 256 KiB of credit for kind 1. The sender subtracts
packet bytes and stops at zero. The engine returns credit when the network stream has
drained, Rust when the packet has been consumed. Kind 2 uses no credit and is dropped when busy.

Commands carry `n`; the engine answers `{"e":"reply","n":n,"ok":true,...}` or `{"ok":false,"error":"text"}`.

Commands (`c`): `init {v:1,home,seed,name,port,lan,bootstrap?,relays?,rooms,active,devices?:[{key,name}],owner?:{key,topic}}`,
`room.add {room}`, `room.upgrade {room,name}`, `room.create {room,name}`, `room.leave {room}`, `room.active {room|null}`,
`name {name}`, `dial {addr}`, `history {room,channel,before?,limit}`, `post {room,channel,id,body,media?}`,
`edit {room,id,body}`, `delete {room,id}`, `channel.add|edit|remove`, `role {room,key,role}`,
`remove {room,key,ban}`, `unban {room,key}`, `room.name {room,name}`, `invite.reset {room}`,
`admit {link}` (sent by both sides, each when its own person approved), `link.close {link}`, `network {relays?,lan?}`,
`search` (look for peers again now, e.g. when a phone's app is opened), `quit`,
`device.invite {code,peer?}` (main device), `device.join {code,name,peer?,auto?}` (device, only without rooms), `device.answer {yes}`, `device.cancel`, `device.unlink {key?}`.

Since 0.14: `room.view {room|null}` (read this room while the active one keeps its live links),
`look {room,kind:"icon"|"banner",data:base64|null}` (owner and admins, at most 512 KiB), and the vault commands, all with `room`:
`vault.list {vault,folder|null,after|null,limit}` -> `{items,next,trail}`, `vault.find {vault,text}` -> `{items,more}`,
`vault.folder {id,vault,parent,name}`, `vault.add {id,vault,parent,path,name,thumb:base64 jpeg|null}`, `vault.edit {id,name,parent}`, `vault.remove {id}`,
`vault.read {id,offset,length}` -> `{data:base64}` (at most 256 KiB), `vault.thumb {id}` -> `{path|null}`, `vault.who {ids}` (answers with `vault.online`),
`vault.save {id,dir}` -> `{path}`, `vault.stop {id}`. Ids are 32 hex digits chosen by the app. A vault is a channel of kind `vault`.
`init` also takes `cache`, the bytes kept for streaming.

Since 0.15: `backup.create {file,password,state,extra}`, `backup.open {file,password,into}` -> `{state}` (before `init`, into an empty
folder), `profile.set {file,changed}` (the newest `changed` wins on all devices of a person), `emoji.add {room,name,data|file}` and
`emoji.remove {room,name}`, and the events `emojis {room,list}` and `profile {file,changed}`. `room` events have `writes`: `null`,
`waiting` (restored, nobody confirmed it yet) or `replaced` (restored elsewhere, read-only). The log entry
`member.writer {key,writer,sig}` names a restored member's new log, signed by that member and added by whoever hears it on protomux
channel `sandio/renew/1`. Emojis travel on `sandio/emoji/1` and profiles on `sandio/profile/1`, outside the log.

Events (`e`): `ready {key}`,
`net {dht, lan:[ip], firewalled, port_busy}`,
`room {room, state, key, enc, name, invite, role, me, members:[{key,name,role,devices:[{key,name}]}], bans, channels, conflict, dropped, error?}`
where `state` is `legacy|joining|pending|open|removed|failed`. `conflict` is only a warning, since any peer with the code can claim it. `dropped` is also only a warning: a member refused our link on protomux channel `sandio/removed/1` because their log no longer lists us. It clears when any member accepts a link. A `failed` room keeps its saved settings and never stops other rooms from opening,
`messages {room, channel, order:[id], items:[message], more}` (tail diff: `items` holds only new or changed messages),
`link.open {link, room, peer, member, check, hash, route:"lan"|"direct"|"relay", initiator}`,
`link.close {link}`, `reply`, `note {text}`,
`devices {devices:[{key,name}]}` (PC: save this list), `owner {key,topic,name}` (device: save this),
`rooms {rooms:[{id,name,secret,key,enc,invite}]}` (device: save this list), `unlinked` (device: erase everything),
`pair {state:"check"|"done"|"ended", name?, check?}`,
`look {room,icon:path|null,banner:path|null}`, `online {room,peers:[key]}` (for the viewed room),
`vault {room,vault,items,size}` (something changed), `vault.job {room,id,vault,name,state,size,done,path?,error?}`, `vault.online {room,files}`.

Message: `{id, author, name, body, ts, edited, deleted, media?}`.

## 6. Live links

Protomux protocol `sandio/live/1`, id = `memberTopic`, open only while the room is active on
both PCs, so presence means "has this room open". One link per peer. LAN is preferred over
direct, direct over relay. Packets are the existing `mesh.rs` packets.

- Voice (packet type 1) goes as an unordered encrypted datagram (`secret-stream` `trySend`) with a
  `u16` sequence number, and falls back to the ordered channel on LAN TCP.
- Screen frames keep the acknowledgement scheme. The in-flight limit follows measured round
  trip time (3 to 12 frames) so distance does not cap frame rate.
- `Voice(on, muted)` becomes `Voice(Option<channel>, muted)`. Audio goes only to peers in the same voice channel.

## 7. LAN fallback

UDP beacon and TCP on 42638 move into the engine with the existing rules: private on-link
addresses only, no tunnel adapters by name, both checked again for every accepted or dialled
TCP connection. TTL 1 applies to the UDP beacon only. Bare has no TCP TTL option, and TTL was
never the security boundary: the authenticated handshake is. The TCP stream is wrapped in `@hyperswarm/secret-stream` with
the same identity, so a LAN connection and a DHT connection are handled by the same code.
This keeps rooms working with no internet at all.

## 8. Trust boundaries

Everything from a peer is untrusted: validate type, size and role before use, in the
engine for the log and in Rust for link packets. An entry Autobase refuses freezes only its writer's feed
(`Writer.prototype.update` in `peer/lib/rooms.js`), because its assertion would otherwise end the process on every start. The engine only replicates with
keys that are current members. Removed members lose their connection and replication at once.

## 9. Verified facts (Windows x64, 2026-12-31)

Measured with the pinned versions in `peer/package.json`:

- `bare-build --host win32-x64 --format executable --base . --name Sandio-Peer --out dist index.js`
  (run in `peer/`) produces `dist/win32-x64/Sandio-Peer.exe`, about 61 MB, in about 2 seconds.
- Two compiled processes with Corestore, encrypted Autobase and Hyperswarm connect through a local
  testnet in about 120 ms and move 1.1 Gbps through a Protomux channel in 48 KiB messages.
- `conn.trySend(buffer)` and `conn.on('message')` on the secret stream deliver unordered datagrams. UDX MTU starts at 1200.
- `new Pipe(0)` and `new Pipe(1)` from `bare-pipe` work with the synchronous pipes Rust's `Stdio::piped()` creates,
  with one trap: a write made inside the previous write's callback is never sent and the stream stalls.
  `Output` in `peer/lib/ipc.js` batches frames and starts the next write from `setImmediate`. All output goes through it.
  Measured from a Rust parent: 3.4 Gbit/s in each direction at once in 48 KiB frames.
- In a compiled executable `require.main === module` is false, so `peer/index.js` starts the engine unconditionally
  and is never imported. The engine class lives in `peer/lib/engine.js`.
- Link packets, credit and voice are handled as soon as they are read. Only control commands queue, one at a time.
- Bare has no `process`, `Buffer` or `require('crypto')` globals. Use `b4a`, `hypercore-crypto` and `bare-*` modules.
- Node 26 and npm are on PATH. `npx brittle-node` and `npx brittle-bare` run tests.
- `bare-os` `networkInterfaces()` returns address, netmask, cidr and `internal`, but no link state.
- `bare-dgram` sockets support `setBroadcast` and `setTTL`. `bare-tcp` sockets have `setNoDelay` and `setKeepAlive`, not TTL.
- Secret stream over `bare-tcp` works. There `trySend` is a **silent no-op**, so LAN voice must use the ordered channel.
- Hyperswarm `relayThrough` accepts a function `(force, swarm)`. Return a relay only when `force` is true, so a relay is used only after a direct attempt fails.
