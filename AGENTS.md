# Nightjar

Host-neutral Moonlight-protocol client for Android, Desktop (Windows, Linux, macOS), iOS/iPadOS, and webOS. **`Rubylight/client/` is the sole editing source of truth** — never edit `RamazanKara/nightjar` directly (`nightjar-mirror.yml` mirrors fast-forward). Global workspace, worktree, attribution, and Tier 0–3 rules live in `AGENTS.md` at the Rubylight repository root.

## Product & architecture invariants

- Start from [docs/code-map.md](docs/code-map.md) and its narrowest test.
- Gate host extras by `HostCapabilities`, never host brand; user-facing text says Nightjar.
- Never add client workarounds for third-party host bugs (e.g. duplicate `<uniqueid>` on Vibepollo/Sunshine); fix Rubylight host bugs on the host, otherwise tell the reporter it is a host-side bug.
- Keep Android and desktop at parity: shared Rust lives under `protocol/`, shared decisions in `nightjar-policy` (`protocol/policy/`, reached via JNI on Android); touch controls are Android-only.
- Gate Linux-only desktop code with `target_os = "linux"` (`cfg(unix)` includes macOS) and Windows-only helpers with `#[cfg(target_os = "windows")]`. Any `.spv` shader change requires `protocol/desktop-media/src/metal/generate.py`.
- Declare settings in `protocol/policy/settings.toml` (`python3 scripts/generate-settings.py`, `--check` verifies; never hand-edit generated files) and check tokens with `python3 scripts/gen_design_tokens.py --check`.
- Fewer settings: prefer safe measured defaults; merge related switches and hide inapplicable ones. Migrate/clear removed, merged, or renamed keys and never reuse retired names (`SettingsKeysTest`, `SettingsRowCountTest`). Help text gives what the player gets, what it costs, and when to change it in two short sentences across both apps and all translations.
- Never change `applicationId` (`com.butterpollo.client`) or the signing key.

## Nightjar-specific commands & signing (from Rubylight root)

- **Tier 0:** `python3 tools/dev.py check --local` and `python3 tools/dev.py cargo --client -- nextest run --profile local -p <crate> --locked` (warm `sccache` default; `--incremental` only for tight single-crate iteration).
- **Android Gradle:** Single-ABI debug APKs use `-PabiFilters=arm64-v8a -PrustProfile=android-dev`; JVM tests use 3-tier workers and `-PtestShard=k/4`.
- **Release & Play Store:** See `.agents/skills/release-prep/SKILL.md` (`python3 tools/release_prep.py <version>`, `client/RELEASE_NOTES.md`, `<=500`-char Play changelog via `tools/nightjar_notes.py`, optional exact-SHA `dry_run=true` promotion on stable tag push, manual Play dispatch when `PLAY_AUTO_UPLOAD=false`).
- **Signing:** Copy `keystore.properties` from outside the repo into `client/` only for a release build, delete immediately after, never print/commit; `apksigner verify --print-certs` SHA-256 must be `312ed322c7c29d1aec4fae4a3979ebcb557af44d821d7f4746c0968548eb630b`.
