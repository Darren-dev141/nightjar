# Nightjar release notes

Full GitHub release notes for Nightjar across Android, Android TV, Windows, Linux, SteamOS, macOS, iOS/iPadOS, Apple TV, and LG webOS.

When `release.yml` publishes a tag `vX.Y.Z`, `scripts/extract_release_notes.py` uses the matching `## New in X.Y.Z` section from this file as the GitHub release body (falling back to the 500-character Google Play changelog in `fastlane/metadata/android/en-US/changelogs/<versionCode>.txt` only when no matching section is filled in here).

- Keep pending notes in `notes.d/<topic>.md` on feature branches rather than editing this file directly.
- Structure each `## New in X.Y.Z` section into three tiers: a 1–2 sentence upgrade summary, `## What's new` / `## Fixes` (with contributor credits `Thanks to **Name** (@login, #N).` above the fold), and `<details><summary>Under the hood</summary>`.
- Use full GitHub URLs (`https://github.com/RamazanKara/Rubylight/issues/N`) whenever referencing an issue or PR in the Rubylight host repository.
