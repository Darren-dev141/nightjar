## en
- **Workstation Mode:** Stream isolated Windows apps over TLS 1.3 with multi-window surfaces, audio, gated clipboard, and instant teardown on detach or revocation.
- **Simpler Settings:** Opens on Blanket defaults for all PCs and games, with per-PC and per-game overrides clearly separated.
- **Fluid UI:** Refined Home, Games, Work, Game Detail, and PCs screens with smooth motion and reduced-motion support.

## desktop
- Multi-window SDL3 Workstation Mode with H.264, HEVC, and AV1 decode, dedicated workstation audio, gated OS clipboard, USB approval guards, and always-local `Ctrl+Alt+Shift+R` input release.
- Session-isolated security key (WebAuthn / FIDO2) client channel with explicit relying-party approval banner across Windows `webauthn.dll`, Linux `/dev/hidraw*`, and macOS HIDAPI (stays gated on host until physical-key isolation is verified).
