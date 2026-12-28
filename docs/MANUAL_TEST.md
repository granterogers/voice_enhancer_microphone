# Manual test plan

What CI can't check: real microphones, VB-CABLE, call apps and human ears. Run before each release
on at least one desktop and one laptop. Record results (✅ / ❌ + notes) in the release notes.

**Setup:** Windows 11, VB-CABLE installed, a headset and the laptop's built-in mic, Teams or Zoom.
Use `Resona-Setup.exe` / `Resona.exe` from the release candidate (the CI artifacts `Resona-Setup` and `Resona-exe`) or the release.

## 1. Install and first run

| # | Step | Expected |
|---|---|---|
| 1.0a | Download `Resona-Setup.exe` from the release in a browser and run it (not as admin) | SmartScreen "unknown publisher" (More info → Run anyway); no UAC prompt; Next → Install → Finish with "Run Resona" ticked starts it; *Resona* in the Start menu; Settings → Apps lists Resona with the release's version |
| 1.0b | Settings → Apps → Resona → Uninstall | Resona closes and is gone from Start menu and Apps; with *Delete the application data* unticked your settings survive a reinstall |
| 1.0c | In Windows PowerShell (not admin) run `irm https://granterogers.github.io/voice_enhancer_microphone/install.ps1 \| iex` | Downloads the setup, installs silently (no SmartScreen prompt, no desktop shortcut), starts Resona; running it again says "already installed" |
| 1.1 | Copy `Resona.exe` to an empty folder (e.g. Desktop) and run it | No admin prompt; nothing else appears in that folder |
| 1.2 | First launch | Onboarding opens; orb animates; no console window |
| 1.3 | Uninstall VB-CABLE, relaunch, go to step 2 of onboarding | "VB-CABLE isn't installed yet" + Download link opens vb-audio.com |
| 1.4 | Reinstall VB-CABLE, relaunch | Step 2 shows "VB-CABLE found" |
| 1.5 | Pick the headset mic, talk | "Your mic" meter moves — also after waiting 2 min on this step, and with VB-CABLE uninstalled |
| 1.5a | Settings → Privacy & security → Microphone → turn off *Let desktop apps access your microphone*, return to step 3 | Within ~3 s: "Your mic is sending pure silence" and an *Open microphone settings* button that opens that page; turning access back on clears it |
| 1.6 | Recalibrate (also after 2 min with no call app open) | Starts at once: "Stay quiet… 3, 2, 1" with the passage already shown; "Now read this out loud" waits for you (take your time); "Keep reading… I'll finish when you stop talking" while you read, slowly or quickly — it never closes mid-sentence; about a second after your last word it closes by itself with a "Calibrated" toast. No Start or Apply buttons |
| 1.6a | After calibrating, look at **Only my voice** in the Your voice card | It's on: "Voices that aren't yours … stay out of your call" |
| 1.6b | Recalibrate and say nothing for 15 s | "I didn't hear you" with **Try again** |
| 1.7 | Finish | Main window; tray icon present |

## 2. In a call

Join a Teams/Zoom test call (Teams: Settings → Devices → "Make a test call"), microphone =
**CABLE Output (VB-Audio Virtual Cable)**.

| # | Step | Expected |
|---|---|---|
| 2.1 | Header pill | "Live in Microsoft Teams" (or Zoom) within ~2 s |
| 2.2 | Talk with a fan / keyboard / music in the room | Background inaudible in the recording; voice natural; no clipped first words |
| 2.3 | Stop talking for 1 s | Orb: Live → Listening… → Auto-muted (grey) within ~0.3 s; the call hears nothing at all (digital silence, no hiss) |
| 2.3a | Not talking: snap your fingers, clap, type, tap the desk near the mic | The orb stays Auto-muted; nothing reaches the call |
| 2.3b | Start a sentence with a soft sound ("Hello", "So…", "Fine") | The first syllable is there in full; the call hears you ~0.25 s late |
| 2.4 | Ctrl+Alt+M with the window in the background | Muted (red ring); the call hears silence within 10 ms, no click; press again to unmute |
| 2.5 | Tray menu → Mute microphone | Same as 2.4; checkmark follows |
| 2.6 | Ctrl+Alt+B (compare) | Raw mic audible in the call; orb outline; press again to return |
| 2.7 | Switch presets during speech | No clicks or dropouts |
| 2.8 | Footer latency | ≈ 230–250 ms total (engine ≈ 222 incl. the gate's 200 ms look-ahead, + device buffers) |
| 2.9 | Leave the call, wait 60 s | Label "Standing by"; the meters keep moving while the window is open; close the window to the tray and CPU drops (Task Manager) |

## 3. Devices

| # | Step | Expected |
|---|---|---|
| 3.1 | Unplug the USB/headset mic mid-call | The call keeps receiving silence (no "mic disconnected" from Teams); Resona falls back to the default communications mic within ~1 s |
| 3.2 | Plug it back | Resona returns to the remembered mic (by endpoint ID), 30 ms crossfade, no click |
| 3.3 | Change the Windows default mic | Followed only when "Windows default" is selected in Settings |
| 3.4 | Bluetooth headset (HFP, 16 kHz) | Works; Bluetooth preset sounds clear |
| 3.5 | Sleep / resume the PC | Audio resumes without restarting Resona |
| 3.6 | Disable VB-CABLE in Sound settings | Banner "VB-CABLE isn't installed"; re-enabling restores output |

## 4. Hear yourself and monitor

| # | Step | Expected |
|---|---|---|
| 4.1 | Hear yourself → Record 10 s, then Play "With Resona" / "Without Resona" | Plays through speakers/headphones (never into the call); Without = raw mic, With = processed |
| 4.2 | Close the panel, reopen | Recording gone (privacy); Listen as and delay remembered |
| 4.2a | Main screen → Hear yourself → **Listen to my voice**, then "3 s later" | Say a sentence; you hear it 3 s later in headphones; switching back to "Live" is immediate (≈ 0.25 s behind you) |
| 4.2c | Move to a noisier room, main screen → **Recalibrate** | Calibration runs (stay quiet, then talk); the gate stops opening for the new room's noise |
| 4.2c | Listening, flip the big **Resona effects** switch Off / On while talking | Off is your bare mic (background noise included) at the same moment in time — no jump; a call hears Resona throughout |
| 4.2h | Only my voice on, in a call: play a YouTube video with someone talking on your speakers, silent yourself | The call hears at most the first half second or so of each new burst of the video's voice, then silence; "Keeping another voice out of your call right now" shows under the switch |
| 4.2i | Same, now talk yourself between the video's sentences | Your sentences come through whole (first syllables included) |
| 4.2j | Switch to another microphone | The switch asks you to recalibrate or do a voice check on this mic; after that it's on for this mic, and switching back keeps the first mic's voice |
| 4.2k | Settings → Privacy → **Forget my voice** | Toast "Resona forgot your voice"; the switch asks to learn it again; `%APPDATA%\app.resona.desktop\voiceprints.json` is gone |
| 4.2l | Window: try to maximise it (title-bar double-click, Win+Up) and drag its edges | Nothing changes size; the content scrolls up and down |
| 4.2d | Listening, switch Speakers to another device in the Microphone and speakers card, then back to the headphones | The monitor follows within about a second each time and "Playing on" names the device; it never stops |
| 4.2e | Main screen → **Voice check** → Start; stay quiet, then read the sentences; **I'm done** | Results within a second: two scores and plain findings; Play raw mic / with Resona play the take; on a Bluetooth headset in call mode it says "sounds like a phone line" |
| 4.2f | In the results: **Save the recordings**, then **Open folder** | Explorer opens `Documents\Resona\Voice check N` with "1 - raw mic.wav", "2 - with Resona.wav" and report.json; both play and line up |
| 4.2g | If there's a suggestion: **Apply and check again** | The slider moves; after the second take the scores show "up from …" |
| 4.2b | Main screen, Background noise removal and Voice warmth sliders | Each change is audible in the monitor within a second; Warm/Rich sounds fuller without adding hiss |
| 4.3 | Live monitor with headphones, delay **Live**, Listen as **Resona output** | You hear yourself almost at once (readout ≈ 40–70 ms); nothing extra in the call |
| 4.4 | Delay **2 s**; say a sentence, stop, listen | The sentence plays back ~2 s later, intact; readout ≈ 2.05 s |
| 4.5 | Listen as **On a call** (monitor and playback) | Slightly duller top end than Resona output (12 kHz codec band), otherwise clean; ~25 ms later |
| 4.6 | Listen as **Weak connection** | Noticeably narrower (8 kHz band), occasional smoothed-over dropouts |
| 4.7 | Listen as **Phone dial-in** | Telephone sound: no deep bass, no sibilance top end |
| 4.8 | Compare with a real call: join a Teams/Zoom test call and record yourself, then play "On a call" back | Close match (the call app's own noise suppression is the expected difference) |

## 5. Settings

| # | Step | Expected |
|---|---|---|
| 5.1 | Change the mute hotkey to Ctrl+Shift+F9 | Works immediately; old hotkey no longer does anything |
| 5.2 | Wi-Fi rule: current network → Café; reconnect Wi-Fi | Preset switches to Café within ~5 s |
| 5.3 | Start with Windows on; reboot | Resona starts in the tray (no window) and processes audio |
| 5.4 | Close the window (×) | Keeps running in the tray; Quit from the tray exits |
| 5.5 | Export diagnostics | JSON in Downloads; contains no audio, includes device names and timings |
| 5.6 | Update automatically on (with network) | Only api.github.com / github.com release traffic (verify with Resource Monitor) |
| 5.7 | Run an older `Resona.exe` while a newer release exists; wait ~2 min | Banner "Resona x.y.z is installed and starts next time"; the folder still holds only `Resona.exe` |
| 5.8 | Restart now | Resona comes back on the new version (Settings → About) with settings intact |
| 5.9 | Older exe again; close to tray; no call running; wait ~5 min | Restarts itself on the new version, stays in the tray |
| 5.10 | Same, but with a Teams/Zoom call using CABLE Output | No restart during the call; it restarts ~2 min after the call ends |
| 5.0a | Without VB-CABLE: setup step 2 → **Install VB-CABLE** | "Downloading…", then Windows' permission prompt; VB-Audio's window opens; after *Install Driver* Resona shows "VB-CABLE found" within ~30 s (or asks for a Windows restart) |
| 5.0b | Same, but say No to the permission prompt | "Install cancelled"; Try again works |
| 5.0c | Settings → Privacy → **Check now** | "Checking GitHub…", then "You're up to date … checked just now" (or the new version downloads) |
| 5.0d | Settings with a long mic name, a Wi-Fi rule and Export diagnostics, window at its narrowest | No sideways scrolling; long names wrap |
| 5.0b | Right after 5.0a (or start Resona with VB-CABLE already installed, and click **Rename it** on the banner) | At most one more Windows permission prompt; then Teams/Zoom list **Resona Microphone (VB-Audio Virtual Cable)**, Windows' Sound settings show no "CABLE In 16ch", and Resona's footer says "your calls (Resona Microphone)" |
| 5.0e | Uninstall VB-CABLE and restart; run `Resona-Setup.exe` (not silent) | During "Installing", one Windows permission prompt, then VB-Audio's window; after *Install Driver* and closing it, setup finishes and Teams/Zoom list **Resona Microphone** — no banner in Resona |
| 5.0f | Same, with the one-line installer (`irm … \| iex`) | It prints "Setting up VB-CABLE…", the same prompt and window, then "VB-CABLE is installed" |
| 5.0c | Settings → turn off *Call apps show "Resona Microphone"*; then uninstall Resona | Names go back to CABLE Output / CABLE Input and CABLE In 16ch is back; after uninstalling with the setting on they're back too |
| 5.11 | Left-click Resona's tray icon; scroll to **Microphone and speakers** | The main window opens (no separate small card); the card lists Resona (cleaned voice) first, then your mics; speakers below; the Windows defaults are ticked |
| 5.11b | Tray icon right-click → **Microphone and speakers…** | The main window opens scrolled to the card |
| 5.12 | Pick another mic in the card; check Settings → System → Sound | It is the Windows default input; Resona now listens to it (its level bar moves when you talk) |
| 5.13 | Pick **Resona (cleaned voice)**; join a Teams test call with the mic on "Default" | The call hears the cleaned voice; Resona keeps the mic it had; the mic volume slider still moves that mic's level in Windows |
| 5.14 | Pick headphones under Speakers; play a video; move Speaker volume, press its mute | Sound moves to the headphones; the slider and mute match the Windows volume flyout |
| 5.15 | Left-click the tray icon while Resona's window is in front | The window hides; another click brings it back |
| 5.16 | Plug a USB headset in while the window is open | It appears within ~2 s |

## 6. Accessibility

| # | Step | Expected |
|---|---|---|
| 6.1 | Navigate everything with Tab / arrows / Space / Esc only | All controls reachable; focus ring visible |
| 6.2 | Narrator | State changes announced ("Live", "Muted"); sliders read their values in words |
| 6.3 | 200 % display scaling, Windows high contrast | Layout intact; text readable |
| 6.4 | "Show animations" off in Windows | Orb stops breathing; transitions are fades |

## 7. Performance

| # | Step | Expected |
|---|---|---|
| 7.1 | 1 h call on battery (laptop) | No dropouts; CPU readout ≤ 35 % of one core (DFN3-LL); Battery saver well below that |
| 7.2 | Compile something / play a game during a call | No crackles; "Late inference blocks" stays near 0 % |
