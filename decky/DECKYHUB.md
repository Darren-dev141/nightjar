# Listing the Decky plugin (for the maintainer)

- **DeckyHub: yes.** Nothing in its rules speaks against Nightjar.
- **Official Decky store: no.** It doesn't accept plugins with any LLM-written code, and some of this plugin's commits name Claude as co-author (`git log --grep=Claude -- decky`).

Rules read on 2026-12-22. Read them again on the day you submit.

## Official Decky store: don't submit

- [Submitting Plugins](https://wiki.deckbrew.xyz/en/plugin-dev/submitting-plugins), section "AI", LLMs and so on: "No. We do not accept any plugin that uses any LLM based code [...] This will not be a debate."
- The [form for a new plugin](https://github.com/SteamDeckHomebrew/decky-plugin-database/blob/main/.github/PULL_REQUEST_TEMPLATE/plugin_addition.md) asks you to confirm: "Generative AI was NOT used to write a majority of the code I am submitting." Only you can answer that for the whole plugin, but the first rule excludes any such code, whatever the share.

People can still install the plugin without the store, through DeckyHub or Decky's **Install Plugin from URL**.

## DeckyHub: rules and where we stand

| Rule | Source | Nightjar |
| --- | --- | --- |
| Public GitHub repository, plugin ZIP attached to a release | [form](https://github.com/mazillka/deckyhub-registry/blob/main/.github/ISSUE_TEMPLATE/add_plugin.yml) | `nightjar-decky.zip`, when the release includes it (8.0.1 and earlier don't) |
| The filter picks exactly one ZIP per release | [PLUGIN_AUTHORS.md](https://github.com/mazillka/deckyhub-registry/blob/main/PLUGIN_AUTHORS.md) | Our releases have several ZIPs, so the entry needs the filter `nightjar-decky` |
| `plugin.json` with a unique `name` and a `flags` list | same | `Nightjar`; no listed plugin has that name |
| `version` in the ZIP equals the release tag | same | The release job writes Nightjar's version into it |
| `repository` in the packed `package.json` | same | `https://github.com/RamazanKara/nightjar` |
| SHA-256 digest | [author guide](https://deckyhub.com/authors.html) | GitHub adds it; `SHA256SUMS-<version>.txt` has it too |
| AI-written code | [README, "AI"](https://github.com/mazillka/deckyhub-registry#catalog-stats-and-badges) | Allowed. The listing gets an **AI** badge |
| Licence | no rule found | GPL-3.0, included in the ZIP |
| Root, network, binaries, self-update | [author guide](https://deckyhub.com/authors.html) and README | Allowed, shown as badges. The plugin has no root flag, no binaries and no updater for itself. It can install Nightjar: the Flatpak from its repository, or the AppImage with its SHA-256 checked |

The plugin neither talks to PCs nor reads the pairing key, so their scan should find no `ssl.CERT_NONE` and no secrets.

DeckyHub also sends each ZIP to VirusTotal, and may send it to MetaDefender. Both keep the file, which is public anyway.

## Before you submit

1. Publish a stable release that has `nightjar-decky.zip`. If the `decky` job failed, the release has a warning instead of the file.
2. On a Steam Deck in Game Mode, install it from this address in Decky's settings (**General**, **Developer mode**; then **Developer**, **Install Plugin from URL**), and try the panel: start and resume a game, add one to the Steam library, disconnect, and change a setting:
   `https://github.com/RamazanKara/nightjar/releases/latest/download/nightjar-decky.zip`
3. Optional: take a picture of the panel on the Deck (Steam + R1) without private PC names. DeckyHub shows the first four pictures of the repository's main README, which today are pictures of the app, not of the plugin. There is no picture of the plugin on a Deck yet; `npm run preview` draws the panel in a browser with made-up PCs and games.
4. Check the file the way DeckyHub does, in a checkout of their repository:
   `python3 scripts/check_release.py <downloaded nightjar-decky.zip> --tag v<version> --repo RamazanKara/nightjar`
   Without a file, `check_release.py RamazanKara/nightjar` reports several ZIPs. That is expected; the entry's filter solves it.

## Submit

You need a GitHub account, nothing else.

**Simple way:** open [Add a plugin](https://github.com/mazillka/deckyhub-registry/issues/new?template=add_plugin.yml).

| Field | Answer |
| --- | --- |
| Title | Add Nightjar |
| GitHub repository | `https://github.com/RamazanKara/nightjar` |
| What does it do? | Shows your PCs and their games in the Quick Access menu, wakes PCs, starts game streams in Nightjar, and adds PC games to the Steam library. Installs Nightjar if it is missing. |
| Category | Utilities |
| Anything else? | I'm the author. The repository also publishes the Nightjar app, so please use the asset filter `nightjar-decky`: the plugin is `nightjar-decky.zip`. The source is in `decky/`. AI tools helped write it. |

**Or a pull request** against their `develop` branch. Add this at the end of `apps` in `registry/apps.json`:

```json
{
  "id": "nightjar",
  "name": "Nightjar",
  "description": "Shows your PCs and their games, wakes PCs, starts game streams in Nightjar, and adds PC games to the Steam library.",
  "repo": "RamazanKara/nightjar",
  "category": "Utilities",
  "detect": {
    "type": "decky-plugin",
    "names": ["Nightjar"]
  },
  "asset": {
    "include": ["nightjar-decky", ".zip"],
    "exclude": ["source"]
  }
}
```

and this at the end of the table under "Repositories" in their README:

```
| Nightjar | Utilities | [RamazanKara/nightjar](https://github.com/RamazanKara/nightjar) |
```

A logo is optional and needs a pull request: `protocol/desktop/packaging/icons/256.png` is within their limit of 256 × 256 pixels and 64 KiB. It goes to `registry/icons/ramazankara/nightjar.png`, with `"ramazankara/nightjar"` in `registry/icons.json`. Say that it is Nightjar's own icon.

Once it is listed, close nightjar #322.

## Updates

- Nightjar's releases carry the plugin under the same version, when they include it. DeckyHub reads new releases about once an hour and then offers the update. There is nothing to submit again.
- If a release lacks the ZIP, DeckyHub's checks can report the entry. Attach the file or let the next release fix it.
- Prereleases are offered only to people who chose them in DeckyHub.
- Someone who used **Install Plugin from URL** without DeckyHub installs the same address again.
- Keep the name `Nightjar` in `plugin.json`, the folder `Nightjar` in the ZIP and the file name `nightjar-decky.zip`. DeckyHub, Decky's settings folder and the address depend on them.

## Withdraw it

Open [Remove or flag a plugin](https://github.com/mazillka/deckyhub-registry/issues/new?template=remove_plugin.yml) with the reason "I'm the author and want it removed". To stop a broken version at once, delete `nightjar-decky.zip` from that release. Neither removes the plugin from Decks that have it; people uninstall it in Decky's plugin list. The plugin's README says what stays behind then.
