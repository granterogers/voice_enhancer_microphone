# End-to-end self-update check (release.yml, after a release is published): run the previous
# release's Resona.exe minimised to the tray, as a real user would, and wait for it to find the new
# release on GitHub, download and verify it, swap it in place and restart itself on it. When the
# previous release has Resona-Setup.exe (0.1.3+), it's installed with that first, and the version
# shown in Settings > Apps must follow the update too.
param(
  [Parameter(Mandatory = $true)][string]$Repo,
  [Parameter(Mandatory = $true)][string]$Tag
)
$ErrorActionPreference = "Stop"
# Any uncaught error fails the step with a non-zero exit code, in Windows PowerShell 5.1 too.
trap { Write-Host "FAILED: $_"; exit 1 }
$new = $Tag.TrimStart("v")

function Get-SelfTestVersion([string]$exe) {
  $out = Join-Path $env:RUNNER_TEMP "e2e-selftest.txt"
  $p = Start-Process -FilePath $exe -ArgumentList @("--self-test", "--seconds", "1") -PassThru `
    -RedirectStandardOutput $out -NoNewWindow
  $null = $p.Handle
  if (-not $p.WaitForExit(120000)) { Stop-Process -Id $p.Id -Force; return $null }
  $first = Get-Content $out -TotalCount 1
  if ($first -match '^Resona (\S+) self-test$') { return $Matches[1] }
  return $null
}

function Get-ResonaProcesses {
  Get-CimInstance Win32_Process -Filter "Name='Resona.exe'" |
    Select-Object ProcessId, CreationDate, ExecutablePath, CommandLine
}

# The newest published release before this one that ships Resona.exe (0.1.1+ has the updater).
$releases = gh api "repos/$Repo/releases?per_page=20" | ConvertFrom-Json
$prev = $releases | Where-Object {
  -not $_.draft -and -not $_.prerelease -and $_.tag_name -ne $Tag -and
  ($_.assets | Where-Object { $_.name -eq "Resona.exe" })
} | Select-Object -First 1
if (-not $prev) { Write-Host "No earlier release ships Resona.exe; nothing to test."; exit 0 }
Write-Host "Updating from $($prev.tag_name) to $Tag"

$viaSetup = [bool]($prev.assets | Where-Object { $_.name -eq "Resona-Setup.exe" })
$uninstKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Resona"
if ($viaSetup) {
  $dl = Join-Path $env:RUNNER_TEMP "resona-e2e-setup"
  New-Item -ItemType Directory -Force $dl | Out-Null
  gh release download $prev.tag_name --repo $Repo --pattern "Resona-Setup.exe" --dir $dl --clobber
  Write-Host "Installing $($prev.tag_name) with Resona-Setup.exe /S"
  $s = Start-Process -FilePath (Join-Path $dl "Resona-Setup.exe") -ArgumentList "/S" -PassThru
  $null = $s.Handle
  if (-not $s.WaitForExit(300000)) { throw "Resona-Setup.exe /S timed out" }
  if ($s.ExitCode -ne 0) { throw "Resona-Setup.exe /S exited with $($s.ExitCode)" }
  $dir = Join-Path $env:LOCALAPPDATA "Resona"
  Write-Host "Settings > Apps shows $((Get-ItemProperty $uninstKey).DisplayVersion)"
} else {
  $dir = Join-Path $env:RUNNER_TEMP "resona-e2e"
  Remove-Item $dir -Recurse -Force -ErrorAction SilentlyContinue
  New-Item -ItemType Directory $dir | Out-Null
  gh release download $prev.tag_name --repo $Repo --pattern "Resona.exe" --dir $dir
}
$exe = Join-Path $dir "Resona.exe"
$keep = @("Resona.exe", "uninstall.exe")
$old = Get-SelfTestVersion $exe
Write-Host "Starting version: $old"
if ($old -eq $new) { throw "the previous release already reports $new" }

# A user who finished onboarding and keeps Resona in the tray, with automatic updates on.
$cfg = Join-Path $env:APPDATA "app.resona.desktop"
New-Item -ItemType Directory -Force $cfg | Out-Null
'{ "onboarded": true, "start_minimized": true, "autostart": false, "auto_update": true }' |
  Set-Content (Join-Path $cfg "settings.json") -Encoding utf8

$log = Join-Path $env:RUNNER_TEMP "e2e-app.log"
$env:RUST_LOG = "info"
$p0 = Start-Process -FilePath $exe -ArgumentList "--minimized" -PassThru -WorkingDirectory $dir `
  -RedirectStandardError $log
$start = Get-Date
Write-Host "[$(Get-Date -Format HH:mm:ss)] started $($prev.tag_name) (pid $($p0.Id)); waiting for the update"

$restarted = $null
while (((Get-Date) - $start).TotalMinutes -lt 15) {
  Start-Sleep -Seconds 15
  $procs = @(Get-ResonaProcesses)
  $restarted = $procs | Where-Object { $_.CommandLine -match '--after-update' -and $_.ExecutablePath -eq $exe }
  $elapsed = [int]((Get-Date) - $start).TotalSeconds
  Write-Host "[$elapsed s] original running: $(-not $p0.HasExited); Resona processes: $($procs.Count); restarted: $([bool]$restarted)"
  if ($restarted -and $p0.HasExited) { break }
}
Write-Host "--- log of the original process ---"
if (Test-Path $log) { Get-Content $log | Write-Host }
Write-Host "--- processes ---"
Get-ResonaProcesses | Format-List | Out-String | Write-Host
Write-Host "--- folder ---"
Get-ChildItem $dir -Force | Format-Table Name, Length | Out-String | Write-Host

try {
  if (-not ($restarted -and $p0.HasExited)) { throw "Resona didn't update and restart itself within 15 minutes" }
  $now = Get-SelfTestVersion $exe
  Write-Host "Resona.exe now reports $now"
  if ($now -ne $new) { throw "expected $new, got $now" }
  for ($i = 0; $i -lt 40; $i++) {
    $extra = Get-ChildItem $dir -Force | Where-Object { $_.Name -notin $keep }
    if (-not $extra) { break }
    Start-Sleep -Milliseconds 500
  }
  if ($extra) { throw "files left beside Resona.exe: $($extra.Name -join ', ')" }
  if ($viaSetup) {
    $shown = (Get-ItemProperty $uninstKey).DisplayVersion
    Write-Host "Settings > Apps now shows $shown"
    if ($shown -ne $new) { throw "Settings > Apps shows $shown after the update, expected $new" }
  }
  $how = if ($viaSetup) { "installed with Resona-Setup.exe" } else { "portable" }
  Write-Host "Updated $($prev.tag_name) -> $Tag ($how) in $([int]((Get-Date) - $start).TotalSeconds) s; nothing extra left in the folder."
} finally {
  Get-ResonaProcesses | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
}
