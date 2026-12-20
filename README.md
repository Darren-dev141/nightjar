<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/wordmark-dark.png">
    <img src="docs/assets/readme/wordmark-light.png" width="276" alt="Nightjar 8.0">
  </picture>
</h1>
<a id="download"></a>
<p align="center">
  <strong>Your PC games on the screen in your hands.</strong><br>
  A free Moonlight client for phones, handhelds, tablets, TVs and computers.<br>
  No Nightjar account, ads or tracking.
</p>
<p align="center">
  <a href="https://github.com/RamazanKara/nightjar/releases/latest"><img src="docs/assets/readme/download.svg" width="204" height="44" alt="Download Nightjar"></a>
  <a href="#host-compatibility"><img src="docs/assets/readme/badges.png" width="320" height="44" alt="Moonlight client · No account · GPL-3.0"></a>
</p>
<p align="center">
  <a href="https://github.com/RamazanKara/nightjar/releases/latest"><b>Windows · macOS · Linux</b></a> &nbsp;·&nbsp;
  <a href="https://play.google.com/store/apps/details?id=com.butterpollo.client"><b>Google Play</b></a> ·
  <a href="https://github.com/RamazanKara/nightjar/releases/latest/download/nightjar.apk">Android APK</a> ·
  <a href="docs/ios.md">iOS &amp; iPadOS</a> · <a href="docs/tvos.md">tvOS</a>
</p>
<p align="center">
  <a href="#at-home-on-every-screen"><img src="docs/assets/readme/showcase.webp" width="940" alt="Nightjar Desktop and Android with Redline ready to resume and the Control Center open over a sample stream."></a><br>
  <sub>DEMO · Desktop and Android · Original artwork and a sample library</sub>
</p>
<p align="center">
  <a href="#install">Install</a> · <a href="#get-started-in-three-steps">Pair a PC</a> · <a href="#games-and-work">Games and Work</a> · <a href="#mcp-remote-computer-use">MCP Computer Use</a> · <a href="docs/index.md">Guides</a>
</p>

## Games and Work

**Workstation Mode in 8.0** gives you a separate Windows desktop while someone plays at the PC. On a host that offers it, select **Work** beside **Games** to open your workspace. Nightjar remembers the last tab for each PC and waits for you to start the session.

<p align="center">
  <img src="docs/assets/readme/desktop-home.webp" width="49%" alt="Games on Desktop with Redline running on Studio PC.">
  <img src="docs/assets/readme/desktop-work.webp" width="49%" alt="Work on Studio PC with Overview, Applications, Displays, Devices, Files, and Performance tabs, verified isolation, and App windows / Full Desktop presentation controls.">
</p>

- **Set up the host.** Use the [Rubylight 8.0 Console](https://github.com/RamazanKara/Rubylight/blob/main/docs/workstation-mode.md) on Windows Pro or Enterprise. Follow the guided checks in **Workstations**, then grant this device view or control access. Pairing alone gives no Work permissions.
- **Open your apps.** Nightjar Desktop and Android support multiple windows. Keyboard and pointer input stay pinned to Work. On desktop, **Ctrl+Alt+Shift+R** releases input locally. Clipboard, files and audio each need permission.
- **Come back later.** Detach and resume your workspace, or use **Emergency disconnect** on the PC. A scoped browser session can use the separate **`/work/`** client.

Native Work connections use mutual TLS 1.3. The host keeps session-isolated security key forwarding off until physical-key testing is complete. For the Windows desktop already in use at the PC, choose **Desktop** from Games. A scoped browser session in **`/work/`** includes its own **Diagnostics** drawer.

## MCP Remote Computer Use

**“Find Redline. I'll take it from here.”** Connect an MCP assistant to Nightjar Desktop or Rubylight Host through the standalone **`rubylight-mcp`** server — opt-in, zero-blur, and always subordinate to your hands.

<p align="center">
  <a href="docs/assets/readme/mcp-takeover.mp4"><picture>
    <source media="(prefers-reduced-motion: reduce) and (prefers-color-scheme: light)" srcset="docs/assets/readme/desktop-mcp-active-light.webp">
    <source media="(prefers-reduced-motion: reduce)" srcset="docs/assets/readme/desktop-mcp-active-dark.webp">
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/readme/mcp-takeover-light.webp">
    <img src="docs/assets/readme/mcp-takeover.webp" width="900" alt="Demo of an MCP agent searching the Games library for Redline under a teal AI AGENT ACTIVE border, opening the 5-row action feed, and immediately yielding to an amber AI AGENT PAUSED border when the human moves the pointer.">
  </picture></a><br>
  <sub><b>DEMO</b> · <a href="docs/assets/readme/mcp-takeover.mp4">Watch the takeover demo in MP4</a> · Simulated agent lease over the sample library</sub>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/desktop-mcp-active-dark.webp">
    <img src="docs/assets/readme/desktop-mcp-active-light.webp" width="49%" alt="Nightjar Desktop HUD showing the teal AI AGENT ACTIVE perimeter border, Pause, Take over, and 5 recent actions.">
  </picture>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/desktop-mcp-paused-dark.webp">
    <img src="docs/assets/readme/desktop-mcp-paused-light.webp" width="49%" alt="Nightjar Desktop HUD immediately after human pointer movement showing the amber AI AGENT PAUSED border and live 5.0s override countdown.">
  </picture>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/android-mcp-active-dark.webp">
    <img src="docs/assets/readme/android-mcp-active-light.webp" width="49%" alt="Nightjar Android WorkToolbar showing the teal AI AGENT ACTIVE border, Take over chip, and expanded 5-row action feed.">
  </picture>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/android-mcp-paused-dark.webp">
    <img src="docs/assets/readme/android-mcp-paused-light.webp" width="49%" alt="Nightjar Android WorkToolbar showing the amber AI AGENT PAUSED border and 5-row action feed with Take over hidden.">
  </picture>
</p>
<p align="center">
  <sub><b>DEMO</b> · Nightjar Desktop and Android zero-blur agent borders (teal active, amber paused)</sub>
</p>

- **Off by default, explicit approval.** Nightjar Desktop listens only when `mcp_computer_use_enabled` is on (or `--enable-mcp-bridge` is passed) and asks for **Approve session** / **Deny** before accepting input.
- **Human always wins.** Local input immediately pauses the agent (default `5000 ms` cooldown), releases held keys and buttons, and switches the zero-blur perimeter border from teal to amber. Press **`Ctrl+Alt+Esc`** to trigger the panic kill switch (reset locally only).
- **Standalone server, optional `--dev` tools.** `rubylight-mcp` stays outside Nightjar's binary dependencies. Default stdio registers 9 `computer-use` tools; **`--dev`** adds 8 diagnostic tools for isolated test runs (`dev_process`, `dev_telemetry`, `dev_logs`, `dev_config`, `dev_fault_inject`, `dev_watchdogs`, `dev_wait_for_state`, `dev_assert_frame`).

From a [Rubylight repository](https://github.com/RamazanKara/Rubylight) checkout, build and stage `rubylight-mcp` with `python3 tools/mcp.py build` first, then launch via `tools/mcp.py` (or run `python3 tools/mcp.py print-config` to emit an absolute staged binary path for MCP clients outside the checkout):

```json
{
  "mcpServers": {
    "rubylight": {
      "command": "python3",
      "args": ["tools/mcp.py", "run", "--target", "auto"]
    }
  }
}
```

[MCP Computer Use guide](https://github.com/RamazanKara/Rubylight/blob/main/docs/mcp-computer-use.md) · [`.mcp.json`](https://github.com/RamazanKara/Rubylight/blob/main/.mcp.json)

## Get started in three steps

1. **Prepare the PC.** Nightjar works with Sunshine, Apollo, Vibepollo, Rubylight, NVIDIA GameStream and other [Moonlight-compatible hosts](#host-compatibility). If you need a host, try [Rubylight](https://github.com/RamazanKara/Rubylight) for Windows or [Sunshine](https://github.com/LizardByte/Sunshine).
2. **Pair on the same network.** [Install Nightjar](#install), select the PC and enter Nightjar's PIN in the host's pairing page. If the PC is missing, choose **Add PC** and enter its local address. With Rubylight you can also scan a QR code on Android or paste a pairing link on desktop.
3. **Start a game.** Pick a title or **Desktop** if the host offers it. Open the **Control Center** with **Back** on Android or **Ctrl+Alt+Shift+Tab** on Windows and Linux. By default, **Disconnect** leaves the game running. **Quit game** closes it on the PC.

[Quick start](docs/quick-start.md) · [Pairing and permissions](docs/pairing.md) · [Common tasks](#what-you-get) · [Troubleshooting](docs/TROUBLESHOOTING.md)

## What you get

The **fluid studio interface in 8.0** adapts to a thumb, a remote or a desktop pointer. It keeps Games and Work within reach, marks running games with a ruby bookmark and opens Settings on the defaults that apply everywhere.

<p align="center">
  <a href="docs/assets/readme/nightjar-tour.mp4"><picture>
    <source media="(prefers-reduced-motion: reduce)" srcset="docs/assets/readme/desktop-home.webp">
    <img src="docs/assets/readme/nightjar-tour.webp" width="900" alt="Nightjar demo tour through Games, Work, PCs, Blanket defaults, Controller Studio, Control Center and Android layouts.">
  </picture></a><br>
  <sub><b>DEMO</b> · <a href="docs/assets/readme/nightjar-tour.mp4">Watch the Nightjar tour in MP4</a> · Sample library and simulated readings</sub>
</p>

### One library for every PC

Choose **Resume** to return to a game, open its cover to check the active profile, or wake a sleeping PC from **PCs**. Hosts with **Host Hub Sync** can share covers and per-game profiles across devices.

<p align="center">
  <img src="docs/assets/readme/desktop-pcs.webp" width="49%" alt="The PCs page shows a running game, an online PC, an offline PC and a PC waiting to pair.">
  <img src="docs/assets/readme/desktop-game.webp" width="49%" alt="Game Detail for Open World with Play, stream settings and controller options.">
</p>

[Library guide](docs/console.md) · [Launcher integrations](docs/FRONTENDS.md) · [Desktop shortcuts and scaling](protocol/desktop/README.md#using-nightjar)

### At home on every screen

**Phone** · Resume a game, inspect its settings or return to a saved workspace. The Games and Work switcher appears only when the host offers both.

<p align="center">
  <img src="docs/assets/readme/phone-home.webp" width="30%" alt="Redline ready to resume on Android.">
  <img src="docs/assets/readme/phone-game.webp" width="30%" alt="Redline game detail and stream settings.">
  <img src="docs/assets/readme/phone-work.webp" width="30%" alt="A connected Work session on Android with a saved editing workspace.">
</p>

**Handheld and TV** · With a controller, move straight from the active game to a shelf of covers. On Android TV, press OK to open a title or hold it for options. Use **Interface layout** on Android to choose a layout.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/handheld-home.webp">
    <img src="docs/assets/readme/handheld-light.webp" width="49%" alt="Games and Work on an Android handheld.">
  </picture>
  <img src="docs/assets/readme/tv-home.webp" width="49%" alt="Android TV with Bright Water in focus and remote button hints.">
</p>

**Tablet and foldable** · A wider Android tablet fits more of your library beside the active game. On **iPhone Duo**, Nightjar fills the open inner display and supports half-open layouts. The iOS 27.1 SDK build keeps iOS 16 support.

<p align="center">
  <img src="docs/assets/readme/tablet-home.webp" width="820" alt="Nightjar on an Android tablet with the active game, a full Steam shelf and a PC card.">
</p>

### Simple first, every setting when you want it

**Blanket defaults** apply across PCs and games. Set resolution, frame rate, bitrate, controllers and audio once. Use **Customize for one PC or game** for exceptions, or search for advanced controls. You can also tune individual ROMs and networks. [Check which value wins](docs/settings.md#which-value-a-stream-uses)

<p align="center">
  <img src="docs/assets/readme/desktop-settings.webp" width="49%" alt="Blanket defaults for every PC and game on Desktop.">
  <img src="docs/assets/readme/desktop-controls.webp" width="49%" alt="Controller Studio with a gamepad diagram, stick response and trigger dead zone.">
</p>

### Every controller, touch and pen

Open **Settings → Controller** for **Controller Studio**. Test a pad, change its mappings and tune stick and trigger dead zones. On Android, edit the virtual gamepad, add touch zones for aiming, use a touchpad or send pen input. [Controls guide](docs/controls.md)

### Tune it while you play

The **Control Center** keeps shortcuts and picture controls over the game. With a supporting host, change bitrate, switch monitors, save a clip or use **Continue here** to move a running game to this device.

<p align="center">
  <img src="docs/assets/readme/desktop-center.webp" width="46%" alt="Desktop Control Center with mouse, overlay and bitrate controls over a demo stream.">
  <img src="docs/assets/readme/control-center.webp" width="51%" alt="Android Control Center with keyboard, shortcuts and touch mode over the sample racing scene.">
</p>

[Control Center guide](docs/controls.md#the-control-center) · [Sharing files, clipboard and USB devices](docs/sharing.md)

### Smooth, and it stays in the game

With Rubylight, **Direct Driver Push** captures the virtual display and **Display Phase Lock** can align capture with a compatible fixed-refresh screen. [Real VRR](docs/real-vrr.md) follows the game’s timing on variable-refresh displays. [Frame Warp](docs/protocol/frame-warp.md) responds to camera turns between frames.

If the picture stutters, open [Stream Doctor](docs/stream-health.md) to check the network, decoder and host. On Android, **Keep Wi-Fi awake** defaults on over Wi-Fi and syncs bidirectionally with the host's Stream Doctor to reduce wireless power-save frame batching, and the **customizable performance HUD** offers **Mini**, **Standard**, **Detailed** and **Classic** styles. [Performance measurements](docs/measurements.md) · [Android engine comparison](docs/PARITY-MATRIX.md#october-23-rust-engine-against-the-c-engine-on-android-b8) · [Automatic recovery](docs/recovery-and-quality.md)

### The picture and sound your setup can play

Nightjar negotiates H.264, HEVC or AV1 with the PC. On a fast local network, **PyroWave 4:4:4** preserves fine colour detail in text and art. Apple Silicon users can opt into [Metal GPU decoding](docs/pyrowave-decode.md) in place of the default CPU decoder.

Compatible devices support HDR10, HDR10+, HLG, Dolby Vision, surround up to 7.1.4 or passthrough to a receiver. **Couch Party Audio** lets each player balance the game and guest voices. [Video and latency](docs/video-and-latency.md)

### Play together, and away from home

Choose **Join** to request a place in a running game or **Guests** to invite a friend where the host permits it. Before travelling, [test remote access](docs/remote-setup.md) and [set up a wake relay](docs/remote-setup.md#wake-the-pc-from-away) if the PC sleeps.

### Private by design

Nightjar streams directly between your device and PC. Check the [sharing guide](docs/sharing.md) before granting clipboard, file or USB access. The [feature overview](docs/features.md) lists which options depend on the host.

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

## Host compatibility

Nightjar supports discovery, PIN pairing, Wake-on-LAN, app lists, video, audio, input, recovery and diagnostics through the Moonlight protocol. Features depend on what the PC advertises, the device can handle and the host permits. [Apollo](https://github.com/ClassicOldSong/Apollo) and [Vibepollo](https://github.com/Nonary/Vibepollo) are also supported.

| Host capability | Provided by | What Nightjar adds |
| --- | --- | --- |
| Sunshine protocol extensions | Sunshine and hosts built on it | DualSense adaptive triggers and lightbar, controller motion and touchpads, native touch and pen |
| Device permissions and virtual displays | Apollo, Vibepollo, Rubylight | One-time PIN pairing, per-device permissions, a virtual display at the device's resolution, fractional refresh rates, clipboard transfer and server commands |
| Rubylight native API and stream extensions | [Rubylight](https://ramazankara.github.io/Rubylight/) 3.0 and later | Home with games from every store, the Session and graphics page with Radeon settings, QR pairing, clipboard sync, files, shared folders and USB forwarding, co-op sessions, HDR10+, HLG and Dolby Vision, 7.1.4 and audio passthrough, bitrate and frame-rate changes during a stream, host hardware readings |
| Rubylight 6.5 extensions | Rubylight 6.5 and later | Frame Warp 2, Quick Suspend, Instant Replay (Stream DVR), the launch curtain, the PC's side of the Stream Doctor, waking the PC from away through a wake relay, the PC's video encoder load |
| Rubylight 7.0 / 7.0.1 extensions | Rubylight 7.0 and later | Couch Party Audio (`0x554C`), Host Hub Sync (per-game profiles, ETag covers, override summaries), local cursor position sync (`0x5542`), Frame Warp 2 3D rotational projection and crosshair lock, per-game PC speaker routing (`play_audio_on_pc`), live monitor switching (`Ctrl+Alt+Shift+F1`–`F12`), one-tap host updates |
| Rubylight 8.0 extensions | Rubylight 8.0 and later | Workstation Mode (isolated Windows apps over `rubylight-work/1` mutual TLS 1.3 on Windows Pro/Enterprise, per-device Work permissions, detach/resume, instant disconnect, and `/work/` browser access with Diagnostics), the `Workstation` stream preset, bidirectional `Keep Wi-Fi awake`, and opt-in MCP Remote Computer Use via the standalone `rubylight-mcp` package |

The **Error correction** setting and host-side automatic bitrate also work with Sunshine-based PCs that support them, PyroWave works with any host that offers it, and Dolby passthrough on Android also comes from other PCs that offer it. When a PC's host lacks a feature, Nightjar hides it or names the host setting or permission it requires. [Host feature support](docs/PARITY-MATRIX.md) lists every capability and the hosts known to provide it.

## Requirements

| Platform | Requirement |
| --- | --- |
| Android, Android TV, Fire TV | Android 7.1 or newer. PyroWave needs 64-bit Android 10 or newer with Vulkan 1.1. Vulkan requests uncompressed front buffers where the driver supports `VK_EXT_image_compression_control_swapchain`. Audio passthrough needs Android 10 or newer. 7.1.4 needs Android 12L or newer and a 12-channel output. |
| macOS | macOS 13 or later, on Apple Silicon or Intel. PyroWave defaults to CPU decoding. On Apple silicon, choose **GPU** in Settings to use native Metal ([PyroWave decode](docs/pyrowave-decode.md)). |
| iOS, iPadOS | iOS or iPadOS 16 or later, on iPhone or iPad (arm64). Built with the iOS 27.1 SDK for iPhone Duo full-screen and half-open layouts while keeping iOS 16+ support. |
| Windows | Windows 10 or 11, x86-64 or ARM64 (a native build for each). HDR needs an HDR display with HDR turned on in Windows. PyroWave GPU decoding needs Vulkan 1.3. |
| Linux | x86-64 with glibc 2.35 or newer (Ubuntu 22.04, Debian 12, Fedora 36 or later). Choose aarch64 packages for ARM handhelds and boards. Hardware decoding through VA-API (including the native VA-API decoder for 8-bit H.264/HEVC), Vulkan video, V4L2 M2M or NVDEC. |
| Apple TV | Apple TV 4K with tvOS 17 or later. |
| LG TV | webOS 5 or later. |
| PC | A Moonlight-compatible host. The host's own requirements apply. |

Use the built-in decoder benchmark to measure your own device. Community-submitted results live in [device results](docs/devices.md#devices).

## Documentation

Explore the [Nightjar website](https://ramazankara.github.io/nightjar/) or find a guide in the [documentation index](docs/index.md).

| Topic | Pages |
| --- | --- |
| Setup | [Quick start](docs/quick-start.md), [pairing and permissions](docs/pairing.md), [play away from home](docs/remote-setup.md) |
| Daily use | [Home and the session menu](docs/console.md), [the Control Center](docs/controls.md#the-control-center), [controls](docs/controls.md), [clipboard, files and USB devices](docs/sharing.md), [MCP Computer Use](https://github.com/RamazanKara/Rubylight/blob/main/docs/mcp-computer-use.md) |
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

Video, audio, input, clipboard contents and files travel only between your device and your PC—except that when you explicitly enable opt-in **MCP Computer Use**, connected local MCP clients receive screen captures and clipboard contents from your session and may forward them to the external AI provider you choose to use. Nightjar contacts GitHub to check for updates (the Google Play build updates through Play instead) and Moonlight's STUN server (`stun.moonlight-stream.org`) to learn the network's public address, so it can tell whether the PC is reachable from outside. On Android it also uses Moonlight's connection-test server (`android.conntest.moonlight-stream.org`) to diagnose connection failures. Problem reports stay on the device until you share them. The [privacy policy](docs/PRIVACY.md) has the details.

## License and credits

Nightjar is licensed under the [GNU General Public License v3.0](LICENSE.txt). Everyone who helped, with their GitHub names, is in [CONTRIBUTORS.md](CONTRIBUTORS.md).

**Pull request contributors** — thank you to everyone whose pull requests have been merged into Nightjar:
- **Wan Arif** ([@zerofltexx](https://github.com/zerofltexx)) for Apple TV (tvOS) support ([Rubylight#284](https://github.com/RamazanKara/Rubylight/pull/284)), **Cliwen21** ([@cliwen21](https://github.com/cliwen21)) for iPhone Duo screens and fold-aware layouts ([Rubylight#295](https://github.com/RamazanKara/Rubylight/pull/295)), **Karan Misra** ([@kidoman](https://github.com/kidoman)) for Apple CI runner retries and release verification ([Rubylight#300](https://github.com/RamazanKara/Rubylight/pull/300)), and **harleybong** ([@harleybong](https://github.com/harleybong)) for webOS packaging, quit handling, build optimization, defaults, polling, and cover-blur memory improvements ([#388](https://github.com/RamazanKara/nightjar/pull/388)–[#393](https://github.com/RamazanKara/nightjar/pull/393)).
- Thanks to [@chakib-belgaid](https://github.com/chakib-belgaid) for macOS support.
- Also thank you to [@umbertomarotta](https://github.com/umbertomarotta), [@griff12](https://github.com/griff12), [@justin-delano](https://github.com/justin-delano), [@madesho](https://github.com/madesho), [@kobimx](https://github.com/kobimx), [@fpanizza1](https://github.com/fpanizza1), [@MarcAlmirallBertran](https://github.com/MarcAlmirallBertran), and [@Sapd](https://github.com/Sapd) for their merged pull requests.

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
