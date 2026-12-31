# Sandio P2P acceptance tests

Run from the repository root on Windows x64 with the installed Node, Bare, Rust dependencies and a current engine build. The process tests need permission to create children with piped stdin and stdout. A sandbox that returns `spawn EPERM` cannot run them.

```powershell
Push-Location peer
try {
    .\node_modules\.bin\brittle-node.cmd test/e2e.test.js
} finally {
    Pop-Location
}

$env:SANDIO_PEER = (Resolve-Path peer/dist/win32-x64/Sandio-Peer.exe).Path
cargo test --release --offline --test mesh_e2e -- --ignored --exact two_meshes_over_hyperdht
```

Check that Cargo reports one passing test. A copy of `Sandio-Peer.exe` beside the test executable takes precedence over `SANDIO_PEER`. The package only has a binary target, so the integration crate imports the desktop modules and also discovers their unit tests. The exact filter selects just the new test.

The Node runner starts real Bare processes at `peer/index.js` with ordinary pipes. Running the suite under Bare skips these parent-process tests. Each scenario creates a fresh three-node loopback HyperDHT, distinct temporary homes and random device seeds sent only through stdin. LAN discovery is disabled. Rust starts two supervised compiled engines, sets the loopback bootstrap and disables LAN before opening any room.

## Acceptance matrix

The JS names below are in [e2e.test.js](../../peer/test/e2e.test.js). Every scenario uses the same [process and admission helper](../../peer/test/helpers/engine.js).

| Criterion | Test | Evidence required |
| --- | --- | --- |
| Create a community and invite by code | invite, two approvals, chat, channels and roles | Owner sees General and Voice. A candidate with only the invite secret finds the owner on a direct route. |
| Approve on both devices | Same test, plus the Rust test | Matching full handshake hashes, six-byte checks and opposing initiators. One approval leaves history and encryption key unavailable. Two yield matching community keys and member links. |
| Chat | invite, two approvals, chat, channels and roles | Remote author, edit, duplicate suppression, history and moderated deletion agree. |
| Channels and roles | Same test | Member cannot create a channel, promote itself or post to a locked channel. Owner edits and locks a channel, promotes a moderator who can post, then removes the channel. |
| Offline sync through a third peer | network interruption and offline sync through a third peer | Owner and author write separately with empty bootstrap lists. The intermediate peer gets the author's message, the author exits, then the owner receives it. All three histories converge. |
| Network interruption | Same test and live link interruption and member removal | Restore bootstrap on restart after isolation. Separately close a live link with both processes running, reactivate the room, verify fresh link numbers and exchange chat. |
| Engine death mid-chat | kill and restart mid-chat | Kill with an outstanding post, send while the peer is down, reopen the same home and retry the uncertain ID. Both histories contain each ID once and chat resumes. |
| Removed member | live link interruption and member removal | Two remaining peers see the ban and lose the expelled peer's links. Restarting with saved credentials yields no link or subsequent history. A stale local post never appears on the remaining peers. |
| 10 MiB with voice | 10 MiB ordered transfer with concurrent voice datagrams | Compare SHA-256 over 10,485,760 random bytes, verify 48 KiB packet boundaries including the short tail, return consumed credit and recover the full 256 KiB window. Multiple kind 2 datagrams must arrive between first and last payload bytes. |
| Real Rust transport | [two_meshes_over_hyperdht](../../tests/mesh_e2e.rs) | Independent Mesh identities, matching approval prompts, both online, authenticated replicated chat and a live measurement round trip to the expected peer. |

The transfer exercises the ordered live-link payload and voice datagram paths. File offers, saving to disk, microphone capture and playback need separate coverage. The interruption cases control bootstrap and live links through IPC. For an abrupt underlying connection loss and automatic redial, [net.test.js](../../peer/test/net.test.js) also runs `testnet ordered 64 KiB packets, credit pressure, voice and reconnect` in process.

## Additional regression checks

Run `npm test` and `npm run test:bare` in `peer/` with dependencies already installed. [stdio.test.js](../../peer/test/stdio.test.js) covers pipe framing and EOF. [community.test.js](../../peer/test/community.test.js) covers wrong proofs, forged operations, invite reset, ownership transfer, legacy upgrade and merge conflicts, damaged rooms and limits. [net.test.js](../../peer/test/net.test.js) covers malformed IPC, credit abuse, LAN filters, route changes and unauthorized replication.

Run `cargo test --release --offline --bin sandio-desktop` for Rust regressions including legacy proof rejection, blocked devices, voice channel isolation and screen control permissions. With the engine configured above, add `-- engine_process --ignored` for the existing supervisor and pairing tests.

## Checks requiring two real networks

Use two Windows PCs behind independent routers, such as home broadband and a mobile hotspot. Record build versions, route, elapsed recovery time and file digests. Keep invites, seeds and room encryption keys out of test reports.

1. Use default bootstrap, exchange a fresh code and compare numbers. Verify direct NAT traversal where available. Repeat on a restrictive pair of networks with a configured blind relay and confirm the reported relay route after direct attempts fail.
2. On each route, talk in the same voice channel, change channels to check isolation, share a screen and send a 10 MiB file. Compare `Get-FileHash -Algorithm SHA256` on the original and saved copy. Check audible continuity, screen acknowledgements and control revocation under real delay and loss.
3. Disconnect one adapter mid-call, post from both sides, then restore connectivity or switch networks without restarting either engine. Verify automatic reconnection, one live link, converged history, no repeated approval and usable media. Repeat removal while a device is offline and confirm it cannot receive later messages on return.
4. Separately, on one physical LAN with internet disconnected, check beacon discovery, TCP voice fallback and manual dialing. Restore internet and verify a single preferred link. Loopback cannot establish physical adapter, firewall or NAT behavior.
