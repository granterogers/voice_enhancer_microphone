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
- The worker adds one block (10 ms) of pipeline latency; a late result fades to silence (since 1.3; before, dry × attenuation-limit gain) instead of glitching.
- Default chain latency was 31.8 ms (DFN3-LL 10 ms + worker 10 ms + pre-roll 10 ms + limiter 1.8 ms) until 1.3, when the voice-only gate's 200 ms look-ahead raised it to ≈ 222 ms (see "Voice-only gate (1.3)").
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

### Voice-only gate (1.3)

Users heard hiss between words and could snap their fingers into a call. The causes were in the
gate: energy alone could open it, it looked only 10 ms ahead, it ducked (−30 dB) for 2.5 s before
muting, and it sat *before* the compressor, leveler and saturation, which lifted what it let
through. 1.3 replaces it, following a research review of commercial voice gates and the
literature. Everything in this section supersedes the energy-opening, duck/mute and raw-onset
bullets above.

- **The voice detector is the authority; level can only veto.** Opening needs `confirm_ms` (70 ms)
  of Silero ≥ `vad_open` (0.6) *and* a voice-band level above floor + 12 dB and within
  `talker_rel_db` of the calibrated talker. Energy never opens the gate.
- **Look-ahead 200 ms.** Silero needs ~32 ms of audio plus 70 ms of confirmation before the gate
  can trust a word, and on a soft or breathy start its probability rises up to ~80 ms after the
  word begins. The main signal is delayed 200 ms, so the opening is back-dated to where the
  probability (minus Silero's window) and the level started rising, then 30 ms more. First
  syllables are kept although the decision is late. Measured over the eight office/street mixes
  (96 sentence starts): 160 ms, the review's suggestion, kept 91; 200 ms keeps 96. Cost:
  in-engine latency goes from ~32 ms to ~222 ms.
- **Evidence survives short dips.** The first word's level can drop for a few blocks (the closure
  of a "t" or "k") while Silero stays at 1.0. That dip used to reset the 70 ms of evidence, and
  the decision then came too late to back-date. A level dip of up to 50 ms now pauses the
  evidence. A drop in Silero's probability still resets it. Likewise, the transient veto delays
  the opening without discarding evidence, because a plosive looks like a click for its first
  few milliseconds. Voicing needs 2 of the last 8 blocks, not 4, because breathy starts reached 4
  too late. Snaps have no pitch, so they still fail. That is fine on Teams/Zoom/Meet (one-way latency there is 150–300 ms already) and was
  the owner's explicit trade ("there might be a little bit of a lag, that's okay").
- **Closed is exactly 0.0.** The gate multiplies last, after the limiter. Nothing after it can
  lift residue, and a closed gate writes bit-exact zeros (no duck, no comfort noise). Fades are
  raised-cosine: 8 ms in, 60 ms out. Hold is 250 ms (Silero ≥ `vad_stay` 0.35 *and* a level within
  `talker_rel_db` of the talker extends it), and the gate stays open at least 200 ms. The level
  condition on hold stops café babble, which keeps Silero up, from holding the gate open
  indefinitely (measured: one opening held for 74 s of babble without it).
- **Transient veto.** On 1 ms sub-blocks of the raw input, a rise of ≥ 18 dB over the previous
  10 ms that decays ≥ 25 dB within 40 ms is an impulse (snap, clap, key). It blocks opening for
  120 ms. A voicing check (normalised autocorrelation ≥ 0.45 at a 70–400 Hz pitch lag, in 4 of the
  last 8 blocks) is also required to open while transient rejection is on.
- **A late ML block outputs silence, not raw audio.** It fades to 0 over 1 ms, where it used to
  mix in raw mic audio at −35 dB.
- **Downward expander** after the gate's delay (voice-band detector, floor + 8 dB, 1:2, ≤ 12 dB,
  2/30/80 ms attack/hold/release) pushes residue between words down while the gate is open.
- **The leveler learns only on confirmed speech** (gate fully open and delayed Silero ≥
  `vad_open`), so pauses and breaths never pump it up.
- **No attenuation limit.** DeepFilterNet's limit is 100 dB (none) and the post-filter is on
  (β 0.02). The Simple "Background noise removal" slider now spans 10–100 dB. *Changed in 1.3.1,
  see "Attenuation limit only while talking".*
- **DeepFilterNet3-LL stays the default.** The review suggested the standard DFN3 model. Measured
  here on office speech at 20 dB SNR (AI stages only, against high-passed clean speech), DFN3
  scored 4.6 dB SI-SDR and DFN3-LL 14.4 dB. DFN3 cut clean speech by up to 9 dB around 1 kHz
  (coherence 0.6 vs 0.99). Until that is understood (probably our streaming of its two look-ahead
  frames), LL is the default and the Studio preset uses it too.
- **Settings migrate.** `chain_version` (2) marks parameters saved for this chain. Older files get
  the new gate, denoiser and expander defaults, but keep the user's input trim, high-pass,
  warmth, loudness, a battery-saver/no-AI choice and limiter ceiling.
- **Eval:** pauses between sentences must be ≥ 99 % exact zeros (office/street, at every SNR) and
  ≤ −90 dBFS. A new noise-only scene of snaps, claps and key clicks at −10 to +20 dB relative to
  speech must produce 0 openings and 0 non-zero output samples.

### Only my voice (1.4)

Owner: "I would play a video on YouTube … it was definitely not my voice, but that was getting
through. If there's a way to identify what's my voice and just filter all the other stuff." The
level-based "ignore quieter voices" can't do that: a video on laptop speakers is as loud as the
user. So Resona now recognises the user's voice.

- **Model: 3D-Speaker CAM++ (VoxCeleb, English), Apache-2.0**, 7 M parameters, 29.6 MB ONNX from
  sherpa-onnx. WeSpeaker ResNet34 was rejected (CC BY 4.0 weights, twice as slow). It runs on
  tract like the other models. tract can't plan it with a symbolic frame count, so it runs on fixed
  one-second windows (98 fbank frames). Shorter clips are tiled; longer ones are averaged over
  windows. About 60 ms per window on one core.
- **Pipeline.** The audio thread decimates the *denoised* signal to 16 kHz and pushes 10 ms blocks
  and the VAD probability into a lock-free ring. A "resona-voiceid" thread scores the newest ≤ 1 s
  of speech: first at 0.5 s of speech, then every 250 ms. Scores come back through a second ring.
  On the audio thread, `VoicePolicy` turns them into a verdict (unknown / me / other) that lasts
  3 s of audio. "Other" vetoes the gate: it can't open, and an open gate closes back-dated to the
  oldest look-ahead audio, cancelling an opening that hasn't been played yet. No allocation,
  lock or syscall is added to the audio thread (`tests/voiceid_rt.rs`, counting allocator).
- **Thresholds from real voices.** 22 Piper voices (internal test only; never committed): EER
  4.4 % on 0.5 s windows, 1.3 % at 1 s, 0 % at 1.5 s. A user's own 1 s windows score 0.46–0.68 at
  the 2nd percentile; another voice's 99th percentile is 0.36–0.57 (mean 0.2). Two thresholds:
  "me" above 0.50, "other" below 0.42 at 1 s; 0.45 / 0.25 at 0.5 s, where the two overlap.
  Simulated on every pair, 100 % of genuine segments end as "me" (none ever "other"), 97 % of other
  voices end as "other" (median at the first 0.5 s score), and 6 % are ever taken for the user.
  A voiceprint whose own windows scatter more (a noisy mic) lowers its thresholds by up to 0.2.
  Changing a mid-sentence "me" to "other" takes two low scores, so one odd second doesn't cut the
  user off.
- **Learning the voice.** Calibration's talking step (now a longer passage, finishing when the
  user stops) and the Voice check collect speech blocks (≥ 2.5 s, up to 40 s). They produce a
  voiceprint: a 512-number unit embedding, how consistent the user's own windows are, and the
  seconds it came from. One voiceprint per microphone, because a headset in call mode and a USB
  mic sound different to the model. A second enrolment on the same mic is merged, weighted by
  seconds. Stored in `voiceprints.json` (see PRIVACY); "Forget my voice" deletes it. With no
  voiceprint for the current mic, the feature is idle and the model isn't loaded.
- **Limits (documented in the app and README).** A new voice after silence can be heard for up to
  its first ~0.5 s: the 200 ms look-ahead hides some of it, and scoring needs half a second of
  speech. When the user and another voice talk at once, the other voice comes through with the
  user's. Removing it would need target-speaker *extraction*, a separate model that could change
  the user's voice. espeak's voices all sound alike to the model (different voices score
  0.74–0.78), so the CI scene uses the most distinct pair. Real voices separate far better.
- **Eval** (`voiceid` scene, espeak): the user and a "TV" voice (−6 dB) take turns across 14
  sentences with 0.6–5 s pauses over office noise. With only-my-voice on, the TV is heard 38 % of
  its talking time instead of 100 %, never more than 2.5 s at once. The user's onsets stay intact
  (6/7; the miss is answering 0.6 s after the TV, while the "other" verdict still stands) and no
  sentence of the user's loses more than 2.5 dB.

### Calibration waits for you (1.4)

Owner: "I'm not sure if you're waiting for me. You should wait for me to say the sentence before
you close it." Calibration used to listen for a fixed 4 s after the first word. Now it ends once
at least 2.5 s have passed and there has been a full second below the room level + 6 dB, or at
15 s. The progress bar stops at 95 % until then, and the dialog says "I'll finish when you stop
talking".

### Fixed-size window (1.4)

Maximised, the one-column layout spread out ("all over the place"). The window is now a fixed
440 × 720 (resizable and maximizable off). Its content scrolls, and turning on expert controls
widens it from code to fit the panel.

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

- The release with the de-hiss, warmer voice and one-screen UI is **1.0.0** (owner's call), not 0.1.5. The updater compares numerically, so every 0.1.x copy updates to it.
- **De-hiss (1.0).** Users heard a steady high-frequency hiss under their voice. Measured with TTS speech through a simulated USB condenser mic (white hiss −58 dBFS, speech −26 dBFS): DFN3-LL removes hiss in pauses (−74 dBFS) but only ~2 dB of it *during* speech, because speech opens its high bands; the old chain then lifted it (air +2 dB @ 11 kHz, exciter, compressor, leveler) to −34.7 dB under the voice in 12–20 kHz. A new stage after the gate keys on the **raw** mic's hiss floor (measured before the denoiser, where the hiss is still there) and turns the top down with downward expansion (threshold floor + 8 dB, 1.5:1, up to −15 dB, opens in 2 ms so sibilants keep their edge, closes over 60 ms). Two instances: 4.5 kHz and 10 kHz, so the very top stays down even while an "s" opens the band below. The cut fades out when the band sits 14–22 dB *below* the raw floor: hiss that leaks through the denoiser sits near the floor, so a band far below it means the denoiser already removed loud noise (café babble) and what is left is voice — without this the de-hiss dulled voices in cafés (eval café 0 dB: −0.50 → −0.28 dB SI-SDR, main −0.2…0). Result: hiss 12–20 kHz −34.7 → −45.9 dB under the voice (male TTS), −35.4 → −47.5 dB (female).
- The de-hiss is a **dynamic high shelf** made of two first-order sections `y = x + (g − 1)·hp₁(x)`, not a crossover split. A Linkwitz–Riley `lp + g·hp` is flat in magnitude but always rotates the phase around the split, which cost ~20 dB of SI-SDR in the eval for nothing audible; each section at g = 1 is exactly the identity, so the stage is bit-transparent while open, and a first-order section never boosts (a subtractive split with a 2nd-order high-pass gave +2 dB at 3.5–5 kHz). The gain sits outside fixed filters: an RBJ biquad shelf whose coefficients followed the gain clicked at up to −24 dBFS in the parameter-jump property test.
- **Warmer default voice (1.0).** "Richer, deeper, like a proper voice": warmth +4.5 dB @ 180 Hz (was +2 @ 150), mud cut −1 dB @ 350 Hz (was −3 @ 300 — it was thinning the body the shelf adds), presence +2.4 dB @ 3 kHz, Q 0.9 (was +3 @ 4 kHz, which sat on top of the hiss), air and the exciter off by default (both mainly brightened hiss), saturation 24 % for gentle harmonics, compressor 10/100 ms. "Voice warmth" (the Simple slider, formerly "Voice polish") now moves warmth 1–6 dB, presence 1–3 dB and saturation 10–30 %; it no longer touches air, so turning it up never adds hiss. High-pass stays at 80 Hz: the eval's reference is high-passed at the same frequency, so moving it shifts every SI-SDR number, and the 180 Hz shelf is what gives the depth.
- "Fill in the gaps" generative restoration (bandwidth extension, neural vocoders that resynthesize the voice) was considered and not shipped: the open models that do it well run offline or need a GPU, and add 100+ ms; Resona's budget is ~30 ms on a laptop CPU. The warmer EQ, de-hiss and gentle saturation are the real-time part of that sound.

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
- **One-screen UI (1.0).** Users found the app "overly complicated". The main window is now one scrolling screen: status orb + big Mute, two level bars ("Your mic" / "What others hear", numbers only in expert mode), **Where are you?** (four picture cards: Quiet room, Busy place → Café, Laptop speakers → Speaker mode, Headset → Bluetooth, plus **Recalibrate** for when the room changes — owner's ask; removed in 1.2.1, see below), **Your voice** (two sliders, each with an icon and a one-line explanation: Background noise removal, Voice warmth), and **Hear yourself** (listen switch, "As I talk / 1 s / 3 s later", and "Turn Resona off to compare"; recording and the call simulation stay one click away in the Hear-yourself dialog). Mic sensitivity and Loudness left the main screen (Calibrate sets sensitivity; the leveler handles loudness); the other presets, save-as and every chain parameter live behind Settings → "Show expert controls", off by default, which also replaced the header's panel button.
- **Tray device picker (1.1).** Left-click on Resona's tray icon opens a small card above the clock to pick the **Windows default** microphone and speakers/headphones, with a volume slider and mute for each (owner's ask; right-click keeps the menu, which also gains "Microphone and speakers…"). Adapted from fluent-sound-switcher (MIT) and stripped to that one job — no gamepad, Bluetooth, overlays, themes, CLI or updater of its own. Decisions:
  - Switching sets the default for all three roles (console, multimedia, communications) via `IPolicyConfig` — the only way Windows' own Sound settings do it; there is no documented API. Volume and mute use the documented `IAudioEndpointVolume`.
  - VB-CABLE's **CABLE Output** is listed first as "Resona (cleaned voice)" — making it the default mic means apps left on "Default" get the cleaned voice. **CABLE Input** is never offered as speakers (you'd hear nothing).
  - Picking a real mic makes Resona follow the Windows default (clears its own mic choice); picking Resona pins Resona to the mic it was using, because Resona must never listen to CABLE Output (its own output). The mic volume slider always controls that real mic, never the cable.
  - A second web view (`picker.html`, same Svelte components, styles and capability as the main window) rather than a native menu: a native menu can't show levels or sliders. It is created hidden at start-up so opening it is instant, and sized to its content.
  - Level bars come from `IAudioMeterInformation`, read ~15×/s only while the card is open. Windows only meters devices some app has open, so idle mics show an empty bar (Resona's own mic and the cable always move).
  - The card's top strip shows Resona's live state (Live / Auto-muted / Muted …) and the same "Your mic" / "What others hear" meters as the main window (owner's ask). Resona normally stops metering when its window is hidden to save CPU; the card counts as a visible window, so metering runs while it's open and stops when it closes.
  - Arrow keys move focus without switching devices; Enter/Space/click switches — arrowing past a mic must not move every call app to it.
- **One window, raw-mic monitor (1.3.1).** Owner: "I don't like this having a miniature screen and then the full screen … just one window that opens up when I click on it … with everything on one screen". The tray card above is gone; tray left-click shows the main window (or hides it if it's already in front), and the device lists, level bars, volume and mute are a **Microphone and speakers** card at the bottom of the main screen (the tray menu's "Microphone and speakers…" scrolls to it). The device logic is unchanged (`resona_host::picker`); level bars are read only while the main window is on screen.
  - **Raw mic / With Resona** in the live monitor (owner: "turn the filters … on and off, just so we can hear what my voice sounds like just straight from the microphone"). Raw plays the mic itself, delayed by Resona's latency (~220 ms) so flipping mid-sentence doesn't jump; only the headphones get it — the call keeps hearing Resona, unlike "Turn Resona off to compare", which bypasses the call too.
  - The monitor stopped for good when the owner switched playback devices: the player opened the default device once and its thread ended on the first device error. It now follows the Windows default playback device (an `IMMNotificationClient` flag for render-default changes), reopens after errors (every 0.5 s while none is usable), and the host restarts a player whose thread has ended. The screen says which device it's playing on.
- **Voice check (1.3.1).** Owner: "rather than me telling you that it sounds terrible, … you know that it sounds terrible beforehand". The main screen's *Voice check* records 3 s of the room and then the user reading six sentences, taking the raw mic and Resona's output together (up to 30 s, the existing record tap), and `resona_engine::voicecheck` measures them: speech and room level (SNR), clipping, the mic's bandwidth (what it picks up at all, so a noisy room isn't mistaken for a narrow mic; ≤ 5 kHz reads as a Bluetooth headset in call mode), the raw voice's tone (four regions against 600 Hz–2 kHz, with thresholds 3–4 standard deviations outside our reference speech so ordinary voices never trigger them), and what Resona changes: tone (only where the voice beats the room by 3 dB, so removed noise doesn't count as lost voice), **voice damage** (frame-by-frame change in the bins where the voice is 15 dB above the room, after removing the fixed EQ and gain difference — the watery sound), words cut, level between words and late noise-removal blocks. Findings are plain sentences; a suggestion moves the two main sliders and "Apply and check again" re-runs it, showing the scores before and after. Both takes can be played back and, only on request, saved as WAVs with the report in `Documents\Resona\Voice check N`. `resona-cli voice-check` runs the same analysis on files.
- **Attenuation limit only while talking (1.3.1).** The voice check showed DeepFilterNet without a limit changing the voice by 2.1 dB (office, 20 dB SNR), 3.6 dB (office, 5 dB) and 6.5 dB (café, 0 dB) frame to frame. A fixed 18–24 dB limit cuts that to 1.3–1.6 / 2.2–2.8 / 2.7–3.5 dB, but in 1.3.0 it also let noise through between words: the voice detector and gate listen to the denoised signal, and the left-over room fooled them. Now the limit travels with each block to the denoiser and applies only while the gate's newest decision is *open*; otherwise the denoiser removes everything, and between words the output is still exact silence (−120 dBFS on office and street fixtures at every limit tested). Default 24 dB: about half the damage in loud rooms, room sound under the voice 24 dB down where speech masks it. The slider is cubic (`10 + 90·x³` dB), so the default sits mid-slider ("Strong") and the top still means no limit. Changing the limit no longer rebuilds the worker. Parameters saved by 1.3.0 (chain version 2) move to the new default. The eval's gate-off reference (what the gate is judged against at each word's start) now denoises at full strength, as the gated chain does before it opens; with the limit applied throughout it carried room sound under every onset, and café scored 11/11/6/10 of 12 onsets kept instead of the true 12/12/10/10, the same as 1.3.0 (café SI-SDR gain +2.8/+2.3/+1.6/+0.1 dB, was +1.9/+1.6/+1.0/−0.8).
- **VB-CABLE shows as "Resona Microphone" (1.2).** Owner's ask: name the microphone properly and drop VB-CABLE's extras. Our own driver would do both, but a kernel driver only installs on ordinary PCs once Microsoft signs it, which needs a Partner Center hardware account and an EV code-signing certificate — and those are issued to registered organisations only, so it's parked. Instead Resona renames VB-CABLE's endpoints the way the Sound control panel does: `PKEY_Device_DeviceDesc` through the undocumented `IPolicyConfig::SetPropertyValue`, with the endpoint property store (admin only) as a fallback; "CABLE Output" → **Resona Microphone**, "CABLE Input" → **Resona Internal** (it can't be turned off: Resona plays the cleaned voice into it). "CABLE In 16ch", the 16-channel playback device VB-CABLE has added since 2024 (its .inf: `VBCABLE.OUTPUTNAME2`, "CABLE In 16 Ch"; Windows shows "16ch"), is turned off with `IPolicyConfig::SetEndpointVisibility`. Windows still shows the driver's name in brackets ("Resona Microphone (VB-Audio Virtual Cable)"); only our own driver could change that. Endpoints are recognised by driver name plus either name, so renaming never breaks Resona's own detection. It's tried without admin rights first; if Windows refuses, Resona runs itself once more elevated (`Resona.exe --cable tidy --elevated`, one UAC prompt) — right after the one-click install, or from the banner / Settings for an existing install (never a surprise prompt at start-up). The setting is on by default; turning it off, or uninstalling Resona (NSIS pre-uninstall hook, not during updates), restores VB-CABLE's names and turns the 16-channel device back on. Changing local device names isn't redistributing VB-CABLE, so its licence terms above are unaffected. A CI job installs the real driver on a Windows runner and checks the result in the registry Windows keeps for audio devices.
- **One-click VB-CABLE (1.1).** Owner's ask: "integrate it so it's all done in one". VB-Audio's licensing page allows shipping the pack "AS IS" in another installer, even silently, if the donationware model stays visible — but the pack's own licence (readme.txt) says "It is not allowed to integrate the VB-CABLE package in another software installation procedure without Author agreement", the shop's terms (§3.1/§3.4) route distribution through distributor licences, and use inside companies needs purchased licences. So Resona never ships it: **Install VB-CABLE** (setup step 2 and the missing-cable banner) downloads the unmodified `VBCABLE_Driver_Pack46.zip` from VB-Audio's public link, checks a pinned SHA-256 (a new pack has a new name; a mismatch falls back to the download page), unpacks it to `%TEMP%` (flat names only) and opens `VBCABLE_Setup_x64.exe` with `ShellExecuteEx` — its manifest requires admin, so Windows shows the UAC prompt, and the user clicks VB-Audio's *Install Driver* and sees its licence. No silent switches: the setup documents none, and silence is what the licence forbids. Resona already adds the cable's stream once it appears, so no restart of Resona; Windows may want a reboot (VB-Audio's advice), which the UI mentions if the cable doesn't show up. Bundling silently in `Resona-Setup.exe` would need VB-Audio's written agreement (and licences for company-wide use).
- **VB-CABLE comes with the install (1.2.1).** Owner: "it should always be installed and integrated into the installer". VB-CABLE's licence (above) still rules out a silent install from our installer without VB-Audio's agreement, so the installers now *start* VB-Audio's setup themselves instead of leaving it to a button: `Resona-Setup.exe` (NSIS post-install hook, interactive installs only) and the one-line `install.ps1` run `Resona.exe --cable install`, which — only if VB-CABLE is missing — relaunches itself with admin rights (the one UAC prompt), downloads and checks the pinned pack, opens VB-Audio's setup (the user clicks *Install Driver*), waits up to 30 s for the devices and renames them in the same elevated run, so there's no second prompt. With VB-CABLE present it only renames. Silent installs (`/S`: tests, the one-liner's own call of the setup) skip it; `install.ps1 -NoCable` / `RESONA_NO_CABLE=1` skips it there (CI's installer tests). The in-app button and banner stay for a skipped or failed install. If VB-Audio grants permission, switching to their silent switches (`-i -h`, which the CI driver test already uses) is a one-line change in `install_cli`.
- **No place picker (1.2.1).** Owner: "the 'where are you' stuff is pointless". The main screen's four cards (Quiet room / Busy place / Laptop speakers / Headset) are gone; **Recalibrate** moved into *Your voice*, and expert mode keeps every preset as chips there. Speaker mode is still suggested by the banner when the mic isn't a headset, and a new banner offers to turn it off once a headset is in use (otherwise there'd be no way back from the main screen).
- **Updates hourly (1.1).** The updater already checked GitHub's latest release, verified, installed and switched over when no call was running; it now first checks ~20 s after start-up (was 90 s) and hourly (was 6 h; 15 min after a failure), far inside GitHub's 60 unauthenticated requests per hour. Settings shows the last check ("You're up to date · checked 5 min ago") with **Check now**, which runs even with automatic updates off. Releases are built from `main` on every version bump, so "latest release" is the newest shipped code.
- **No sideways scrolling in dialogs (1.1).** Settings could scroll horizontally on real PCs: the dialog body's `overflow-y: auto` implies horizontal scrolling too, and a long mic name widened its `<select>`, a long Wi-Fi name or the diagnostics path (no spaces) widened their rows. The shared dialog body is now one `minmax(0, 1fr)` column with `overflow-x: hidden` and `overflow-wrap: anywhere`, and selects/inputs may shrink; an e2e test fills Settings with very long names at 440 and 360 px and checks nothing sticks out.
- **Calibration jumps straight in (1.1.1).** Owner: "you don't give me any time to say the calibration text" and "unnecessary steps and buttons". Opening Calibrate now starts it (no intro screen, no Start); the sentence is on screen during the 3 s quiet step so you can read ahead; the talking step **waits for the first word** (100 ms at least 12 dB above the room's broadband level measured in the quiet step, so hiss and clicks don't count; up to 15 s) and then records 4 s, with a progress bar (status is sent 5×/s during calibration); the result is applied automatically and the dialog closes with a toast (no results table, no Apply). If no voice arrives in 15 s the room measurement is kept, nothing about the voice changes (trim 0), and the dialog offers *Try again*. Setup's calibrate step opens it straight from *Continue* and moves on by itself once it has heard you. The gate's calibration buffer grew from 3 s to 4 s of frames.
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
