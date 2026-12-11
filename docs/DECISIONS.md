# Decisions

One line each: decision — reason. Newest at the bottom of each section.

## Repository & tooling

- Repo is `voice_enhancer_microphone`, product name **Resona** — the repository already existed under that name; renaming is the owner's call.
- Rust workspace with five crates + vendored `third_party/deep_filter` — the layout in the build prompt §1.
- Exact pin `tract-* = "=0.21.4"` — upstream libDF's lockfile uses it and newer 0.21.x broke libDF's `symbol_table` usage.
- Vendored libDF (`deep_filter`, MIT/Apache-2.0) from the v0.5.6 tag instead of crates.io — crates.io only has 0.2.5, which predates DFN3; only lib/tract/transforms/logging are kept.
- Dependencies built with `debug-assertions = false` in dev/test — tract's model compaction trips a debug assertion that is not a real error; our own crates keep assertions on.
- `cargo fmt` runs per crate (`-p`) — the vendored crate is kept byte-close to upstream for easy diffing.

## Models

- DFN3 weights are downloaded by `models/fetch.{sh,ps1}` with SHA-256 checks, not committed — keeps the repo small; licence of the weights is MIT/Apache per the repo, see models/README.md for the open question (#717).
- Silero VAD v6.2 (16 kHz, opset 15) is committed in a "frozen" form with its shape-only `If` nodes inlined — tract 0.21 can't run Silero's `If` nodes; the freeze script is in `models/tools/` and was verified bit-close against onnxruntime.
- Silero runs through tract, not `ort` — one inference runtime, no native DLL to ship, pure Rust cross-compiles to Windows.
- TEN VAD is not used — excluded by the build prompt.

## Real-time engine

- DeepFilterNet always runs on the inference worker thread (never inline) — tract allocates on every call, which violates the no-allocation rule on the audio thread; Auto placement checks `realtime_safe()` first.
- The worker adds one block (10 ms) of pipeline latency; late results fall back to dry × attenuation-limit gain instead of glitching — prevents dropouts when the CPU stalls.
- Default chain latency is 31.8 ms (DFN3-LL 10 ms + worker 10 ms + pre-roll 10 ms + limiter 1.8 ms) — inside the 35 ms budget; standard DFN3 (+20 ms) is offered as "Studio" with the higher latency shown in the UI.
- Parameters go through `ArcSwap` + a generation counter, meters through an `rtrb` ring, model swaps through an `rtrb` ring with a "graveyard" ring back — nothing is freed or locked on the audio thread.
- Clock drift is corrected by a Hermite resampler driven by a PI controller on the render-ring fill (±0.3 % clamp) — standard approach, cheap, artifact-free at the ppm level.
- Format conversion uses a windowed-sinc resampler to/from 48 kHz — device rates of 44.1/16/96 kHz are common.
- Power-saving idle (AI off, silence out, no meters) needs *both* "no app has read the Resona mic for 60 s" and "nothing in Resona needs audio": the main window is on screen, or a calibration (including one requested but not yet started), recording, playback or monitor is running. Before 0.1.4 idle followed the first condition alone, so after a minute of setup without a call the mic meter froze at −∞ and calibration never started (owner's report). The UI's "Standing by" still means "no app is using the mic".
- Without VB-CABLE the backend keeps the mic running with no output (meters, calibration and "Hear yourself" work, and setup reports the cable missing) and adds the cable's stream once it's installed, with no restart. Before 0.1.4 a missing cable stopped audio entirely, and setup wrongly said "VB-CABLE found" because the status came from a backend that had already exited. An adapter built for a new render stream now uses the mic's real format (it assumed 48 kHz mono, which only worked for 48 kHz mono mics).
- Input that is exactly zero for 3 s raises `mic_silent`: a real mic always has some noise, so pure digital silence means Windows' "Let desktop apps access your microphone" is off, or the device is muted. Setup, calibration and the main window say so, with a button to the Windows setting.

## Voice gate

- The noise floor is a slow 90th-percentile quantile tracker plus a minimum-statistics guard, learnt only while the VAD says "not speech" — a minimum tracker sat ~10 dB under fluctuating noise (babble, keyboard) and made the gate chatter.
- Calibrate sets the floor to the 90th percentile of 5 ms voice-band frames over 3 s — matches what the tracker converges to, so calibration doesn't get undone.
- The energy detector looks at 250 Hz–4 kHz only — door slams, HVAC rumble and hiss carry most of their energy outside the voice band.
- Energy opening needs 3 consecutive 5 ms frames above floor+margin, or 2 with one ≥ 10 dB above it — single clicks/keystrokes don't open the gate; 15 ms is still inside the 20 ms pre-roll budget.
- An energy-only opening (VAD never confirmed) closes after 150 ms instead of the full hold — keeps transient noise from holding the gate open for 400 ms.
- The gate learns the near-end talker's level (confirmed speech, 3 s time constant). Energy more than 26 dB below the talker doesn't open it and VAD votes more than 32 dB below don't count (user-adjustable "background voice rejection") — Silero can't tell the user from a distant voice (café babble, a colleague), but the person at the mic is 20+ dB louder. This is a deliberate extension of §4's "floor + 10 dB OR VAD ≥ 0.5".
- The talker level is seeded by Calibrate's speech step and only learns from confirmed speech within 12 dB of the estimate, with no decay — a decay walked it down ~14 dB over a minute of café noise and re-opened the gate on babble.
- The final output is hard-clamped to ±1 after the limiter — the A/B "raw" path and pathological input must never exceed full scale at the device.
- Raw-input onset hint: the gate sees the denoised signal ~20 ms after the raw input, so a raw voice-band frame within 3 dB of the talker level that jumped 12 dB above the previous 30 ms (two frames running) opens the gate early — 20 ms of extra pre-roll without extra latency. Café onsets went from 9/12 to 11–12/12.
- The leveler's detector is K-weighted (BS.1770) — "−18 dBFS RMS" then lands on −18 LUFS even when the denoiser dulls speech (café), which the loudness check measures.
- Manual mute fades over 10 ms; full mute after 2.5 s silence fades with a 100 ms time constant — click-free.

## Evaluation

- Speech fixtures are synthetic TTS (espeak-ng on Linux, SAPI on Windows) with original sentences — no licensed corpora in the repo; scene noise is synthesised (babble from TTS, pink/brown noise, events).
- SI-SDR is measured on the AI-only chain against the high-passed clean speech — the voice chain (EQ, compression, saturation) intentionally changes the waveform and would swamp the metric.
- Onset preservation compares the first 30 ms vs the next 270 ms energy ratio of the gated output against the same chain with the gate off — isolates clipping by the gate from what the denoiser removes; the ratio vs clean is reported too.
- Onset ratios are clamped at −25 dB relative to the following word — residue the denoiser already pushed that far down is not an audible syllable.
- Onset energies get an absolute −60 dBFS floor — when the denoiser has already removed a word's first 30 ms (−70 dBFS residue), ducking that residue isn't audible clipping.
- The eval applies the input trim Calibrate's speech step would suggest (speech toward −20 dBFS RMS) — the leveler is limited to ±6 dB by §3, so the loudness target assumes a calibrated input, as in the product flow.
- The p99 < 5 ms check measures the audio-thread call in the shipped configuration (ML on the worker, blocks paced at 10 ms). Whole-block time with DFN inline must meet the 10 ms block deadline, and late ML blocks must be ≤ 0.5 % — DFN never runs on the audio thread (tract allocates), so "inline p99 < 5 ms" isn't the real constraint.
- The silence floor is the median of 50 ms output windows in each non-speech region — door slams and clinks open the gate by §4's own energy rule; they're scored by the chatter check, not the floor.
- Gate checks are split: the spec's absolute targets (onsets kept, chatter ≤ 1/10 s) gate CI for office/street at SNR ≥ 10 dB and their noise-only files; silence floors also cover café at 20 dB. Café results (onsets 11/12 at 20 dB, noise-only chatter 1.66/10 s) are **regression guards** against the committed baseline instead — café "noise" is other people talking, which a level-and-VAD gate can't fully separate from the user; it is reported in every eval summary as a known limitation, not hidden.
- `eval` runs each scene with the preset a user would pick (Café for café, Quiet room otherwise); `--preset` forces one — presets (and SSID rules) are how the product handles a café.
- Café "laughter-level peaks" are +12 dB bursts of the babble every 18–30 s — they reach the user's own level, so each one legitimately opens the gate once; one every 9 s would by itself exceed the 1-per-10 s chatter budget.
- Noise-only chatter files use the 15 dB SNR noise level — the prompt's "babble at −15 dB" scene.
- Speech-mix chatter (openings in pauses between the user's own sentences) is a regression guard (street at 10 dB: 1.03/10 s from door slams, which §4's energy rule opens for by design).
- Chatter regression guards allow +1.0 per 10 s over the baseline (two openings in a ~20 s file): tract selects CPU-specific kernels at runtime, and last-bit differences between CI runner CPUs flipped one borderline café gate decision (1.66 locally, 2.17 on one runner).
- The SI-SDR guard is a committed baseline (`test-fixtures/eval-baseline.json`, mean − 1.5 dB per SNR) — catches regressions without failing on run-to-run jitter.
- The parameter-jump click test (`parameter_jumps_never_click`, random parameters every block, Δ² < −40 dBFS) skips samples on the output safety clamp. Seed 3162199749871641982 stacks +6 dB trim, +10 dB warmth and +10 dB mud with the limiter off; the tone then sits on ±1.0 every cycle and the corners of the flat tops read as −35 dBFS "clicks" with no parameter changing. That's clipping the user dialled in, which `survives_hostile_inputs` covers, not a smoothing bug. The seed stays as a fixed regression case, and 600 random seeds pass.

## Voice chain

- The Café preset widens the leveler range to ±12 dB (default stays ±6 dB per §3) — removing babble also removes 3–5 dB of the user's own speech energy; with ±6 dB café output measured −20.6 LUFS, with ±12 dB −19.1 LUFS (target −18 ± 2).

## Desktop app

- `resona-host` crate holds everything the app does that isn't UI (audio session lifecycle, settings, presets, SSID rules, meters, record/monitor tap, self-test) — testable on Linux CI without WebView2/WebKitGTK; the Tauri crate is a thin command layer.
- The Tauri crate (`app/src-tauri`) is its own Cargo workspace, excluded from the engine workspace — it needs WebKitGTK on Linux; engine CI stays dependency-free and the app builds on Windows CI.
- Autostart, global hotkeys, tray and URL opening are driven from Rust, not from JS plugins — the web view gets only `core:default` and Resona's own commands (smallest capability surface).
- URLs the UI may open are allow-listed in Rust (vb-audio.com, the project's GitHub) — a compromised web view can't open arbitrary URLs.
- Update check uses `ureq` with `native-tls` (SChannel on Windows) — no bundled TLS stack or CA bundle.
- SSID is read from `netsh wlan show interfaces` every 5 s on the UI pump thread — no location-permission prompt (the WLAN API needs it on Windows 11 24H2+), and the output format is stable.
- Monitor/playback renders through a separate WASAPI stream to the default *console* device with AUTOCONVERTPCM, never to VB-CABLE — so the call never hears the monitor; Windows does the rate conversion (quality is irrelevant for monitoring).
- The record/monitor tap copies (before, after) samples into an `rtrb` ring only while recording or monitoring — zero cost otherwise, never blocks the audio thread.
- Applying a preset keeps the input trim — trim belongs to the microphone (set by Calibrate), presets describe the sound.
- `bypass_all` is never persisted (params.json, presets) — the A/B compare must not survive a restart.
- The 10 s recording is discarded when the Hear-yourself panel closes — PRIVACY.md promises it stays in memory only while in use.
- Browser mock bridge (`mock-bridge.ts`) drives the whole UI without Tauri — the same build serves Playwright, axe and the website screenshots; `defaults.json` is generated from the engine and a Rust test fails if it drifts.
- Simple view shows orb, state, mute and both meters above the fold; presets and four sliders scroll below — at 440 × 760 everything didn't fit, and level feedback matters more than sliders you set once.
- npm 11 in CI — npm 10.9's arborist crashes ("reading 'edgesOut'") resolving this dependency set.
- Playwright pinned to 1.63.0 — matches the preinstalled Chromium in the dev container; CI installs the same browser build.
- Rust toolchain pinned to 1.97.0 (`rust-toolchain.toml`) — CI's `stable` moved to 1.100 with new default clippy lints; pinning keeps local and CI identical (bump deliberately).
- Exe smoke test copies `Resona.exe` alone into an empty folder on `windows-latest`, checks with `dumpbin /dependents` that it imports only DLLs that ship with Windows (no VC runtime, no WebView2Loader), runs `--self-test` there and checks nothing was written beside it — proves the single file is complete.
- `BlockProcessor::prepare_thread` runs once on every audio thread before its loop — `arc_swap` allocates a small per-thread node on a thread's first `load()`; found by the soak test's counting allocator when the first parameter change came after warm-up.
- The output ring is pre-filled with the target plus the Hermite drift resampler's 4 samples of interpolation history — without them a jittered pair of render callbacks between two captures underran once at start-up (self-test).
- Soak runs shorter than 60 s skip the heap-growth check (the second model still loads after warm-up) but keep the zero-allocation and underrun checks.

## Website and releases

- `/site` is plain Vite + TypeScript, no framework — one static page; 7 kB of JS, Lighthouse 100/100/96–100/100.
- The download button and changelog come from one runtime call to the GitHub releases API, cached in `localStorage` for an hour (60 requests/hour/IP unauthenticated); the static fallback links to the Releases page.
- The before/after demo is rendered by `resona-cli demo` in `pages.yml` (café, 5 dB SNR, default preset); the unprocessed clip is played at the processed clip's integrated loudness so "after" can't win by being louder. Clips aren't committed.
- Both demo clips play in lockstep, one muted — switching is instant and sample-aligned, no re-seek.
- The Open Graph image and PNG icons are rendered from HTML/SVG with headless Chromium (`site/scripts/assets.mjs`); app screenshots come from the Playwright run.
- Lighthouse CI runs the desktop preset in `pages.yml` and fails under 90 per category (§8); mobile is checked locally (99/100/100/100).
- Release notes are generated by `scripts/release-notes.sh` from Conventional Commits since the previous tag; the release holds two assets, `Resona-Setup.exe` and `Resona.exe`, and the notes carry both SHA-256s (the updater reads the `Resona.exe` line).
- Releases ship a single portable `Resona.exe` instead of the spec's NSIS + MSI installers (owner's call): `tauri build --no-bundle` already gives a self-contained exe — models embedded (`embed-models`), VC runtime and WebView2 loader linked statically by `tauri-build`, settings and WebView2 data in `%APPDATA%`/`%LOCALAPPDATA%`. WebView2 itself is part of Windows 11. The eval still gates every release; its report and the screenshots stay CI artifacts.
- Since 0.1.3 releases also ship **`Resona-Setup.exe`** (owner's call, superseding "only Resona.exe"): a double-click install, an entry in Settings → Apps and a normal uninstall matter for people who won't run a loose exe or a PowerShell command. It's Tauri's NSIS bundle in `currentUser` mode — no admin, installs to `%LOCALAPPDATA%\Resona`, Start menu shortcut, uninstaller that also clears the start-with-Windows entry — and it installs the very same `Resona.exe` (CI checks the bytes match; the build passes `--no-binary-patching`, since Tauri otherwise stamps an "NSIS" marker into the packaged exe for its updater plugin, which Resona doesn't use). `mainBinaryName` makes the installed exe `Resona.exe`. No MSI: per-machine installs need admin and want signing first (ROADMAP).
- Installed copies update exactly like portable ones (download, checksum, self-test, `self-replace` in the install folder); the updater then sets `DisplayVersion` in the per-user uninstall entry, but only when that entry's `InstallLocation` is the running exe's folder, so Settings → Apps never shows a stale version. Re-running the setup is the repair path. Running the downloaded setup silently for updates (Tauri-updater style) was rejected: more moving parts, and the swap-in-place path is already tested end to end.
- The one-line install now downloads `Resona-Setup.exe` and runs it with `/S`, so there's one installed layout whichever way people install; it removes the desktop shortcut a silent NSIS install adds (it promises the Start menu only). `RESONA_PORTABLE=1` keeps the portable mode, which is also the fallback for a release without a setup. Copies the first one-line installer put in `%LOCALAPPDATA%\Programs\Resona` are moved over by both the script and the setup's post-install hook (`app/src-tauri/windows/hooks.nsh`): start-with-Windows is re-pointed and the old exe removed.
- Background self-update, on by default (owner's call; the spec had an opt-in check). It's still the only network use and one switch turns it off. Every 6 hours (first 90 s after start, retry after 1 h on failure): latest release → `Resona.exe` asset from this repo's release downloads only → size bounds + SHA-256 from the release notes → the download's own `--self-test` must pass and report the new version → `self-replace` swaps it in place of the running exe (rename-aside; the old copy is deleted after exit). The SHA-256 guards against corrupt or truncated downloads, not against a compromised GitHub account — code signing (ROADMAP) is the fix for that.
- An installed update takes over by itself only at a quiet moment — window in the tray and no call app recording from CABLE Output for 2 minutes — so a call is never cut; otherwise the banner offers "Restart now", and the next launch runs it anyway. The new process waits for the old one (`--after-update <pid>`) so single-instance doesn't hand it back.
- Jobs that install `espeak-ng` (eval, demo) are pinned to `ubuntu-24.04`: on the `ubuntu-latest` 26.04 image `apt` can't locate it (Dec 2026). Revisit when the image includes the universe archive.
- "Hear yourself → Listen as" simulates the far end of a call with the real Opus codec (libopus via the `opus` crate, VoIP mode, 20 ms packets): **On a call** 24 kbit/s super-wideband, **Weak connection** 12 kbit/s wideband with 5 % packet loss concealed by Opus, and **Phone dial-in** as 300–3400 Hz G.711 μ-law at 8 kHz. Meet and Discord use Opus; Teams (SILK/Satin) and Zoom (SILK-derived) use same-class codecs at similar rates, so this is the most faithful thing we can run locally. Call apps' own noise suppression/AGC isn't simulated (setup tells users to turn it to Low/Off) — stated in the UI.
- The call simulation runs on the tap worker, not the audio thread; playback renders the 10 s take through it once when Play is pressed.
- Live monitor: 0–5 s delay (chips + slider). "Live" adds nothing, and the tap worker polls every 2 ms while monitoring; the headphone queue is capped at 80 ms beyond the chosen delay so mic/headphone clock drift can't make it creep later. The UI shows the estimated mouth-to-ear time (engine + I/O + codec + delay + output buffer) — "Live" is about 40–70 ms, not zero, because noise removal itself needs ~30 ms.
- Releases are cut by raising the version on `main` (`scripts/bump-version.sh`), not by pushing a tag: `release.yml` creates the tag and release itself after the eval, app tests and exe smoke test pass. Lets the release be automated end to end from a merge; it refuses a version lower than the latest release.
- After each release, `update-e2e` runs the previous release's `Resona.exe` minimised on a Windows runner and waits for it to update and restart itself onto the new one — the full path a user's copy takes (GitHub API, download, checksum, self-test, swap, quiet restart). It's informational (`continue-on-error`) because the release is already published by then.
- One-line install: `irm https://granterogers.github.io/voice_enhancer_microphone/install.ps1 | iex` (owner's ask). The script lives in `site/public/` so its URL is short and stable; it uses the same rules as the updater (latest release, assets from this repo's downloads only, SHA-256 from the notes, and GitHub's asset digest must agree), installs per-user (writable, so self-update works; no admin; `%LOCALAPPDATA%\Programs\Resona` in 0.1.2, `%LOCALAPPDATA%\Resona` via the setup since 0.1.3), adds a Start menu shortcut, starts it, and doubles as repair/update (`-Uninstall` removes exe, shortcut and start-with-Windows entry; settings stay). It runs in a child scope so `iex` leaves nothing behind in the user's session, and it's ASCII-only because Windows PowerShell 5.1 reads BOM-less scripts as ANSI. Not winget/Scoop yet: both need a manifest PR to an outside repo per release; revisit with code signing.
- Only releases reach users, not every push: the app follows GitHub *Releases*, and a release is cut when a merge to `main` raises the version. Docs, CI and site changes don't make users download 75 MB; any app change meant for users ships with `scripts/bump-version.sh` in the same PR.
- GitHub Pages must be set to "GitHub Actions" as its source once in the repository settings — a workflow token can't enable Pages.

## Dependencies and advisories

- tract 0.21.4 → 0.21.16 (same API line as upstream DeepFilterNet) for RUSTSEC-2026-0217 (NNEF tensor parser; we load ONNX only, but the fix is free).
- RUSTSEC-2026-0009 (`time` < 0.3.47) is ignored in `deny.toml`: it is a build-script-only dependency (tract-linalg 0.21.x pins `liquid =0.26.8`, which caps `time` < 0.3.42, to render its own kernel templates) and is not linked into Resona. Remove when moving to tract 0.22+.
- The desktop app's cargo-deny step checks licences, bans and sources; advisories there currently flag `quick-xml` 0.38 via `plist` 1.8 (latest), used by Tauri for macOS Info.plist handling — Resona parses no XML at runtime. Tracked in ROADMAP.
- cargo-deny runs as an installed binary (`taiki-e/install-action`) rather than the Docker action, whose container can't use the pinned toolchain.
