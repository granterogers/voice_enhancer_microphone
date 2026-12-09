# Synthesize speech for the test fixtures with Windows SAPI (System.Speech). Output: generated\tts\
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Speech
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$out = Join-Path $here "generated\tts"
New-Item -ItemType Directory -Force -Path $out | Out-Null
$synth = New-Object System.Speech.Synthesis.SpeechSynthesizer
$voices = @($synth.GetInstalledVoices() | Where-Object { $_.Enabled } | ForEach-Object { $_.VoiceInfo.Name })
if ($voices.Count -eq 0) { throw "no SAPI voices installed" }
$fmt = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo(22050, [System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen, [System.Speech.AudioFormat.AudioChannel]::Mono)
$rates = @(0, 1, -1, 2)
function Speak($text, $path, $i) {
  $synth.SelectVoice($voices[$i % $voices.Count])
  $synth.Rate = $rates[$i % $rates.Count]
  $synth.SetOutputToWaveFile($path, $fmt)
  $synth.Speak($text)
  $synth.SetOutputToNull()
}
$i = 0
foreach ($line in Get-Content (Join-Path $here "sentences.txt")) {
  if ($line.Trim() -eq "") { continue }
  Speak $line (Join-Path $out ("speech_{0:D2}.wav" -f $i)) $i; $i++
}
$j = 0
foreach ($line in Get-Content (Join-Path $here "babble.txt")) {
  if ($line.Trim() -eq "") { continue }
  Speak $line (Join-Path $out ("babble_{0:D2}.wav" -f $j)) ($j + 1); $j++
}
Write-Host "generated $i speech and $j babble clips in $out (voices: $($voices -join ', '))"
