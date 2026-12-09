# Fetch the DeepFilterNet3 model archives into models\dl and verify their SHA-256.
$ErrorActionPreference = "Stop"
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$dl = Join-Path $here "dl"
New-Item -ItemType Directory -Force -Path $dl | Out-Null
$base = "https://raw.githubusercontent.com/Rikorose/DeepFilterNet/v0.5.6/models"
$models = @{
  "DeepFilterNet3_ll_onnx.tar.gz" = "5998e58e8ba0e09bb76986ef97b84afa065a571ef282d4a1222f341e3251cf3a";
  "DeepFilterNet3_onnx.tar.gz"    = "c94d91f70911001c946e0fabb4aa9adc37045f45a03b56008cb0c8244cb63616"
}
foreach ($name in $models.Keys) {
  $path = Join-Path $dl $name
  $want = $models[$name]
  if ((Test-Path $path) -and ((Get-FileHash $path -Algorithm SHA256).Hash.ToLower() -eq $want)) {
    Write-Host "ok   $name (cached)"; continue
  }
  for ($i = 0; $i -lt 4; $i++) {
    try { Invoke-WebRequest -UseBasicParsing -Uri "$base/$name" -OutFile "$path.part"; break }
    catch { if ($i -eq 3) { throw }; Start-Sleep -Seconds (3 * ($i + 1)) }
  }
  $got = (Get-FileHash "$path.part" -Algorithm SHA256).Hash.ToLower()
  if ($got -ne $want) { throw "checksum mismatch for $name ($got)" }
  Move-Item -Force "$path.part" $path
  Write-Host "got  $name"
}
