# Real-driver check of Resona's VB-CABLE tidy-up on a Windows runner: installs VB-CABLE from
# VB-Audio's pack (the same URL and pinned SHA-256 as the app's one-click install), then checks —
# in the registry Windows keeps for audio devices, not through Resona's own code — that
# `Resona.exe --cable tidy` renames the microphone to "Resona Microphone" and the playback side to
# "Resona Internal" and turns "CABLE In 16 Ch" off, that `--cable restore` undoes it, that the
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

# VB-CABLE's endpoints as Windows stores them: name (PKEY_Device_DeviceDesc), driver name
# (PKEY_DeviceInterface_FriendlyName) and state (1 on, 2 off, 4 not present, 8 unplugged).
function Get-CableEndpoints {
  foreach ($flow in "Render", "Capture") {
    $root = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\$flow"
    if (-not (Test-Path $root)) { continue }
    foreach ($k in Get-ChildItem $root) {
      $props = Get-ItemProperty (Join-Path $k.PSPath "Properties") -ErrorAction SilentlyContinue
      if (-not $props) { continue }
      $adapter = $props.'{026e516e-b814-414b-83cd-856d6fef4822},2'
      if ($adapter -notlike "*VB-Audio Virtual Cable*") { continue }
      [pscustomobject]@{
        Flow  = $flow
        Name  = $props.'{a45c254e-df1c-4efd-8020-67d146a850e0},2'
        State = (Get-ItemProperty $k.PSPath).DeviceState
      }
    }
  }
}
function Show-Cable([string]$when) {
  Write-Host "VB-CABLE devices $($when):"
  Get-CableEndpoints | ForEach-Object { Write-Host ("  {0,-8} {1,-20} state {2}" -f $_.Flow, $_.Name, $_.State) }
}
function Show-Diagnostics {
  Write-Host "Audio services:"
  Get-Service AudioEndpointBuilder, Audiosrv | ForEach-Object { Write-Host "  $($_.Name): $($_.Status)" }
  Write-Host "VB-Audio devices (PnP):"
  Get-PnpDevice -ErrorAction SilentlyContinue | Where-Object { "$($_.FriendlyName) $($_.InstanceId)" -match "VB-?Audio|CABLE" } |
    ForEach-Object { Write-Host "  $($_.Class) | $($_.FriendlyName) | $($_.Status) | $($_.InstanceId)" }
  Write-Host "Driver store:"
  pnputil /enum-drivers | Select-String -Context 0, 6 "vbMmeCable|vbaudio" | ForEach-Object { Write-Host "  $_" }
  Write-Host "All audio endpoints in the registry:"
  foreach ($flow in "Render", "Capture") {
    $root = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\$flow"
    if (-not (Test-Path $root)) { Write-Host "  (no $flow key)"; continue }
    foreach ($k in Get-ChildItem $root) {
      $props = Get-ItemProperty (Join-Path $k.PSPath "Properties") -ErrorAction SilentlyContinue
      Write-Host ("  {0} state {1}: {2} / {3}" -f $flow, (Get-ItemProperty $k.PSPath).DeviceState,
        $props.'{a45c254e-df1c-4efd-8020-67d146a850e0},2', $props.'{026e516e-b814-414b-83cd-856d6fef4822},2')
    }
  }
}
function Find-Endpoint([string]$flow, [string]$name) {
  @(Get-CableEndpoints | Where-Object { $_.Flow -eq $flow -and $_.Name -eq $name -and $_.State -in 1, 2 })
}
function Test-Tidy {
  (Find-Endpoint Capture "Resona Microphone" | Where-Object State -eq 1).Count -eq 1 -and
  (Find-Endpoint Render "Resona Internal" | Where-Object State -eq 1).Count -eq 1 -and
  (Find-Endpoint Render "CABLE In 16 Ch" | Where-Object State -eq 1).Count -eq 0 -and
  (Find-Endpoint Capture "CABLE Output").Count -eq 0
}
function Test-Original {
  (Find-Endpoint Capture "CABLE Output" | Where-Object State -eq 1).Count -eq 1 -and
  (Find-Endpoint Render "CABLE Input" | Where-Object State -eq 1).Count -eq 1 -and
  (Find-Endpoint Render "CABLE In 16 Ch" | Where-Object State -eq 1).Count -eq 1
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
  Wait-Until { Test-Original } 30 "VB-CABLE's three devices to appear"
} catch {
  # The setup's silent switches aren't documented: install the driver package directly the way
  # Microsoft's devcon does (a root device with VB-CABLE's hardware ID, then its .inf).
  Write-Host "No VB-CABLE devices after the setup; installing its driver package directly"
  Show-Diagnostics
  Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class DevInst {
  [StructLayout(LayoutKind.Sequential)]
  public struct SP_DEVINFO_DATA { public int cbSize; public Guid ClassGuid; public int DevInst; public IntPtr Reserved; }
  [DllImport("setupapi.dll", SetLastError = true)]
  static extern IntPtr SetupDiCreateDeviceInfoList(ref Guid cls, IntPtr hwnd);
  [DllImport("setupapi.dll", SetLastError = true, CharSet = CharSet.Unicode)]
  static extern bool SetupDiCreateDeviceInfoW(IntPtr set, string name, ref Guid cls, string desc, IntPtr hwnd, int flags, ref SP_DEVINFO_DATA data);
  [DllImport("setupapi.dll", SetLastError = true, CharSet = CharSet.Unicode)]
  static extern bool SetupDiSetDeviceRegistryPropertyW(IntPtr set, ref SP_DEVINFO_DATA data, int prop, byte[] buf, int size);
  [DllImport("setupapi.dll", SetLastError = true)]
  static extern bool SetupDiCallClassInstaller(int fn, IntPtr set, ref SP_DEVINFO_DATA data);
  [DllImport("newdev.dll", SetLastError = true, CharSet = CharSet.Unicode)]
  static extern bool UpdateDriverForPlugAndPlayDevicesW(IntPtr hwnd, string hwid, string inf, int flags, out bool reboot);
  public static string Install(string inf, string hwid) {
    Guid media = new Guid("4d36e96c-e325-11ce-bfc1-08002be10318");
    IntPtr set = SetupDiCreateDeviceInfoList(ref media, IntPtr.Zero);
    SP_DEVINFO_DATA d = new SP_DEVINFO_DATA();
    d.cbSize = Marshal.SizeOf(d);
    if (!SetupDiCreateDeviceInfoW(set, "MEDIA", ref media, null, IntPtr.Zero, 1, ref d)) return "create failed " + Marshal.GetLastWin32Error();
    byte[] ids = System.Text.Encoding.Unicode.GetBytes(hwid + "\0\0");
    if (!SetupDiSetDeviceRegistryPropertyW(set, ref d, 1, ids, ids.Length)) return "hardware id failed " + Marshal.GetLastWin32Error();
    if (!SetupDiCallClassInstaller(0x19, set, ref d)) return "register failed " + Marshal.GetLastWin32Error();
    bool reboot;
    if (!UpdateDriverForPlugAndPlayDevicesW(IntPtr.Zero, hwid, inf, 1, out reboot)) return "driver install failed " + Marshal.GetLastWin32Error();
    return "ok (reboot needed: " + reboot + ")";
  }
}
"@
  Write-Host ("direct install: " + [DevInst]::Install((Join-Path $dir "vbMmeCable64_win10.inf"), "VBAudioVACWDM"))
  try {
    Wait-Until { Test-Original } 90 "VB-CABLE's three devices to appear"
  } catch {
    Show-Diagnostics
    throw
  }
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
