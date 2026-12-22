# Nightjar release notes

Full GitHub release notes for Nightjar across Android, Android TV, Windows, Linux, SteamOS, macOS, iOS/iPadOS, Apple TV, and LG webOS.

When `release.yml` publishes a tag `vX.Y.Z`, `scripts/extract_release_notes.py` uses the matching `## New in X.Y.Z` section from this file as the GitHub release body (falling back to the 500-character Google Play changelog in `fastlane/metadata/android/en-US/changelogs/<versionCode>.txt` only when no matching section is filled in here).

- Keep pending notes in `notes.d/<topic>.md` on feature branches rather than editing this file directly.
- Structure each `## New in X.Y.Z` section into three tiers: a 1–2 sentence upgrade summary, `## What's new` / `## Fixes` (with contributor credits `Thanks to **Name** (@login, #N).` above the fold), and `<details><summary>Under the hood</summary>`.
- Use full GitHub URLs (`https://github.com/RamazanKara/Rubylight/issues/N`) whenever referencing an issue or PR in the Rubylight host repository.

## Unreleased

<!-- DRAFT for 8.1. At the release, rename this heading to "New in 8.1.0". Every bullet is one line. CHECK at the end of a line: settle it before the release. List them: grep -n '<!--' client/RELEASE_NOTES.md. No mark may be left at the release, this one included. The paragraph about the Mac, iPhone and Apple TV files is added by release.yml. -->

**Nightjar 8.1 has a new look and a red icon on every device, with your last game right on Home. Your controls stay steadier on a poor connection, and away from home it finds your PC sooner.** Coming from Moonlight, you no longer have to pair your PCs again.

Update your PC too: what is marked with **PC** needs [Rubylight 8.1](https://github.com/RamazanKara/Rubylight/releases/tag/v8.1.0). There, your game also keeps its display when the connection drops.

### What's new

- **A new look:** Home opens with the game you played last, its art fills the screen, and one button resumes or starts it. Every game has its own page. While a stream starts, you see how far it is, and if it can't start, why and what helps. It works the same with touch, a controller and a remote, in dark, light, OLED black and high contrast.
- **A clearer Control Center:** Eight sections, Quick, Picture, Audio, Clips, PC, Controller, Guests and Power, with large tiles for what one press does. It also says what is wrong with a stream and what you can do.
- **Steadier controls on a poor connection (PC):** A lost packet no longer holds up a button press or freezes the sticks until it was sent again. The next one, a few milliseconds later, brings what is missing, for mouse and keyboard too. After a short network dropout, presses also reach the game sooner.
- **Keep pressing, it still reconnects:** Buttons you press as the connection drops no longer cancel reconnecting. On our Retroid handheld, after 10 and after 30 seconds without Wi-Fi, the stream came back by itself 6 to 10 seconds after the Wi-Fi did, and the buttons worked from the first picture. To stop reconnecting, let go for a second, then press Back.
- **Streams start sooner (PC):** Nightjar and the PC now prepare more at the same time. On our Retroid handheld over Wi-Fi, with a PC with AMD graphics and everything already running, the first picture came 0.53 seconds after **Play**, instead of 0.72 with 8.0.2. The sound starts sooner by as much.
- **Back at your PC sooner away from home ([#440](https://github.com/RamazanKara/nightjar/issues/440)):** With **Play over the internet** on, on the PC and in Nightjar, it looks for the PC over the internet from the first second, no longer only after several failed tries, and the PC's row says so. Phones, tablets and TVs that only ever connect through a VPN such as Tailscale are now set up for it too ([Rubylight #336](https://github.com/RamazanKara/Rubylight/issues/336)).
- **Shortcuts from your controller ([#381](https://github.com/RamazanKara/nightjar/issues/381)):** Give a saved keyboard shortcut a combo such as Select + X. You can also choose what sits in each of the eight places of the Hold Start wheel.
- **Magnifier ([#309](https://github.com/RamazanKara/nightjar/issues/309)):** A small window over the stream shows one part of the picture larger, such as a minimap. Drag it, zoom it and resize it. On Android it works when Nightjar draws the stream on the GPU, for example with **Render through Vulkan**. LG TVs and Apple TV don't have it.
- **Washed-out colors in Elden Ring and similar HDR games (PC):** The Control Center says so and can read the picture as HDR10, with Undo. If a game offers HDR only on a real HDR display, one tap plays it there next time.
- **Sound around you, on headphones:** With **Spatial sound** under **Settings → Audio**, a game's surround sound plays around you. Your device does it where its system can: Android 12L or newer, with head tracking if the headphones offer it, Windows with Windows Sonic, Dolby Atmos or DTS, and Mac, iPhone, iPad and Apple TV. For other headphones, and on Linux, the PC's headphone surround does it. Off by default. On Android the sound arrives more than a tenth of a second later.
- **Coming from Moonlight (Windows, macOS, Linux):** Nightjar can use the PCs of the Moonlight on the same computer without pairing again. The first start offers it when it finds Moonlight, and it stays under **Add PC → From Moonlight**. In the Flatpak you choose Moonlight's file there.

### 30 fps games in Balanced and Smoothest

<!-- CHECK 30 FPS: one of the three lines below stays, without its mark; delete the others and this comment. The Retroid runs decide: 30 fps game, 60 fps stream, 60 Hz, Balanced. Counted are uneven pictures a minute, shown for longer or shorter than their turn (not late ones). With and without the repair must come from one stream: figures of different streams never stand side by side in one sentence, so 7.9.7 and 8.0.1 are named without figures. Measured on 22 December, uneven a minute and delay, one stream each: 8.0.2 113 and 36.7 ms, Android's own rule in that same stream 24 and 40.7 ms, 7.9.7 70 and 40.2 ms, 8.0.1 53 and 40.7 ms. So "than with 7.9.7" is confirmed. The sentence "That is about as late as ..." stays only in the line that ships, and only if that repair showed it on the Retroid. No figure from a replay. Say "a game that holds 30 fps". The PC's final rule: it repeats for a game that holds a half, a third or a quarter of the stream's rate over time (30 in 60; 30, 40 or 60 in 120), also with uneven distances between its pictures; a game whose rate wanders stays as in 8.0.2. The PC line comes first: its repair is in round 8. If Android's own rule wins, its line speaks of Android and the PC line of the others. If the PC's repair is taken out again, the section "Games at 30 fps in a 60 fps stream" in client/docs/video-and-latency.md goes too. -->
- **They move more evenly again (PC):** With 8.0.2, more pictures of a game that holds 30 fps stayed on screen too long or too short than with 7.9.7. The PC now repeats such a game's pictures in between and never holds a new one back<!-- CHECK 60 IN 120: only if the laptop's block shows it, then open this half sentence:, and the same goes for a 60 fps game in a 120 fps stream -->. On our Retroid handheld at 60 Hz with **Balanced**, [NN] pictures a minute are uneven with it and [NN] without. In return, such a game's pictures show about [N] ms later on average than with 8.0.2. That is about as late as with 7.9.7 and 8.0.1, and more even than with both. <!-- CHECK EMULATORS: only if the Retroid confirms it, then open this sentence: An emulator that holds 30 fps with uneven steps gains too, and shows about [4 to 6] ms later. --> **Balanced** is the default on Windows, so you get this there without changing anything. **Lowest latency** stays as it is. [How it works](https://github.com/RamazanKara/nightjar/blob/main/docs/video-and-latency.md#games-at-30-fps-in-a-60-fps-stream). <!-- CHECK 30 FPS, THE PC REPEATS (e337aee94a, in round 8): fill in the three numbers from the Retroid run; N has to hold for a 60 fps game in a 120 fps stream too, or that half sentence names its own. "That is about as late as ..." only if the run shows fewer than 53 uneven a minute at about 40 ms -->
- **They move more evenly again on Android:** With 8.0.2, more pictures of a game that holds 30 fps stayed on screen too long or too short than with 7.9.7. Nightjar now keeps such a game's rhythm itself. On our Retroid handheld at 60 Hz with **Balanced**, [24] pictures a minute are uneven with it and [113] without. In return, such a game's pictures show about [4] ms later on average than with 8.0.2. That is about as late as with 7.9.7 and 8.0.1, and more even than with both. Games at the stream's full rate stay as they are. <!-- CHECK 30 FPS, ANDROID'S OWN RULE (t3/81-android-smooth): only if it beats the PC's repeat on the Retroid by 23 December midday. The numbers are from its device run (36.7 to 40.7 ms), which also shows "That is about as late as ...". The help section then needs a sentence that Android does this itself -->
- **Still less even than with 7.9.7:** Since 8.0.2, more pictures of a game that holds 30 fps stay on screen too long or too short. On our Retroid handheld at 60 Hz with **Balanced**, it is [113] a minute. This is not repaired in 8.1. <!-- CHECK 30 FPS, NO REPAIR IN 8.1: fill in the final number -->

### Also new

- **Aim with the gyro only while you hold a button:** Choose it under **Settings → Controller → Gyro button**. A click on L3 or R3 can switch the gyro instead. With the on-screen controls on Android ([#439](https://github.com/RamazanKara/nightjar/issues/439)), a button that toggles keeps the gyro on until you tap it again, and LT and the other built-in buttons can be picked too. **Gyro acceleration** there has four curves, from Linear to Strong.
- **Your own Steam account (PC):** While the PC changes to the account you chose for this device in its console, Nightjar says so.
- **The PC follows your foldable (Android, PC, [Rubylight #275](https://github.com/RamazanKara/Rubylight/issues/275)):** With **Resolution** on **Screen size**, opening or closing the device during a stream also changes the PC's virtual display. If the PC can't follow, the statistics overlay says why.
- **See a waiting game update (PC):** A game's card and page say when its update is waiting or running, and how far it is. **Update now** asks Steam to update it without starting a stream. <!-- CHECK: the same one as in rust/RELEASE_NOTES.md: press "Update now" once for a Steam game with a real update waiting -->
- **Tips for your streams:** After a few evenings, Home can suggest one setting that does better on your device, with its numbers and Undo.
- **Find settings by the words you use:** Typing "vsync", "input lag" or "second monitor" finds the right setting. The words are English only.
- **Choose the keys of the PC keyboard (Android, iPhone, iPad, [#398](https://github.com/RamazanKara/nightjar/issues/398)):** Hide F1–F12, the number row or the arrow keys, and the other keys get larger.
- **Games outside Nightjar (off by default):** Your PCs' games in Android TV's own search and a **Continue playing** channel, the last three under Nightjar's icon, and in Spotlight on iPhone and iPad.
- **A link to a game:** **Copy link** on a game's page makes a link for a note, an NFC tag or another app. It opens the page and never starts a game by itself.
- **HDR10+ together with 4:4:4 full color (PC, [#315](https://github.com/RamazanKara/nightjar/issues/315)):** Linux and macOS now also follow the brightness of each scene in HDR10+ streams.
- **Router trouble has a name:** The Stream Doctor recognises a Wi-Fi router that keeps leaving its channel, says how long the Wi-Fi pauses, and what stops it.
- **Smoother streams on TVs that interrupt their own Wi-Fi (Android TV):** Some TVs keep listening for screen sharing and wireless speakers, and each time their Wi-Fi leaves the stream for a moment, about once a second. Nightjar notices it, stops the listening and tells you once. On a TCL TV, the pauses fell from 54 to 3 a minute, and the breaks in the sound from 54 to 2. It needs Android 13 or newer. [What it means for your TV](https://github.com/RamazanKara/nightjar/blob/main/docs/stream-health.md#a-tv-that-listens-for-other-devices).
- **Rumble for more GameSir controllers (Android, [#320](https://github.com/RamazanKara/nightjar/issues/320)):** For models Nightjar doesn't know yet, such as the Lenovo Legion G9, **Controller test** has **Try rumble**. If you felt it, the controller rumbles in streams too.

#### Windows, Linux, Mac and Steam Deck
- **Move to a new computer:** **Settings → App** saves your settings, PCs, profiles and shortcuts to one file with a password and restores them on another Windows, Linux or Mac computer. Your pairings go along if you include them.
- **Start a game from the desktop:** **Create shortcut** on a game's page puts it on the Windows desktop or in the Linux app menu.
- **Decky panel for Steam Deck ([#322](https://github.com/RamazanKara/nightjar/issues/322)):** It shows your PCs' games with covers, puts them into your Steam library, changes resolution, frame rate, bitrate and HDR, and shows live numbers while you stream.
- **Touch screens on Windows and Linux ([#398](https://github.com/RamazanKara/nightjar/issues/398)):** A tap with three fingers opens the Control Center, one with four the keyboard. Both can be changed.
- **Menus you can read from the sofa ([#442](https://github.com/RamazanKara/nightjar/issues/442)):** **Interface scale** now goes up to 400 % in full screen on a 4K screen, and 300 % on a 1440p one. Before, 250 % was the most.
- **Search from anywhere:** Ctrl+K opens the search on every page.

#### iPhone, iPad, Apple TV and Mac
- **Play on a monitor or TV (iPhone and iPad):** A connected display shows the stream full screen, at its own resolution, refresh rate and HDR. The device becomes its touchpad and keyboard.
- **DualSense triggers (iPhone, iPad, Apple TV):** Games can give them resistance, a weapon's pull and vibration.
- **VoiceOver (iPhone and iPad):** The launcher, the settings and the menu of a stream can be used with VoiceOver, Switch Control and Speak Screen.
- **Variable refresh rate on a Mac:** With an Adaptive-Sync display, a fullscreen stream shows pictures at the game's own pace. Nightjar goes back to V-Sync if the display doesn't follow.

#### LG TVs
- **10-bit SDR color:** Smoother skies and gradients without HDR, with HEVC or AV1.
- **The PC's Remote Monitor, Remote Input, Disconnect and Terminate tiles** now do what they say.

### Different after updating

These change without you choosing them.

- **Keep Wi-Fi awake is off:** 8.0 turned it on for everyone, and this update turns it off once, also if you had turned it on yourself in 8.0. Turn it on again under **Settings → Streaming → Connection** if your stream stutters because the Wi-Fi of your device goes to sleep. **Why did my stream stutter?** then offers it. With a 30 fps game it may not notice, so try it yourself there.
- **Nightjar's icon is red:** a folded bird instead of the yellow moon. It is the same app, and your PCs and settings are still there.
- **Games that hold 30 fps show about [N] ms later with Balanced (PC),** the default on Windows, and with Smoothest. In return, they move more evenly. **Lowest latency** stays as it is. <!-- CHECK 30 FPS, DELAY: only if the PC's repeats ship; N as in "30 fps games in Balanced and Smoothest" above. If 30 fps in 60 and 60 fps in 120 end with different delays, name the larger one. If the 60 in 120 half sentence is opened above, say here "Games that hold 30 fps, or 60 fps in a 120 fps stream, show ..." -->
- **Balanced on an HDMI or USB-C display (Android) waits for the next refresh:** Pictures that arrive just around a refresh show later: with a game at the stream's rate up to half a refresh on average, about 8 ms at 60 Hz and 4 ms at 120 Hz, and with a slower game up to a whole one. In return, it no longer drops several pictures a second ([#334](https://github.com/RamazanKara/nightjar/issues/334)). **Lowest latency**, the default, stays as it is.
- **Sound (Windows, Linux, Apple devices, older LG TVs) waits as long as your network needs:** Less on a steady network, up to 35 ms on Wi-Fi that delivers in bursts, and up to 55 ms on older LG TVs. About 20 seconds after the network calms down it goes back; older LG TVs take ten minutes.
- **Some statistics are counted differently, which makes nothing faster:** **Display wait** and **Host incl. send** cover the last two seconds, so a slow start no longer raises them for up to ten. On Windows, Linux and Mac, **Capture** is now the capture time of every picture. On LG TVs, the "most" value includes a picture's whole wait and can be higher than before.
- **Select and controller combos:** Only if you set such a combo, a short press of Select reaches the PC when you let go, and a long one a quarter of a second late.
- **Start + Select + LB + RB opens the Control Center** in new installations on Windows, Linux, Mac, iPhone, iPad, Apple TV and LG TVs, as on Android. If you already use Nightjar, it keeps leaving the stream until you set **Stream exit shortcut** to **Off**.
- **The on-screen keyboard (desktop)** no longer opens by itself while you play with a controller.
- **The TV's keyboard (LG TVs) opens by itself** when a text field on the PC gets the focus, unless you play with a controller or type on a USB keyboard. **Auto-open keyboard for text fields** turns it off.
- **A Mac with an Adaptive-Sync display uses Variable refresh rate** in fullscreen. Each picture waits a short moment so that it appears in the game's rhythm. Turn **Variable refresh rate** off for V-Sync.
- **Taps with three and four fingers on a touch screen (Windows, Linux)** open the Control Center and the keyboard. **Three-finger tap** and **Four-finger tap** can be set to **Off**.
- **An iPhone or iPad connected to a monitor** shows the stream there. Turn it off under **Settings → Display & image → Stream on a connected monitor**.
- **Text and pictures copied from Work stay on your clipboard** while another window is in front, so that you can paste them there. They go when you leave Work. On Windows, copied text stays out of the clipboard history and the cloud clipboard. [Details](https://github.com/RamazanKara/Rubylight/blob/main/docs/workstation-mode.md#copy-text-and-pictures).
- **Away from home, Nightjar asks public servers sooner:** That is now one second after it starts looking for a PC that offers **Play over the internet**, also when the PC is off. With that setting off, it never asks them. [What they see](https://github.com/RamazanKara/nightjar/blob/main/docs/PRIVACY.md).
- **Mobile data:** Android, iPhone and iPad, and Windows and Linux on a metered network, tell you at most once a day when a stream uses it, also with **Hide connection warnings** on.
- **iPhone, iPad and Apple TV say when a new version is out.** **Check for updates automatically** turns it off.
- **LG TVs open on Home,** as **Startup screen** says.
- **An Android TV that already showed your games on its home screen** keeps them: **Show games outside Nightjar** is on there.
- **Stream tips are on.** **Stream tips** in the settings turns them off.

### Fixes

#### All platforms
- **Work:** A window that the PC stopped comes back by itself, or Nightjar says that it can't (PC). On Android, Work now offers to resume after a Wi-Fi dropout. A copy made in another app reaches the Workstation when you go back to its window, and file transfers go on when a window opens, closes or changes its size.
- **A dropout of a little over ten seconds ended the stream with error 0x80004005:** Nightjar now reconnects, with older Rubylight versions on the PC too.
- **Guests stay out once they are removed (PC):** If the player removes you from their game while your connection is gone, Nightjar says so and no longer asks to join again by itself. If only the connection dropped, it still brings you back.
- **Fewer waits at the start:** Nightjar sends several of a stream's opening requests together. With **Jumbo frames** on, a wired network that passed the test isn't tested before every stream again.
- **The 14 translations were read against the English texts:** Wrong meanings, texts still in English and settings with two names are corrected.

<details>
<summary><b>Android & Android TV</b></summary>

- **Backups forgot choices made for one PC:** They now hold **Display on the PC**, **Adaptive quality** and the game chosen for **Startup screen**.
- **The mobile data notice never showed for most people:** It was tied to **Hide connection warnings**.
- **The bar with Test inputs covered buttons in the touch layout editor ([#439](https://github.com/RamazanKara/nightjar/issues/439)):** You can now drag it away.
- **Installed with Obtainium,** Nightjar leaves updates to it instead of asking a second time.
- **Slow TV boxes and phones with little memory:** Nightjar keeps less artwork in memory and opens Home with less work in its way.
- **Home changed to a blurred cover for a moment after a stream:** It no longer does.
- **Bluetooth LE Audio earbuds sounded worse during a stream ([#441](https://github.com/RamazanKara/nightjar/issues/441)):** Android can lower their sound just because Nightjar may use the microphone. With **Microphone forwarding** off, **Settings → Audio** now offers to give that permission back, on Android 13 or newer.
- **A TV with a wrong heat reading** no longer warns of heat in every stream.
- **Settings on a TV could open with the on-screen keyboard over the page,** which took every key of the remote until you pressed Back. It stays closed now.

</details>

<details>
<summary><b>Windows, Linux, Mac & Steam Deck</b></summary>

- **HDR on a second monitor (Windows):** Streams now start in HDR when Nightjar opens there. Before, they were refused with “Move this window to the display with HDR on”.
- **Turning HDR on or off in Windows went unnoticed:** HDR calibration now follows at once, AI enhancement and 10-bit SDR color from the next stream on.
- **Streams at 480 FPS and more (Windows)** lose fewer pictures after a network hiccup on a screen with a variable refresh rate.
- **A black or garbled picture with some Linux graphics drivers:** Before the first HEVC or AV1 stream, Nightjar checks that the driver decodes a picture correctly. If not, the next decoder takes over and Nightjar tells you.
- **The first picture on Windows waited for Nightjar's own drawing code:** It is now prepared while Nightjar connects.
- **PyroWave with HDR ran in SDR without a word:** A PC whose PyroWave has no HDR now streams HDR in HEVC. When no HDR codec fits at all, Nightjar says that the stream runs in SDR.
- **Automatic quality turned itself off** while the picture stood still, or when you changed the size on a PC with a **Max encode resolution**.
- **Two open Nightjar windows undid each other's changes** to settings, profiles, PCs, shortcuts and favorites.
- **A PC that was set up again:** Its card offers **Pair again** and keeps its settings, recent games and favorites.
- **Invites:** Opening one while you are away no longer replaces the PC's home address, and pairing the same PC by PIN at the same time now works.
- **Many games, many PCs:** After a fast scroll through a long library, the covers on screen load first. On very large networks, Nightjar lists up to 48 found PCs; those you added or paired always have their place.
- **Files with long Cyrillic or Chinese names (Linux and Mac)** now download, and the number field takes a comma as the decimal point.
- **Installed from the `.deb` or `.rpm`,** Nightjar never said that there was a new version. It does now, and **About** names the command that updates it.

</details>

<details>
<summary><b>iPhone, iPad, Apple TV & Mac</b></summary>

- **Pictures piled up in front of the display (macOS 14 or later, iPhone, iPad, Apple TV):** Now only one waits there, and a second one only while the connection is uneven or with **Balanced**.
- **A finished picture or controller input waited for the next screen refresh (iPhone, iPad, Apple TV):** Nightjar now handles it at once.
- **File transfers stopped when the screen locked itself (iPhone and iPad):** The screen should now stay on. If you lock the device yourself or switch apps, iOS still ends a longer transfer.
- **Exports, screenshots and space (iPhone and iPad):** A new export no longer replaces the last one, older screenshots stay, and Nightjar deletes its copy of a file once it is sent.
- **Mouse speed above 300 percent and the size of the on-screen controls (iPhone and iPad)** now do what the settings say. The phone also vibrates while a controller without rumble is connected.
- **Apple TV forgot the game chosen for Startup screen** when the system cleared the app's storage. It keeps it now.

</details>

<details>
<summary><b>LG TVs</b></summary>

- **Cancel now ends a pairing:** Before, the PC went on asking for the old PIN.
- **Settings that did nothing:** The buttons for the Control Center, the controller's mouse speed, **Overlay opacity**, and an overlay chosen for one PC or game now apply. Settings the TV can't use are gone.
- **Menus shrank after Reset all settings:** They keep the size made for a TV.
- **The TV's own remote reached the PC as an extra controller:** It no longer does.
- **A late first picture when the TV's player wasn't ready in time:** Nightjar asks the PC for a fresh picture at once.

</details>

### Please try again with 8.1

- **Hardware decoding on Windows fails ([#437](https://github.com/RamazanKara/nightjar/issues/437)):** The problem report now names the step that failed, with the error code and the driver's version. Please send a new one: **Settings → App → Report a problem → Save report**.

<details>
<summary>Under the hood</summary>

- **Input when packets get lost:** Every event has a number. Each packet repeats what the PC hasn't confirmed yet, and the PC applies each event once and in order.
- **Uneven connections on Apple devices:** Nightjar learns how early the display needs a picture and asks the PC to aim for that. Only when pictures still arrive unevenly does a second one wait; after 30 even seconds the reserve shrinks again. macOS 13 stays as it was.
- **60 fps on a 120 Hz Mac:** With a Rubylight PC that times pictures to the screen, they are aimed at the right refresh.
- **Sound on Windows:** Nightjar asks for a 5 ms audio period, which helps only with drivers that offer periods below 10 ms.
- **Sound after a network stall (Windows, Linux, Apple devices, LG TVs):** It fades back in instead of jumping, and the delay the stall caused goes away again.
- **Sound at low bitrates (Android):** Nightjar now uses short sound packets from 2 Mbps on instead of 5, so a lost one costs 20 ms instead of 40.
- **Linux decoders:** With **Native decoders** on, a graphics driver that hangs no longer keeps a stream from starting, and a decoder that failed isn't tried again at every reconnect.
- **First picture:** The log has a line for each stream that shows how long each step took.
- **Settings:** The pages of a PC, game or profile no longer list settings without an effect there. **Reset all settings** on desktop also turns off the mobile data bitrate cap. **Use spectator virtual display** is gone, as it never did anything in Nightjar.
- **Command line:** PCs and games are found by name in upper or lower case in every alphabet.
- **Problem reports:** A user name with an apostrophe is hidden completely.

</details>

Something doesn't work, or motion looks worse than before? Please [open an issue](https://github.com/RamazanKara/nightjar/issues/new/choose), attach Nightjar's problem report, and say which device and which **Frame pacing** you use. Thank you!

## New in 8.0.2

**Nightjar 8.0.2 makes motion smoother on Windows, gets you back into a dropped stream sooner, and wakes your PC and starts your game with one button.** On Android you can now aim by turning your device. There are many fixes for Android TV, desktop, iPhone and iPad, and LG TVs.

For the smoothest games, update your PC too: Rubylight 8.0.2 no longer holds back frames when a game's frame rate doesn't quite match the display. [More about it](https://github.com/RamazanKara/Rubylight/releases/tag/v8.0.2)

The Mac, iPhone, iPad and Apple TV versions will follow later. Until then, [Nightjar 8.0.1](https://github.com/RamazanKara/nightjar/releases/tag/v8.0.1) keeps working on Mac, iPhone and iPad.

### What's new

- **Smoother motion on Windows, for a little more delay:** New installations now start with **Balanced** as their **Frame pacing**. When the stream runs at your screen's own rate, motion should be more even, but pictures show about half a screen refresh later: about 8 ms at 60 Hz, 4 ms at 120 Hz. This applies when **Variable refresh rate** is off or your screen doesn't have it. For the quickest response, open **Settings → Display & image**, turn **Variable refresh rate** off if it is on, and set **Frame pacing** to **Lowest latency**. If you already use Nightjar, your setting stays, and Nightjar asks you once if it can't tell whether you chose it and the answer would change something. Linux, Mac and Android stay on Lowest latency; on Linux and Android you can choose Balanced yourself. On an external HDMI display connected to an Android device, it changes nothing.
- **Keys and clicks reach your PC sooner (Windows and Linux):** With V-Sync, they could wait for the next screen refresh, up to 16.7 ms at 60 Hz. On Linux, keys, clicks and mouse movements now mostly go out at once; on Wayland some still wait, more often while the mouse moves. On Windows, this helps keys with **Send system keys** off, and moves and clicks of the desktop pointer.
- **Back into the game after a dropped connection:** The first automatic reconnect starts at once, and it keeps trying while the PC is still closing the old stream. Mac, iPhone, iPad and Apple TV now also reconnect when the network itself goes away, and LG TVs now reconnect by themselves.
- **Play wakes your PC:** When the PC is asleep, the big button on Home (Android) and **Play** on a game (desktop) wake it and then start the game. So does a game you start on desktop from Steam, Playnite, ES-DE or the command line.
- **Nightjar says what is wrong:** No sound, a controller the game ignores or a picture that stands still? The first page of the Control Center names the problem (for problems only the PC can see, update Rubylight to 8.0.2). A stream that fails says what happened and, in most cases, what to do next instead of only showing a code. Each PC says whether you can play it away from home.
- **Aim by turning your device (Android):** In a Look (Mouse) or Look (Stick) touch zone, turn on gyro aiming for all play or only while you hold a custom button.

### Also new

- **Smooth over lost frames (Android and desktop, off by default):** When Wi-Fi drops frames, the last whole picture should keep moving with the game's camera for up to a quarter of a second instead of freezing. Characters hold their pose meanwhile, and edges may blur. Turn it on under **Settings → Video → More**. It needs Rubylight 8.0.2 on the PC.
- **Take your touch presets with you (Android):** Send saved presets to a paired Rubylight PC or save them to a password-protected file, and import them on another device. Your existing layouts stay as they are.
- **More devices:** LG TVs from 2018 and 2019 and the Decky plugin for Steam Deck now have their own downloads. They are listed under **New downloads** below.
- **Dolby format of your choice (Android):** With **Audio passthrough** on, pick Dolby Digital (AC3) or Dolby Digital Plus (E-AC3) for stereo or 5.1, even when your TV also offers PCM. If a stream uses Opus instead, its status line says why.
- **Two streaming hosts on one PC (Android, desktop, LG TVs):** Hosts that share an ID but use different ports keep separate pairings. Thanks to **harleybong** (@harleybong, https://github.com/RamazanKara/nightjar/pull/406).
- **HEVC without copying on a Raspberry Pi 5:** With a custom Raspberry Pi FFmpeg build, `NIGHTJAR_HEVC_DRM_PRIME=1` should show 8-bit HEVC directly on the screen when Linux runs without a desktop. Thanks to **ouryuk** (@ouryuk, https://github.com/RamazanKara/Rubylight/pull/323).
- **Keep a bitrate you changed during a stream:** Choose **Start with this bitrate from now on** under the slider in the Control Center.
- **During a call (Android):** The stream says that it paused the game's sound and your microphone. **Keep playing** turns both on again, for example when you use voice chat on the same device. A phone call always pauses them.
- **Playing with others:** Nightjar says that you are waiting to be let in, and why it didn't work out. Before you take over or quit a game on another device, it says what happens to the stream there.
- **iPhone and iPad:** Pair with the QR code on the PC's Devices page and send files to the PC. Clips, screenshots and downloads are in Nightjar's folder in the Files app.
- **Battery and heat:** The statistics show what a stream takes from the battery and how long the charge lasts (charge and heat only on iPhone and iPad). Nightjar tells you once when heat slows the device down.
- **No controller connected (Android TV and LG TVs):** The connecting screen says so and where to pair one, and Nightjar tells you when the last one disconnects.
- **`nightjar json` (desktop):** Other launchers can read your PCs, games, stream and settings.

### Fixes

#### All platforms
- **A broken picture stayed while nothing on the PC moved:** With **Keep Wi-Fi awake** on, Nightjar now asks for it again within about half a second.
- **Still pictures and the connection warning:** Rubylight 8.0.2 sends a still picture as rarely as twice a second. One lost frame of it doesn't turn the performance overlay's dot red or lower the bitrate.
- **Controllers could wait for other work:** On Android, a slow controller's rumble no longer holds up what else the PC sends. On desktop, a controller whose button you hold is read every millisecond instead of every four.
- **One late packet turned off early loss recovery for five minutes:** It no longer does, so a later loss is repaired sooner. With some older Sunshine hosts, a wrong guess even turned it off for the rest of the stream.
- **Lossless sound stayed off after a long network outage:** With lossless surround or Hi-Res sound, and with **Disconnect timeout** on the PC and **Network dropout timeout** raised, it now comes back within about half a second.
- **A saved PC lost its pairing or was not found:** A PC that Nightjar is connected to keeps its pairing when a clone of it or a second host on it refuses this device. On desktop, a PC is also found again after it got another saved PC's old address.
- **A click landed where the pointer went after it on a poor connection:** It now lands where you clicked.
- **Motion after a still screen started up to 8 ms late with variable refresh rate:** It should now start without that delay.
- **Everyday settings were hard to find:** Video codec, Adaptive bitrate and Frame pacing are on the first Settings page (Frame pacing only while variable refresh rate is not in use).
- **When a PC refuses to pair,** you see its own reason.

<details>
<summary><b>Android & Android TV</b></summary>

- **Coming back to a stream from another app closed it after 10 seconds when the PC didn't answer:** It now reconnects, or stays open with the reason and **Reconnect**.
- **The stream ended when you changed to a screen with or without HDR,** or turned on bold text in the small window. It goes on now.
- **A TV remote took a player slot:** With separate players, a remote that also calls itself a gamepad waits for a gamepad button first.
- **The phone's gyro stayed off after a controller disconnected:** With on-screen controls, it now comes back at once.
- **Steam Controller (2026) went back to moving the mouse, or stopped vibrating after half a second:** Both should be fixed, and several controllers on one puck should each get their own player.
- **Clicks landed beside the pointer with a mouse attached:** With **Mouse mode** on **Automatic**, the pointer now keeps up when you move it slowly with a finger or a controller.
- **Quit game did nothing for a game another device had left running:** It works now, and the question says when another device has the game open.
- **Settings and touch layouts for one game did not always apply:** They now hold wherever you start the game. If you chose the settings with an earlier version, open the game's page once.
- **Calls left the microphone off or let the game's sound in after a reconnect:** Sound and microphone now follow the call.
- **Workstation's picture stayed smeared or black, or the session ended for small reasons:** The picture catches up after a network hiccup, the screen stays on, and the session goes on when the theme changes, you unfold the phone or Android asks for the microphone.
- **AV1 with sound but no picture on some boxes ([#243](https://github.com/RamazanKara/nightjar/issues/243)):** After a decoder hangs, Nightjar sets it up without any low-latency option, which should bring the picture back. You can also turn them off yourself with **AV1 low-latency flags** in **Settings → Advanced**.
- **120 fps looked like 60 on TVs that report 60 Hz ([#231](https://github.com/RamazanKara/nightjar/issues/231)):** **Render through Vulkan** and PyroWave should no longer skip every other picture with **Balanced** or **Smoothest video** once you unlocked the higher frame rate.
- **Sharper colored text was called unsupported on devices with an NVIDIA decoder:** The check now uses a picture size these decoders should accept.
- **Phone performance hints were on although Settings said off:** They are now really off after a new installation. If they are on for you, they stay on.
- **HDR10+ data got through with HDR10 only:** It is now blocked with Vulkan and Frame Warp too.
- **Dead ends when adding a PC, updating or restoring a backup:** Adding a PC goes straight to pairing, invites show their result again after an interruption, a stopped update can be tried again, and a mistyped backup password can be corrected.
- **Large text, TalkBack and turning the phone:** Long choices take a second line, HDR calibration keeps its buttons on the screen, TalkBack names the sliders, and Home keeps your search.
- **Questions before playing:** The first stream no longer starts with a battery question whose button did nothing, and the mobile data warning comes once a day instead of at every start.

</details>

<details>
<summary><b>Desktop & SteamOS</b></summary>

- **Pictures missed their screen refresh although a Rubylight PC timed them (Wayland; Windows and X11 with Balanced with FPS limit or Smoothest video):** The PC now sends them earlier, so far fewer should miss it.
- **Even motion got lost on Linux:** Fractional V-Sync keeps its rhythm on Wayland after a second without a new picture, and pictures are timed to your screen again two seconds after its clock failed for a moment.
- **The launcher ignored keyboard and controller after a stream:** It responds again, and switching away lets go of held buttons, so nothing opens by accident when you return.
- **The last stream never finished closing and blocked the next one:** Nightjar now says to close and reopen the app. On Windows, a 7.1.4 sound output that stops answering no longer blocks a new stream.
- **Buttons you still held for the game stopped a reconnect:** They no longer do.
- **Friends who wanted to join were not always announced:** They are again, and the Control Center has its **Guests** page and the invite, also when the PC lets devices join without asking.
- **An HDR stream ended when the display stopped showing HDR:** It goes on in SDR, and bright parts are no longer cut off there.
- **Changes in the Control Center were lost:** Touch input, on-screen controls, audio haptics and video scaling now stay for the next stream.
- **First start did not find a PC you allowed a little later:** Nightjar keeps looking and offers **Search again**.
- **A minimized stream kept drawing:** It rests now, while sound and input go on.
- **Updates:** Starting without a network no longer puts off the check for 12 hours, and **Update now** works again after an update that did not install.
- **Controller navigation:** The D-pad gets out of text fields again, and closing a dialog returns to the row you came from.
- **Covers and the stream menu did not fit a TV:** The PC cards show the whole game cover, and the menu leaves more of the picture visible.
- **Start did nothing in Work > Overview on an idle PC:** It now sends its request. Resume, Watch, Continue here and Refresh status also work before you connect.
- **Steam Controller (2026):** It should vibrate with every host and controller type, and trackpad clicks in menus should no longer move the pointer.
- **Motion controls did nothing on the Steam Deck:** Nightjar now says when Steam has switched the motion sensor off, and what to change.
- **Nightjar opened on the wrong one of two identical monitors:** It returns to the one it was closed on.
- **Fullscreen lowered an external monitor's resolution or refresh rate (Mac):** It should stay as it is when it already shows the whole stream evenly.
- **Linux without a desktop:** **Fill (crop)** crops instead of squeezing the picture, HDR at Auto no longer stops a start, touches land where you touch, and the PC learns that your display shows HDR. A graphics driver that refuses video planes no longer makes Nightjar crash when a stream ends.
- **Native decoders (off by default):** On Linux they now decode AV1 too and no longer show wrong blocks and colors in some streams. On Windows they lose fewer pictures after a network hiccup on a VRR screen.

</details>

<details>
<summary><b>iPhone, iPad & Mac</b></summary>

- **HDR streams in AV1 looked gray:** That should be fixed on devices that decode AV1 in the chip.
- **Use device motion sensor needed a PlayStation controller first (iPhone and iPad):** It should now work with the on-screen controller and controllers without a gyro, and turn the right way however you hold the device.
- **The keyboard covered the text field (iPhone and iPad):** With a Rubylight PC, the stream should now move up to keep the field visible.
- **The search for PCs did not start again (iPhone, iPad and Apple TV):** It now should when you come back to Nightjar and right after you allow Local Network access.
- **The screen could slow down during a stream above 60 fps, and stayed fast on a still home screen (iPhone and iPad with 120 Hz):** Nightjar now asks iOS for the full rate only while you play.
- **The Work tab showed programs that can't open here (iPhone, iPad and Apple TV):** It is gone for a PC in Workstation Mode, because its programs need several windows.
- **The video decoder was allowed to run slowly to save power:** Nightjar no longer allows that.

</details>

<details>
<summary><b>LG TVs</b></summary>

- **Frozen picture when the TV's decoder stopped:** Nightjar should now say so and try to bring the picture back. On webOS 4.4 the stream ends and Nightjar offers **Reconnect**.
- **Cancel, Resume and Quit did not do what they said:** Cancelling a slow start should no longer start the game anyway, Resume should work for a game the PC doesn't list, and **Quit game when I leave** should really close it, after asking.
- **Waking a PC sent one signal and said nothing:** Nightjar now shows that it is waiting and tries again for up to 90 seconds.
- **A game played on another device started without asking:** The TV now asks whether to continue here, join or stream here too.
- **Buttons that did nothing or only said "not available":** Search again, pairing with a one-time PIN, testing the connection and joining a co-op session should work now.
- **Missing settings:** **PC display**, **Emulated controller**, **Network dropout timeout** and **Mouse speed** are now on the TV too.
- **Messages in English only, and named after keyboard keys:** They now follow your language and say **OK** and **Back**. Holding **OK** on a game or PC opens its options.
- **Full storage or a damaged pairing key:** Nightjar keeps your paired PCs when the storage is full, and offers to pair again instead of closing at every start.
- **Buttons reached the wrong app:** A controller used in another app should no longer operate Nightjar.

</details>

### New downloads

- **LG TVs from 2018 and 2019 (webOS 4):** Add `https://ramazankara.github.io/nightjar/webos44/repo.json` in the Homebrew Channel. The package from the usual address does not start on these TVs, so uninstall that one first.
- **Decky plugin for Steam Deck:** `nightjar-decky.zip`. Install it with Decky's **Install Plugin from URL**.

### Still open: please try again with 8.0.2

- **“Bad Image” error when Nightjar starts on Windows with Smart App Control ([#430](https://github.com/RamazanKara/nightjar/issues/430)):** The DLLs in the ZIP and installer are now signed, because Smart App Control can block unsigned ones. If the error is still there, please tell us the name of the blocked file.
- **Steam's sidebar and the game react to the same button in the Steam Deck's Game Mode ([#429](https://github.com/RamazanKara/nightjar/issues/429)):** Nightjar now leaves the controller to Steam while its sidebar, menu or on-screen keyboard is open. Please tell us how it goes on your Deck.

<details>
<summary>Under the hood</summary>

- **Balanced on Windows and on Linux with X11:** Each picture is shown at the refresh its time on the PC falls on, when the stream is within 2 % of the screen's rate.
- **What Balanced costs on Windows:** Where Windows shows Nightjar's window directly, as it often does in borderless fullscreen, the default, a picture shows about 8 ms later than with Lowest latency at 60 Hz, 4 ms at 120 Hz and 2.5 ms at 240 Hz. With a Rubylight PC that times its pictures to your screen, it can be 6 to 10 ms at 60 Hz. Where the desktop puts the picture together, as in a window, it is only about 1 to 2.5 ms. On a screen faster than the stream, such as 60 fps on 144 Hz, it should add almost nothing. The **Native** and **Enthusiast** presets and `--no-frame-pacing` still use Lowest latency.
- **Why Linux stays on Lowest latency:** On Wayland and with Vulkan, Lowest latency queues pictures for the screen, and Balanced no longer does. There, Balanced should show them sooner, but more of them come out uneven.
- **Linux without a desktop (KMS):** Balanced shows every picture in turn. With a PC that times pictures, every pacing but Lowest latency should now miss far fewer refreshes. Lowest latency is timed as before.
- **Balanced on Android (not the default):** With a PC that times pictures, such as Rubylight, each picture takes the next free refresh. Motion should be more even, for about one refresh more delay.
- **Smooth over lost frames:** The PC sends the camera's movement with every frame, under 0.1 Mbit/s at 60 fps. While it is on, Android upscaling and Dolby Vision give way, as with Frame Warp.
- **Frame processing:** Fewer frame and packet copies, shared decoder state and error correction work, and separate decode and presentation dependencies.
- **AV1:** The native parser reads tile sizes and skips tile data by checked offsets, rejects incomplete groups and recovers at the next sequence. iPhone, iPad and Apple TV without AV1 in the chip use a decoder made for ARM processors.
- **Still pictures:** A PC may send only two frames a second while nothing moves. Loss is now judged once 24 frames of a moving picture or five lost frames have come together.
- **Shared hosts:** Pairing is bound to the selected address, port and certificate from handshake to save.
- **Problem reports:** They say when a button, key, touch or mouse move left late or never reached the PC, never which key or where.
- **Video planes (Linux without a desktop):** When a driver refuses them, the renderer draws an 8-bit stream and a notice says so. A 10-bit or HDR stream ends with a message.

</details>

Something doesn't work, or motion looks worse than before? Please [open an issue](https://github.com/RamazanKara/nightjar/issues/new/choose), attach Nightjar's problem report, and say which device and which **Frame pacing** you use. Thank you!

## New in 8.0.1

**Nightjar 8.0.1 delivers a major upgrade for MediaTek Android TVs, fixes Desktop 5.1/7.1 surround sound downmixing, adds a unified lowest-latency release method selector with Follow PC frame timing, unlocks 256-button virtual controller presets with History & Undo, adds Apple Silicon macOS Game Mode and wakeup fixes, polishes Desktop overlays & Steam Deck controls, and includes a webOS 4.4 legacy testing build in CI!**

### What's new

- **MediaTek Android TV decoder defaults, direct full-range SDR & unified lowest-latency release method (Android):** MediaTek TV decoders now configure cleanly with Android low-latency mode and real-time priority out of the box, wait past MediaTek's initial pre-VUI output format so full-range SDR streams stay on direct output when supported, and add **MediaTek decoder tuning** (Auto, Boost, Off), a unified **Lowest-latency release method** selector (**Standard**, **Follow PC frame timing**, **Fast V-Sync**, **Immediate**) with inline eligibility notes, and **Retry decoder low-latency keys** under **Settings → Advanced → Compatibility**.
- **256 custom on-screen buttons & safer preset editing (Android, #400, #401, #402):** Touch layouts now unlock up to 256 custom buttons and support direct preset overwrite, 5-version History restore, and Undo right after deleting a preset.
- **Individual Nintendo Joy-Con (L/R) vertical mode (Desktop, [Rubylight#325](https://github.com/RamazanKara/Rubylight/issues/325)):** Single Joy-Cons now stream in upright vertical orientation with unrotated stick, shoulder, SL/SR, and gyro/accelerometer axes paired with dedicated Joy-Con (L) and (R) host profiles.
- **Remembered expanded settings & surfaced overrides (Android & Desktop, #422):** Desktop now remembers expanded "More settings" sections across restarts just like Android, and any customized or per-PC/game/profile overridden setting automatically stays visible even when a "More settings" fold is closed.
- **Host-guided on-screen keyboard panning (Android, [Rubylight#308](https://github.com/RamazanKara/Rubylight/issues/308)):** When streaming from a Rubylight 8.0.1 host, Android automatically pans to the focused text field so auto-focused inputs stay clearly above the keyboard.
- **LG webOS 4.4 legacy playback in CI testing builds (webOS, #394, #426):** Adds automatic fallback to legacy NDL v1 video (H.264 up to 1080p60) and stereo SDL audio with bundled libopus, published for now as an optional glibc 2.24 CI testing artifact (`webos44-release`) rather than a standard release asset. Thanks to **harleybong** (@harleybong, #394). Thanks to **harleybong** (@harleybong, #426).

Thanks to **Karan Misra** (@kidoman, https://github.com/RamazanKara/Rubylight/pull/304).

### Fixes

#### Android & Android TV
- **Calmer Keep Wi-Fi awake packet cadence:** Sends fewer return packets during quiet scenes to avoid recurring Wi-Fi batching behavior.
- **Adaptive audio buffering across short network gaps:** Android audio adapts to repeated short network interruptions without raising starting delay or extending gaps while the reserve refills.
- **Immediate touch delivery beside on-screen controls:** Android requests unbuffered touch dispatch beside on-screen controls and sends pointer moves before collecting timing diagnostics.
- **Cleaner Android TV PCs screen & covers:** Shows the full cover art of running apps, keeps remote button hints clear of the selected PC card, keeps covers visible with large text and update notices, and trims the default TV wallpaper raster size.
- **Clearer decoder, compositor, and color diagnostics:** Stream Doctor and recent stream logs explain exactly why vendor low-latency keys were skipped, report SDR and HDR color-aspect mismatches cleanly while ignoring unspecified values, keep measuring post-lock TV compositor judder after callback recovery, and only announce a full-range Vulkan switch after Vulkan creation succeeds.

#### Desktop & SteamOS
- **True 5.1 and 7.1 surround sound restored on Desktop & SteamOS ([Rubylight#299](https://github.com/RamazanKara/Rubylight/issues/299)):** Releases Nightjar's launcher interface-sound audio device before starting a stream connection (and keeps launcher audio closed while connecting) so SDL3 opens the playback device natively at 6 or 8 channels instead of downmixing 5.1/7.1 streams to stereo at lower volume.
- **Workstation Mode Start and Resume from idle/detached PCs (#428):** **Work → Overview** maps unstarted workstations cleanly to ready-to-start, keeps Start and Resume enabled for controllers across both Rubylight 8.0.1 and 8.0.0, hides unavailable Watch actions while detached, and cleans up stale displays/runtimes on host reset.
- **No more accidental tab switches from trigger mouse clicks (#418):** Analog LT/RT pulls no longer switch launcher tabs or hide the cursor on Steam Deck and Steam Controller mouse-trackpad layouts (tabs switch via LB/RB while LT/RT keeps 10× coarse stepping on sliders and the numeric keypad).
- **No bleed-through gamepad input behind overlays (#429):** When another window or overlay (such as Steam Big Picture / SteamOS overlay) covers Nightjar, launcher menus, Launch Curtain, Control Center, virtual keyboard, Radial Quick Wheel, and held-Guide/chord shortcuts ignore gamepad and Steam Controller HID input and clear held navigation repeats on focus loss.

#### macOS
- **No forced macOS Game Mode throttling in fullscreen (#420):** Opts the macOS app bundle out of automatic Game Mode so entering fullscreen on Apple Silicon no longer throttles background audio or disrupts Bluetooth peripherals.
- **SDL3 event-wakeup race & HDR display state updates (#420):** Applies the SDL3 event-wakeup-race and display-HDR-state patches in the bundled macOS SDL3 build so VideoToolbox frame-ready notifications wake the render loop reliably and macOS display HDR state changes propagate cleanly.

<details>
<summary>Under the hood</summary>

- **MediaTek TV Codec2 (`vendor.mtk-codec2.*`):** Auto skips inapplicable mobile `vendor.mtk.vdec.*` presets, `vdec-lowlatency`, `operating-rate=32767`, and `vendor.START.low-latency.enable` (while preserving detection-only AV1/RFI capability reporting via `vendor.mtk-codec2.low-latency-mode`). Boost try 1 drops `operating-rate=32767` while retaining `KEY_LOW_LATENCY=1` and `KEY_PRIORITY=0`. Background `DecoderBenchmark` shares the configure fallback ladder and keys cache entries by MediaTek mode and `VendorKeyHangs` quarantine.
- **Pre-VUI full-range deferral:** Defers MediaTek full-range SDR Vulkan fallback for 5 decoded frames after the initial `onOutputFormatChanged`, preserving prior mismatch evidence on aspectless confirmation formats and handling transient `CodecException` locally after output buffer release.
- **Lowest-latency release method & Follow PC frame timing:** Unifies `list_low_latency_release_mode` (`standard`, `host_timing`, `fast_vsync`, `immediate`) with inline `SettingRules` eligibility reasons, migrates pre-release `checkbox_immediate_release` / `checkbox_fast_vsync` keys, and routes `host_timing` through `HostFrameClock` / `ScheduledRelease` on fixed-refresh direct Lowest latency output (refreshing across mid-stream Vulkan or upscaler handovers).
- **Desktop launcher audio lifecycle ([Rubylight#299](https://github.com/RamazanKara/Rubylight/issues/299)):** Calls `UiFeedbackPlayer::suspend_for_stream()` inside `App::begin_attempt` before spawning `Connecting::start`, suppresses launcher audio while connecting or launching, and restores feedback cleanly on cancel or failure so SDL3 closes its 2-channel physical device before surround stream initialization.
- **macOS bundle & SDL3:** Declares `public.app-category.utilities`, `LSSupportsGameMode=false`, and `GCSupportsGameMode=false`, and patches SDL3 wakeup and HDR display notifications in `macos-deps.sh`.
- **webOS legacy NDL v1:** Probes `NDL_DirectMediaLoad` explicitly before choosing v2 vs v1, tracks stream ownership tokens in `LegacyNdl`, guards SDL audio FFI teardown, and packages a glibc 2.24 `webos44-release` variant.

</details>
