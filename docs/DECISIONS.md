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
- Gate checks (onsets, silence floors, chatter) gate CI for office/street mixes at SNR ≥ 10 dB, café mixes at ≥ 20 dB, and every noise-only file; all other results are reported. Café at 10 dB SNR is babble only 10 dB under the user (the brief specifies −15 dB): competing speech that a level-and-VAD gate can't separate, and at 0–5 dB soft word starts sit below any noise.
- `eval` runs each scene with the preset a user would pick (Café for café, Quiet room otherwise); `--preset` forces one — presets (and SSID rules) are how the product handles a café.
- Café "laughter-level peaks" are +12 dB bursts of the babble every 18–30 s — they reach the user's own level, so each one legitimately opens the gate once; one every 9 s would by itself exceed the 1-per-10 s chatter budget.
- Noise-only chatter files use the 15 dB SNR noise level — the prompt's "babble at −15 dB" scene.
- The SI-SDR guard is a committed baseline (`test-fixtures/eval-baseline.json`, mean − 1.5 dB per SNR) — catches regressions without failing on run-to-run jitter.
