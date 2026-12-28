# Testing

Everything below runs in GitHub Actions (`.github/workflows/ci.yml`, and `pages.yml` for the
website) on every push and pull request; the nightly schedule lengthens the soak test and fuzzing.

| Layer | What | Where | CI job |
|---|---|---|---|
| DSP units | Filters, compressor, de-esser, saturator, leveler, limiter, resampler, gate state machine, noise floor | `crates/resona-dsp` (`cargo test`) | Test (ubuntu, windows) |
| Property tests | `proptest`: no NaN/Inf, bounded output, parameter sanitising, resampler round-trips | `crates/*/tests`, `#[cfg(test)]` | Test |
| Engine integration | Full chain through the virtual backend: clock drift ±300 ppm, jitter, unplug/replug, format changes, model hot-swap | `crates/resona-engine` | Test |
| Soak | 120 s per push / **2 h nightly** (simulated device time, real processing) with a counting allocator: **zero allocations on the audio thread**, and heap growth < 32 MB, measured with the same preset settled before and after and every model loaded once beforehand (typically ~0.1 MB) | `crates/resona-engine/tests/soak.rs` (`RESONA_SOAK_SECONDS`) | Test |
| Host | Settings/presets persistence, SSID parsing, hotkey validation, meter aggregation, record/monitor tap, demo audio session restart | `crates/resona-host` | Test |
| WASAPI | Format conversion, app names, idle tracking (all OS); device enumeration + 5 s live run when hardware exists (SKIPs on CI runners without a mic/VB-CABLE) | `crates/resona-wasapi`, `resona-cli self-test --wasapi` | Test (windows) |
| Eval | Quality, gate behaviour, loudness, latency, timing on generated fixtures — see below | `resona-cli eval` | Eval |
| Benchmarks | Criterion per-stage and per-preset block time; `bench` reports p50/p99/max and real-time factor | `crates/resona-cli/benches`, `resona-cli bench` | Criterion benches compile, Eval |
| Fuzzing | `cargo-fuzz`: preset JSON parsing, engine blocks with random parameter jumps — 60 s per target per push, 30 min nightly | `fuzz/` | Fuzz |
| UI unit | Formatting, Simple-control mapping (must match `params.rs`), orb model, mock gate | `app/src/**/*.test.ts` (Vitest) | App UI |
| UI e2e + a11y | Playwright against the built UI with the mock host: every gate state, mute (button + Ctrl+Alt+M), keyboard preset radio group, save preset, A/B, Advanced panel, Settings (SSID rules, Escape), Calibrate flow, Hear yourself, onboarding — **axe-core WCAG 2.2 AA on every view**; screenshots uploaded as artifacts | `app/e2e` | App UI |
| Lint | rustfmt, clippy `-D warnings`, cargo-deny (licences — no GPL/AGPL — bans, sources, advisories) for both workspaces; ESLint, Prettier, svelte-check | — | Lint, App UI, Desktop app |
| Desktop app | rustfmt/clippy/tests for the Tauri crate, `tauri build --bundles nsis` → `Resona.exe` + `Resona-Setup.exe` | `app/src-tauri` | Desktop app (windows) |
| Exe smoke | Copy `Resona.exe` alone into an empty folder, check its DLL imports are all part of Windows, run `--self-test` there (embedded models load, engine runs 5 s through the virtual backend, WASAPI enumeration), check nothing appeared beside it; then `--apply-update` swaps in a staged copy the way a background update does (staged exe self-tests first) and the folder must again hold only `Resona.exe`, which must still pass its self-test | `scripts/exe-smoke-test.ps1` | Desktop app (windows) |
| Setup | `Resona-Setup.exe /S` on a clean runner: no admin, installs the byte-identical `Resona.exe` to `%LOCALAPPDATA%\Resona`, Settings → Apps entry (name, version, publisher, location, uninstaller), Start menu shortcut; moves an older one-line install over (old exe gone, start-with-Windows re-pointed); installed exe self-tests; `--apply-update` from the install folder restores `DisplayVersion` and leaves only `Resona.exe` + `uninstall.exe`; silent uninstall removes exe, entry, shortcuts and the start-with-Windows value | `scripts/setup-smoke-test.ps1` | Desktop app (windows), Release |
| One-line installer | `install.ps1` piped to `Invoke-Expression` exactly as documented, each run in a fresh Windows PowerShell 5.1 / PowerShell 7 process like a new window: fresh install (right SHA-256, only `Resona.exe` in the folder, Start menu shortcut, caller's `$ErrorActionPreference` untouched, no launch with `RESONA_NO_LAUNCH`), re-run reports "already installed" and starts it, a damaged exe is replaced, `-Uninstall` stops it and removes folder, shortcut and start-with-Windows entry; after every Pages deploy the same test runs against the live URL via `irm` | `scripts/installer-test.ps1` | CI (`installer`: latest release; Desktop app: this build, through the setup and portable), Pages (`installer-live`) |
| Self-update e2e | After each release: the previous release (installed with its `Resona-Setup.exe` when it has one, else its portable `Resona.exe`) runs minimised on a Windows runner and must find, download, verify and install the new release and restart itself on it, leaving only `Resona.exe` | `scripts/update-e2e.ps1` | Release (`update-e2e`) |
| Voice check | Analysis on synthetic voices: a clean take scores 100 with no findings; a 3.8 kHz (Bluetooth-like) mic, clipping and noise, cut words and dropouts are each called out; the script fits the take. UI: quiet/read steps, results, playback choice, save, apply-and-check-again with "up from" scores, axe | `crates/resona-engine/src/voicecheck.rs`, `app/e2e` | Test, App UI |
| Hear yourself | Call simulation (Opus passes speech band and cuts above 12 kHz / 8 kHz, packet loss rate, phone 300–3400 Hz, μ-law), monitor delay line and 80 ms queue cap, delay limit, playback rendered through the chosen profile; UI keyboard radio groups, delay chips/slider, latency readout, axe | `crates/resona-host/src/{callsim,host}.rs`, `app/e2e` | Test, App UI |
| Website | Release-picking and changelog parsing (Vitest), Prettier, `tsc`, build, then **Lighthouse CI** (3 runs, fail under 90 in any category); the before/after clips are re-rendered by the current engine | `site/` | Pages |

## Eval

`resona-cli gen-fixtures` builds the scenes; `resona-cli eval` scores them.

* **Speech:** 12 original sentences synthesised with espeak-ng (Linux) or SAPI (Windows,
  `test-fixtures/generate.ps1`). Nothing licensed is committed.
* **Scenes:** *office* (HVAC rumble + keyboard), *street* (traffic + door slams), *café*
  (multiple overlapping TTS voices at −15 dB, low-passed, plus cups and laughter-level bursts).
  Each mixed at 20 / 10 / 5 / 0 dB SNR, plus a noise-only file per scene, plus *transients*
  (finger snaps, claps and key clicks at −10 to +20 dB relative to speech, in a quiet room, no
  speech at all).
* **Three chains per mix:** AI-only (for SI-SDR), the full chain, and the full chain with the gate
  off (the reference for onset clipping).

| Check | Target | Notes |
|---|---|---|
| SI-SDR improvement | ≥ committed baseline − 1.5 dB per SNR | `test-fixtures/eval-baseline.json` |
| Onsets | first 30 ms ≥ −3 dB vs gate-off | office/street ≥ 10 dB SNR (48/48) |
| Silence between sentences | ≤ −90 dBFS | median of 50 ms windows, after hold + fade-out |
| Exact silence | ≥ 99 % of pause samples are exactly 0.0 | office/street, every SNR |
| Snaps, claps, key clicks | 0 openings, 0 non-zero output samples | *transients* scene |
| Chatter | ≤ 1 opening per 10 s | office/street noise-only files |
| Loudness | −18 ± 2 LUFS | every scene at 20 and 10 dB SNR |
| Latency | ≤ 245 ms, readout within ±1 ms | measured by impulse vs the UI's readout (200 ms of it is the gate's look-ahead) |
| Audio-thread block p99 | < 5 ms | real-time paced run, ML on the worker |
| Whole block with DFN inline p99 | < 10 ms | the block deadline |
| Late ML blocks | ≤ 0.5 % | real-time paced run |
| Café (regression guards) | ≥ / ≤ baseline | onsets at 20 dB, noise-only chatter, speech-mix chatter |
| Only my voice (`voiceid` scene) | other voice heard ≤ 50 % of its talking time, ≤ 2.5 s at once; the user's onsets ≥ all but one; no user sentence > 2.5 dB quieter | the user and a "TV" voice (−6 dB) taking turns; enrolled through the engine like the app does |

### Latest results (Linux, DFN3-LL, per-scene presets)

* In-engine latency **221.8 ms** (readout 221.8 ms), of which 200 ms is the gate's look-ahead.
* Audio-thread p99 **0.73 ms**; DFN inline p99 5.7 ms; real-time factor 0.33; late ML blocks
  0.2–1 % on the (shared) development machine.
* SI-SDR improvement: office/street **+11.0 … +16.7 dB**; café +1.0 … +1.9 dB at 5–20 dB SNR.
* Onsets: office/street 96/96 at every SNR; café 12/12 at 10–20 dB.
* Pauses between sentences: **exactly 0.0** (100 % of samples) in every office/street mix and café
  at 5–20 dB.
* Snaps, claps and key clicks with no speech: **0 openings, 0 non-zero samples**.
* Loudness: −19.2 … −19.6 LUFS.
* Chatter: office 0, street 0, **café 0.77 per 10 s (known limitation)**.

The full table is in each CI run's job summary and the `eval-report` artifact.

### Only my voice

`resona-cli eval --only voiceid` runs just this scene. `resona-cli voice-id --enrol a.wav b.wav --
test.wav …` prints whole-file and per-window similarity to a voiceprint learned from the first
files, and timing. The live path is covered by `crates/resona-engine/tests/voiceid_rt.rs`: the
speaker-ID thread runs in real time and the audio thread makes zero allocations.

Latest: the other voice is heard 38 % of its talking time (was 100 %), longest 1.85 s. User onsets
are 6/7 and the worst user sentence is −1.4 dB. The voice was learned from 6.6 s of speech.

### Known limitation: background voices

In the café scene the "noise" is other people talking. DeepFilterNet treats nearby speech as
speech, and the gate's VAD fires on it. The talker-relative threshold ("Ignore voices quieter than
you by", 16 dB in the Café preset) and Calibrate's speech step keep distant voices out, but laughter
bursts and voices within ~10 dB of the user still open the gate about 0.8 times per 10 s with no
user speech at all. *Only my voice* (1.4) handles a single loud other voice, such as a video or the
TV. The café scene's overlapping crowd is still scored without it, so these numbers stay
comparable. These results are tracked so they can only improve. See `docs/ROADMAP.md`.

## Running locally

```bash
./models/fetch.sh                                   # DFN3 models (SHA-256 checked)
cargo test --workspace --exclude deep_filter --release
./test-fixtures/generate.sh && cargo run --release -p resona-cli -- gen-fixtures --tts test-fixtures/generated/tts
cargo run --release -p resona-cli -- eval --baseline test-fixtures/eval-baseline.json
cd app && npm ci && npm run lint && npm run check && npm test && npm run e2e
```

Manual checks that need real hardware are in `docs/MANUAL_TEST.md`.
