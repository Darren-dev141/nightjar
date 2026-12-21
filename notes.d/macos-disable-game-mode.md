## desktop
- **Opt macOS bundle out of automatic Game Mode in fullscreen.** Nightjar's macOS bundle now declares `public.app-category.utilities` with `LSSupportsGameMode=false` and `GCSupportsGameMode=false` so entering fullscreen on Apple Silicon does not automatically trigger macOS Game Mode, which can throttle background audio and disrupt Bluetooth peripherals. (#420)
