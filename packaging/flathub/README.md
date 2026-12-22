# Nightjar on Flathub (`io.github.ramazankara.nightjar`)

Nightjar is not on Flathub yet. Its own signed Flatpak repository on GitHub Pages keeps working and does not depend on anything here. This page is for the maintainer: what Flathub allows, the steps from pull request to verified app, updates, and what changes for people who use our repository. [SOURCE-BUILD.md](SOURCE-BUILD.md) has the build and permission facts.

Rules read on docs.flathub.org on 2026-12-22. Read them again on the day of submission: the AI policy changed twice in September 2026.

## Read this first: the AI rules

From Flathub's [generative AI policy](https://docs.flathub.org/docs/for-app-authors/requirements#generative-ai-policy):

> Flathub manifests must not contain AI-generated or AI-assisted content. Disclosure does not exempt manifests from this restriction.

> Submitters must disclose any AI-generated code, documentation, packaging, or other material they know or reasonably believe is included in the application or its Flathub packaging. The disclosure must identify the affected parts and approximate extent.

> AI tools or agents must not open or automate Flathub submission pull requests, or generate their commit messages, descriptions, review comments, or replies.

And from the [linter page](https://docs.flathub.org/docs/for-app-authors/linter#exception-policies):

> Please do not use LLMs in any way to handle exceptions PRs. The exception can be permanently denied in that case.

What follows from that:

- **There is no Flathub manifest in this repository, on purpose.** A person has to write it. SOURCE-BUILD.md was researched with AI and contains no manifest text. Flathub allows AI for research, but the line to "AI-assisted" is theirs to draw, so ask them if in doubt.
- **Do not copy** `protocol/desktop/packaging/linux/flatpak/io.github.ramazankara.nightjar.yml.in` unless you know that no AI wrote it.
- **Write the pull request, commit messages and replies yourself**, including the reasons for the permissions.
- **Do not ask an AI agent to review the pull request.** "Submitters must not request AI-agent reviews."
- **Nightjar itself has to be disclosed.** Parts of its code, documentation, translations, metainfo and the update script were written with AI. Reviewers "may reject a submission, including without further review, based on the extent or role of generated material". This is the largest risk beside Nightjar's age (below), and no packaging work removes either.

Asking first costs little: open an issue at [flathub/flathub](https://github.com/flathub/flathub/issues) or ask in their Matrix room, describe how Nightjar is developed, and ask whether a submission makes sense.

## Other rules that matter for us

| Rule | Nightjar |
| --- | --- |
| "All source available submissions must be built entirely from source code", without network | Possible, but not built yet. [What is prebuilt today](SOURCE-BUILD.md#what-is-prebuilt-today) |
| Runtimes "must be the latest version at that time of submission" | 26.08 today; our own bundle uses 25.08 |
| Permissions "must be kept to an absolute minimum", and a portal is mandatory where one fits | The most likely discussion. [Permissions](SOURCE-BUILD.md#permissions) |
| No "Low quality, automated or machine-generated or mixed translations" | Written about the English texts. Most of our other languages are machine-assisted ([Translations](../../docs/TRANSLATIONS.md)), so say so |
| "Applications that have only existed for a very short period of time will generally not be accepted" | **At risk.** The public repository dates from 7 October 2026. It has tagged releases and users, and builds on much older projects; exceptions are decided case by case |
| App ID must match the repository, verified by the repository's owner | `io.github.ramazankara.nightjar` matches `github.com/RamazanKara/nightjar` |
| Metainfo and desktop file come from the app's own repository | They pass validation. The [quality guidelines](https://docs.flathub.org/docs/for-app-authors/metainfo-guidelines/quality-guidelines), which are optional, also ask for window frames in the pictures, windows of at most 1000x700, and notes for every release |
| No source code or binaries in the submission | Only the manifest and `cargo-sources.json` |

A `flathub.json` is not needed: Flathub builds x86_64 and aarch64 by default.

## Before the submission

1. **Release** a stable version whose tag contains this folder's metainfo changes. The release scripts add its `<release>` entry with date and link to `protocol/desktop/packaging/linux/io.github.ramazankara.nightjar.metainfo.xml`; add one or two sentences about the release to it before tagging. Stores show the newest entry as the version.
2. **Check the pictures.** The screenshots point to the tag `v8.0.1`. If the interface changed, point them to a tag with new pictures. The packaged icon is still the amber bird while the app shows the ruby one; decide which it should be, then choose the two `<branding>` colors to match. They are a proposal made for the amber icon.
3. **Fork** [flathub/flathub](https://github.com/flathub/flathub/fork) with "Copy the master branch only" unticked, and create a branch from `new-pr`.
4. **Write** `io.github.ramazankara.nightjar.yml` in it by hand, with the facts in [SOURCE-BUILD.md](SOURCE-BUILD.md).
5. **Generate** `cargo-sources.json` beside it with [Flathub's generator](SOURCE-BUILD.md#cargo-crates).
6. **Build, install and lint** it on a Linux PC. This has not been done yet, so expect to fix something:

   ```sh
   flatpak install -y flathub org.flatpak.Builder
   flatpak run --command=flathub-build org.flatpak.Builder --install io.github.ramazankara.nightjar.yml
   flatpak run --command=flatpak-builder-lint org.flatpak.Builder manifest io.github.ramazankara.nightjar.yml
   flatpak run --command=flatpak-builder-lint org.flatpak.Builder repo repo
   flatpak run io.github.ramazankara.nightjar
   ```

7. **Try it:** pair a PC, stream H.264, HEVC and AV1 with hardware decoding, stream PyroWave, connect a controller, and on a Steam Deck check HDR in Game Mode.

## From pull request to verified app

1. Open the pull request yourself, against the base branch **`new-pr`**, not `master`. Title: `Add io.github.ramazankara.nightjar`. Keep their template and fill it in, with the AI disclosure and why each permission is needed.
2. Answer the reviewers in the same pull request; never close and reopen it. They start a test build with `bot, build`.
3. When it is accepted, Flathub creates `flathub/io.github.ramazankara.nightjar` and invites you. Two-factor login must be on, and the invitation has to be accepted **within one week**.
4. The first build appears one to two hours after the merge. Install it once from Flathub and stream.
5. Get verified: log in at [flathub.org](https://flathub.org/login) with the GitHub account that owns `RamazanKara/nightjar`, open **Developer Portal → Nightjar → Verification** and follow it. For an `io.github.` ID the GitHub login is the proof; no file or DNS entry is needed.
6. Update the Flatpak section of `docs/steam-deck.md` and the download page.

## Each new release

`scripts/update_flathub.py` sets the tag and commit of the Nightjar source in the manifest, writes `cargo-sources.json` again, and names files behind the other modules that changed. It takes stable tags only and never commits or pushes:

```sh
git clone https://github.com/flathub/io.github.ramazankara.nightjar
git clone --depth 1 https://github.com/flatpak/flatpak-builder-tools
uv run --no-project --with aiohttp --with tomlkit --with PyYAML \
  python scripts/update_flathub.py v8.0.3 io.github.ramazankara.nightjar \
  --cargo-generator flatpak-builder-tools/cargo/flatpak-cargo-generator.py
```

Then open a pull request in that repository, install the test build it links, and merge. Flathub publishes from its `master`. It asks for no more than reasonable intervals, so not every release needs to go there. The script can run from a workflow later. Flathub's own update bot cannot replace it: it can move the tag, but it does not write `cargo-sources.json`.

## People who use our repository today

The app ID and the `stable` branch are the same, so it is the same app to Flatpak. Settings, paired PCs and the device identity are in `~/.var/app/io.github.ramazankara.nightjar` and stay, as long as nobody chooses "delete data" while uninstalling.

- **Nobody is moved automatically.** An installed copy keeps updating from the repository it came from, and Flatpak cannot redirect an app to another repository.
- **To switch**, with Nightjar closed:

  ```sh
  flatpak uninstall --user io.github.ramazankara.nightjar
  flatpak install --user flathub io.github.ramazankara.nightjar
  flatpak remote-delete --user nightjar
  ```

  The first command must not have `--delete-data`. The last one removes our repository and is optional; its name can differ (`flatpak remotes --user`). For a system-wide install, leave out `--user`. A Steam shortcut keeps working because the app ID is the same. These steps follow Flatpak's documented behavior and should be tried once with the real Flathub build before they are published.
- **Keep our repository running** after the Flathub launch. Turning it off leaves everyone who has not switched without updates and without a message.
- **Tell people if a permission is missing** on Flathub that our own Flatpak has; [Permissions](SOURCE-BUILD.md#permissions) names the feature behind each.

## Signing the self-hosted Flatpak OSTree repository (GitHub Actions secrets)

SteamOS Discover rejects unsigned `.flatpakref` remotes. To let `.github/workflows/release.yml` sign both the GitHub Pages OSTree repository and `nightjar.flatpakref`/`.flatpakrepo`, configure two repository secrets on `RamazanKara/nightjar`:

- `FLATPAK_GPG_KEY_ID`: full key fingerprint (40 hex characters) of the dedicated signing key.
- `FLATPAK_GPG_KEY_B64`: single-line Base64 encoding of the exported private key (`gpg --export-secret-keys`).

Generate and upload a dedicated passwordless signing key in an isolated temporary keyring (leaving your personal GPG keyring untouched):

```sh
export GNUPGHOME="$(mktemp -d)"
chmod 700 "$GNUPGHOME"

gpg --batch --passphrase '' --quick-generate-key \
  "Nightjar Flatpak Release Signing <flatpak@nightjar.invalid>" rsa4096 sign never

KEY_ID="$(gpg --list-secret-keys --with-colons | awk -F: '$1 == "fpr" { print $10; exit }')"
echo "FLATPAK_GPG_KEY_ID=$KEY_ID"

# Upload both secrets directly with GitHub CLI (or copy-paste into Settings -> Secrets -> Actions):
gh secret set FLATPAK_GPG_KEY_ID -R RamazanKara/nightjar --body "$KEY_ID"
gpg --export-secret-keys "$KEY_ID" | base64 | tr -d '\n' \
  | gh secret set FLATPAK_GPG_KEY_B64 -R RamazanKara/nightjar

# Optional: back up the exported key offline before removing the temporary keyring.
rm -rf "$GNUPGHOME"
```

When either secret is unset, `.github/workflows/release.yml` emits a `::warning::` annotation and a step-summary notice so unsigned releases never slip through silently.
