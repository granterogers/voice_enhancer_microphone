# Checks that Resona.exe is a true single-file app: copies it alone into an empty folder, checks it
# imports only DLLs that ship with Windows, runs its --self-test there, and checks it wrote nothing
# beside itself. Used by CI on windows-latest (no microphone, no VB-CABLE: the device check passes).
param([Parameter(Mandatory = $true)][string]$Exe)
$ErrorActionPreference = "Stop"

# Start a process and wait for it with a time limit, so a hang fails this step instead of the runner.
function Invoke-Bounded([string]$file, [string[]]$argList, [int]$timeoutSec, [string]$label, [hashtable]$extra = @{}) {
  Write-Host "[$(Get-Date -Format HH:mm:ss)] $label"
  $p = Start-Process -FilePath $file -ArgumentList $argList -PassThru @extra
  $null = $p.Handle  # keep the handle so ExitCode is available after exit
  if (-not $p.WaitForExit($timeoutSec * 1000)) {
    Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
    throw "$label timed out after $timeoutSec s"
  }
  return $p.ExitCode
}

if (-not (Test-Path $Exe)) { throw "no executable at $Exe" }
$dir = Join-Path $env:RUNNER_TEMP "resona-standalone"
Remove-Item $dir -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory $dir | Out-Null
$app = Join-Path $dir "Resona.exe"
Copy-Item $Exe $app
Write-Host ("Resona.exe: {0:N1} MB" -f ((Get-Item $app).Length / 1MB))

# 1. Imports: every DLL must come with Windows (System32 or an API set). The VC runtime and the
#    WebView2 loader are linked statically, so they must not appear at all.
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$dumpbin = & $vswhere -latest -products * -find "VC\Tools\MSVC\**\bin\Hostx64\x64\dumpbin.exe" | Select-Object -First 1
if (-not $dumpbin) { throw "dumpbin.exe not found" }
$deps = & $dumpbin /nologo /dependents $app |
  ForEach-Object { $_.Trim() } | Where-Object { $_ -match '^[\w\.\-]+\.dll$' } | Sort-Object -Unique
Write-Host "Imported DLLs:"; $deps | ForEach-Object { Write-Host "  $_" }
$bad = @()
foreach ($d in $deps) {
  if ($d -match '^(vcruntime|msvcp|concrt|vccorlib|ucrtbased|webview2loader)') { $bad += "$d (should be linked statically)"; continue }
  if ($d -match '^(api|ext)-ms-') { continue }
  if (-not (Test-Path (Join-Path "$env:SystemRoot\System32" $d))) { $bad += "$d (not part of Windows)" }
}
if ($bad) { throw "Resona.exe needs files that would have to sit beside it:`n  $($bad -join "`n  ")" }

# 2. Self-test from the empty folder: embedded models load, the engine runs, devices enumerate.
$out = Join-Path $env:RUNNER_TEMP "selftest-standalone.txt"
$code = Invoke-Bounded $app @("--self-test", "--seconds", "5") 180 "self-test" `
  @{ RedirectStandardOutput = $out; NoNewWindow = $true; WorkingDirectory = $dir }
if (Test-Path $out) { Get-Content $out | Write-Host }
if ($code -ne 0) { throw "self-test failed with exit code $code" }

# 3. Nothing was unpacked or written beside the exe.
$extra = Get-ChildItem $dir -Force | Where-Object { $_.Name -ne "Resona.exe" }
if ($extra) { throw "files appeared beside Resona.exe: $($extra.Name -join ', ')" }
Write-Host "Standalone exe smoke test passed."
