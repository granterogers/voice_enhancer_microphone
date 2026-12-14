# Real-driver check of Resona's VB-CABLE tidy-up on a Windows runner: installs VB-CABLE from
# VB-Audio's pack (the same URL and pinned SHA-256 as the app's one-click install), then checks —
# through Windows' audio API, as call apps see the devices, with the registry and Device Manager
# views printed alongside — that
# `Resona.exe --cable tidy` renames the microphone to "Resona Microphone" and the playback side to
# "Resona Internal" and turns "CABLE In 16ch" off, that `--cable restore` undoes it, that the
# app tidies by itself at start-up, and that uninstalling Resona puts VB-CABLE's names back.
#   ./scripts/vbcable-test.ps1 -Exe <Resona.exe> -Setup <Resona-Setup.exe>
param(
  [Parameter(Mandatory = $true)][string]$Exe,
  [Parameter(Mandatory = $true)][string]$Setup
)
$ErrorActionPreference = "Stop"
trap { Write-Host "FAILED: $_"; exit 1 }
$Exe = (Resolve-Path $Exe).Path
$Setup = (Resolve-Path $Setup).Path

function Invoke-Bounded([string]$file, [string[]]$argList, [int]$timeoutSec, [string]$label) {
  Write-Host "[$(Get-Date -Format HH:mm:ss)] $label"
  $out = Join-Path $env:RUNNER_TEMP "vbc-out.txt"
  $p = Start-Process -FilePath $file -ArgumentList $argList -PassThru -NoNewWindow -RedirectStandardOutput $out
  $null = $p.Handle
  if (-not $p.WaitForExit($timeoutSec * 1000)) {
    Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
    throw "$label timed out after $timeoutSec s"
  }
  if (Test-Path $out) { Get-Content $out | ForEach-Object { Write-Host "  | $_" } }
  return $p.ExitCode
}
function Wait-Until([scriptblock]$cond, [int]$seconds, [string]$what) {
  for ($i = 0; $i -lt $seconds * 2; $i++) { if (& $cond) { return }; Start-Sleep -Milliseconds 500 }
  throw "timed out waiting for: $what"
}

# VB-CABLE's endpoints as apps see them through Windows' audio API (what `Resona.exe --cable
# status` prints: kind, name, full name, on/off).
function Get-AppView {
  $out = Join-Path $env:RUNNER_TEMP "vbc-status.txt"
  Remove-Item $out -ErrorAction SilentlyContinue
  $p = Start-Process -FilePath $Exe -ArgumentList "--cable", "status" -PassThru -NoNewWindow -RedirectStandardOutput $out
  $null = $p.Handle
  if (-not $p.WaitForExit(30000)) { Stop-Process -Id $p.Id -Force; throw "--cable status hung" }
  foreach ($line in @(Get-Content $out -ErrorAction SilentlyContinue)) {
    $f = $line -split "`t"
    if ($f.Count -eq 4) { [pscustomobject]@{ Kind = $f[0]; Name = $f[1]; Full = $f[2]; On = ($f[3] -eq "on") } }
  }
}
# The same endpoints in the registry Windows keeps for them (raw name values and state; state
# 1 = on, 2 = off, 0x10000001 = on but hidden, i.e. turned off in the Sound control panel).
function Show-Registry {
  foreach ($flow in "Render", "Capture") {
    $root = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\$flow"
    if (-not (Test-Path $root)) { continue }
    foreach ($k in Get-ChildItem $root) {
      $props = Get-Item (Join-Path $k.PSPath "Properties") -ErrorAction SilentlyContinue
      if (-not $props) { continue }
      $vals = foreach ($n in $props.GetValueNames()) {
        if ($n -notlike "{a45c254e-df1c-4efd-8020-67d146a850e0},*" -and $n -notlike "{b3f8fa53-0004-438e-9003-51a46e139bfc},*") { continue }
        $v = $props.GetValue($n)
        if ($v -is [byte[]]) { $v = "bytes " + (($v | Select-Object -First 48 | ForEach-Object { $_.ToString("x2") }) -join "") }
        "$n=$($props.GetValueKind($n)):$v"
      }
      $text = $vals -join " ; "
      if ($text -notmatch "CABLE|Resona|VB-Audio") { continue }
      Write-Host ("  registry {0} state 0x{1:x}: {2}" -f $flow, (Get-ItemProperty $k.PSPath).DeviceState, $text)
    }
  }
}
function Show-Cable([string]$when) {
  Write-Host "VB-CABLE devices $($when):"
  Get-AppView | ForEach-Object { Write-Host ("  {0,-10} {1,-18} {2,-45} {3}" -f $_.Kind, $_.Name, $_.Full, $(if ($_.On) { "on" } else { "off" })) }
  Get-PnpDevice -Class AudioEndpoint -ErrorAction SilentlyContinue | Where-Object FriendlyName -like "*VB-Audio*" |
    ForEach-Object { Write-Host "  device manager: $($_.FriendlyName) | $($_.Status)" }
  Show-Registry
}
function Show-Diagnostics {
  Write-Host "Audio services:"
  Get-Service AudioEndpointBuilder, Audiosrv | ForEach-Object { Write-Host "  $($_.Name): $($_.Status)" }
  Write-Host "VB-Audio devices (PnP):"
  Get-PnpDevice -ErrorAction SilentlyContinue | Where-Object { "$($_.FriendlyName) $($_.InstanceId)" -match "VB-?Audio|CABLE" } |
    ForEach-Object { Write-Host "  $($_.Class) | $($_.FriendlyName) | $($_.Status) | $($_.InstanceId)" }
  Show-Cable "(diagnostics)"
}
function Test-Tidy {
  $v = @(Get-AppView)
  @($v | Where-Object { $_.Kind -eq "microphone" -and $_.Name -eq "Resona Microphone" -and $_.Full -like "Resona Microphone (*" -and $_.On }).Count -eq 1 -and
  @($v | Where-Object { $_.Kind -eq "playback" -and $_.Name -eq "Resona Internal" -and $_.Full -like "Resona Internal (*" -and $_.On }).Count -eq 1 -and
  @($v | Where-Object { $_.Name -like "CABLE*" -and $_.On }).Count -eq 0
}
function Test-Original {
  $v = @(Get-AppView)
  @($v | Where-Object { $_.Kind -eq "microphone" -and $_.Name -eq "CABLE Output" -and $_.Full -like "CABLE Output (*" -and $_.On }).Count -eq 1 -and
  @($v | Where-Object { $_.Kind -eq "playback" -and $_.Name -eq "CABLE Input" -and $_.On }).Count -eq 1 -and
  @($v | Where-Object { $_.Kind -eq "playback" -and $_.Name -like "CABLE In 16*" -and $_.On }).Count -eq 1
}
function Invoke-Cable([string]$exe, [string]$action) {
  $code = Invoke-Bounded $exe @("--cable", $action) 60 "Resona.exe --cable $action"
  if ($code -ne 0) { throw "--cable $action exited with $code" }
}

Write-Host "== 0. Windows audio and VB-CABLE"
foreach ($svc in "AudioEndpointBuilder", "Audiosrv") {
  Set-Service $svc -StartupType Automatic
  Start-Service $svc
}
$src = Get-Content (Join-Path $PSScriptRoot "..\app\src-tauri\src\vbcable.rs") -Raw
$url = [regex]::Match($src, 'PACK_URL: &str = "([^"]+)"').Groups[1].Value
$pin = [regex]::Match($src, 'PACK_SHA256: &str = "([0-9a-f]{64})"').Groups[1].Value
if (-not $url -or -not $pin) { throw "couldn't read the pack URL and hash from vbcable.rs" }
$zip = Join-Path $env:RUNNER_TEMP "vbcable.zip"
$dir = Join-Path $env:RUNNER_TEMP "vbcable"
Invoke-WebRequest $url -OutFile $zip -UseBasicParsing
$sha = (Get-FileHash -Algorithm SHA256 $zip).Hash.ToLowerInvariant()
if ($sha -ne $pin) { throw "pack sha256 $sha, expected $pin" }
Expand-Archive $zip $dir -Force
$sw = [Diagnostics.Stopwatch]::StartNew()
$p = Start-Process (Join-Path $dir "VBCABLE_Setup_x64.exe") -ArgumentList "-i", "-h" -PassThru
$null = $p.Handle
if (-not $p.WaitForExit(180000)) { Stop-Process -Id $p.Id -Force; throw "VB-CABLE setup didn't finish" }
Write-Host "VB-CABLE setup exited with $($p.ExitCode) after $([int]$sw.Elapsed.TotalSeconds) s"
try {
  Wait-Until { Test-Original } 90 "VB-CABLE's three devices to appear"
} catch {
  Show-Diagnostics
  throw
}
Show-Cable "after install"

Write-Host "`n== 1. --cable tidy renames and turns the 16-channel device off"
Invoke-Cable $Exe "tidy"
Show-Cable "after tidy"
if (-not (Test-Tidy)) { throw "VB-CABLE isn't tidy after --cable tidy" }
Invoke-Cable $Exe "tidy" # again: nothing left to do
if (-not (Test-Tidy)) { throw "a second tidy changed something" }
Invoke-Cable $Exe "status"

Write-Host "`n== 2. --cable restore puts VB-CABLE's names back"
Invoke-Cable $Exe "restore"
Show-Cable "after restore"
if (-not (Test-Original)) { throw "VB-CABLE isn't back to its own names after --cable restore" }

Write-Host "`n== 2b. --cable install (what Resona-Setup.exe runs) with VB-CABLE there only renames it"
Invoke-Cable $Exe "install"
Show-Cable "after --cable install"
if (-not (Test-Tidy)) { throw "--cable install with VB-CABLE present didn't tidy it" }
Invoke-Cable $Exe "restore"
$code = Invoke-Bounded $Exe @("--cable", "install", "--no-tidy") 60 "Resona.exe --cable install --no-tidy"
if ($code -ne 0) { throw "--cable install --no-tidy exited with $code" }
if (-not (Test-Original)) { throw "--cable install --no-tidy renamed VB-CABLE" }

Write-Host "`n== 3. without admin rights (informational: decides whether users see a UAC prompt)"
$marker = Join-Path $env:RUNNER_TEMP "vbc-basic.txt"
$cmd = Join-Path $env:RUNNER_TEMP "vbc-basic.cmd"
Remove-Item $marker -ErrorAction SilentlyContinue
Set-Content $cmd "@echo off`r`nstart /wait `"`" `"$Exe`" --cable tidy --elevated`r`necho %ERRORLEVEL% > `"$marker`"" -Encoding ascii
& runas.exe /trustlevel:0x20000 "cmd /c `"$cmd`""
try {
  Wait-Until { Test-Path $marker } 60 "the standard-user run"
  $basic = (Get-Content $marker).Trim()
  Write-Host "standard user: --cable tidy exited with $basic (0 = no prompt needed, 4 = needs admin)"
  Show-Cable "after the standard-user run"
} catch { Write-Host "standard-user run didn't report back: $_" }
Invoke-Cable $Exe "restore"
if (-not (Test-Original)) { throw "restore after the standard-user run failed" }

Write-Host "`n== 4. the app tidies by itself at start-up"
$app = Start-Process $Exe -ArgumentList "--minimized" -PassThru
try {
  Wait-Until { Test-Tidy } 60 "Resona to tidy VB-CABLE at start-up"
  Show-Cable "after start-up"
} finally {
  Stop-Process -Id $app.Id -Force -ErrorAction SilentlyContinue
  Get-Process Resona -ErrorAction SilentlyContinue | Stop-Process -Force
}

Write-Host "`n== 5. uninstalling Resona gives VB-CABLE its names back"
$installed = Join-Path $env:LOCALAPPDATA "Resona\Resona.exe"
$code = Invoke-Bounded $Setup @("/S") 300 "Resona-Setup.exe /S"
if ($code -ne 0) { throw "setup exited with $code" }
if (-not (Test-Tidy)) { throw "expected VB-CABLE still tidy before uninstalling" }
$uninstaller = (Get-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Resona").UninstallString.Trim('"')
$null = Invoke-Bounded $uninstaller @("/S") 300 "uninstall /S"
Wait-Until { -not (Test-Path $installed) } 120 "Resona.exe to be removed"
Wait-Until { Test-Original } 30 "VB-CABLE's own names after uninstalling"
Show-Cable "after uninstalling Resona"

Write-Host "`nVB-CABLE tidy-up test passed."
