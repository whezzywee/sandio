# Sandio 0.17

A Windows x64 app for small groups of friends, over the internet or on one home network. PCs connect straight to each other. There is no Sandio account or server. Only the update check asks GitHub, and you can turn it off. Rust and GPUI provide the desktop interface, and a second program, Sandio-Peer.exe, finds and connects people using the open source Holepunch libraries. Capture and remote input are built in using adapted Rubylight code.

**[Download for Windows and Android](https://github.com/whezzywee/sandio/releases/latest)**

New in 0.17:

- Sandio looks for new versions and updates itself, with **Update**, **Later** and **Skip**.
- On the phone, a call is one small square you can move over every page.
- Photos work as room banners on the phone.

Your version has to be 0.17 before it updates itself, so install it once.

New in 0.16:

- **Profiles** open when you click someone's picture, with their banner, status and page. HTML and CSS pages now show on the phone too.
- A status for yourself and for each voice channel, **Mention**, names only you see, and roles of your own with a small icon.
- Several accounts on one PC or phone. Add, switch or delete them.
- Calls from the phone, and a small call square you can move over every page there.
- Full screen voice chat, a channel list beside the call, bigger stickers, and a box to select several files in a vault.
- New, shorter Settings on both.

0.16 works together with 0.15. Older versions ignore statuses and custom roles.

New in 0.15:

- **Back up your account** into one encrypted file with a password, and restore it on a PC or phone.
- Call, share the screen and control a PC from the phone. Watch with the chat below, full screen or in a small window.
- Change the quality while you share. The speed no longer drops when little moves or a frame is late.
- Emojis of your own for each room, and menus on people, channels and the empty space of a vault.
- Your picture and banner are the same on all your devices, and banners move on the phone.

Everyone in a room needs 0.15 before someone in it restores a backup.

New in 0.14:

- Make an account on the phone alone, and sign in on another device with a QR code.
- **Vaults**, shared folders whose pictures and videos play before you save them.
- Read and write in another room during a call.
- Move, float and resize the chat and people panels, and change the interface size.
- Room pictures and banners, menus on a click, and a preview of the screen you share.

Everyone in a room that uses a vault needs 0.14.

New in 0.13: a new look on the PC and the phone. Connecting, joining and opening now show what is happening and how long it takes. Pictures in chat are sharp and open full screen, and the window you want to share is picked from live previews.

New in 0.12: an [Android app](#your-phone) that you link to your PC. Everyone in a room needs 0.12 before someone links a phone.

Internet connections have so far only been tested from one PC. See [what has and has not been tested](docs/p2p/LIMITS.md#tested-and-not-tested).

## First use

1. Close older Sandio copies. Run **Sandio-Setup-0.17.0-x64.exe** on each PC and choose **Install**. If you use the portable ZIP, extract all of it and keep Sandio.exe and Sandio-Peer.exe together.
2. On one PC, select **Create a room** and click **Create room**. Open **Invite people** and give the code privately to people you trust.
3. On each other PC, select **Join a room**, enter the **Room code** and choose **Join room**. Capital letters, spaces and hyphens do not matter. The PCs can be on different networks.
4. Compare the numbers on both screens, for example over the phone. Select **Numbers match** on both PCs only if they are the same.

A newcomer is approved once, by the owner, an admin or a moderator who has the room open. Everyone else in the room then knows them. On later launches Sandio returns to the last room and reconnects.

Your rooms are the tabs at the top. Press **+** there to start another or enter a code. The arrow beside the room name opens its menu. Up to 12 rooms can be saved. Switching rooms ends calls and stops transfers. Messages stay in each room.

## Channels, roles and history

- Rooms start with a **General** text channel and a **Voice** channel. Owners and admins add more with **+** beside **Chat** or **Voice**. A channel can be limited to moderators and up. A room can have 50 channels and 256 members.
- Click a picture to see that person's profile. Right-click a person under **People** for their role, to remove or ban them, or to give them a role of your own making. The owner and admins change roles. Moderators and up can **Remove** or **Ban** people with a lower role and delete their messages.
- The owner can hand the room over with **Make owner**. If the owner loses their PC first, nobody can take over, because each PC is its own identity.
- Click a message for its menu, with **Copy text**, **Edit** and **Delete**. Scroll up or click **Earlier messages** for older ones.
- Messages are saved, encrypted, on every member's PC. If someone is offline they get them later from any member who has them. Two members need to be online at the same time for messages to spread.
- Click the room name for the room menu. **Leave this room** keeps the encrypted log on your PC. Coming back needs the code and a new approval.

## Room pictures and panels

Admins and the owner set a room picture and a banner in the room menu. Everyone in the room sees them. **Settings > Look > Interface size** makes everything larger. **Auto** picks a size that suits your screen.

Drag the title of the chat or people panel to any side of the window, like snapping a window in Windows, or drop it in the middle to float it. Drag an edge to resize it. Double-click the title to put it back. Your layout is saved on this PC.

## Floating windows and voice

Click **Small window over your game** at the top right of a call for a movable, always-on-top speaker indicator and call controls. Use a windowed or borderless game. Exclusive fullscreen can cover the overlay. While watching, click **Small window** for a floating player. Both use the same call and decoder as the main window. Drag the title area to move it. **Open** restores the main view, **×** closes just the floating window, and **Stop** there ends viewing while leaving voice connected.

Right-click a person, or click them in the voice channel, to adjust their local voice volume from 0 to 200%, mute them or reset to 100%. These settings work with 3D sound on or off. **3D sound** is off until you turn it on in **Settings**. **Settings > Voice and video > Noise suppression** runs locally on the microphone. Switch it off for music or if it clips quiet speech.

## Updating from 0.10

Versions 0.10 and 0.11 cannot talk to each other, and 0.10 cannot receive 0.11 as an automatic update. Install 0.17 on every PC once.

1. Close Sandio and run the installer on each PC, using the same Windows accounts. **Do not create a new room.** Rooms, settings and paired PCs are kept.
2. Open the same room. One person chooses **Upgrade room** and becomes its owner.
3. Everyone else opens the room and waits. PCs that were paired in 0.10 join without comparing numbers again.

Chat in 0.10 was never saved, so the history starts empty.

### Later updates

Sandio asks the [releases on GitHub](https://github.com/whezzywee/sandio/releases) for a new version when it opens and every 6 hours. It downloads in the background and then shows a card:

- **Update** restarts Sandio as the new version. During a call, stream or transfer it waits for the end.
- **Later** keeps a button in the title bar. The update installs when you close Sandio.
- **Skip** leaves this version out. The next one asks again.

**Settings > Connection > Updates** checks right away and has switches for looking and for updating by itself. On the phone the same is under **You**. It downloads by itself on Wi-Fi only, and Android asks once whether Sandio may install its updates.

Members also pass newer signed versions to each other over direct or local connections, never through a relay. Install the newer release on one PC and open the same room on both. Sandio downloads when both PCs are out of voice and screen sharing, pauses for file traffic on the connection and then asks in the same way. Turn off **Settings > Connection > Updates from friends** to opt out.

Sandio.exe, Sandio-Peer.exe and their signed release record are exchanged. A pinned ECDSA P-256 public key verifies the version and the size and SHA-256 digest of both programs before they are replaced. The prior pair is kept for recovery and restored if the swap fails. Use the full installer for changes to documentation, bundled source or Windows uninstall information. The phone app checks size, SHA-256 digest, package name and version, and Android only accepts an update that is signed with the same key.

### Saved devices

**Settings > Connection > Saved devices** lists PCs you have approved or blocked. **Forget** removes the local record and **Unblock** lets a blocked PC ask again. Neither changes who is a member of the room. To take someone out, use **Remove** or **Ban**. Changing Windows accounts or deleting the local profile gives this PC a new identity, which needs a new approval.

## Install and remove

Setup installs to %LOCALAPPDATA%\Programs\Sandio for the current Windows account. It adds Sandio to Start and offers a desktop shortcut. No administrator account, internet connection or separate runtime download is needed to install. The installer does not change firewall rules. Run setup again to update or repair the app. To uninstall, remove Sandio from Windows Settings under Apps. This leaves the profile, rooms, messages and received files under %LOCALAPPDATA%\Sandio intact.

## Your own share

Your own share shows as a tile in the call, with the number of viewers. Click it to switch or stop. The preview pauses while you use another window, and **Settings > Voice and video > Show what I'm sharing** turns it off. **F8** ends screen sharing from any window.

The line under the name shows the picture height, new pictures a second and the received megabits a second. A still desktop sends very few pictures.

## Chat media

Attach or drop JPG, PNG, WebP, GIF, MP4, M4V or MOV files into chat and press **Send**. The filename, size and a small JPEG preview become part of the chat history. Pictures then load sharp by themselves, straight from the sender over the encrypted connection. Videos and GIFs load when you play them. The sender must be online with the original unchanged, also after restarting Sandio. Otherwise the post says **Preview only**. Every member can save the original while it is shared.

Click a picture to see it full screen. The arrow keys go to the next one and Escape goes back. Only one video or GIF plays at a time. Moving to a call stage or screen viewer stops the chat player. **Save** writes the original into **Received files**. Sandio keeps sharp copies of up to 400 pictures you have seen, so they stay sharp when the sender is offline. GIFs up to 48 MiB loop from RAM. Larger ones play once. Still-image previews are limited to 64 MiB input. Video support depends on the Windows decoders. Use H.264 MP4 with AAC stereo for compatibility. Preview playback is capped at 30 FPS and scaled to fit 1280 × 720. Unsupported files can still be saved.

## Vaults

A vault is a folder that everyone in the room shares, next to the chat and voice channels. Admins add one under **Vaults**. Everyone can then add files and folders, rename them and move them. You can remove what you added, and moderators can remove files of others.

Files stay on the devices of the people who have them. Pictures, GIFs and MP4 videos open right away and stream from there, so someone who has the file must be online. **Save to this PC** keeps a copy. From then on it opens without anyone else online, and your PC helps to send it to others. Other kinds of files must be saved before you can open them.

Everyone in a room that uses a vault needs 0.14. Recently streamed vault parts are kept unencrypted on the device.

## Backups

**Settings > Account > Back up this account** on the PC, or **You > Back up this account** on the phone, saves your account, rooms, chats, linked devices, profile and room emojis in one file. Files in vaults and files you sent or received are not inside. Choose a password of at least 10 characters. Nobody can reset it, and whoever has the file and the password can be you.

To restore, choose **Restore a backup** on the first screen. You can read your rooms at once, and write as soon as one friend from each room is online. The copy on the old device then becomes read-only, and linked devices follow the restored one. Everyone in your rooms needs 0.15 first.

## Everyday controls

- Press Enter to send to the current channel. Click a message for its menu. A dot marks channels with new messages.
- Press **+** or drop one file into chat. Check the attachment and press **Send** or Enter. For ordinary files, each member who is online sees the offer and chooses **Save** or **Decline** independently. Transfers have progress and cancel controls. Files are streamed to temporary storage and saved without overwriting existing files. Open **Received files** to find them.
- Use the small arrow on the microphone button to choose your microphone and speakers. Choices are saved on this PC and apply during calls. The output also handles incoming stream sound and call alerts. Choose **Windows default** to use the system devices. The phone button, **Ring everyone**, rings available members. Click a member and select **Call in room** to ring just that person. Answering joins the voice channel, so others can join too. You only hear people in the same voice channel. Invitations expire after 30 seconds. **Join muted** answers with your microphone off. The call view shows the people in voice, who is speaking and who is sharing. **Chat next to this** shows the messages beside the call, and the channel's name above them opens a list of the other channels. **Full screen** gives the call the whole screen. Open another room to read and write there without leaving the call. Files and calls in that room wait until this call ends. Click any channel to read there while you talk, and **Back to the call** in the voice bar brings the call back.
- Each microphone sends 16 kHz mono PCM. With stereo headphones, turn on **3D sound** in Settings to place voices in a line, arc or grid, or drag each voice in manual mode. The mixer adjusts delay, balance and volume locally. The headphone button deafens voice and mutes your mic.
- Click **Share** and pick a window or a screen from the live pictures. Then choose **Low data**, **Gaming** or **Fine detail**, check the sound switch and press **Start sharing**. All room members can watch, including people who join later. The pictures are silent, stay on your PC and stop when you close the picker. They are hidden while sharing a whole display to keep other windows private. Network video waits for a viewer. To change sources while sharing, use **Switch** in the live bar. This keeps viewers connected and revokes control. Minimizing a shared window pauses the stream. Closing it ends the stream. The call also shows a small preview of what you share. It pauses while you use another app, and **Settings > Voice and video > Show what I’m sharing** turns it off.
- **Give control** is only available on the main display and requires the host to select and confirm a viewer. Check who it is. One viewer at a time can use the mouse and basic keyboard input on the ordinary Windows desktop. Use **Take back control** to keep sharing. Stop sharing with **F8** on the host or the red button. The app refuses to start sharing if F8 is busy. Administrator prompts, the lock screen, protected content and system shortcuts are outside the supported scope.
- Sandio uses Desktop Duplication on an upright main SDR display and Windows Graphics Capture for other monitors and individual windows. **Share its sound** includes the selected app's process tree, which can include other windows and tabs. **Share this PC’s sound** defaults to on and captures games, notifications and other apps as 48 kHz stereo, excluding Sandio. It requires Windows support for process loopback. Switch it off before sharing sensitive audio. Microphone audio requires joining voice.
- In the viewer, **Fill the window** hides the sidebar. **Chat next to this** keeps the stream in view. Escape restores the panels or returns to chat. Use **Back to screen** to reopen the viewer. The call controls keep voice mute and deafen separate from stream sound. **Sound on** and **Stop watching** affect only your own stream playback. A switch to the secure desktop pauses capture, blanks the new viewer and revokes control. After Windows returns, sharing retries automatically. To restore control the host must grant it again.

## Profile customization

Click your picture at the bottom left and choose **Edit profile**. **Simple** has your name, status, pictures, a few words about you and a color. What others see is always beside it. Choose a JPG, PNG, WebP, animated GIF or a video supported by Windows Media Foundation such as an H.264 MP4. Banners also accept animated WebP and APNG. Video support depends on installed Windows codecs. The file limit is 150 MB. Animations are cropped to silent GIFs of up to ten seconds and 100 stored frames. Short GIF banners preserve each frame with a minimum delay of 20 ms. Longer GIFs use the available frames across the clip and retain slow holds where possible. Videos and avatars are sampled at about 10 FPS. The loop is 96 × 96 for avatars and 288 × 96 for banners. Very large GIFs may be shortened to limit decoding work. Members get the processed media over the encrypted connection when they connect and after edits. They never receive the original file or its audio. Banners loop while visible, even with your microphone off. Sandio checks the motion and frame timings. It leaves natural loops alone, overlaps moving sections of uneven loops, and can play a localized gesture forward and backward when both ends are still. The loop duration can change. Existing banners gain the new playback automatically. Reimport the original GIF to restore frames discarded by older versions. Avatars stay still until you speak. Turning off **Settings > Look > Animations** stops these effects locally.

### Design a profile page

Open **HTML & CSS** in Edit profile. The HTML and CSS tabs support multiline input, visual line numbers, indentation with Tab, scrolling, Ctrl+Z and Ctrl+Y. The preview and combined byte count update while you type. Drop a UTF-8 .html file directly onto the editor to load it as a draft. Only **Save profile** publishes changes. To start from a template, try **Retro**, **Neon**, **Cozy** or **Mint** and watch the preview. **Copy page** copies the code for editing in a text editor. Use **Load .html** to import a local UTF-8 file like [Retro.html](Retro.html). Begin with a style block followed by your profile content. Save the profile to publish it to your room.

~~~html
<style>
.profile { background: linear-gradient(135deg, #152339, #36194e) }
.name { color: #f7bdff; font-family: Georgia }
.avatar { border: 3px solid #65ddcb; border-radius: 48px }
.row { display: flex; gap: 8px }
section { background: #151525; padding: 10px; border-radius: 12px }
</style>
<h2>About me</h2>
<div class="row"><section>Games</section><section>Music</section></div>
~~~

The native renderer accepts h1–h3, p, div, section, header, footer, article, main, aside, ul, li, blockquote, code, span, small, b, strong, i, em, hr and br. Close paired tags and quote attributes. Use class, id and inline style. Select one tag, .class, #id or * per rule. Rules apply in order. Blocks stack vertically by default. Use display flex to create equal-width columns. The special selectors .profile, .name and .avatar style the card, display name and portrait frame. The body selector styles your content.

Use hex colors, two-color linear gradients, solid borders, padding, gap, border-radius, font-size, font-weight, font-style, font-family, text-decoration and text-align. Sizes use pixels. HTML and CSS share an 8 KB limit. Sandio renders a restricted subset locally. It cannot run JavaScript or fetch web content.

## Your phone

You can start on the phone or on the PC, and then be the same person on both, with the same name, rooms, messages and role. The device you start on is your main device. It asks before another one joins, and rooms are added and left there.

1. Copy the APK to an Android 10 or newer phone and open it. Android asks once to allow installing from that app.
2. Choose **Create an account** to start on the phone. If you already use Sandio on a PC, choose **I have Sandio on my PC**.

To bring your PC's account to the phone, open **Settings > Account > Phone and other PCs** on the PC, choose **Link a phone** and scan the code with the phone. To bring the phone's account to a new PC, choose **Sign in** on the PC's first screen, then **You > Your devices > Sign in on a PC** on the phone, and scan the code on the PC. You can type the 16-letter code instead. The numbers on both must match before you confirm. A code works once, for 10 minutes. A second PC can also join a PC: type its code under **Settings > Account > Phone and other PCs**.

The phone can chat, send pictures, videos and files, approve newcomers, talk in voice channels and watch shared screens. It works while the PC is off. Rooms are created, joined and left on your main device. It can also share its own screen, and control a PC whose owner gives it control. 3D sound is not on the phone.

The phone has three pages: **Chats**, **People** and **You**. Voice, calls and shared screens open over them, and a small square keeps the call above every page while you do something else. Drag it anywhere, tap it to open the call, or use its buttons to share your screen, mute or hang up. Pictures load by themselves, up to 48 MB on Wi-Fi and 4 MB on mobile data. Tap a message to copy, edit or delete it.

Notifications need **Stay connected** under **You**, because there is no server that could wake the phone. If the phone is lost, choose **Unlink** under your devices on the main device. The main device itself cannot be unlinked from another one, so keep it safe.

## Network and privacy

**Finding people.** The room code is hashed into a topic on the public HyperDHT, a network run by its users with starting nodes from Holepunch. Online members announce themselves there and newcomers look them up. The topic does not reveal the code. PCs then connect directly using UDP. Home routers normally need no port forwarding.

**Without internet.** Sandio also finds PCs on the same network with UDP broadcasts on port 42638 and connects over TCP on the same port. Only private on-link addresses are accepted, and common tunnel adapters are skipped. Rooms keep working on a home network with no internet.

**When a direct connection fails.** Some mobile and company networks cannot connect to each other directly. Sandio can use a relay in that case, but does not include one. Add relay keys under **Settings > Connection > A friend doesn’t show up** if someone you trust runs one. Relays only see encrypted data.

**Who can see what.** Every connection is encrypted and tied to both device keys. The code alone does not let anyone in: a moderator or higher must approve them, and only after comparing numbers. Members see each other's internet addresses. Anyone who has the code can see the addresses of members who are online, but not messages. If the code leaks, choose **Invite people > Reset invite code**. After a ban, reset it too. The app has not had an independent security review. [SECURITY.md](docs/p2p/SECURITY.md) lists the protections and the accepted risks.

**Upload.** Voice, screens and files go separately to each person. Sending a 1 GB file to three people who accept it uploads roughly 3 GB, and screen upload grows with the number of watchers. A vault file comes from every device that has it at once, so popular files get faster.

**On this PC.** Everything is under %LOCALAPPDATA%\Sandio. Sandio uses [Windows Data Protection](https://learn.microsoft.com/en-us/windows/win32/api/dpapi/nf-dpapi-cryptprotectdata) for room codes and keys in config.json and for the device key in identity. Saved messages in communities are encrypted with the room key. Programs running as your Windows user may still access them. Profile text, preferences, files in Inbox, the sharp pictures in Previews and the list of files you shared in sent.json are stored without this protection. Room pictures and recently streamed vault parts are also kept unencrypted on the device. Do not restore an old copy of the communities folder. Distribute the installer or portable ZIP only.

If no one appears, check for an older copy still running, mismatched codes, and that a moderator, admin or the owner has the room open. On a home network, check Windows Firewall and guest Wi-Fi isolation. **Settings > Connection > A friend doesn’t show up** shows local addresses and lets you try the other PC directly. [LIMITS.md](docs/p2p/LIMITS.md) has more.

## Screen measurements

The presets cap resolution and frame rate. The app preserves aspect ratio and never enlarges the display. When the primary display is driven by a compatible NVIDIA GPU, D3D11 scales and converts desktop textures to NV12. NVENC compresses them to low-latency H.264 once for all viewers. The viewer requests hardware H.264 decoding through Windows Media Foundation and Direct3D 11, with a CPU fallback and SIMD color conversion. Check the viewer header for GPU or CPU alongside H.264. Windows Media Foundation is required. Windows N editions may need the Media Feature Pack.

The live bar shows **NVENC** or **CPU**. If the encoder or a viewer cannot use H.264, the share falls back to JPEG tiles for all viewers. Computer audio and the cursor travel separately. Mouse-only notifications are drained within the capture interval. The viewer combines pending moves and keeps the final position for each button event.

| Maximum preset | NVENC target per viewer | CPU JPEG motion target |
| --- | ---: | ---: |
| 720p at 30 FPS | 10 Mbps | 40 Mbps |
| 1080p at 60 FPS | 32 Mbps | 175 Mbps |
| 4K at 24 FPS | 55 Mbps | 250 Mbps |

After another PC joins, use **Test my connection** in the share window to estimate available throughput. The test sends a 1.5 MiB encrypted burst per peer. NVENC considers the slowest measured viewer at initialization. Each viewer returns a receipt after processing video. Sandio limits unacknowledged video to between 3 and 12 pictures per viewer, depending on distance, and adjusts the shared target bitrate based on these delays and missed sends. Sustained congestion steps NVENC resolution down before restoring it gradually when conditions improve. The 1080p preset can fall to 900p then 720p, 4K to 1440p then 1080p, and 720p to 576p then 480p. All viewers share one encode. It also reduces the amount of file data sent ahead of media while sharing or in voice. Actual rates vary. A still desktop needs fewer frames. Hardware, network congestion and GPU contention can limit performance.

For a repeatable GPU test, run the synthetic motion benchmark below. It measures time to the first decoded update and the distribution of gaps between updates over an in-memory connection. It changes NVENC bitrate twice during playback. These measurements exclude GPUI presentation, network delays and game load. The screen statistics show recent decoded updates, which can drop to zero when nothing changes.

## Build and verify

Use stable Rust for x86_64-pc-windows-msvc with Visual Studio C++ Build Tools and Windows SDK, and Node.js with npm for the engine in peer. Node.js is not needed to run Sandio. The first build downloads dependencies. [BUILD.md](docs/p2p/BUILD.md) has the full steps, and [ARCHITECTURE.md](docs/p2p/ARCHITECTURE.md) explains how the parts fit.

~~~powershell
cargo fmt --check
cargo clippy --release --locked --all-targets -- -D warnings
cargo test --release --locked
cargo build --release --locked
Push-Location peer
npm.cmd ci
npm.cmd test
npm.cmd run test:bare
Pop-Location
.\package.ps1
.\package.ps1 -Installer
~~~

The standalone binary is target/release/sandio-desktop.exe. It needs Sandio-Peer.exe beside it. The package script builds both, signs them and produces dist/Sandio-0.17 and dist/Sandio-0.17-Windows-x64.zip with source and license notices.

The -Installer switch builds dist/Sandio-Setup-0.17.0-x64.exe independently of the portable package. The build script verifies the pinned Tools.InnoSetup 6.7.3 NuGet archive, uses its local compiler, and includes the x64 desktop runtime from Visual Studio's C++ redistributable directory. Only the first compiler download needs network access. The installer is unsigned in Windows. The separate release signature, which lets members pass updates on, uses the non-exportable Windows CNG key Sandio.LanRelease.v1 in the original release account. Keep that account and key available to package future versions. Builds on other machines without that key do not participate in automatic updates. Losing the key requires distributing a new installer with a new pinned public key to all users.

~~~powershell
cargo test --release --locked gpu_motion_feedback -- --ignored --nocapture
cargo test --release --locked full_motion_loopback -- --ignored --nocapture
cargo test --release --locked -- --include-ignored --nocapture --test-threads=1
~~~

Set SANDIO_TEST_BANNERS to a folder of moving images and run `cargo test --release banner_folder -- --ignored --nocapture`. Run `cargo test --release window_capture_switch -- --ignored --nocapture` separately to check local capture using two overlapping test windows.

For the optional MP4 playback and animated import checks set SANDIO_TEST_CLIP to a moving local H.264 MP4 of at least 10 seconds. Run packaging before the signed-release check, and set SANDIO_PEER to the built Sandio-Peer.exe for the tests that start the engine. The encoder load benchmark requires continuous motion on the display. The last command includes benchmarks that read the primary desktop in memory and send frames only to a local test viewer. The tests do not save the screen or inject input. Voice tests cover mixing and packet handling without opening microphones. Use two real PCs, on one network and on two different ones, to check connections, firewall behavior, microphone quality and hands-on control. [TESTING.md](docs/p2p/TESTING.md) lists those checks.

Developer options include --home DIR for an isolated profile, --port NUMBER, --connect IPv4:PORT and --benchmark. Benchmark mode writes elapsed milliseconds from main to GPUI window opening in sandio-frame-ms.txt and exits. It skips networking and excludes process loading and physical monitor presentation. A 0.5 ms full desktop startup was not achieved.

See THIRD-PARTY.md and LICENSE for the source credits and GPL-3.0-only terms.
