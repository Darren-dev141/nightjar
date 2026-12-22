# Nightjar Decky Loader Plugin

A native SteamOS Quick Access Panel plugin for [Decky Loader](https://decky.xyz/) that lets Steam Deck players manage and launch Nightjar streams without leaving Steam Gaming Mode.

## Features

- **Paired PC discovery** — Reads Nightjar's existing Flatpak config (`~/.var/app/io.github.ramazankara.nightjar/config/nightjar`) or native Linux config (`~/.config/nightjar`) without duplicating credentials or requiring a second pairing step.
- **Live reachability & running game status** — Queries paired PCs concurrently over pinned mutual-TLS HTTPS (`/serverinfo` and `/applist`, verifying each PC's pinned certificate SHA-256) with a short timeout and HTTP fallback so the Quick Access Panel never freezes.
- **Wake-on-LAN** — Sends standard 102-byte WoL magic packets using Nightjar's saved MAC addresses and subnet broadcasts for offline PCs.
- **One-tap launch & resume** — Starts Nightjar Flatpak directly into a running game (`flatpak run io.github.ramazankara.nightjar stream <host> <app>`), a PC's library (`--host <host>`), or the Nightjar launcher.
- **One-tap Flatpak update check & install** — Checks `flatpak remote-ls --updates` for `io.github.ramazankara.nightjar` and applies available updates non-interactively from the Quick Access Panel.

## Prerequisites

1. **SteamOS / Steam Deck** with [Decky Loader](https://decky.xyz/) installed.
2. **Nightjar Flatpak** (`io.github.ramazankara.nightjar`) installed and paired with at least one PC (see the [Steam Deck guide](https://github.com/RamazanKara/nightjar/blob/main/docs/steam-deck.md)).

## Install

In Decky's settings, turn on **Developer mode** under **General**. Then, under **Developer**, enter this address at **Install Plugin from URL** when the [latest release](https://github.com/RamazanKara/nightjar/releases/latest) includes `nightjar-decky.zip` (8.0.1 and earlier don't). Decky shows no error if the file is missing:

```
https://github.com/RamazanKara/nightjar/releases/latest/download/nightjar-decky.zip
```

Install the same address again to update. `SHA256SUMS-<version>.txt` in the same release has the file's SHA-256.

Open the Steam Quick Access menu (`...` button), open the Decky plug icon, and select **Nightjar**.

In Gaming Mode, the plugin creates a Steam shortcut named **Nightjar (Decky)** on first launch so the stream opens in front of Steam. It updates that shortcut with your selected PC and game each time. If you rename or remove it, the plugin creates a new shortcut on the next launch.

Removing the plugin in Decky leaves two things behind: the **Nightjar (Decky)** shortcut, which you can remove in Steam, and its saved ID in `~/homebrew/settings/Nightjar/managed_shortcut.json`, which you can delete.

## Permissions and network

- It runs as your normal user, not as root, and contains no programs besides its own Python and JavaScript.
- It talks to your paired PCs on your network. It reads Nightjar's saved PCs and its pairing key to do so, and sends neither anywhere else.
- PCs have self-signed certificates, so the plugin turns off the usual certificate authority check and instead compares each PC's certificate with the one saved when you paired it. A PC with a different certificate counts as offline. A PC that doesn't answer over HTTPS is asked over plain HTTP whether it's on, without the key.
- The update buttons run `flatpak` for Nightjar itself. The plugin doesn't update its own files.

## Build

Requires Node.js 22.18+ or 23.6+, npm and Python 3, in a checkout of the [Nightjar repository](https://github.com/RamazanKara/nightjar):

```bash
cd decky
npm ci --ignore-scripts
npm run package
```

This builds `dist/index.js` from the package versions in `package-lock.json` and writes `out/nightjar-decky.zip`. The release job runs the same steps on Node.js 22. The ZIP has fixed times and order, so the same sources and tools give the same file.

## Development & Tests

Run the TypeScript check and Python backend unit tests:

```bash
cd decky
npm run typecheck
python3 -m unittest discover -s tests -v
```

## Architecture

- `main.py` — Decky Loader async `Plugin` entrypoint (`get_status`, `get_hosts`, `wake_host`, `launch_host`, `resume_game`, `check_flatpak_update`, `apply_flatpak_update`).
- `py_modules/nightjar_decky/` — Zero-dependency Python standard-library backend (`config.py`, `host_probe.py`, `wol.py`, `flatpak.py`, `launcher.py`).
- `src/` — React + TypeScript Quick Access Panel UI built against `@decky/api` and `@decky/ui`.

Architectural reference: [punktfunk/punktfunk](https://github.com/punktfunk/punktfunk) (`clients/decky`, MIT / Apache-2.0).

## License

[GPL-3.0-only](https://github.com/RamazanKara/nightjar/blob/main/LICENSE.txt). The ZIP includes it as `LICENSE`, and the licences of the packages built into `dist/index.js` as `THIRD_PARTY_LICENSES.txt`.
