# Tuning

How each stage is set by default, why, and what to change for an unusual room or mic. Values
are the "Quiet room" preset; other presets are listed in `crates/resona-engine/src/params.rs`.

## Before anything else: Calibrate

Settings → **Calibrate for this room** (or the onboarding step) listens for 3 s of silence, then
3 s of normal speech. It:

1. sets the gate's **noise floor** (90th percentile of the silence);
2. measures **your voice level** and seeds the talker-relative threshold;
3. suggests an **input trim** that brings your speech to about −20 dBFS RMS. *Apply* adds it to
   the current trim.

Calibrate again when you move rooms or change microphones.

## Signal chain

| Stage | Default | Notes |
|---|---|---|
| Input trim | 0 dB | Set by Calibrate. Leave speech around −20 dBFS; the leveler only corrects ±6 dB. |
| High-pass | 80 Hz, on | 100 Hz for laptop mics and Bluetooth (presets do this). |
| AI noise removal | DFN3-LL, attenuation limit 35 dB | Lower the limit (20–25 dB) if your voice sounds thin or "underwater"; raise it (45–55 dB) for loud rooms. *Studio* uses full DFN3 (+20 ms latency). *Battery saver* uses RNNoise. |
| Voice gate | open at floor + 10 dB or VAD ≥ 0.5; stay while VAD ≥ 0.35 | See below. |
| Mud cut | −3 dB @ 300 Hz | Boxy cut (−2 dB @ 900 Hz) for small rooms (Café enables it). |
| Warmth / Presence / Air | +2 dB @ 150 Hz / +3 dB @ 4 kHz / +2 dB @ 11 kHz | "Voice polish" scales all three. |
| De-esser | up to 6 dB | Off for Bluetooth (already band-limited). |
| Compressor | −24 dB, 3:1, 8/80 ms, 6 dB knee | *Studio* 4:1 @ −26 dB for a broadcast sound; *Speaker mode* 2:1. |
| Saturation | 15 % | Off for *Speaker mode* and *Battery saver*. |
| Leveler | −18 dBFS RMS (K-weighted), ±6 dB, 2 s | Learns only while the gate is open. Café uses ±12 dB, because removing babble also takes energy out of your voice. |
| Limiter | −1 dBFS true-peak, 1.5 ms look-ahead | |

## Voice gate (auto-mute)

| Parameter | Default | Effect |
|---|---|---|
| Open above noise floor | +10 dB | Lower if quiet speech is cut; raise if background noise opens the gate. "Mic sensitivity" in Simple view moves this together with the VAD thresholds. |
| Voice confidence to open / stay | 0.50 / 0.35 | Silero VAD probability. |
| Ignore voices quieter than you by | 26 dB (Café 16, Co-working 18) | After Calibrate (or a few sentences of speech) the gate knows your level and ignores energy far below it. Smaller = rejects closer voices, but risks your own quiet words. 0 = off. |
| Pre-roll (look-ahead) | 10 ms | Plus a raw-input onset detector that opens up to ~20 ms earlier for plosives. |
| Attack / Hold / Release | 2 / 400 / 200 ms | Longer hold for slow talkers; shorter release for a tighter sound. |
| Duck depth | −30 dB | How quiet "Listening…" is. *Speaker mode* uses −15 dB to keep the call's echo canceller fed. |
| Full mute after | 2.5 s | Then true digital silence (or comfort noise if enabled). |

### Troubleshooting

* **First syllable cut off.** Recalibrate; lower "Open above noise floor" by 2–3 dB; check the trim
  puts your speech near −20 dBFS on the "Your mic" meter.
* **Gate opens for keyboard or clicks.** Raise "Open above noise floor"; make sure Calibrate ran in
  the real room. Single clicks shouldn't open it: the energy rule needs three frames, or two strong
  sustained ones.
* **Gate opens for colleagues or café chatter.** Use the *Café* or *Co-working* preset; lower
  "Ignore voices quieter than you by" towards 14–16 dB; recalibrate *while speaking at your normal
  level*.
* **Voice sounds processed.** Lower the attenuation limit to 25 dB and "Voice polish" to Subtle.
* **Echo complaints on laptop speakers.** Use *Speaker mode* (Resona suggests it when your mic isn't
  a headset).

## Latency budget (DFN3-LL)

| Part | ms |
|---|---:|
| DFN3-LL algorithmic | 10 |
| Inference hand-off (worker thread) | 10 |
| Gate look-ahead | 10 |
| Limiter look-ahead | 1.8 |
| **Engine total** | **31.8** |
| Device buffers (WASAPI, typical) | +3 … 20 |

The Advanced panel shows the live breakdown.
