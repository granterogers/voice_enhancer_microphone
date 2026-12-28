# Privacy

Resona processes your voice **entirely on your computer**.

* **No audio ever leaves the machine.** Capture, noise removal, voice detection and the voice
  chain all run locally. There is no cloud processing and no account.
* **No telemetry, analytics or crash reporting.**
* **Network use is limited to updates and, if you ask for it, VB-CABLE.** With *Update
  automatically* on (the default; Settings → Privacy), Resona asks GitHub for the latest release
  about 20 seconds after it starts and every hour after that (and when you press *Check now*). When there's a newer version it downloads `Resona.exe` from this
  project's GitHub Releases. These requests send nothing about you beyond what any HTTPS request
  carries (IP address, a generic `Resona-update-check` user agent). The download is checked
  against the SHA-256 in the release notes and must pass its own self-test before it replaces
  the app. Turn the setting off and Resona makes no network requests at all.
  Downloads are staged in `%LOCALAPPDATA%\app.resona.desktop\update\` and removed afterwards.
* **Install VB-CABLE** (only when you click it) downloads VB-Audio's driver pack from
  `download.vb-audio.com` with a generic `Resona-vbcable-install` user agent, checks its SHA-256,
  unpacks it to `%TEMP%\Resona-VBCABLE\` and opens VB-Audio's own installer; the folder is
  deleted when the installer closes.
* **Installing.** `Resona-Setup.exe` makes no network requests, except on a PC without Microsoft
  Edge WebView2 (it's part of Windows 11), where it fetches Microsoft's WebView2 installer. The
  one-line installer (`install.ps1`) asks GitHub's release API for the latest release and downloads
  `Resona-Setup.exe` (or `Resona.exe`) from it, and nothing else.
* **Recordings stay in memory.** The 10-second "Hear yourself" test and the Voice check keep
  audio in RAM only and discard it when you close the panel. Nothing is written to disk unless
  you click **Save the recordings** in the Voice check, which writes two WAV files (your raw mic
  and Resona's output) and the report to `Documents\Resona\Voice check N` on your PC; Resona
  never uploads them, and you can delete the folder at any time. Live monitor plays to your
  own speakers/headphones only. The "Listen as" call simulations (Opus, phone line) run on your
  PC; nothing is sent anywhere to produce them.
* **Your voiceprint stays on this PC.** For *Only my voice*, Resona learns how you sound from what
  you say while calibrating or during a Voice check, and keeps one voiceprint per microphone in
  `%APPDATA%\app.resona.desktop\voiceprints.json`: 512 numbers that describe a voice (a
  speaker embedding), plus how many seconds of speech it came from. It isn't audio and can't be
  turned back into audio. It is never sent anywhere and is not in the diagnostics export.
  Settings → Privacy → **Forget my voice** deletes the file; the speech it was learned from is
  never stored.
* **Diagnostics export never contains audio.** "Export diagnostics" writes a text/JSON file with
  app version, OS version, device names and formats, latency, CPU load, underrun counts and the
  current settings, so you can attach it to a bug report yourself. Review it before sharing.
* **Settings** (presets, devices, hotkeys, Wi-Fi rules) are stored locally in
  `%APPDATA%\app.resona.desktop\` (`settings.json`, `params.json`, `presets\`). Wi-Fi (SSID) rules read the current network name locally to
  switch presets; the name is never sent anywhere.
* **The Microphone and speakers card** reads your devices' names, volume and a momentary level (a
  single number, not audio) from Windows only while Resona's window is open, and changes
  Windows' default devices and volume only when you click. Nothing is stored or sent.
* **Removing Resona:** Settings → Apps → Resona → Uninstall (tick *Delete the application data*
  to remove your settings too). For the portable exe: turn off *Start with Windows*, delete
  `Resona.exe`, and delete `%APPDATA%\app.resona.desktop`. Resona writes nothing beside the exe.
