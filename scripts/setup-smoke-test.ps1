# End-to-end check of Resona-Setup.exe on a Windows runner: silent per-user install (no admin),
# what Windows shows (Settings > Apps entry, Start menu), that it moves over an older one-line
# portable install, that the installed exe is byte-identical to the portable Resona.exe and passes
# its self-test, that a self-update keeps the Settings > Apps version current, and that uninstalling
# removes everything except the user's settings.
#   ./scripts/setup-smoke-test.ps1 -Setup <path to *-setup.exe> -Exe <portable Resona.exe> -Version 0.1.3
param(
  [Parameter(Mandatory = $true)][string]$Setup,
  [Parameter(Mandatory = $true)][string]$Exe,
  [Parameter(Mandatory = $true)][string]$Version
)
$ErrorActionPreference = "Stop"
# Any uncaught error fails the step with a non-zero exit code, in Windows PowerShell 5.1 too.
trap { Write-Host "FAILED: $_"; exit 1 }

function Invoke-Bounded([string]$file, [string[]]$argList, [int]$timeoutSec, [string]$label, [hashtable]$extra = @{}) {
  Write-Host "[$(Get-Date -Format HH:mm:ss)] $label"
  $p = Start-Process -FilePath $file -ArgumentList $argList -PassThru @extra
  $null = $p.Handle
  if (-not $p.WaitForExit($timeoutSec * 1000)) {
    Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
    throw "$label timed out after $timeoutSec s"
  }
  return $p.ExitCode
}
function Sha([string]$path) { (Get-FileHash -Algorithm SHA256 -LiteralPath $path).Hash.ToLowerInvariant() }
function Wait-Until([scriptblock]$cond, [int]$seconds, [string]$what) {
  for ($i = 0; $i -lt $seconds * 2; $i++) { if (& $cond) { return }; Start-Sleep -Milliseconds 500 }
  throw "timed out waiting for: $what"
}

$installDir = Join-Path $env:LOCALAPPDATA "Resona"
$installed = Join-Path $installDir "Resona.exe"
$uninstKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Resona"
$runKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
$startLnk = Join-Path ([Environment]::GetFolderPath("Programs")) "Resona.lnk"
$desktopLnk = Join-Path ([Environment]::GetFolderPath("Desktop")) "Resona.lnk"
$oldDir = Join-Path $env:LOCALAPPDATA "Programs\Resona"
$shell = New-Object -ComObject WScript.Shell

Write-Host ("Setup: {0} ({1:N1} MB)" -f (Split-Path $Setup -Leaf), ((Get-Item $Setup).Length / 1MB))
if (Test-Path $installDir) { throw "$installDir already exists on this runner" }

# An older one-line install (portable copy) with start-with-Windows on, for the installer to adopt.
New-Item -ItemType Directory -Force $oldDir | Out-Null
Copy-Item $Exe (Join-Path $oldDir "Resona.exe")
if (-not (Test-Path $runKey)) { New-Item -Path $runKey -Force | Out-Null }
New-ItemProperty -Path $runKey -Name "Resona" -Value "`"$oldDir\Resona.exe`" --minimized" -Force | Out-Null

Write-Host "`n== 1. silent install"
$code = Invoke-Bounded $Setup @("/S") 300 "Resona-Setup.exe /S"
if ($code -ne 0) { throw "setup exited with $code" }
if (-not (Test-Path $installed)) { throw "no $installed" }
Get-ChildItem $installDir | ForEach-Object { Write-Host "  $($_.Name)  $($_.Length)" }
if ((Sha $installed) -ne (Sha $Exe)) { throw "installed Resona.exe differs from the portable Resona.exe" }

$entry = Get-ItemProperty $uninstKey
Write-Host "Settings > Apps: $($entry.DisplayName) $($entry.DisplayVersion) by $($entry.Publisher) in $($entry.InstallLocation)"
if ($entry.DisplayName -ne "Resona") { throw "DisplayName is $($entry.DisplayName)" }
if ($entry.DisplayVersion -ne $Version) { throw "DisplayVersion is $($entry.DisplayVersion), expected $Version" }
if ($entry.InstallLocation.Trim('"').TrimEnd('\') -ine $installDir) { throw "InstallLocation is $($entry.InstallLocation)" }
$uninstaller = $entry.UninstallString.Trim('"')
if (-not (Test-Path $uninstaller)) { throw "uninstaller $uninstaller missing" }
if (-not (Test-Path $startLnk)) { throw "no Start menu shortcut" }
if ($shell.CreateShortcut($startLnk).TargetPath -ine $installed) { throw "Start menu shortcut points elsewhere" }

Write-Host "`n== 2. the older one-line install was adopted"
if (Test-Path (Join-Path $oldDir "Resona.exe")) { throw "old portable copy still in $oldDir" }
$run = (Get-ItemProperty $runKey).Resona
Write-Host "Run entry: $run"
if ($run -ne "`"$installed`" --minimized") { throw "start-with-Windows entry not moved to the new install" }

Write-Host "`n== 3. installed exe self-test"
$out = Join-Path $env:RUNNER_TEMP "setup-selftest.txt"
$code = Invoke-Bounded $installed @("--self-test", "--seconds", "3") 180 "self-test" @{ RedirectStandardOutput = $out; NoNewWindow = $true }
Get-Content $out | Write-Host
if ($code -ne 0) { throw "self-test failed with $code" }
if ((Get-Content $out -TotalCount 1) -ne "Resona $Version self-test") { throw "self-test reported another version" }

Write-Host "`n== 4. a self-update keeps Settings > Apps current"
Set-ItemProperty $uninstKey -Name DisplayVersion -Value "0.0.1"
$stage = Join-Path $env:RUNNER_TEMP "resona-setup-stage"
New-Item -ItemType Directory -Force $stage | Out-Null
Copy-Item $Exe (Join-Path $stage "Resona-staged.exe")
$out = Join-Path $env:RUNNER_TEMP "setup-apply.txt"
$code = Invoke-Bounded $installed @("--apply-update", (Join-Path $stage "Resona-staged.exe")) 300 "apply update" @{ RedirectStandardOutput = $out; NoNewWindow = $true }
Get-Content $out | Write-Host
if ($code -ne 0) { throw "apply update failed with $code" }
$v = (Get-ItemProperty $uninstKey).DisplayVersion
if ($v -ne $Version) { throw "after the update Settings > Apps shows $v, expected $Version" }
Wait-Until { @(Get-ChildItem $installDir | Where-Object { $_.Name -notin @("Resona.exe", "uninstall.exe") }).Count -eq 0 } 60 "self-update leftovers to go"
if ((Sha $installed) -ne (Sha $Exe)) { throw "exe changed unexpectedly after the update" }

Write-Host "`n== 5. silent uninstall"
$code = Invoke-Bounded $uninstaller @("/S") 300 "uninstall /S"
# NSIS uninstallers re-launch themselves from %TEMP% and return at once: wait for the effects.
Wait-Until { -not (Test-Path $installed) } 120 "Resona.exe to be removed"
Wait-Until { -not (Test-Path $uninstKey) } 60 "the Settings > Apps entry to be removed"
if (Test-Path $startLnk) { throw "Start menu shortcut left behind" }
if (Test-Path $desktopLnk) { throw "desktop shortcut left behind" }
if ((Get-ItemProperty $runKey -ErrorAction SilentlyContinue).PSObject.Properties.Name -contains "Resona") { throw "start-with-Windows entry left behind" }
Write-Host "`nSetup smoke test passed."
