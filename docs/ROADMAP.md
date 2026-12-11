# Roadmap

What's done is in the README. These are the next steps, in priority order.

## Next

1. **Background-voice rejection (café).** The gate's biggest weakness (1.7 false openings per 10 s
   on café babble, 11/12 onsets kept at 20 dB SNR; see `docs/TESTING.md`). Candidates, all
   on-device:
   - a small **speaker-verification embedding** enrolled during Calibrate's speech step, gating on
     "is this the user" rather than "is this speech";
   - **direction / proximity cues** from mic-array devices (inter-channel coherence) where the OS
     exposes raw channels;
   - a **personalised DFN** mode (DeepFilterNet can condition on a speaker embedding).
2. **Real-hardware validation matrix.** Run `docs/MANUAL_TEST.md` on: USB condenser (48 kHz),
   laptop array (Realtek, 16/48 kHz), Bluetooth HFP headset (16 kHz), USB-C dongle (44.1 kHz), and
   with Teams, Zoom, Meet and Discord. Record results in the release notes.
3. **Code signing.** Sign `Resona.exe` and `Resona-Setup.exe` (Azure Trusted Signing or an OV certificate).
   Without it, SmartScreen warns on first run.
4. **Bundled virtual device (optional).** VB-CABLE is donationware and installed separately. A
   signed, open-source virtual audio driver (e.g. based on Microsoft's SysVAD sample) would remove
   a setup step, but needs EV signing and WHQL attestation.
5. **Managed deployment.** Releases ship a per-user `Resona-Setup.exe` and the portable `Resona.exe`.
   For IT rollouts (Intune and similar) add a per-machine MSI and a winget manifest — both want
   code signing (item 3) first.

## Later

- **AVX-512 / ARM64 builds.** tract has NEON kernels: a Windows-on-ARM build (Snapdragon X) is a
  matter of CI and testing.
- **Per-app routing.** Process-loopback capture (Windows 10 2004+) for a "clean my speakers too"
  mode (incoming call audio).
- **Auto-update** through Tauri's updater with signed manifests (the check exists; installing is
  manual today).
- **Localisation.** The UI copy is centralised; add a string table.
- **tract 0.22+** — drops the build-time `time` advisory exception; re-run the eval to confirm
  identical output.
- **Bump Tauri/`plist`** once a release moves past `quick-xml` 0.38 (RUSTSEC-2026-0194/0195), then
  enforce advisories for the desktop app too.
- **Light theme and Windows high-contrast (forced-colors) styling.**
- **macOS** (CoreAudio backend + BlackHole). The engine and host are portable; only the backend
  is Windows-specific.

## Not planned

- Cloud processing, accounts or telemetry (see `docs/PRIVACY.md`).
- APOs / Equalizer APO tricks, NVIDIA Maxine, Krisp SDK, JUCE (excluded by the project brief).
