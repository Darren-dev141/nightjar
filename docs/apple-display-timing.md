# Display timing on macOS, iOS and tvOS

[Nightjar docs](index.md) › [Engineering notes](index.md#engineering-notes)

How Nightjar decides when a picture goes to an Apple display with V-Sync on. **No figure on this page was measured on a device.** They come from a model of the display, which `stream/macos_metal_present/tests.rs` also builds around the real decision code.

## One picture in front of the display

A `CAMetalLayer` queues up to three drawables. At a stream rate equal to the refresh rate no refresh is ever spare, so a picture that once waits behind another makes every later one wait too.

Nightjar counts a picture as shown once the refresh it was in time for has passed (`OneWaiting`). The refresh times come from the display link of the stream's window. Until then:

- With **Lowest latency** and **Balanced** at the display's rate, the next picture waits up to 5 ms for that refresh. If it would take longer, it gives way to the picture after it, as on Windows and X11.
- Any other present waits its turn, so that never more than one waits.
- The frame pacings that show every picture keep Metal's queue.

It does not wait for Metal's presented handler, which comes some milliseconds after the refresh. It does not use two drawables either: that queue is shorter but never drains.

The queue also hid uneven arrival. Without it, 0.5 % of the pictures at 60 Hz and 2.3 % at 120 Hz stay for the wrong number of refreshes on Wi-Fi in the model, against under 0.1 % before. On a cable it is 0.1 % at most. **Smoothest video** keeps the queue.

macOS 13 has no such display link and presents as before. So does a window that is not on screen.

**What it assumes:** a picture presented 3 ms before a refresh is on it (`PRESENT_LEAD_US`). On a device that needs longer, a second picture can wait without Nightjar knowing: with 5 ms the model gives 15.7 ms from decoded to shown at 120 Hz, not 7.4 ms.

## Aim of the phase lock

With a Rubylight PC that times pictures to the screen, they are aimed at 5.0 ms before the refresh at 120 Hz and 7.2 ms at 60 Hz (`deadline_before_refresh`), also when the display has refreshes to spare.

## Passes on iOS and tvOS

SDL runs the app once per refresh there. During a stream a decoded picture or an input of a game controller also queues a pass on the main queue, one at a time (`OnePass`). The display link's passes continue for menus and animations. Nothing is queued without a stream or in the background. A keyboard's keys still wait for the display link's next pass.

## Check on a device

Compare this build with the one before it, with the same PC, game and settings: V-Sync on, Variable refresh rate off, Lowest latency, HEVC, no upscaling. Use a game that runs faster than the stream, or the phase lock does not steer. Use a cable where possible. Take two minutes for each run and leave out the first 20 seconds.

| Device | Runs |
| --- | --- |
| Mac, macOS 14 or later | 60 on 60 Hz, 120 on 120 Hz, 60 on 120 Hz, each in full screen and in a window |
| iPhone or iPad with ProMotion | 120 fps and 60 fps |
| Apple TV or a 60 Hz iPhone | 60 fps |
| Mac on macOS 13, if there is one | 60 on 60 Hz: it must behave as before |

**Start with the measurement log on**

```sh
# Mac
NIGHTJAR_TIMING_CSV=~/Desktop/timing.csv MTL_HUD_ENABLED=1 /Applications/Nightjar.app/Contents/MacOS/nightjar
# iPhone, iPad, Apple TV (developer-signed). The file is in the app's Documents, Library/Caches on Apple TV.
xcrun devicectl device process launch --device <device> \
  --environment-variables '{"NIGHTJAR_TIMING_CSV":"timing.csv"}' <bundle id>
```

`NIGHTJAR_PRESENT_SKIP=0` turns the one-picture rule off, for a comparison within one build.

**Compare**

| Number | Where | Expected |
| --- | --- | --- |
| Decoded to present call | `present_ns` − `decoder_output_ns` in the CSV | iPhone, iPad, Apple TV: from anywhere within a refresh to under 2 ms for most pictures |
| Present call to screen | Instruments, **Metal System Trace**, display track | Never more than one picture queued behind the one on screen |
| `longest draw and present` | `nightjar: pacing:` lines in `nightjar.log`, every 10 s | A few ms. Close to a whole refresh means that Metal's queue is full and the 3 ms are too short |
| `gave way` | the same lines | Over a cable fewer than ten a minute. Hundreds mean the refresh times are wrong |
| Phase lock | `nightjar: phase report: … aim …` in the log | `aim` near 7200 at 60 Hz and 5000 at 120 Hz, never 0 |
| Delay to the screen | a 240 fps camera on the PC's screen and the device, a flash or a mouse click | After a stall about 40 ms less at 60 on 60 Hz and 20 ms less at 120 on 120 Hz (calculated), never more than before |

**Provoke a stall:** switch the Wi-Fi access point's channel, or pause the PC's network for a moment. The delay must be back within a second.

**Find the lead time:** repeat 120 on 120 Hz with `NIGHTJAR_PRESENT_LEAD_US` at 1000, 3000, 5000 and 7000. The right value is the smallest one with short draws and never two pictures queued.

**On iPhone, iPad and Apple TV also try**

- Switch to another app and back, open Control Center, lock the screen and take a call during a stream. The picture must return and no input may stay pressed.
- End the stream from the menu, and by stopping the game on the PC, ten times each.
- Open the stream menu and scroll in it while the game moves. It must stay smooth and answer touches.
- Move a stick in circles for a minute. Watch the CPU use in Xcode and the device's heat against the build before.
- Connect and remove a controller during a stream, then press a button within a second of a pause.

Send back `nightjar.log`, the CSV files and the Metal System Trace of one run each.
