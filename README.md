# Nightjar

<a id="download"></a>

[![Stable release](https://img.shields.io/github/v/release/RamazanKara/nightjar?label=release&color=c41242&style=flat-square)](https://github.com/RamazanKara/nightjar/releases)
**[Download Nightjar](https://github.com/RamazanKara/nightjar/releases/latest)** · [Google Play](https://play.google.com/store/apps/details?id=com.butterpollo.client) · [Install](#install) · [Setup](#get-started-in-three-steps) · [User guide](docs/index.md) · [Website](https://ramazankara.github.io/nightjar/)

Nightjar is a free, open-source **client** for streaming games and the desktop from your PC. Install it on the phone, handheld, TV or computer you play from. No Nightjar account, ads or tracking.

Nightjar works with Sunshine, Apollo, Vibepollo, Rubylight, NVIDIA GameStream and other [Moonlight-compatible hosts](#host-compatibility). It pairs separately and can run alongside other clients.

## Get started in three steps

1. **Prepare the PC.** Start the host and check its app list. If you need a host, try [Rubylight](https://github.com/RamazanKara/Rubylight) for Windows or [Sunshine](https://github.com/LizardByte/Sunshine).
2. **Pair on the same network.** [Install Nightjar](#install), select the PC and enter Nightjar's PIN in the host's pairing page. If the PC is missing, choose **Add PC** and enter its local address. With Rubylight you can also scan a QR code on Android or paste a pairing link on desktop.
3. **Start a game.** Pick a title or **Desktop** if the host offers it. Open the **Control Center** with **Back** on Android or **Ctrl+Alt+Shift+Tab** on Windows and Linux. By default, **Disconnect** leaves the game running. **Quit game** closes it on the PC.

[Quick start](docs/quick-start.md) · [Pairing and permissions](docs/pairing.md) · [Common tasks](#what-you-get) · [Troubleshooting](docs/TROUBLESHOOTING.md)

## Install

Choose the package for the device running Nightjar. The [release page](https://github.com/RamazanKara/nightjar/releases/latest) includes file checksums in `SHA256SUMS-<version>.txt`. Check [system requirements](#requirements) before installing.

| Device | Installation |
| --- | --- |
| Android phones, tablets and handhelds | Use [Google Play](https://play.google.com/store/apps/details?id=com.butterpollo.client) or open [nightjar.apk](https://github.com/RamazanKara/nightjar/releases/latest/download/nightjar.apk) and allow installation when asked. |
| Android TV or Fire TV | Use Google Play where available, or enter **3815143** in AFTVnews' [Downloader](https://www.aftvnews.com/downloader/) to get the release APK. |
| Windows | Run the `x86_64` or `arm64` setup file for your processor. It installs for your account without administrator rights. Extract the ZIP for a portable copy. |
| macOS | Open the universal DMG for Apple silicon and Intel, drag **Nightjar** into Applications and [allow it to open](protocol/desktop/README.md#install) on first launch. |
| Linux | Install the DEB on Debian or Ubuntu, the RPM on Fedora or run the AppImage. Choose `aarch64` on ARM devices. |
| Steam Deck | Use the [Flatpak and Game Mode guide](docs/steam-deck.md). |
| iPhone or iPad | [Sideload the iOS IPA](docs/ios.md) (`Nightjar-<version>-ios-arm64.ipa`) with AltStore, SideStore, Sideloadly or Xcode. |
| Apple TV 4K | [Re-sign and install the tvOS build](docs/tvos.md) with an Apple TV provisioning profile. The IPA is a workflow artifact. |
| LG TV | Follow the [webOS guide](docs/webos.md) for Homebrew Channel or Developer Mode installation. |

<details>
<summary>Desktop package names and Linux commands</summary>

Use the version and processor in your downloaded filename. For Windows, choose `nightjar-desktop-<version>-windows-x86_64-setup.exe` or `nightjar-desktop-<version>-windows-arm64-setup.exe`. The macOS package is `nightjar-desktop-<version>-macos-universal.dmg`.

On Linux, open a terminal in the download folder and use the command for your package. Replace `<version>` with the release number before running it.

- Debian or Ubuntu — `sudo apt install ./nightjar-desktop-<version>-linux-x86_64.deb`
- Fedora — `sudo dnf install ./nightjar-desktop-<version>-linux-x86_64.rpm`
- Flatpak — `flatpak install --user ./nightjar-desktop-<version>-x86_64.flatpak`
- AppImage or archive — make the AppImage executable and run it, or extract the `.tar.gz` and run `./nightjar`.

</details>

<details>
<summary>Signing, updates and settings</summary>

Release APKs use the Nightjar release key. Its certificate SHA-256 is `312ed322c7c29d1aec4fae4a3979ebcb557af44d821d7f4746c0968548eb630b`. The Google Play build updates through Play. Other Android builds check GitHub and ask before installing. For [Obtainium](https://github.com/ImranR98/Obtainium), add `https://github.com/RamazanKara/nightjar`.

The Windows installer and Linux AppImage check once per launch and preserve settings and paired PCs on update. Portable Windows builds link to the release page. The [desktop installation guide](protocol/desktop/README.md#installing) covers removal, signing and settings locations.

</details>

## What you get

| To do this | Start here |
| --- | --- |
| Find a game or wake its PC | [Home and the library](#one-library-for-every-pc) |
| Stream isolated Windows apps alongside a local user | [Games and Work](#games-and-work) |
| Use a remote, handheld or touchscreen | [Navigation](#at-home-on-every-screen) · [Controllers and touch](#every-controller-touch-and-pen) |
| Set a different resolution for one PC or game | [Settings and profiles](#simple-first-every-setting-when-you-want-it) |
| Change bitrate, switch monitors or save a clip | [Control Center](#tune-it-while-you-play) |
| Improve motion, HDR or audio | [Stream health](#smooth-and-it-stays-in-the-game) · [Picture and sound](#the-picture-and-sound-your-setup-can-play) |
| Invite a friend or play outside your network | [Guests and remote play](#play-together-and-away-from-home) |

### Games and Work

On a Rubylight 8.0 or later PC provisioned for Workstation Mode (Windows Pro or Enterprise), **Games** and **Work** sit side by side and Nightjar remembers your last choice for each PC. **Work** streams isolated Windows desktop applications over dedicated mutual TLS 1.3 (`rubylight-work/1`) with multi-window surfaces, pinned keyboard and pointer input (on desktop, `Ctrl+Alt+Shift+R` always releases input locally), gated bidirectional clipboard, optional isolated audio, detach/resume across generations and instant disconnect/teardown — while someone else uses or plays at the PC.

Every device starts without Work access; grant it separately in the host's **Workstations** page ([host setup guide](https://github.com/RamazanKara/Rubylight/blob/main/docs/workstation-mode.md) · [permissions](docs/console.md#games-and-work)). Session-isolated security key (WebAuthn) forwarding stays off on the host until physical-key isolation is verified. On Windows, the ordinary **Desktop** entry still opens the session already in use on the PC.

## A closer look

### One library for every PC

![Nightjar Home with Redline ready to resume, recently played games and a Steam library](docs/assets/shots/desktop-games.webp)

*Desktop development preview with a sample library. The Work tab appears only on a PC that offers it.*

**Home** gathers games from paired PCs. Choose **Resume** to return to the running game, or open its cover to check the PC and stream settings. If the PC is asleep, choose **Wake**. Hosts with **Host Hub Sync** can share covers and per-game profiles across devices. [Library guide](docs/console.md) · [Launcher integrations](docs/FRONTENDS.md)

### At home on every screen

Use touch, a remote, a controller or a keyboard to browse across unified opaque studio surfaces with reduced-motion-aware transitions. On Android, **Interface layout** can switch between TV and handheld layouts. On iPhone Duo, Nightjar supports full-screen and half-open layouts (built with the iOS 27.1 SDK while preserving iOS 16+ support). On desktop, **Ctrl+0** resets interface scaling. The [desktop guide](protocol/desktop/README.md#using-nightjar) covers windows, keyboard shortcuts and display choices. Thanks to [@chakib-belgaid](https://github.com/chakib-belgaid) for macOS support.

### Simple first, every setting when you want it

**Settings** opens directly on **Blanket defaults** — everyday settings that apply across every PC and game unless overridden. Per-PC, per-game, ROM and network overrides plus advanced tuning stay neatly separated behind disclosures and instant search. Check [which value a stream uses](docs/settings.md#which-value-a-stream-uses) before adjusting a global setting.

### Smooth, and it stays in the game

If a game stutters, open [Stream Doctor](docs/stream-health.md) to check the network, decoder and host. Try one change at a time. [Real VRR](docs/real-vrr.md) follows the game's timing on compatible displays. [Frame Warp](docs/protocol/frame-warp.md) responds to camera turns between frames.

[Performance measurements](docs/measurements.md) · [Android engine comparison](docs/PARITY-MATRIX.md#october-23-rust-engine-against-the-c-engine-on-android-b8) · [Recovery and automatic quality](docs/recovery-and-quality.md)

### The picture and sound your setup can play

Nightjar negotiates H.264, HEVC or AV1 with the PC. Compatible devices also support PyroWave, 4:4:4 colour, HDR10, HDR10+, HLG or Dolby Vision. For audio, choose stereo, surround up to 7.1.4 or passthrough to a receiver. **Couch Party Audio** lets each player balance game sound and guest voices. [Video and latency](docs/video-and-latency.md)

### Every controller, touch and pen

Open **Settings → Controller** to test a controller, change button mappings and set dead zones. On Android you can edit the on-screen gamepad, add touch zones for aiming, use a touchpad or send pen input. Available controls depend on both the device and host. [Controls guide](docs/controls.md)

### Tune it while you play

The [Control Center](docs/controls.md#the-control-center) keeps common actions under **Quick**, **Picture**, **Audio** and **Controls & PC** on Android and desktop. Supporting hosts let you adjust bitrate during play, switch screens, save a clip or move a running game to another device with **Continue here**. [Watch the client tour](docs/assets/readme/nightjar-tour.mp4)

### Play together, and away from home

Choose **Join** to request a place in a running game, or **Guests** to invite a friend where the host permits it. Before travelling, [test remote access](docs/remote-setup.md) and [set up a wake relay](docs/remote-setup.md#wake-the-pc-from-away) if the PC sleeps.

### Private by design

Nightjar streams directly between your device and PC. Check the [sharing guide](docs/sharing.md) before granting clipboard, file or USB access. The [feature overview](docs/features.md) lists which options depend on the host.

## Host compatibility

Nightjar supports discovery, PIN pairing, Wake-on-LAN, app lists, video, audio, input, recovery and diagnostics through the Moonlight protocol. Features depend on what the PC advertises, the device can handle and the host permits. [Apollo](https://github.com/ClassicOldSong/Apollo) and [Vibepollo](https://github.com/Nonary/Vibepollo) are also supported.

| Host capability | Provided by | What Nightjar adds |
| --- | --- | --- |
| Sunshine protocol extensions | Sunshine and hosts built on it | DualSense adaptive triggers and lightbar, controller motion and touchpads, native touch and pen |
| Device permissions and virtual displays | Apollo, Vibepollo, Rubylight | One-time PIN pairing, per-device permissions, a virtual display at the device's resolution, fractional refresh rates, clipboard transfer and server commands |
| Rubylight native API and stream extensions | [Rubylight](https://ramazankara.github.io/Rubylight/) 3.0 and later | Home with games from every store, the Session and graphics page with Radeon settings, QR pairing, clipboard sync, files, shared folders and USB forwarding, co-op sessions, HDR10+, HLG and Dolby Vision, 7.1.4 and audio passthrough, bitrate and frame-rate changes during a stream, host hardware readings |
| Rubylight 6.5 extensions | Rubylight 6.5 and later | Frame Warp 2, Quick Suspend, Instant Replay (Stream DVR), the launch curtain, the PC's side of the Stream Doctor, waking the PC from away through a wake relay, the PC's video encoder load |
| Rubylight 7.0 / 7.0.1 extensions | Rubylight 7.0 and later | Couch Party Audio (`0x554C`), Host Hub Sync (per-game profiles, ETag covers, override summaries), local cursor position sync (`0x5542`), Frame Warp 2 3D rotational projection and crosshair lock, per-game PC speaker routing (`play_audio_on_pc`), live monitor switching (`Ctrl+Alt+Shift+F1`–`F12`), one-tap host updates |
| Rubylight 8.0 extensions | Rubylight 8.0 and later | Workstation Mode (isolated Windows apps over `rubylight-work/1` mutual TLS 1.3 on Windows Pro/Enterprise, per-device Work permissions, detach/resume, instant disconnect, and `/work/` browser access) |

The **Error correction** setting and host-side automatic bitrate also work with Sunshine-based PCs that support them, PyroWave works with any host that offers it, and Dolby passthrough on Android also comes from other PCs that offer it. When a PC's host lacks a feature, Nightjar hides it or names the host setting or permission it requires. [Host feature support](docs/PARITY-MATRIX.md) lists every capability and the hosts known to provide it.

## Requirements

| Platform | Requirement |
| --- | --- |
| Android, Android TV, Fire TV | Android 7.1 or newer. PyroWave needs 64-bit Android 10 or newer with Vulkan 1.1. Vulkan requests uncompressed front buffers where the driver supports `VK_EXT_image_compression_control_swapchain`. Audio passthrough needs Android 10 or newer. 7.1.4 needs Android 12L or newer and a 12-channel output. |
| macOS | macOS 13 or later, on Apple Silicon or Intel. PyroWave defaults to CPU decoding; an optional native Metal GPU decoder is available via `--pyrowave-metal` builds on Apple Silicon ([PyroWave decode](docs/pyrowave-decode.md)). |
| iOS, iPadOS | iOS or iPadOS 16 or later, on iPhone or iPad (arm64). Built with the iOS 27.1 SDK for iPhone Duo full-screen and half-open layouts while keeping iOS 16+ support. |
| Windows | Windows 10 or 11, x86-64 or ARM64 (a native build for each). HDR needs an HDR display with HDR turned on in Windows. PyroWave GPU decoding needs Vulkan 1.3. |
| Linux | x86-64 with glibc 2.35 or newer (Ubuntu 22.04, Debian 12, Fedora 36 or later). Choose aarch64 packages for ARM handhelds and boards. Hardware decoding through VA-API (including the native VA-API decoder for 8-bit H.264/HEVC), Vulkan video, V4L2 M2M or NVDEC. |
| Apple TV | Apple TV 4K with tvOS 17 or later. |
| LG TV | webOS 5 or later. |
| PC | A Moonlight-compatible host. The host's own requirements apply. |

Use the built-in decoder benchmark to measure your own device. Community-submitted results live in [device results](docs/devices.md#devices).

## Documentation

The [documentation index](docs/index.md) lists every guide and reference.

| Topic | Pages |
| --- | --- |
| Setup | [Quick start](docs/quick-start.md), [pairing and permissions](docs/pairing.md), [play away from home](docs/remote-setup.md) |
| Daily use | [Home and the session menu](docs/console.md), [the Control Center](docs/controls.md#the-control-center), [controls](docs/controls.md), [clipboard, files and USB devices](docs/sharing.md) |
| Tuning | [Video and latency](docs/video-and-latency.md), [recovery and automatic quality](docs/recovery-and-quality.md), [settings reference](docs/settings.md) |
| Problems | [Troubleshooting](docs/TROUBLESHOOTING.md), [stream health](docs/stream-health.md), [FAQ](docs/faq.md) |
| Desktop | [Nightjar for macOS, Windows and Linux](protocol/desktop/README.md), [Android and desktop compared](docs/CLIENT-PARITY.md) |

## What players are saying

<details>
<summary>Read feedback from players</summary>

- *“The inclusion of support for high polling mice and keyboard, the smoothness of the VRR, the reduced latency overall; I'm absolutely floored by how good it's turned out!”* — **/u/flyingk**
- *“Nightjar is currently my favourite Android client. I really love its modern, clean UI. It feels great to use!”* — **daniel7277**
- *“The integrated library, session controls, and host-aware options make it feel like a complete console experience.”* — **tylerlane**
- *“thank you for creating such a beautiful, clean Android client.”* — **rishisinghawadhiya**
- *“I really like your modern on-screen controller design.”* — **magicwand9099**
- *“the vrr works wonders”* — **u/Potential_Sorbet1809**
- *“Played for about 30 minutes, worked great, no issues.”* — **elkinjosetm**
- *“I believe Nightjar is currently the superior client for Android.”* — **jun182**
- *“It looks absolutely beautiful”* — **daniel7277**
- *“feels absolutely amazing! It's so satisfying.”* — **daniel7277**
- *“I love nightjar”* — **ASE236-lang**
- *“the telemetry/export tools make this kind of investigation much easier.”* — **VirtualGIT20**
- *“its working perfectly right now.”* — **leonardo7999-byte**
- *“I have been using nightjar and reporting issues to the developer! It has been great!”* — **u/ssjucrono**
- *“much more plug and play and easier to understand.”* — **u/wolf0x**

</details>

## Building from source

The [macOS guide](protocol/desktop/README.md#macos) covers installing the release download, running the Rust client and packaging Nightjar.app yourself.

The Android app builds with Gradle and JDK 21. Its native code needs the Android NDK and Rust. The streaming engine and the desktop client are a Cargo workspace under [`protocol/`](protocol), shared by both apps.

- [Building Nightjar](docs/building.md): toolchains, tests, signing, the release workflow and the documentation checks.
- [Building the desktop client](protocol/desktop/README.md#building): Windows and Linux builds and packaging.

## Contributing

Report bugs and request features in the [issue tracker](https://github.com/RamazanKara/nightjar/issues/new/choose). [Device results](docs/devices.md) explains how to submit your device's benchmark, and [translations](docs/TRANSLATIONS.md#help-translate) explains how to correct or add a language. Nightjar ships in 15 languages on Android, Windows, Linux and macOS.

## Privacy

Video, audio, input, clipboard contents and files travel only between your device and your PC. Nightjar contacts GitHub to check for updates (the Google Play build updates through Play instead) and Moonlight's STUN server (`stun.moonlight-stream.org`) to learn the network's public address, so it can tell whether the PC is reachable from outside. On Android it also uses Moonlight's connection-test server (`android.conntest.moonlight-stream.org`) to diagnose connection failures. Problem reports stay on the device until you share them. The [privacy policy](docs/PRIVACY.md) has the details.

## License and credits

Nightjar is licensed under the [GNU General Public License v3.0](LICENSE.txt). Everyone who helped, with their GitHub names, is in [CONTRIBUTORS.md](CONTRIBUTORS.md).

**Pull request contributors** — thank you to everyone whose pull requests have been merged into Nightjar:
- **Wan Arif** ([@zerofltexx](https://github.com/zerofltexx)) for Apple TV (tvOS) support ([Rubylight#284](https://github.com/RamazanKara/Rubylight/pull/284)), **Cliwen21** ([@cliwen21](https://github.com/cliwen21)) for iPhone Duo screens and fold-aware layouts ([Rubylight#295](https://github.com/RamazanKara/Rubylight/pull/295)), **Karan Misra** ([@kidoman](https://github.com/kidoman)) for Apple CI runner retries and release verification ([Rubylight#300](https://github.com/RamazanKara/Rubylight/pull/300)), and **harleybong** ([@harleybong](https://github.com/harleybong)) for webOS packaging, quit handling, build optimization, defaults, polling, and cover-blur memory improvements ([#388](https://github.com/RamazanKara/nightjar/pull/388)–[#393](https://github.com/RamazanKara/nightjar/pull/393)).
- Also thank you to [@umbertomarotta](https://github.com/umbertomarotta), [@chakib-belgaid](https://github.com/chakib-belgaid), [@griff12](https://github.com/griff12), [@justin-delano](https://github.com/justin-delano), [@madesho](https://github.com/madesho), [@kobimx](https://github.com/kobimx), [@fpanizza1](https://github.com/fpanizza1), [@MarcAlmirallBertran](https://github.com/MarcAlmirallBertran), and [@Sapd](https://github.com/Sapd) for their merged pull requests.

Nightjar is a fork of [Moonlight Android](https://github.com/moonlight-stream/moonlight-android) by Cameron Gutman, Diego Waxemberg, Aaron Neyer, Andrew Hennessy and contributors, and was previously published as Butterpollo and as Rubylight Android ([rename history](docs/RENAME.md)). It incorporates work from these GPL-3.0 projects:

- [moonlight-common-c](https://github.com/moonlight-stream/moonlight-common-c), the protocol library Nightjar's Rust engine was ported from and the project Nightjar began as, and [moonlight-qt](https://github.com/moonlight-stream/moonlight-qt) by Cameron Gutman and contributors, for the desktop client's keyboard and controller tables, decoder setup, default bitrate curve, drawing straight to the display through DRM/KMS on Linux and the display's native resolution on macOS, and Moonlight's FFmpeg patch for HEVC 4:4:4 hardware decoding on Windows ([moonlight-qt-deps](https://github.com/moonlight-stream/moonlight-qt-deps))
- [Artemis Android](https://github.com/ClassicOldSong/moonlight-android) by ClassicOldSong, for Apollo extension behavior, decoder setup and the touchpad gestures (tap to click, two-finger scroll, tap-and-drag), which Umberto Marotta ported
- [Moonlight V+](https://github.com/qiin2333/moonlight-vplus) by qiin2333, for soft-keyboard, stylus handwriting isolation, Android 16.1+ keyboard capture, Nintendo Joy-Con L+R pairing, encrypted backup/SAF sync workflow, home-screen widget and embedded host WebUI concepts, decoder and controller handling, the GL renderer probe, inspiration for the Hold-Start radial quick wheel, draggable 4-style performance HUD and analog stick calibration wizard, the passive USB waveform haptics companion architecture for Razer Kishi Sensa HD and waveform-to-rumble fallback (`binding/input/haptics/`), audio-to-haptics UX inspiration, and in-stream microphone input switcher inspiration (#727), alongside [Moonlight V+ PC](https://github.com/qiin2333/moonlight-qt), for controller button hints, the desktop client's D3D11 draw pass, AI enhancement, touchpad input, Linux USB forwarding, crash dumps, update check, macOS DualSense Bluetooth HID research and the Universal macOS `.dmg` packaging flow
- [AlkaidLab/moonlight-audio-haptics](https://github.com/AlkaidLab/moonlight-audio-haptics) (Apache-2.0), as architectural inspiration for Nightjar Android's client-side audio-to-haptics scene modes and output-target routing (implemented independently in Rust/Java), and [PeaSyo](https://github.com/Geocld/PeaSyo) (AGPL-3.0), for documenting the Razer Kishi HID-PCM wire-format facts used by `KishiPcmEncoder.java` and `KishiUsbHapticsSink.java`
- [Moonlight X](https://github.com/MoreOrLessSoftware/moonlight-android/tree/mlsoft-x) by MoreOrLessSoftware, for Exynos and Tensor decoder settings and the Vulkan renderer
- [Moonlight iOS/tvOS](https://github.com/moonlight-stream/moonlight-ios) by Cameron Gutman and contributors (GPL-3.0), for the Apple TV controller selection rule
- [jvanderv42's Nightjar fork](https://github.com/jvanderv42/nightjar), for the per-controller gyroscope mapping (axes, inversion, sensitivity and the Flydigi preset) and the in-stream motion readings
- [moonlight-noir](https://github.com/derflacco/moonlight-android) by derflacco, for decoder low-latency settings and the Android CPU warm-up profiles
- Nonary's moonlight-qt fork, the reference for the desktop client's VRR pacing and D3D11VA rendering, and the source of the Windows VRR sync switch `blank` (`stream/present/{pacer,vrr}.rs` and `stream/render/pacing.rs`), the macOS refresh range (`client/protocol/desktop-media/src/mac_display.rs`, commit 19758e5e6), and SteamOS/Flatpak Gamescope WSI host-layer preference, Steam Input controller identity, Steam Performance Overlay VRR advisory detection, and opt-in BenQ GR10 dock VRR recovery (`packaging/linux/flatpak/`, `stream/steamos_vrr/`)
- [Punktfunk](https://git.unom.io/unom/punktfunk) (MIT / Apache-2.0), as an architectural reference for Nightjar's native SteamOS Decky Loader plugin (`client/decky/`)
- [Nonary/moonlight-common-c](https://github.com/Nonary/moonlight-common-c), for the DualSense waveform protocol and the controller speaker PCM format, and Nonary's moonlight-qt fork by Chase Payne at commit b72d0c2, for the DualSense speaker over Bluetooth (`client/protocol/desktop-media/src/dualsense_bt_audio.rs`), built on mrFunkill's [decky-dualsense-wired](https://github.com/mrFunkill/decky-dualsense-wired) research
- [jlobue10/moonlight-android](https://github.com/jlobue10/moonlight-android) and [jlobue10/moonlight-qt-arm](https://github.com/jlobue10/moonlight-qt-arm) by jlobue10, for Steam Controller (2026) Bluetooth LE GATT and HID-over-GATT support (`SteamControllerBleDriver.java`, `SteamControllerBleManager.java`, `sc26_hid.rs`, and `steam_controller_2026.rs`), alongside Linux `hid-steam`, SDL's `SDL_hidapi_steam_triton.c` (zlib), and `SteamController-Android` (MIT)

The desktop and iOS builds include [cros-codecs](https://github.com/chromeos/cros-codecs), [OpenH264](https://github.com/ralfbiedert/openh264-rust) and [rav1d](https://github.com/memorysafety/rav1d). Their [decoder notices](protocol/desktop/assets/NOTICE-DECODERS.txt) ship with each build, alongside the license for [libde265](https://github.com/strukturag/libde265).

The bundled third-party components (PyroWave, Granite, volk, KosmicKrisp from Mesa, the Khronos Vulkan loader, SPIRV-Tools, SPIRV-Headers, libadrenotools, AMD FSR 1, Qualcomm SGSR 1, SDL, FFmpeg, the Figtree font and others) keep their own licenses. [License and credits](docs/index.md#license-and-credits) names each contribution and the notices to retain when redistributing.

<sub>Thank you to everyone who opened pull requests, reported bugs, requested features and tested builds; you are all in [CONTRIBUTORS.md](CONTRIBUTORS.md).</sub>
