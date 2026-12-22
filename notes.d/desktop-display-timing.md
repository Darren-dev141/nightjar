## en
- With Variable refresh rate, motion after a still screen starts without the extra delay it could get before, up to 8 ms in a simulation.

## desktop
- With V-Sync on Windows and on Linux with X11, screens that need a longer wait lose fewer pictures again, as before 7.0.1. That costs delay: in a window at 120 fps, 57 pictures a minute are lost instead of 86 for 2 ms more, and at 60 fps 18 instead of 21 for 3 ms more. This is a replay of arrivals recorded at 60 fps.
- A Rubylight PC that times pictures to your screen now sends them early enough for the desktop to show them at their refresh: on Linux, and on Windows with Balanced with FPS limit and Smoothest video. Calculated from the same recordings with the time a Windows desktop needs, 1 to 2 of 100 pictures miss it at 60 Hz on Linux instead of 66 to 95, and they show 3.5 to 8.5 ms sooner. Without a desktop (KMS), under 1 of 100 misses it instead of 9, for about 4 ms more delay.
- On Wayland, Fractional V-Sync keeps its even cadence after a second without a new picture.
- On Linux, when the display's clock fails for a moment, pictures are timed to your screen again after 2 seconds. Until now that stopped until the display changed.
