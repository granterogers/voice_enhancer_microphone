#!/usr/bin/env bash
# Fetch the DeepFilterNet3 model archives and the CAM++ speaker model into models/dl and verify
# their SHA-256.
# Models are not committed to the repository (size; see models/README.md for licences).
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p dl
BASE="https://raw.githubusercontent.com/Rikorose/DeepFilterNet/v0.5.6/models"
fetch() {
  local name="$1" sha="$2" base="${3:-$BASE}"
  if [ -f "dl/$name" ] && echo "$sha  dl/$name" | sha256sum -c --status 2>/dev/null; then
    echo "ok   $name (cached)"; return
  fi
  curl -fsSL --retry 4 --retry-delay 3 -o "dl/$name.part" "$base/$name"
  echo "$sha  dl/$name.part" | sha256sum -c --status || { echo "checksum mismatch for $name" >&2; exit 1; }
  mv "dl/$name.part" "dl/$name"
  echo "got  $name"
}
fetch DeepFilterNet3_ll_onnx.tar.gz 5998e58e8ba0e09bb76986ef97b84afa065a571ef282d4a1222f341e3251cf3a
fetch DeepFilterNet3_onnx.tar.gz    c94d91f70911001c946e0fabb4aa9adc37045f45a03b56008cb0c8244cb63616
# 3D-Speaker CAM++ (VoxCeleb, Apache-2.0), ONNX export from sherpa-onnx (Apache-2.0).
fetch 3dspeaker_speech_campplus_sv_en_voxceleb_16k.onnx 98daf9bcf1c8abf3db374fec4c27a5eda7c58705bb3f180d057b085a72a88bb5 \
  "https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-recongition-models"
