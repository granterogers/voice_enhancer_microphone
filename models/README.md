# Models

| File | Source | Licence | In repo? |
|---|---|---|---|
| `DeepFilterNet3_ll_onnx.tar.gz` | [Rikorose/DeepFilterNet](https://github.com/Rikorose/DeepFilterNet) `v0.5.6/models/` | Repository is MIT OR Apache-2.0. The weights' licence is not stated separately; see [issue #717](https://github.com/Rikorose/DeepFilterNet/issues/717). | No, fetched by `fetch.sh` / `fetch.ps1` (SHA-256 pinned) |
| `DeepFilterNet3_onnx.tar.gz` | same | same | No, fetched |
| `3dspeaker_speech_campplus_sv_en_voxceleb_16k.onnx` | 3D-Speaker [`iic/speech_campplus_sv_en_voxceleb_16k`](https://www.modelscope.cn/models/iic/speech_campplus_sv_en_voxceleb_16k) (CAM++ trained on VoxCeleb), ONNX export from [k2-fsa/sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx/releases/tag/speaker-recongition-models) | Apache-2.0 (model card and sherpa-onnx); VoxCeleb is CC BY 4.0 | No, fetched (SHA-256 pinned) |
| `silero_vad_v6.2_16k_frozen.onnx` | [snakers4/silero-vad](https://github.com/snakers4/silero-vad) `v6.2/src/silero_vad/data/silero_vad_16k_op15.onnx` (sha256 `7ed98ddb…2c49`) | MIT | **Yes** (1.3 MB, derived) |

## Fetching

```bash
models/fetch.sh          # Linux/macOS
```

```powershell
pwsh models/fetch.ps1    # Windows
```

Files land in `models/dl/` (git-ignored). `resona-ai` looks there at runtime, or in
`$RESONA_MODELS_DIR`, or next to the executable (`models/`). Release builds embed the archives and the speaker model
(`--features resona-ai/embed-models`).

## Why the speaker model runs on fixed one-second windows

tract can't plan CAM++ with a symbolic number of frames (a `Slice` in the context-aware layers
fails to type), so `resona-ai::speaker` fixes the input to `[1, 98, 80]`: one second of 80-band
Kaldi fbank (25 ms window, 10 ms shift, global mean removed). Shorter clips are tiled to fill it;
longer ones are cut into one-second windows whose unit-length embeddings are averaged. One window
takes about 60 ms on one core, on the speaker-ID thread, never on the audio thread.

## Why the Silero graph is "frozen"

The upstream ONNX export contains tracer-generated `If` nodes whose conditions depend only on
tensor shapes (8 kHz vs 16 kHz paths). tract types both branches and rejects them because they
disagree on rank. `tools/silero_inline_if.py` fixes the input to `[1, 576]` (512 samples plus 64 of
context), evaluates each condition once with onnxruntime, splices in the branch that's taken, and
checks the result is numerically identical (atol 1e-6) to the original on random inputs. Regenerate
with:

```bash
pip install onnx onnxruntime numpy
python3 models/tools/silero_inline_if.py silero_vad_16k_op15.onnx models/silero_vad_v6.2_16k_frozen.onnx
```
