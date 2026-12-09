# Test audio sources

No recorded or copyrighted audio is used. Everything is generated in CI:

| Material | How | Licence |
|---|---|---|
| Speech | `generate.sh` (espeak-ng, Linux) or `generate.ps1` (Windows SAPI) speaking `sentences.txt` | Text written for this project (MIT) |
| Café babble | Several overlapping TTS voices speaking `babble.txt`, mixed at −15 dB and low-passed | same |
| White / pink / brown noise, keyboard clicks, HVAC hum, door slams, laughter-level peaks | Synthesised by `resona-cli gen-fixtures` | MIT |
| Fallback speech | `resona_engine::testsig::voice_like` (formant synthesiser) when no TTS engine is available | MIT |

`resona-cli gen-fixtures` mixes speech with each noise scene at 20, 10, 5 and 0 dB SNR and writes a
`manifest.json` with the exact speech onset and offset times, so every metric has ground truth.
