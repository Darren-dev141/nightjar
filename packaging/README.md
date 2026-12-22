# Packages and stores

For the maintainer: what each package manager and store allows, what is prepared here, and what is left to submit. Nothing in this repository submits, pushes or opens anything there. What players can use today is in Rubylight's [Install commands and updates](https://github.com/RamazanKara/Rubylight/blob/main/docs/getting-started.md#install-commands-and-updates).

Rules read on 2026-12-22. Read them again on the day of submission.

## The files

Each stable release makes them from its own checksums and keeps them as the workflow artifact `packages`. By hand, with the release's checksum file:

```sh
# Nightjar, in this folder's parent
python3 scripts/gen_packages.py --version 8.0.1 --sha256sums SHA256SUMS-8.0.1.txt --out packages
# Rubylight, in its own repository
python3 rust/release/packages.py --version 8.0.3 --sha256sums SHA256SUMS --out packages
```

Rubylight needs a release whose setup knows `--installed-by` (8.0.3); for an older one the script stops. After a release signed at home, run the script by hand, as signing changes the checksums.

## What to submit where

| Where | Rules on AI and automation | State | To do |
| --- | --- | --- | --- |
| **winget** | None found on AI. [AGENTS.md](https://github.com/microsoft/winget-pkgs/blob/master/AGENTS.md) tells agents to follow the pull request template. [Policies](https://github.com/microsoft/winget-pkgs/blob/master/doc/Policies.md) | Files made and checked against the 1.28 schemas, not yet installed | On Windows: `winget validate --manifest <folder>`, `winget install --manifest <folder>`. Then a pull request to `microsoft/winget-pkgs` for each package, and Microsoft's contributor agreement |
| **Scoop** | None found on AI. Start with an issue; pull requests without one are unwelcome. [Contributing](https://github.com/ScoopInstaller/.github/blob/main/.github/CONTRIBUTING.md) | Files made and checked against Scoop's schema, not yet installed | An issue at `ScoopInstaller/Extras`, then the pull request. Their bot adds later versions |
| **Chocolatey** | None found on AI. [Moderators](https://docs.chocolatey.org/en-us/community-repository/moderation/) review the packages | Files made, scripts not yet run | On Windows: `choco pack`, `choco install nightjar --source .`, `choco uninstall nightjar`. Then `choco push` with your own account, for each release |
| **Homebrew** | Our own tap, so none apply. The main repository wants AI [disclosed and reviewed](https://docs.brew.sh/Responsible-AI-Usage), and [Gatekeeper](https://docs.brew.sh/Acceptable-Casks) must accept the app, which it doesn't without notarization | Works; every release updates it | Nothing |
| **AUR** | None found on AI. [No duplicates](https://wiki.archlinux.org/title/AUR_submission_guidelines), and check what you upload | [`nightjar-desktop-bin`](https://aur.archlinux.org/packages/nightjar-desktop-bin) belongs to a volunteer; 7.9.6 on 2026-12-22 | Flag it out of date there, or offer the maintainer help. Do not upload our own recipe |
| **nixpkgs** | Allowed if a person understands and checks it, with an `Assisted-by:` line (tool and model) in the commit and **no AI-written text in the pull request**. [Policy](https://github.com/NixOS/nixpkgs/blob/master/CONTRIBUTING.md#automationai-policy) | `package.nix` made, **never evaluated**. It uses the release's binaries; reviewers may ask for a build from source | On a PC with Nix: build it, start it, stream. Then the pull request in your own words |
| **Obtainium** | Needs no listing. The [directory](https://github.com/ImranR98/apps.obtainium.imranr.dev/blob/main/APP_CRITERIA.md) takes projects older than 8 months, so ours from June 2027 | `obtainium/link.txt` adds the app with the right APK chosen | Try the link on a phone, then put it on the download page |
| **Debian, Ubuntu** | Debian [leaves AI to the contributor's responsibility](https://www.debian.org/vote/2026/vote_002) since August 2026 | `.deb` on the release page. The archive itself builds from source with its own libraries and needs a sponsor | To decide: a repository of our own on GitHub Pages would bring updates by `apt`, but needs another signing key |

## No files, on purpose

| Where | Why | Facts |
| --- | --- | --- |
| **Flathub** | Manifests must not contain AI-assisted content | [flathub/README.md](flathub/README.md) |
| **Decky store** (Steam Deck) | Its [form](https://github.com/SteamDeckHomebrew/decky-plugin-database/blob/main/.github/PULL_REQUEST_TEMPLATE/plugin_addition.md) asks you to confirm that AI did not write most of the code | The plugin's `.zip` on the release page installs without the store. Nightjar itself comes as a Flatpak |
| **Fedora COPR** | Fedora [allows disclosed AI help](https://docs.fedoraproject.org/en-US/council/policy/ai-contribution-policy/), but COPR takes only [what its rules allow to distribute](https://docs.copr.fedorainfracloud.org/user_documentation.html) | Our packages carry FFmpeg's H.264 and HEVC decoders, which are covered by patents. Ask Fedora Legal first; RPM Fusion is the usual place for such programs |
| **F-Droid** | No AI rule yet: Debian's was [proposed](https://gitlab.com/fdroid/admin/-/issues/699) on 2026-11-29 | The [inclusion policy](https://f-droid.org/docs/Inclusion_Policy/) wants everything built from source on their servers, but `libpyrowave-shared.so` is prebuilt in our repository. It wants six months of public development or proven users, and downloads of updates only after a clear yes. F-Droid signs with its own key unless the build is reproducible, so players would have to reinstall to switch |

## How a copy knows its package manager

| Copy | Known by | Updates |
| --- | --- | --- |
| winget, Chocolatey | The setup keeps `/INSTALLEDBY=` (Nightjar) or `--installed-by` (Rubylight) | Either way, the app's own update or the command: winget goes by the version Windows lists, and the Chocolatey package leaves an equal or newer version alone |
| Scoop | `install.json` and `manifest.json` beside the program | Only Scoop |
| Homebrew | Its Caskroom folder | Either way (`auto_updates`) |
| Flatpak, AUR | `/.flatpak-info`, pacman's list | Only the package manager |
| `.deb`, `.rpm` from the release page | dpkg's or rpm's database | No repository has them, so Nightjar looks for a new version and links to it |
| Android | The app that installed it | Google Play and Obtainium update what they installed; Nightjar's own check stays off |

About in Nightjar and **Settings → This PC → Updates** in Rubylight show the command.
