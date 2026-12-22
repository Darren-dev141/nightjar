## en
- With Variable refresh rate, motion after a still screen starts without the extra delay it could get before, up to 8 ms in a simulation.

## desktop
- With V-Sync on Windows and on Linux with X11, displays that need a longer wait lose fewer pictures: 57 a minute instead of 86 in a replay of recorded arrivals at 120 fps in a window.
- On Linux, a Rubylight PC that times pictures to your screen now sends them early enough for the desktop to show them at their refresh. Calculated from the same recordings at 60 Hz, 1 to 2 of 100 pictures miss it instead of 66 to 95, and they show 3.5 to 8.5 ms sooner. Without a desktop (KMS), under 1 of 100 misses it instead of 9, for about 4 ms more delay.
- On Wayland, Fractional V-Sync keeps its even cadence after a second without a new picture.
- On Linux, when the display's clock fails for a moment, pictures are timed to your screen again after 2 seconds. Until now that stopped until the display changed.
