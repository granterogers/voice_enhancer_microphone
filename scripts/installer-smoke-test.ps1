# Installs each Resona installer silently, runs the installed app's --self-test, then uninstalls.
# Used by CI on windows-latest (no microphone, no VB-CABLE: the device check reports and passes).
param([Parameter(Mandatory = $true)][string]$BundleDir)
$ErrorActionPreference = "Stop"

function Invoke-SelfTest([string]$exe, [string]$label) {
  Write-Host "== $label self-test: $exe"
  $out = Join-Path $env:RUNNER_TEMP "selftest-$label.txt"
  $p = Start-Process -FilePath $exe -ArgumentList "--self-test", "--seconds", "5" -Wait -PassThru `
    -RedirectStandardOutput $out -NoNewWindow
  if (Test-Path $out) { Get-Content $out | Write-Host }
  $tmp = Join-Path $env:TEMP "resona-self-test.txt"
  if (Test-Path $tmp) { Get-Content $tmp | Write-Host }
  if ($p.ExitCode -ne 0) { throw "$label self-test failed with exit code $($p.ExitCode)" }
}

function Find-AppExe([string[]]$dirs) {
  foreach ($d in $dirs) {
    if (Test-Path $d) {
      $exe = Get-ChildItem -Path $d -Filter *.exe -Recurse |
        Where-Object { $_.Name -notmatch "^(uninstall|unins)" } | Select-Object -First 1
      if ($exe) { return $exe.FullName }
    }
  }
  throw "installed Resona executable not found in: $($dirs -join ', ')"
}

# NSIS (per-user install, silent).
$nsis = Get-ChildItem "$BundleDir/nsis/*-setup.exe" | Select-Object -First 1
if (-not $nsis) { throw "no NSIS installer in $BundleDir/nsis" }
Write-Host "Installing $($nsis.Name)"
$p = Start-Process -FilePath $nsis.FullName -ArgumentList "/S" -Wait -PassThru
if ($p.ExitCode -ne 0) { throw "NSIS install failed: $($p.ExitCode)" }
$exe = Find-AppExe @("$env:LOCALAPPDATA\Resona", "$env:LOCALAPPDATA\Programs\Resona")
Invoke-SelfTest $exe "nsis"
$un = Get-ChildItem (Split-Path $exe) -Filter "uninstall*.exe" | Select-Object -First 1
if ($un) { Start-Process -FilePath $un.FullName -ArgumentList "/S" -Wait }

# MSI (per-machine, quiet).
$msi = Get-ChildItem "$BundleDir/msi/*.msi" | Select-Object -First 1
if (-not $msi) { throw "no MSI in $BundleDir/msi" }
Write-Host "Installing $($msi.Name)"
$log = Join-Path $env:RUNNER_TEMP "msi-install.log"
$p = Start-Process msiexec.exe -ArgumentList "/i", "`"$($msi.FullName)`"", "/qn", "/norestart", "/l*v", "`"$log`"" -Wait -PassThru
if ($p.ExitCode -ne 0) { Get-Content $log -Tail 50 | Write-Host; throw "MSI install failed: $($p.ExitCode)" }
$exe = Find-AppExe @("$env:ProgramFiles\Resona", "${env:ProgramFiles(x86)}\Resona")
Invoke-SelfTest $exe "msi"
Start-Process msiexec.exe -ArgumentList "/x", "`"$($msi.FullName)`"", "/qn", "/norestart" -Wait
Write-Host "Installer smoke test passed."
