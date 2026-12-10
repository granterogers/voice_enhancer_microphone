# Installs each Resona installer silently, runs the installed app's --self-test, then uninstalls.
# Used by CI on windows-latest (no microphone, no VB-CABLE: the device check reports and passes).
param([Parameter(Mandatory = $true)][string]$BundleDir)
$ErrorActionPreference = "Stop"

# Start a process and wait for it alone (not its children) with a time limit, so a hung installer
# or app fails this step with a log instead of stalling the runner.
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

function Invoke-SelfTest([string]$exe, [string]$label) {
  Write-Host "== $label self-test: $exe"
  $out = Join-Path $env:RUNNER_TEMP "selftest-$label.txt"
  $code = Invoke-Bounded $exe @("--self-test", "--seconds", "5") 180 "$label self-test" `
    @{ RedirectStandardOutput = $out; NoNewWindow = $true }
  if (Test-Path $out) { Get-Content $out | Write-Host }
  $tmp = Join-Path $env:TEMP "resona-self-test.txt"
  if (Test-Path $tmp) { Get-Content $tmp | Write-Host }
  if ($code -ne 0) { throw "$label self-test failed with exit code $code" }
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
$code = Invoke-Bounded $nsis.FullName @("/S") 600 "NSIS install"
if ($code -ne 0) { throw "NSIS install failed: $code" }
$exe = Find-AppExe @("$env:LOCALAPPDATA\Resona", "$env:LOCALAPPDATA\Programs\Resona")
Invoke-SelfTest $exe "nsis"
$un = Get-ChildItem (Split-Path $exe) -Filter "uninstall*.exe" | Select-Object -First 1
if ($un) {
  $null = Invoke-Bounded $un.FullName @("/S") 300 "NSIS uninstall"
  # NSIS uninstallers relaunch themselves from %TEMP% and return at once: wait for the files to go.
  for ($i = 0; $i -lt 60 -and (Test-Path $exe); $i++) { Start-Sleep -Milliseconds 500 }
}

# Where Windows says a product was installed (uninstall registry entries).
function Get-InstallLocations([string]$name) {
  $keys = @(
    "HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*",
    "HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*",
    "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*"
  )
  Get-ItemProperty $keys -ErrorAction SilentlyContinue |
    Where-Object { $_.DisplayName -like "$name*" -and $_.InstallLocation } |
    ForEach-Object { $_.InstallLocation.Trim('"') }
}

# MSI (per-machine, quiet).
$msi = Get-ChildItem "$BundleDir/msi/*.msi" | Select-Object -First 1
if (-not $msi) { throw "no MSI in $BundleDir/msi" }
Write-Host "Installing $($msi.Name)"
$log = Join-Path $env:RUNNER_TEMP "msi-install.log"
$code = Invoke-Bounded msiexec.exe @("/i", "`"$($msi.FullName)`"", "/qn", "/norestart", "/l*v", "`"$log`"") 600 "MSI install"
if ($code -ne 0) { Get-Content $log -Tail 50 | Write-Host; throw "MSI install failed: $code" }
$dirs = @("$env:ProgramFiles\Resona", "${env:ProgramFiles(x86)}\Resona")
$dirs += @(Get-InstallLocations "Resona")
# The MSI's own record of its install directory.
$dirs += @(Select-String -Path $log -Pattern 'Property\(S\): (INSTALLDIR|APPLICATIONFOLDER) = (.+)$' |
  ForEach-Object { $_.Matches[0].Groups[2].Value.Trim() })
$dirs = $dirs | Where-Object { $_ } | Select-Object -Unique
try {
  $exe = Find-AppExe $dirs
} catch {
  Write-Host "MSI install directory properties:"
  Select-String -Path $log -Pattern 'Property\(S\): (INSTALLDIR|APPLICATIONFOLDER|ProductName|ALLUSERS|ProgramFiles64Folder)' | ForEach-Object { Write-Host $_.Line }
  Select-String -Path $log -Pattern 'Installation success|Product: |Return value 3' | ForEach-Object { Write-Host $_.Line }
  throw
}
Invoke-SelfTest $exe "msi"
$null = Invoke-Bounded msiexec.exe @("/x", "`"$($msi.FullName)`"", "/qn", "/norestart") 600 "MSI uninstall"
Write-Host "Installer smoke test passed."
