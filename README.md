# Resona

[![Download for Windows](https://img.shields.io/github/v/release/granterogers/voice_enhancer_microphone?label=Download%20for%20Windows&logo=windows&color=3ddbb8)](https://github.com/granterogers/voice_enhancer_microphone/releases/latest)
[![CI](https://github.com/granterogers/voice_enhancer_microphone/actions/workflows/ci.yml/badge.svg)](https://github.com/granterogers/voice_enhancer_microphone/actions/workflows/ci.yml)
[![Website](https://img.shields.io/badge/website-resona-5b8cff)](https://granterogers.github.io/voice_enhancer_microphone/)

**Sound clear in every call.** Resona sits between your real microphone and Teams, Zoom or Meet on
Windows 11. It removes background noise with on-device AI, mutes you automatically when you stop
talking, and gives your voice a broadcast polish — in about 32 ms, entirely on your PC.

<p align="center">
  <img src="site/public/screenshots/simple-open.png" width="300" alt="Resona's main window: a glowing teal orb labelled Live, a mute button, two level bars and the Your voice sliders">
  &nbsp;
  <img src="site/public/screenshots/advanced.png" width="560" alt="Resona with expert controls on: a side panel with input, AI noise removal, de-hiss and voice gate controls">
</p>

## What it does

* **AI noise removal** — [DeepFilterNet3](https://github.com/Rikorose/DeepFilterNet) (low-latency
  model by default) removes keyboards, fans, traffic and dogs. RNNoise for battery saving.
* **Voice-only gate** — only your voice opens the mic (Silero VAD decides; finger snaps,
  claps and key clicks are rejected), and between sentences the call gets digital silence,
  exactly zero. It looks 200 ms ahead so first syllables aren't clipped, and learns your level
  so quieter background voices don't open it.
* **Only my voice** — Resona learns how you sound while you calibrate (or do a voice check) and
  keeps other voices out of your call: a YouTube video, the TV, a colleague nearby. A small
  speaker-recognition model ([3D-Speaker CAM++](https://github.com/modelscope/3D-Speaker)) checks
  every quarter second of speech against your voiceprint on a background thread; another voice
  keeps the gate shut and a late verdict cuts what is still in the 200 ms look-ahead. A new voice
  can slip through for its first half second or so, and a voice talking *over* you comes through
  with you. One voiceprint per microphone (512 numbers, never audio), kept on your PC; Settings →
  *Forget my voice* deletes them.
* **Broadcast voice chain** — high-pass, mud/boxiness cuts, warmth, presence, air, de-esser,
  compressor, gentle saturation, a −18 dBFS leveler and a true-peak limiter.
* **Made for calls** — global mute hotkey (Ctrl+Alt+M), A/B compare with the raw mic, "Live in
  Teams" indicator, presets (Quiet room, Café, Co-working, Speaker mode, Bluetooth, Studio,
  Battery saver), Wi-Fi-based preset switching, "Hear yourself" — a live monitor (as fast as
  possible, or delayed up to 5 s so you can talk, then listen) and a 10-second before/after
  test, both playable **as a caller would hear you** on a Teams/Zoom/Meet call, a weak
  connection or a phone line — plus tray and start with Windows.
* **One window** — click the tray icon and everything is on one screen: Resona's live state and
  level meters, your voice settings, "Hear yourself" (with a big **Resona effects On/Off** switch
  so you can flip between the bare microphone and Resona while you listen), and your Windows microphone and speakers or headphones,
  with a level bar per device and volume and mute for both.
* **Voice check** — read a few sentences and Resona tells you, in plain words, how good your
  microphone is (level, background noise, Bluetooth-style narrow sound, boomy or thin) and what
  its own processing does to your voice (watery noise removal, cut-off words, dropouts), lets you
  hear the raw mic and the result side by side, suggests better settings and checks again.
* **Private** — no audio leaves your PC, no account, no telemetry ([privacy](docs/PRIVACY.md)).
* **Keeps itself up to date** — checks GitHub for the latest release shortly after start-up and
  every hour, installs it in the background and switches over only when you're not in a call
  (Settings → *Update automatically*, with the last check and a *Check now* button).

## Install

1. Download **`Resona-Setup.exe`** from [Releases](https://github.com/granterogers/voice_enhancer_microphone/releases/latest)
   and run it: Next, Install, done. It installs for your Windows account
   into `%LOCALAPPDATA%\Resona`, adds Resona to the Start menu and to **Settings → Apps**, and
   starts it. If [VB-CABLE](https://vb-cable.com) (free donationware virtual audio cable by
   VB-Audio) isn't installed yet, the installer sets it up too: it downloads VB-Audio's own
   package from vb-audio.com, checks it, and opens VB-Audio's installer — say *Yes* to Windows,
   click *Install Driver*. (VB-CABLE's licence doesn't allow installing it silently from another
   installer, so that one click is VB-Audio's.)
2. Follow the 1-minute setup. If VB-CABLE still isn't there (you skipped it, or Windows wants a
   restart first), setup and the banner offer **Install VB-CABLE**, which does the same.
3. Choose **Resona Microphone (VB-Audio Virtual Cable)** as the microphone in your call app.
   Resona renames VB-CABLE's "CABLE Output" to that, and switches off the extra
   "CABLE In 16ch" speaker VB-CABLE adds (Settings → *Call apps show "Resona Microphone"*
   turns this off; uninstalling Resona gives VB-CABLE its own names back).

**One command instead** (PowerShell): the same install, run silently. If VB-CABLE is missing it
then opens VB-Audio's installer as above (or add `-NoCable` to skip that).

```powershell
irm https://granterogers.github.io/voice_enhancer_microphone/install.ps1 | iex
```

It downloads the latest `Resona-Setup.exe`, checks its SHA-256 against the release notes and
GitHub's own digest, installs Resona, sets up VB-CABLE if it's missing, and starts Resona. Run it
again any time to repair or update. From Command Prompt: `powershell -c "irm https://granterogers.github.io/voice_enhancer_microphone/install.ps1 | iex"`.

**No installer:** `Resona.exe` on the same release page is the same app as one portable file
(no DLLs or model files beside it; the AI models are built in). Run it from a folder you can
write to, so it can update itself. (`… | iex` with `$env:RESONA_PORTABLE=1` set does this for you.)

Every copy, installed or portable, **keeps itself up to date** from GitHub Releases.

**SmartScreen:** builds aren't code-signed yet (see [ROADMAP](docs/ROADMAP.md)), so a file
downloaded with a browser shows "Windows protected your PC — unknown publisher" when you open it.
Choose **More info → Run anyway**. The one-line install doesn't get this prompt, because files
PowerShell downloads aren't marked as coming from the internet. (With *Smart App Control* turned on,
Windows blocks unsigned apps however they arrive; signing fixes that.) The release notes list the
SHA-256 of both files; check with `Get-FileHash .\Resona-Setup.exe` in PowerShell.

**Removing it:** Settings → Apps → Resona → Uninstall (or
`& ([scriptblock]::Create((irm https://granterogers.github.io/voice_enhancer_microphone/install.ps1))) -Uninstall`). For the portable exe, turn off *Start with
Windows* in Settings, then delete `Resona.exe`. Your settings live in `%APPDATA%\app.resona.desktop`
(delete that folder too to remove them).

Listen to a before/after demo on the [website](https://granterogers.github.io/voice_enhancer_microphone/#demo).

## How it works

```mermaid
flowchart LR
  mic["Microphone"] --> cap["WASAPI capture<br/>(any rate/format)"]
  cap --> ad["Stream adapter<br/>resample · drift control"]
  subgraph audio ["Audio thread (MMCSS Pro Audio, no alloc/locks/IO)"]
    ad --> pre["Trim · DC · high-pass"]
    pre --> dfn["DeepFilterNet3-LL"]
    dfn --> gate["Voice gate<br/>Silero VAD + level<br/>+ only my voice"]
    gate --> chain["EQ · warmth · presence · air<br/>de-esser · compressor · saturation"]
    chain --> lev["Leveler −18 LUFS · true-peak limiter"]
  end
  dfn <-. "lock-free rings" .-> worker["Inference worker thread"]
  dfn <-. "16 kHz speech · verdicts" .-> vid["Speaker ID thread<br/>(CAM++)"]
  lev --> ren["WASAPI render"] --> cable["VB-CABLE"] --> app["Teams · Zoom · Meet"]
  ui["Tauri UI (Svelte)"] <-. "ArcSwap params · meter ring" .-> audio
```

A real-time audio thread (MMCSS "Pro Audio", no allocations, locks, logging or I/O) runs the DSP;
neural inference runs on a worker thread and hands results back through lock-free rings. See
[ARCHITECTURE](docs/ARCHITECTURE.md).

| | |
|---|---|
| Latency (engine) | 222 ms (DFN3-LL + the voice gate's 200 ms look-ahead), shown live in the app |
| Audio-thread p99 | 0.7 ms per 10 ms block |
| CPU | real-time factor 0.25 with DFN3-LL (a quarter of one core on a CI runner); RNNoise for low-power laptops |
| Noise removal | +12 to +17 dB SI-SDR on office/street noise at 0–10 dB SNR; exact digital silence between sentences |

Full quality, latency and timing results are in [TESTING](docs/TESTING.md). The latest eval
report is the job summary and `eval-report` artifact of the most recent
[CI run on main](https://github.com/granterogers/voice_enhancer_microphone/actions/workflows/ci.yml?query=branch%3Amain); every release
build must pass the same eval before it is published.

Testing at a glance: DSP unit and property tests, engine integration through a virtual audio
backend with clock drift and device changes, a soak test with a counting allocator (zero audio-thread
allocations; 2 h nightly), an objective eval (SI-SDR, onset preservation, silence floor, gate
chatter, loudness, latency, p99 block time) against a committed baseline, cargo-fuzz, Criterion
benchmarks, Vitest + Playwright + axe for the UI, Lighthouse for the site, and a Windows smoke test
that runs `Resona.exe --self-test` alone in an empty folder and checks it imports only Windows DLLs,
then installs, updates and uninstalls `Resona-Setup.exe` silently.

## Build from source

Requirements: Rust 1.97 (pinned in `rust-toolchain.toml`), Node 22 with npm 11, and on Windows the
MSVC build tools and WebView2 (preinstalled on Windows 11).

```bash
./models/fetch.sh                      # DeepFilterNet3 models, SHA-256 verified (PowerShell: models/fetch.ps1)
cargo test --workspace --exclude deep_filter --release
cd app && npm ci && npx tauri build    # NSIS + MSI in app/src-tauri/target/release/bundle
```

UI development without audio hardware: `cd app && npm run dev` opens the UI with a simulated host
(append `?state=muted`, `?onboarded=0`, `?advanced=1` for expert controls, `?cable=0` to explore states).

Offline tools: `cargo run --release -p resona-cli -- --help` (process WAV files, generate test
fixtures, run the eval, benchmark, self-test).

## Repository

| Path | What |
|---|---|
| `crates/resona-dsp` | DSP stages (filters, dynamics, leveler, limiter, resampler, gate) |
| `crates/resona-ai` | DeepFilterNet3 / RNNoise / Silero VAD behind `Denoiser` / `Vad` traits (tract) |
| `crates/resona-engine` | Signal chain, voice gate, presets, meters, inference worker, stream adapter, virtual backend |
| `crates/resona-wasapi` | Windows WASAPI backend, device notifications, session list, monitor player |
| `crates/resona-host` | App host: audio session lifecycle, settings, presets, Wi-Fi rules, self-test |
| `crates/resona-cli` | Offline processing, fixture generation, eval, benchmarks |
| `app/` | Svelte 5 UI + Tauri 2 desktop app (`app/src-tauri`) |
| `site/` | Website (GitHub Pages) |
| `docs/` | [Architecture](docs/ARCHITECTURE.md) · [Decisions](docs/DECISIONS.md) · [Tuning](docs/TUNING.md) · [Testing](docs/TESTING.md) · [Privacy](docs/PRIVACY.md) · [Visual style](docs/VISUAL_STYLE.md) · [Roadmap](docs/ROADMAP.md) · [Manual tests](docs/MANUAL_TEST.md) · [Third-party notices](docs/THIRD_PARTY_NOTICES.md) |

## Maintainers

* Releases: run `scripts/bump-version.sh X.Y.Z` and merge to `main`. When the version on `main`
  goes up, `release.yml` runs the eval (strict; the report stays a run artifact) and the app tests,
  builds and smoke-tests `Resona-Setup.exe` and `Resona.exe`, then creates tag `vX.Y.Z` and a GitHub
  Release with those two files and notes generated from Conventional Commits (including both SHA-256s). Installed copies pick
  it up within 6 hours. A last job starts the previous release on a Windows runner and checks that
  it updates and restarts itself onto the new one. (Pushing a `v*` tag by hand also releases.)
* Website: `pages.yml` deploys `/site` on every push to `main`. One-off setup: Settings → Pages →
  Source: **GitHub Actions**.
* Suggested branch protection for `main`: require a pull request, require the CI checks (Lint,
  Test ubuntu/windows, Eval, App UI, Desktop app, Fuzz) and the Pages build to pass, and require
  linear history.

## Licence

MIT — see [LICENSE](LICENSE). Third-party components and their licences are listed in
[THIRD_PARTY_NOTICES](docs/THIRD_PARTY_NOTICES.md). VB-CABLE is a separate product by VB-Audio
Software and is not bundled.
