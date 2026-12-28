#!/usr/bin/env bash
# Synthesize speech for the test fixtures with espeak-ng (Linux). Output: test-fixtures/generated/tts/
# All text is original and written for this project; no copyrighted audio is used.
set -euo pipefail
cd "$(dirname "$0")"
out=generated/tts
mkdir -p "$out"
command -v espeak-ng >/dev/null || { echo "espeak-ng not installed (sudo apt-get install espeak-ng)"; exit 1; }
voices=("en-us+m3" "en-gb+f3" "en-us+f2" "en-gb+m1")
rates=(150 165 175 160)
i=0
while IFS= read -r line; do
  [ -z "$line" ] && continue
  v=${voices[$((i % ${#voices[@]}))]}; r=${rates[$((i % ${#rates[@]}))]}
  espeak-ng -v "$v" -s "$r" -w "$out/speech_$(printf %02d $i).wav" "$line"
  i=$((i+1))
done < sentences.txt
j=0
while IFS= read -r line; do
  [ -z "$line" ] && continue
  v=${voices[$(((j + 1) % ${#voices[@]}))]}
  espeak-ng -v "$v" -s 170 -w "$out/babble_$(printf %02d $j).wav" "$line"
  j=$((j+1))
done < babble.txt
# "Only my voice": the user (one voice) and another voice (a video, the TV), espeak voices the
# speaker-embedding model tells apart (same voice ≈ 0.8, these others ≤ 0.4).
k=0
while IFS= read -r line; do
  [ -z "$line" ] && continue
  espeak-ng -v "en-us+f2" -s 165 -w "$out/voiceid_me_$(printf %02d $k).wav" "$line"
  k=$((k+1))
done < sentences.txt
tv=("en-us+m3" "en-us+m7")
k=0
while IFS= read -r line; do
  [ -z "$line" ] && continue
  espeak-ng -v "${tv[$((k % 2))]}" -s 175 -w "$out/voiceid_tv_$(printf %02d $k).wav" "$line"
  k=$((k+1))
done < babble.txt
echo "generated $i speech and $j babble clips (plus voice-ID clips) in $out"
