# Visual style

Resona should feel like a piece of studio hardware that happens to live in your tray: calm,
dark, precise, with one living element — the orb — that tells you everything at a glance.

## Principles

1. **One glance.** The orb's colour and motion answer "am I live?" from across the room.
2. **Quiet chrome.** Panels recede (low-contrast surfaces, thin hairlines); signal is the colour.
3. **Precise numbers.** Tabular figures for every dB, ms and %. Units always shown.
4. **Motion with meaning.** Animate state changes (150–250 ms, ease-out), never decoration.
   Respect `prefers-reduced-motion`: the orb stops breathing and transitions become fades.
5. **Accessible by default.** WCAG 2.2 AA contrast for text (≥ 4.5:1), visible focus rings,
   every control reachable by keyboard, state never conveyed by colour alone (label + icon).

## Colour

Dark theme only (calls happen in every lighting condition; a dark UI never flashes on a shared
screen).

| Token | Value | Use |
|---|---|---|
| `--bg` | `#0B0D12` | Window background |
| `--surface-1` | `#12151C` | Cards |
| `--surface-2` | `#181C25` | Raised controls, slider tracks |
| `--hairline` | `rgba(255,255,255,0.07)` | Borders, dividers |
| `--text` | `#E8EAF0` | Primary text (15.9:1 on `--bg`) |
| `--text-2` | `#A3A9B8` | Secondary text (7.9:1) |
| `--text-3` | `#7B8294` | Tertiary, units (4.9:1) |
| `--live` | `#3DDBB8` | Gate open / live (teal) |
| `--live-2` | `#5B8CFF` | Gradient partner (azure) |
| `--hold` | `#2FA58C` | Hold |
| `--duck` | `#6A6FD8` | Ducked (indigo) |
| `--muted` | `#3A4152` | Auto-muted |
| `--manual` | `#FF5A6A` | Manual mute (coral red) |
| `--warn` | `#FFB547` | Warnings (VB-CABLE missing, high CPU) |
| `--focus` | `#8FB3FF` | Focus ring |

Meters use a three-stop gradient `--live → #B6F09C → --warn` with the top 3 dB in `--manual`.

## Type

* **Inter** (SIL OFL 1.1, bundled via `@fontsource-variable/inter`, no network) for UI;
  `font-feature-settings: "tnum" 1, "cv11" 1` on numbers.
* **JetBrains Mono** (OFL) for the diagnostics view only.
* Scale: 12 / 13 / 15 / 20 / 28 px; weights 400 / 500 / 600. Letter-spacing −0.01em above 20 px.

## Layout

* Main window 440 × 760 (Simple); Advanced opens a 480 px side panel (window 920 × 760).
* 8 px grid; card radius 16; control radius 10; pill radius 999.
* Main screen, top to bottom: header (wordmark · "Live in Teams" pill · settings), the orb with
  the state label and hint, the Mute button, "Your mic" and "What others hear" bars side by side,
  then three cards: **Your voice** (two sliders with an icon and a one-line explanation each, and
  Recalibrate), **Hear yourself** (listen switch, Raw mic / With Resona, delay, where it's
  playing, turn Resona off to compare, a link to record and simulate a call) and **Microphone and
  speakers** (Windows default devices with level bars, volume and mute). The tray icon opens this
  window; there is no second window. Footer: mic → your calls (CABLE Output). Orb,
  state, mute and meters stay above the fold at 440 × 760; the cards scroll. Expert controls
  (Settings) add the side panel, preset chips, dBFS readouts, latency and CPU.

## The orb

A 184 px canvas circle with a soft radial gradient and an outer glow.

| Gate state | Colour | Motion |
|---|---|---|
| Open | `--live` → `--live-2` | Radius and glow follow the output level (fast attack, 120 ms release) |
| Hold | `--hold` | Level-following, glow fading |
| Ducked | `--duck` at 60 % | Slow breathing (4 s) |
| Muted (auto) | `--muted` | Very slow breathing (6 s), no glow |
| Manual mute | `--manual` ring, dark core, slash glyph | Static |
| Bypass (A/B) | Outline only | Static |

The label under the orb always names the state in words ("Live", "Listening…", "Auto-muted",
"Muted", "Bypassed").

## Iconography

Lucide-style 1.75 px strokes, 20 px default, drawn inline as SVG (no icon font, no network).

## Copy

Plain language, sentence case, no jargon in Simple view ("Noise removal", not "Attenuation
limit"). Advanced view uses the precise names with units.

## Website

`/site` uses the same tokens, Inter and the orb gradient, at a reading scale (17 px body, fluid
headings). The hero's waveform is a slow, speech-shaped animation drawn in the live gradient (a
still frame under `prefers-reduced-motion`). The before/after player shows both waveforms, the one
you hear in `--live`, the other grey; the A/B switch is the same pill radiogroup as the app's.
