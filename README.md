# Sandio 0.10

A Windows x64 app for small groups on one home LAN. Rust and GPUI provide the desktop interface. Capture and remote input are built in using adapted Rubylight code. No browser, relay, accounts or separate Rubylight install are needed.

## Floating windows and voice

Click **Overlay** in the call header for a movable, always-on-top speaker indicator and call controls. Use a windowed or borderless game. Exclusive fullscreen can cover the overlay. While watching, click **PiP** for a floating player. Both use the same call and decoder as the main window. Drag the title area to move it. **Open** restores the main view, **×** closes just the floating window, and **Stop** in PiP ends viewing while leaving voice connected.

Click a person under **People** to adjust their local voice volume from 0 to 200%, mute them or reset to 100%. These settings work with spatial audio on or off. **Settings > Noise suppression** runs locally on the microphone. Switch it off for music or if it clips quiet speech.

## Updating an existing room

Close older copies and update both PCs to 0.10. Keep the same Windows accounts and open the same saved room. **Do not create a new room.** The first time you upgrade from a release without device pairing, compare the three groups of digits on both screens. Click **Numbers match** on both PCs only if they match and you recognize the request. There is no need to send the old room code again. Subsequent app restarts and updates reuse the approved device identities.

Each viewer needs 0.10 for the latest banner transitions. Signed 0.7, 0.8 and 0.9 installations can receive the new executable through an approved LAN connection. Older versions need the installer. Install the newer release on one PC, then open the same room on both. Sandio downloads when both PCs are out of voice and screen sharing, pauses for file traffic on the connection and shows **Restart for …** after verification. Click it to apply. Closing the app without applying discards the pending download. Reconnect to retry. Disable **Settings > Verified LAN updates** to opt out.

Only Sandio.exe and its signed release record are exchanged. A pinned ECDSA P-256 public key verifies the version, file size and SHA-256 digest. The app verifies the executable before replacement and keeps the prior binary as Sandio.previous.exe for recovery. Use the full matching installer for changes to dependencies, documentation, bundled source, or Windows uninstall information. There is no internet update service.

If you see an unexpected request, choose **Block**. Open **Settings > Paired PCs** to review saved PCs. **Forget** disconnects that device and requires fresh approval on both sides. **Unblock** lets a blocked PC request pairing again. These actions affect this PC and room only. Leaving a room clears its local pairings and saved code. Deleting the local profile or changing Windows accounts can require a new invite. The protected data format requires 0.5 or later.

## First use

1. Close older Sandio copies. Run **Sandio-Setup-0.10.0-x64.exe** on each PC and choose **Install**. If you use the portable ZIP, extract it instead.
2. Connect to the same private Wi-Fi or Ethernet network. Open Sandio from Start or run Sandio.exe.
3. On one PC, select **Create a room** and click **Create room**. Open **Invite people** and give the code to the other people you trust.
4. On each other PC, select **Join a room**, enter the **Room code** and choose **Join room**. The four groups are case insensitive. Spaces and hyphens are optional.
5. Compare the numbers on both screens. Select **Numbers match** on each PC to approve this pair. Repeat for every new pair of PCs in a group. A paired device appears under **People**. On later launches the app returns to the last room and looks for peers again. Click the room name to switch rooms or enter another code.

Joining saves the code even if the creator is offline. Any two paired members of the same room can communicate without the creator. Up to 12 room codes can be stored. Only one room is active. Switching clears the current conversation, ends calls and stops transfers. Room members who are offline miss messages.

## Install and remove

Setup installs to %LOCALAPPDATA%\Programs\Sandio for the current Windows account. It adds Sandio to Start and offers a desktop shortcut. No administrator account, internet connection or separate runtime download is needed. The installer does not change firewall rules. Run setup again to update or repair the app. To uninstall, remove Sandio from Windows Settings under Apps. This leaves the profile and received files under %LOCALAPPDATA%\Sandio intact.

## Gaming overlay

Start **Share screen** and click **Stats**. Drag the title strip over a windowed or borderless game. The overlay can appear in the shared desktop. With multiple viewers, click the name to switch between them. **F8** ends screen sharing. The overlay reports stream performance, not a game's rendering rate.

- **Viewer FPS** counts new picture updates ready for the viewer UI each second. A still desktop sends very few frames.
- **Latency** measures the smoothed round trip from queueing a frame until its processing acknowledgement, or the age of an older outstanding frame. This includes buffering and processing. It cannot measure the physical display.
- **Mbps** measures received compressed video bytes per second in megabits. It excludes voice, audio and packet overhead.
- **Dropped** counts updates merged or superseded on the viewer before UI pickup. **Skipped at source** counts capture opportunities skipped under backpressure or while waiting for a key frame. Counts reset on rewatch. A dash means no fresh sample.

## Chat media

Attach or drop JPG, PNG, WebP, GIF, MP4, M4V or MOV files into chat and press **Send**. Updated peers get the filename, size and a small JPEG poster. **Open** or **Play** pulls the media over the same paired, encrypted link in 32 KiB ranges. No web server or separate LAN port is involved. The sender must stay connected with the original unchanged and the post in their recent history. After a disconnect, send the post again. Every room member receiving the post can save the original.

Only one preview plays at a time. Expand it to see more detail, use Escape to go back, or close it. Moving to a call stage or screen viewer stops the chat player. **Save** writes the original into **Received files**. Previews stay in memory. GIFs up to 8 MiB can loop from RAM. Larger ones play once. Still-image previews are limited to 64 MiB input. Video support depends on the Windows decoders. Use H.264 MP4 with AAC stereo for compatibility. Preview playback is capped at 30 FPS and scaled to fit 1280 × 720. Unsupported files can still be saved.

## Everyday controls

- Press Enter to send to the room. Click a message to copy its text. The app keeps the most recent 250 entries in memory.
- Select **File** or drop one file into chat. Check the attachment and press **Send** or Enter. For ordinary files, each connected member sees the offer and chooses **Save** or **Decline** independently. Transfers have progress and cancel controls. Files are streamed to temporary storage and saved without overwriting existing files. Open **Received files** to find them.
- Use the arrow beside **Join voice** or **Mute** to choose your microphone and speakers. Choices are saved on this PC and apply during calls. The output also handles incoming stream sound and call alerts. Choose **Windows default** to use the system devices. **Call room** rings available members. Click a member and select **Call in room** to ring just that person. Answering joins shared room voice, so others can join too. Invitations expire after 30 seconds. **Join muted** answers with your microphone off. The call view shows the people in voice, who is speaking and who is sharing. Select **Chat** to return to messages, then **Back to call** for the participant grid.
- Each microphone sends 16 kHz mono PCM. With stereo headphones, use **Spatial audio** to place voices in a line, arc or grid, or drag each voice in manual mode. The mixer adjusts delay, balance and volume locally. The headphone button deafens voice and mutes your mic.
- Use the arrow beside **Share screen** to choose a display or a single app window. Check the source, quality and sound before starting. All paired room members can watch, including people who join later. Hover over a source for a live local preview. Check it again before starting. Previews are silent and run at up to four updates per second. They close when you exit the picker and confirmation dialog. They are hidden while sharing a whole display to keep previews of other windows private. Network video waits for a viewer. To change sources while sharing, use the arrow beside **Stop sharing** and confirm **Switch source**. This keeps viewers connected and revokes control. Minimizing a shared window pauses the stream. Closing it ends the stream.
- **Give control** is only available on the main display and requires the host to select and confirm a viewer. Check both name and address. One viewer at a time can use the mouse and basic keyboard input on the ordinary Windows desktop. Use **Revoke control** to keep sharing. Stop sharing with **F8** on the host or the red button. The app refuses to start sharing if F8 is busy. Administrator prompts, the lock screen, protected content and system shortcuts are outside the supported scope.
- Sandio uses Desktop Duplication on an upright main SDR display and Windows Graphics Capture for other monitors and individual windows. **Share app audio** includes the selected app's process tree, which can include other windows and tabs. **Share computer audio** defaults to on and captures games, notifications and other apps as 48 kHz stereo, excluding Sandio. It requires Windows support for process loopback. Switch it off before sharing sensitive audio. Microphone audio requires joining voice.
- In the viewer, **Expand** hides the sidebar. **Chat** keeps the stream connected. Escape restores an expanded stream or returns to chat. Use **Back to screen** to reopen the viewer. The call controls keep voice mute and deafen separate from stream sound. **Mute stream** and **Stop watching** affect only your own stream playback. A switch to the secure desktop pauses capture, blanks the new viewer and revokes control. After Windows returns, sharing retries automatically. To restore control the host must grant it again.

## Profile customization

Install 0.10 on every PC. Open **Edit profile** and choose **Media** beside the avatar or banner. Import a JPG, PNG, WebP, animated GIF or a video supported by Windows Media Foundation such as an H.264 MP4. Banners also accept animated WebP and APNG. Video support depends on installed Windows codecs. The file limit is 150 MB. Animations are cropped to silent GIFs of up to ten seconds and 100 stored frames. Short GIF banners preserve each frame with a minimum delay of 20 ms. Longer GIFs use the available frames across the clip and retain slow holds where possible. Videos and avatars are sampled at about 10 FPS. The loop is 96 × 96 for avatars and 288 × 96 for banners. Very large GIFs may be shortened to limit decoding work. Peers get the processed media over the encrypted LAN connection at join and after edits. They never receive the original file or its audio. Banners loop while visible, even with your microphone off. Sandio checks the motion and frame timings. It leaves natural loops alone, overlaps moving sections of uneven loops, and can play a localized gesture forward and backward when both ends are still. The loop duration can change. Existing banners gain the new playback automatically. Reimport the original GIF to restore frames discarded by older versions. Avatars stay still until you speak. Use **Preview avatar** to test this without opening your microphone. **Settings > Reduce motion** suppresses these effects locally.

### Design a profile page

Open **HTML & CSS** in Edit profile. The HTML and CSS tabs support multiline input, visual line numbers, indentation with Tab, scrolling, Ctrl+Z and Ctrl+Y. The preview and combined byte count update while you type. Drop a UTF-8 .html file directly onto the editor to load it as a draft. Only **Save profile** publishes changes. To start from a template, try **Retro**, **Orbit** or **Mint** and watch the preview. **Copy page** copies the code for editing in a text editor. Use **Load .html** to import a local UTF-8 file like [Retro.html](Retro.html). Begin with a style block followed by your profile content. Save the profile to publish it to your room.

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

## Network and privacy

Every pair of PCs connects directly. Sandio uses UDP broadcasts on port 42638 for discovery and TCP on the same port for messages, files, voice, video and control. Discovery runs about every 1.5 seconds while in a room. Sandio also retries previously successful outbound LAN addresses, rechecking the local network and authenticating the peer on each connection. Changed IP addresses are rediscovered by beacon. Transfers, screen control and viewing must be started again following a disconnect.

Traffic uses local network capacity. Sending a 1 GB file to three people who accept it sends roughly 3 GB over the LAN. Screen upload scales with the number of watchers. Sandio has no internet service. It checks for on-link private or link-local IPv4 addresses, allows loopback for testing, excludes common tunnel adapters and sets TTL to one. Virtual adapters or bridged networks may still be local from Windows' perspective. Use a trusted home network. Keep public-network firewall access disabled.

An opaque room tag is visible on the LAN. Sandio uses Snow's Noise XXpsk3 transport with a shared key derived from a random 80-bit room code. Holding the room code allows a LAN peer to request pairing. Each PC checks the full remote static public key against its saved list for that room. For a first pairing the numbers come from the handshake transcript and expire after two minutes. Until both sides approve, Sandio withholds the app greeting, profile, chat, voice, files and screen. The comparison only helps if you actually check the other screen. A display name and IP address can change. Pairing never grants remote control. The app has not had an independent security review.

Local files live under %LOCALAPPDATA%\Sandio. Sandio uses [Windows Data Protection](https://learn.microsoft.com/en-us/windows/win32/api/dpapi/nf-dpapi-cryptprotectdata) for saved room data in config.json and for the device key and pairings in identity. These records are tied to the Windows user. Programs running as that user may still access them. Profile text, preferences and accepted files in Inbox are stored locally without this protection. Distribute the installer or portable ZIP only.

If no one appears, check for an older running copy, mismatched codes, Windows Firewall on the private network and guest Wi-Fi isolation. Settings > Connection help shows local addresses and lets you try the other PC directly. No port forwarding is needed.

## Screen measurements

The presets cap resolution and frame rate. The app preserves aspect ratio and never enlarges the display. When the primary display is driven by a compatible NVIDIA GPU, D3D11 scales and converts desktop textures to NV12. NVENC compresses them to low-latency H.264 once for all viewers. The viewer requests hardware H.264 decoding through Windows Media Foundation and Direct3D 11, with a CPU fallback and SIMD color conversion. Check the viewer header for GPU or CPU alongside H.264. Windows Media Foundation is required. Windows N editions may need the Media Feature Pack.

The live bar shows **NVENC** or **CPU**. If the encoder or a viewer cannot use H.264, the share falls back to JPEG tiles for all viewers. Computer audio and the cursor travel separately. Mouse-only notifications are drained within the capture interval. The viewer combines pending moves and keeps the final position for each button event.

| Maximum preset | NVENC target per viewer | CPU JPEG motion target |
| --- | ---: | ---: |
| 720p at 30 FPS | 10 Mbps | 40 Mbps |
| 1080p at 60 FPS | 32 Mbps | 175 Mbps |
| 4K at 24 FPS | 55 Mbps | 250 Mbps |

After another PC joins, use **Share screen > Test LAN** to estimate available throughput. The test sends a 1.5 MiB encrypted burst per peer. NVENC considers the slowest measured viewer at initialization. With both PCs on 0.10, each viewer returns a receipt after processing video. Sandio limits unacknowledged video to three pictures per viewer and adjusts the shared target bitrate based on these delays and missed sends. Sustained congestion steps NVENC resolution down before restoring it gradually when conditions improve. The 1080p preset can fall to 900p then 720p, 4K to 1440p then 1080p, and 720p to 576p then 480p. All viewers share one encode. It also reduces the amount of file data sent ahead of media while sharing or in voice. Actual rates vary. A still desktop needs fewer frames. Hardware, network congestion and GPU contention can limit performance.

For a repeatable GPU test, run the synthetic motion benchmark below. It measures time to the first decoded update and the distribution of gaps between updates over an encrypted loopback connection. It changes NVENC bitrate twice during playback. These measurements exclude GPUI presentation, physical LAN delays and game load. The screen statistics show recent decoded updates, which can drop to zero when nothing changes.

## Build and verify

Use stable Rust for x86_64-pc-windows-msvc with Visual Studio C++ Build Tools and Windows SDK. The first build downloads dependencies. The packaged app works offline.

~~~powershell
cargo fmt --check
cargo clippy --release --locked --all-targets -- -D warnings
cargo test --release --locked
cargo build --release --locked
.\package.ps1
.\package.ps1 -Installer
~~~

The standalone binary is target/release/sandio-desktop.exe. The package script produces dist/Sandio-0.10/Sandio.exe and dist/Sandio-0.10-Windows-x64.zip with source and license notices.

The -Installer switch builds dist/Sandio-Setup-0.10.0-x64.exe independently of the portable package. The build script verifies the pinned Tools.InnoSetup 6.7.3 NuGet archive, uses its local compiler, and includes the x64 desktop runtime from Visual Studio's C++ redistributable directory. Only the first compiler download needs network access. The installer is unsigned in Windows. The separate LAN release signature uses the non-exportable Windows CNG key Sandio.LanRelease.v1 in the original release account. Keep that account and key available to package future versions. Builds on other machines without that key do not participate in automatic updates. Losing the key requires distributing a new installer with a new pinned public key to all users.

~~~powershell
cargo test --release --locked gpu_motion_feedback -- --ignored --nocapture
cargo test --release --locked full_motion_loopback -- --ignored --nocapture
cargo test --release --locked -- --include-ignored --nocapture --test-threads=1
~~~

Set SANDIO_TEST_BANNERS to a folder of moving images and run `cargo test --release banner_folder -- --ignored --nocapture`. Run `cargo test --release window_capture_switch -- --ignored --nocapture` separately to check local capture using two overlapping test windows.

For the optional MP4 playback and animated import checks set SANDIO_TEST_CLIP to a moving local H.264 MP4 of at least 10 seconds. Run packaging before the signed-release check. The encoder load benchmark requires continuous motion on the display. The last command includes benchmarks that read the primary desktop in memory and send frames only to a local test viewer. The tests do not save the screen or inject input. Voice tests cover mixing and packet handling without opening microphones. Use two real PCs to check physical Wi-Fi, firewall behavior, microphone quality and hands-on control.

Developer options include --home DIR for an isolated profile, --port NUMBER, --connect IPv4:PORT and --benchmark. Benchmark mode writes elapsed milliseconds from main to GPUI window opening in sandio-frame-ms.txt and exits. It skips networking and excludes process loading and physical monitor presentation. A 0.5 ms full desktop startup was not achieved.

See THIRD-PARTY.md and LICENSE for the source credits and GPL-3.0-only terms.
