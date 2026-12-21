# Architecture

Resona is a virtual microphone for Windows 11. It captures the real mic, cleans it up locally
(AI noise removal → voice gate → broadcast voice chain), and renders the result into VB-CABLE,
which Teams, Zoom and Meet select as their microphone. Nothing leaves the machine.

```
 physical mic ──WASAPI capture──► StreamAdapter ──► Engine (48 kHz, 480-sample blocks) ──► StreamAdapter ──WASAPI render──► "CABLE Input"
 (any rate/ch)                    downmix, sinc→48k    │                                    PI drift, sinc→device rate      │
                                                       │                                                                   ▼
                                                       │                                                 Teams / Zoom / Meet record "CABLE Output"
                                                       ▼
                                           meters (rtrb) → UI      params (ArcSwap) ← UI
```

## Crates

| Crate | Role | Platform |
|---|---|---|
| `resona-dsp` | Every DSP stage: smoothing, biquads, DC blocker, high-pass, EQ, de-esser, compressor, saturation/exciter, leveler, true-peak limiter, resamplers + drift controller, noise floor, voice gate | any |
| `resona-ai` | `Denoiser` (DeepFilterNet3-LL / DFN3 / RNNoise / off) and `Vad` (Silero v6.2) traits, model loading, timing helpers | any |
| `resona-engine` | The real-time `Engine` + its `Controller`, the signal chain, presets, meters, the ML worker, the device-independent `StreamAdapter`, the `AudioBackend` trait and the virtual backend | any |
| `resona-wasapi` | WASAPI backend: endpoints, IAudioClient3 streams, MMCSS, device notifications, "Live in" sessions, idle detection | Windows (pure-Rust parts tested everywhere) |
| `resona-cli` | `process`, `gen-fixtures`, `eval`, `bench`, `demo`, `self-test`, `devices`, `gate-trace` | any |
| `app/` | Tauri 2 + Svelte 5 desktop app | Windows |

## Signal chain (48 kHz mono, 10 ms blocks)

1. Input trim + DC blocker (input meter)
2. High-pass 80 Hz, 18 dB/oct
3. DeepFilterNet3-LL (no attenuation limit, post-filter β 0.02), on the inference worker, plus
   Silero VAD
4. Voice gate decision (Silero decides, level and a transient/voicing check can only veto),
   then the 200 ms look-ahead delay
5. Downward expander (floor + 8 dB, 1:2, ≤ 12 dB)
6. De-hiss (two dynamic high shelves keyed on the raw mic's hiss floor)
7. Mud cut −1 dB @ 350 Hz (optional boxy cut @ 900 Hz)
8. De-esser, split band, auto threshold, ≤ 6 dB
9. Compressor 3:1, 10/100 ms, 6 dB knee, auto make-up (gain-reduction meter)
10. Warmth +4.5 dB low shelf @ 180 Hz, presence +2.4 dB @ 3 kHz (air off by default)
11. Parallel saturation 24 %
12. Leveler −18 dBFS RMS, ±6 dB, 2 s, learns only on confirmed speech
13. True-peak limiter −1 dBTP, 1.5 ms look-ahead, 50 ms release (output meter)
14. Voice gate gain, the last multiply: raised-cosine 8 ms in / 60 ms out, exactly 0.0 when
    closed (see DECISIONS, "Voice-only gate (1.3)")

Every stage has a click-free bypass (`BypassFade`), every parameter is smoothed, and there is a
time-aligned global A/B bypass.

## Threads and real-time rules

| Thread | Does | Never does |
|---|---|---|
| **Audio** (MMCSS "Pro Audio", EcoQoS off) | WASAPI events → `StreamAdapter` → `Engine::process_block` → render | allocate, lock, log, file I/O, syscalls other than WASAPI and event waits |
| **Inference worker** | DeepFilterNet + Silero for block *n−1* while the audio thread handles block *n* | touch WASAPI |
| **Control** (backend) | device notifications, stream rebuilds, session watcher, idle detection, dropping old streams | real-time work |
| **UI** (Tauri) | `Controller` calls, meter draining, persistence | anything on the audio path |

How the audio thread stays allocation-free:

* Parameters: `ArcSwap<EngineParams>` + a generation counter; the audio thread copies the
  (`Copy`) struct when the generation changes. Every backend calls
  `BlockProcessor::prepare_thread` before its loop so `arc_swap`'s one-off per-thread node is
  allocated then, not on the first parameter change mid-call.
* Meters: an `rtrb` SPSC ring of `MeterFrame` (Copy) → UI.
* ML model swaps (preset changes DFN3-LL ↔ DFN3 ↔ RNNoise): built on the UI side, passed through
  an `rtrb` ring, cross-faded in, and the old model is returned through a "graveyard" ring and
  dropped by `Controller::housekeeping` — never freed on the audio thread.
* Device rebuilds: the control thread builds the new `Stream` (and any resampler for its rate)
  and passes it in; the old one goes back through a garbage ring.
* Inference: tract allocates per call, so DeepFilterNet always runs on the worker; results come
  back with sequence numbers, and a late block fades to silence (no raw audio leaks into the
  call; counted as `late_blocks`).
* A counting global allocator in `tests/soak.rs` asserts zero allocations on the audio thread
  across simulated hours with device unplugs, format changes and parameter fuzzing.

## Latency budget (default preset)

| Part | ms |
|---|---|
| DeepFilterNet3-LL algorithmic | 10.0 |
| Worker pipeline (one block) | 10.0 |
| Gate look-ahead | 200.0 |
| Limiter look-ahead + TP filter | 1.8 |
| **In-engine total** | **≈ 222** |
| + output ring target (drift headroom) | 10 |
| + device periods (IAudioClient3: ~2–3 ms each, standard: 10 ms each) | 5–20 |

The readout in the app is computed from the same numbers the engine uses
(`Controller::latency_report`), and `resona-cli eval` checks it against an impulse measurement
(±1 ms).

## Device independence and testing

`StreamAdapter` is shared verbatim by the WASAPI backend and the virtual backend. The virtual
backend is a discrete-event simulator with independent capture/render clocks (ppm drift),
callback jitter, unplug/replug and capture format changes (48 k → 16 k Bluetooth → 44.1 k). This
is how CI covers the exact code that runs on Windows without audio hardware.
