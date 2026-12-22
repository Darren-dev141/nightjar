# Nightjar for Decky Loader

Nightjar in the Quick Access menu of a Steam Deck or another SteamOS handheld, through [Decky Loader](https://decky.xyz/).

- **Your PCs**: which are on, asleep or playing a game. Wake one that sleeps.
- **Their games** with covers. Press A to play.
- **A PC game in your Steam library**: press X on it. It gets its own entry with artwork, and Steam counts its playing time.
- **Stream settings** for this device: resolution, frame rate, bitrate and HDR.
- **While you stream**: frame rate, bitrate, latency and loss. Disconnect, or quit the game on the PC.
- **Nightjar itself**: install and update it, as Flatpak or AppImage.

## Install

You need [Decky Loader](https://decky.xyz/). In Decky's settings, turn on **Developer mode** under **General**. Then, under **Developer**, enter this address at **Install Plugin from URL** when the [latest release](https://github.com/RamazanKara/nightjar/releases/latest) includes `nightjar-decky.zip` (8.0.1 and earlier don't). Decky shows no error if the file is missing:

```
https://github.com/RamazanKara/nightjar/releases/latest/download/nightjar-decky.zip
```

Install the same address again to update. `SHA256SUMS-<version>.txt` in the same release has the file's SHA-256.

Open the Quick Access menu (`...` button), then Decky's plug icon, then **Nightjar**. If Nightjar isn't installed yet, install it there. Open it once and pair your PC (see the [Steam Deck guide](https://github.com/RamazanKara/nightjar/blob/main/docs/steam-deck.md)); the PC then shows up in the menu.

The plugin needs Nightjar 8.0.2 or later. With an older one it offers the update.

## Good to know

- Steam brings only games it started to the front. So the plugin makes a Steam shortcut named **Nightjar (Decky)** and starts everything through it. If you rename or remove it, the next start makes a new one.
- You can rename a game's own entry. The plugin still starts it. To remove it, press X on the game again, or use Steam's own menu.
- Starting a game ends the stream that runs.
- With Nightjar's app lock on, the panel shows no PCs or games. Unlock Nightjar and use it there.

Removing the plugin in Decky leaves two things behind: its Steam entries, the **Nightjar (Decky)** shortcut and any games you added, which you can remove in Steam, and their saved IDs, `managed_shortcut.json` and `steam_games.json` in `~/homebrew/settings/Nightjar`, which you can delete.

## Permissions and network

- It runs as your normal user, not as root, and contains no programs besides its own Python and JavaScript.
- It never talks to your PCs and never reads your pairing key. It asks the installed Nightjar ([`nightjar json`](https://github.com/RamazanKara/nightjar/blob/main/docs/json-interface.md)).
- Installing the Flatpak adds two sources for your user, as the Steam Deck guide does by hand: Nightjar's own repository and Flathub, which has the runtime.
- The AppImage comes from Nightjar's GitHub releases. It goes to `~/Applications/Nightjar.AppImage`, and only when its SHA-256 matches the one GitHub lists.
- The plugin doesn't update its own files.

## Build

Requires Node.js 22.18+ or 23.6+, npm and Python 3, in a checkout of the [Nightjar repository](https://github.com/RamazanKara/nightjar):

```bash
cd decky
npm ci --ignore-scripts
npm test             # types, the backend with a stand-in Nightjar, the Steam shortcuts
npm run preview      # out/preview.html: the panel in a browser, without a Deck
npm run package      # out/nightjar-decky.zip
```

The release job builds and packs with the same steps on Node.js 22. The ZIP has fixed times and order, so the same sources and tools give the same file.

| Where | What |
| --- | --- |
| `main.py` | The methods the panel calls |
| `py_modules/nightjar_decky/` | `nightjar.py` asks Nightjar, `copies.py` finds, installs and updates it, `steam.py` keeps the shortcuts' ids. Standard library only |
| `src/` | The panel: `panel.tsx`, `games.tsx`, `stream.tsx`, `settings.tsx`. `play.ts` starts games, `steam.ts` handles Steam's shortcuts, `art.ts` makes the artwork |
| `preview/` | Stand-ins for Steam and Decky |

Architectural reference: [punktfunk/punktfunk](https://github.com/punktfunk/punktfunk) (`clients/decky`, MIT / Apache-2.0).

## License

[GPL-3.0-only](https://github.com/RamazanKara/nightjar/blob/main/LICENSE.txt). The ZIP includes it as `LICENSE`, and the licences of the packages built into `dist/index.js` as `THIRD_PARTY_LICENSES.txt`.
