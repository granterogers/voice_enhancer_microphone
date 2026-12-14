#!/usr/bin/env bash
# Release notes from Conventional Commits between the previous tag and $1 (default HEAD).
# Usage: scripts/release-notes.sh v0.2.0 > notes.md
set -euo pipefail
to="${1:-HEAD}"
prev="$(git describe --tags --abbrev=0 "${to}^" 2>/dev/null || true)"
range="${prev:+$prev..}$to"
repo_url="https://github.com/${GITHUB_REPOSITORY:-granterogers/voice_enhancer_microphone}"

declare -A title=(
  [feat]="Features" [fix]="Fixes" [perf]="Performance" [docs]="Documentation"
  [test]="Tests" [ci]="Build and CI" [build]="Build and CI" [refactor]="Internal"
  [chore]="Internal" [style]="Internal"
)
order=(feat fix perf docs test ci refactor other)
declare -A items=()
breaking=""

while IFS=$'\t' read -r sha subject; do
  [[ -z "$sha" ]] && continue
  if [[ "$subject" =~ ^([a-z]+)(\([^\)]*\))?(!)?:\ (.*)$ ]]; then
    type="${BASH_REMATCH[1]}"; scope="${BASH_REMATCH[2]}"; bang="${BASH_REMATCH[3]}"; text="${BASH_REMATCH[4]}"
    scope="${scope#(}"; scope="${scope%)}"
    line="- ${scope:+**$scope:** }$text ([\`${sha:0:7}\`]($repo_url/commit/$sha))"
    [[ -n "$bang" ]] && breaking+="$line"$'\n'
    key="$type"; [[ -z "${title[$type]:-}" ]] && key=other
    [[ "$key" == build ]] && key=ci
    [[ "$key" == chore || "$key" == style ]] && key=refactor
  else
    [[ "$subject" =~ ^Merge ]] && continue
    line="- $subject ([\`${sha:0:7}\`]($repo_url/commit/$sha))"; key=other
  fi
  items[$key]+="$line"$'\n'
done < <(git log --no-merges --format='%H%x09%s' "$range")

echo "## What's changed${prev:+ since $prev}"
echo
if [[ -n "$breaking" ]]; then printf '### Breaking changes\n\n%s\n' "$breaking"; fi
for k in "${order[@]}"; do
  [[ -z "${items[$k]:-}" ]] && continue
  if [[ "$k" == other ]]; then h="Other changes"; else h="${title[$k]}"; fi
  printf '### %s\n\n%s\n' "$h" "${items[$k]}"
done
sha="${SHA256:-}"
setup_sha="${SETUP_SHA256:-}"
cat <<NOTE
### Install

1. Download **\`Resona-Setup.exe\`** below and run it: Next, Install, done. It installs for your
   Windows account only, so there's no admin prompt, and you can remove it from Settings → Apps.
2. No [VB-CABLE](https://vb-cable.com) yet? Click **Install VB-CABLE** in Resona's setup: it
   downloads VB-Audio's own package and opens their installer (VB-CABLE is donationware).
   Then pick **Resona Microphone** as the microphone in Teams, Zoom or Meet.
3. Windows SmartScreen may warn about an unknown publisher because builds are not code-signed yet:
   choose **More info → Run anyway**.

Or in one command from PowerShell (same install, no clicks):

\`\`\`powershell
irm https://granterogers.github.io/voice_enhancer_microphone/install.ps1 | iex
\`\`\`

Prefer no installer? **\`Resona.exe\`** is the same app as a single portable file; run it from any
folder you can write to. Every copy keeps itself up to date.
NOTE
echo
echo "Third-party licences (including libopus, BSD-3-Clause): [docs/THIRD_PARTY_NOTICES.md](${repo_url}/blob/main/docs/THIRD_PARTY_NOTICES.md)."
if [[ -n "$setup_sha" ]]; then
  printf '\nSHA-256 of `Resona-Setup.exe`: `%s`\n' "$setup_sha"
fi
if [[ -n "$sha" ]]; then
  # The app's updater and install.ps1 read this exact line.
  printf '\nSHA-256 of `Resona.exe`: `%s`\n' "$sha"
fi
if [[ -n "$sha$setup_sha" ]]; then
  printf '\n(check in PowerShell with `Get-FileHash .\\Resona-Setup.exe`)\n'
fi
