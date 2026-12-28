# Tuning

How each stage is set by default, why, and what to change for an unusual room or mic. Values
are the "Quiet room" preset; other presets are listed in `crates/resona-engine/src/params.rs`.

## Before anything else: Calibrate

**Recalibrate** on the main screen (or the setup step) starts at once: 3 s of silence while the
sentence to read is already on screen, then it waits for your first word (up to 15 s) and listens
for 4 s from there. Then it applies the result and closes by itself. It:

1. sets the gate's **noise floor** (90th percentile of the silence);
2. measures **your voice level** and seeds the talker-relative threshold;
3. adds an **input trim** that brings your speech to about −20 dBFS RMS to the current trim.

If it never hears you, it keeps the room measurement, changes nothing about your voice, and offers
*Try again*.

Calibrate again when you move rooms or change microphones.

## Signal chain

| Stage | Default | Notes |
|---|---|---|
| Input trim | 0 dB | Set by Calibrate. Leave speech around −20 dBFS; the leveler only corrects ±6 dB. |
| High-pass | 80 Hz, on | 100 Hz for laptop mics and Bluetooth (presets do this). |
| AI noise removal | DFN3-LL; 24 dB attenuation limit while you talk, none between words | Lower it ("Background noise removal" slider) if your voice sounds thin or "underwater"; the **Voice check** measures this. Between words the gate is silent whatever the setting. *Battery saver* uses RNNoise. |
| Voice gate | opens on 70 ms of VAD ≥ 0.6 (level can only veto); stays while VAD ≥ 0.35; exactly silent when closed | See below. |
| De-hiss | up to −15 dB above 4.5 kHz and 10 kHz | Turns the top down to the mic's own hiss floor between the louder parts of words; opens in 2 ms for "s" sounds. Deeper (20–25 dB) for very hissy mics; off if your voice sounds dull. |
| Mud cut | −1 dB @ 350 Hz | Boxy cut (−2 dB @ 900 Hz) for small rooms (Café enables it). |
| Warmth / Presence / Air | +4.5 dB @ 180 Hz / +2.4 dB @ 3 kHz / air off | "Voice warmth" moves warmth (1–6 dB), presence (1–3 dB) and saturation together. Air (+2 dB @ 11 kHz) is off by default because it mostly brightens hiss. |
| De-esser | up to 6 dB | Off for Bluetooth (already band-limited). |
| Compressor | −24 dB, 3:1, 10/100 ms, 6 dB knee | *Studio* 4:1 @ −26 dB for a broadcast sound; *Speaker mode* 2:1. |
| Saturation | 24 % | Off for *Speaker mode* and *Battery saver*. |
| Leveler | −18 dBFS RMS (K-weighted), ±6 dB, 2 s | Learns only on confirmed speech. Café uses ±12 dB, because removing babble also takes energy out of your voice. |
| Limiter | −1 dBFS true-peak, 1.5 ms look-ahead | |

## Voice gate (auto-mute)

| Parameter | Default | Effect |
|---|---|---|
| Voice confidence to open / stay | 0.60 / 0.35 | Silero VAD probability; the "Mic sensitivity" control moves both. Only the voice detector can open the gate. |
| Voice needed before opening | 70 ms | How long the detector must be sure. Longer rejects more non-voice sounds but needs more look-ahead. |
| Open above noise floor | +12 dB | A veto: below this the gate never opens, however sure the detector is. Calibrate sets the floor for your room. |
| Ignore voices quieter than you by | 26 dB (Café 16, Co-working 18) | After Calibrate (or a few sentences of speech) the gate knows your level and ignores energy far below it. Smaller = rejects closer voices, but risks your own quiet words. 0 = off. |
| Look-ahead | 200 ms (80–300) | The audio is delayed so the gate can open *before* the word it has just recognised; this is most of Resona's latency. |
| Fade in / Hold / Fade out | 8 / 250 / 60 ms | Raised-cosine fades. Longer hold for slow talkers. The gate stays open at least 200 ms. |
| Block snaps, claps and clicks | on | Sharp sounds that rise ≥ 18 dB in 1 ms and die away within 40 ms block opening for 120 ms; opening also needs a pitched (voiced) sound. |
| Push down room noise between words | on | A downward expander 8 dB above the noise floor (1:2, at most 12 dB) while the gate is open. |

When the gate is closed the call gets exact digital silence: no ducking, no comfort noise.

### Troubleshooting

* **First syllable cut off.** Recalibrate; raise "Mic sensitivity"; raise the look-ahead to
  200 ms; check the trim puts your speech near −20 dBFS on the "Your mic" meter.
* **Gate opens for keyboard or clicks.** Make sure "Block snaps, claps and clicks" is on and
  Calibrate ran in the real room. Energy alone never opens the gate, so this should be rare.
* **Gate opens for colleagues or café chatter.** Use the *Café* or *Co-working* preset; lower
  "Ignore voices quieter than you by" towards 14–16 dB; recalibrate *while speaking at your normal
  level*.
* **A video, the TV or a colleague gets through.** Turn on **Only my voice** (Your voice card). If
  it asks, recalibrate or do a voice check on *this* microphone so Resona learns how you sound on
  it. A new voice can still slip through for about half a second, and anyone talking *over* you
  comes through with you.
* **Only my voice cuts you off.** Recalibrate with the mic you use for calls, reading at your normal
  call level. Each calibration adds to what it knows. If it keeps happening, turn Only my voice
  off and let us know (Export diagnostics; it never contains audio).
* **Voice sounds processed.** Run the **Voice check** (main screen): it measures how much the noise removal changes your voice and suggests settings. Otherwise turn "Background noise removal" down and "Voice warmth" to Natural. Flip **Resona effects** off in Hear yourself to judge the mic itself.
* **Hiss under your voice.** Check De-hiss is on (expert controls); raise its depth to 20–25 dB; turn the input trim down if your mic's gain is maxed out (cheap mics hiss most at full gain).
* **Echo complaints on laptop speakers.** Use *Speaker mode* (Resona suggests it when your mic isn't
  a headset).

## Latency budget (DFN3-LL)

| Part | ms |
|---|---:|
| DFN3-LL algorithmic | 10 |
| Inference hand-off (worker thread) | 10 |
| Gate look-ahead | 200 |
| Limiter look-ahead | 1.8 |
| **Engine total** | **≈ 222** |
| Device buffers (WASAPI, typical) | +3 … 20 |

The Advanced panel shows the live breakdown.
