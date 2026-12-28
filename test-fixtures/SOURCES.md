# Test audio sources

No recorded or copyrighted audio is used. Everything is generated in CI:

| Material | How | Licence |
|---|---|---|
| Speech | `generate.sh` (espeak-ng, Linux) or `generate.ps1` (Windows SAPI) speaking `sentences.txt` | Text written for this project (MIT) |
| Café babble | Several overlapping TTS voices speaking `babble.txt`, mixed at −15 dB and low-passed | same |
| Only-my-voice scene | `generate.sh` only: "you" is espeak-ng `en-us+f2` reading `sentences.txt`, the "TV" is `en-us+m3` / `en-us+m7` reading `babble.txt`; `gen-fixtures` alternates them over office noise (`voiceid_scene.wav`, enrolment in `voiceid_enrol.wav`). `generate.ps1` doesn't make it, so the scene is skipped on Windows. | same |
| White / pink / brown noise, keyboard clicks, HVAC hum, door slams, laughter-level peaks | Synthesised by `resona-cli gen-fixtures` | MIT |
| Fallback speech | `resona_engine::testsig::voice_like` (formant synthesiser) when no TTS engine is available | MIT |

`resona-cli gen-fixtures` mixes speech with each noise scene at 20, 10, 5 and 0 dB SNR and writes a
`manifest.json` with the exact speech onset and offset times, so every metric has ground truth.
