# Nightjar's shared pictures and device results

Nightjar's website is part of [rubylight.de](https://rubylight.de/nightjar/) and lives in [the Rubylight repository](https://github.com/RamazanKara/Rubylight/tree/main/www), which also makes the pages that stay at the old address, https://ramazankara.github.io/nightjar/. This folder keeps what other parts of the project use:

- `assets/nightjar.svg` is the folded bird, the source of the apps' own mark and of every launcher icon. Run `python3 scripts/gen_design_tokens.py` and `python3 scripts/make_icons.py` after changing it.
- `assets/launcher.png` (192 × 192) is the launcher icon, drawn by `scripts/make_icons.py`. The Flatpak repository shows it from the old address.
- `assets/redline.webp` is original sample artwork. Tests, demos and the READMEs' pictures use it.
- `assets/Figtree-700.ttf` and `assets/Figtree-400.ttf` draw the text in those pictures. `assets/Figtree-OFL.txt` is the font's license.
- `data/device-results.json` holds the measured decoders of the table in [device results](../docs/devices.md). The [workflow](../docs/devices.md#for-maintainers) or `scripts/add-device-results.mjs` changes it.
