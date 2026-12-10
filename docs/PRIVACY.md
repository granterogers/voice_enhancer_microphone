# Privacy

Resona processes your voice **entirely on your computer**.

* **No audio ever leaves the machine.** Capture, noise removal, voice detection and the voice
  chain all run locally. There is no cloud processing and no account.
* **No telemetry, analytics or crash reporting.** Resona makes no network requests on its own.
* **One optional network call:** "Check for updates" (off by default; on only if you turn it on
  in Settings, then at most once a day). It fetches the latest release metadata from GitHub
  Releases and sends nothing about you beyond what any HTTPS request carries (IP address, user
  agent). Installing an update is always your choice.
* **Recordings stay in memory.** The 10-second "Hear yourself" test keeps audio in RAM only and
  discards it when you close the panel. Nothing is written to disk. Live monitor plays to your
  own speakers/headphones only.
* **Diagnostics export never contains audio.** "Export diagnostics" writes a text/JSON file with
  app version, OS version, device names and formats, latency, CPU load, underrun counts and the
  current settings, so you can attach it to a bug report yourself. Review it before sharing.
* **Settings** (presets, devices, hotkeys, Wi-Fi rules) are stored locally in
  `%APPDATA%\app.resona.desktop\` (`settings.json`, `params.json`, `presets\`). Wi-Fi (SSID) rules read the current network name locally to
  switch presets; the name is never sent anywhere.
* **Removing Resona:** turn off *Start with Windows*, delete `Resona.exe`, and delete
  `%APPDATA%\app.resona.desktop` to remove your settings too. Resona writes nothing beside the exe.
