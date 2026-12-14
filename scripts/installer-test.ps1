# End-to-end test of site/public/install.ps1 on a Windows runner, run the way users run it
# (piped to Invoke-Expression).
#   ./scripts/installer-test.ps1 [-Url https://.../install.ps1] [-ReleaseDir dist] [-Portable]
# By default it installs the latest published release. -Url fetches the script with
# Invoke-RestMethod first, exactly like the one-liner. -ReleaseDir uses a local build
# (Resona.exe + Resona-Setup.exe) instead, and also checks that an older one-line install is moved
# over. -Portable tests the no-installer mode. With an installer available (and not -Portable) the
# script must install through Resona-Setup.exe; otherwise it installs the portable exe.
param(
    [string]$Installer = "$PSScriptRoot/../site/public/install.ps1",
    [string]$Url,
    [string]$ReleaseDir,
    [switch]$Portable
)
$ErrorActionPreference = 'Stop'
# Any uncaught error fails the step with a non-zero exit code, in Windows PowerShell 5.1 too.
trap { Write-Host "FAILED: $_"; exit 1 }
$ProgressPreference = 'SilentlyContinue'
$passed = $false
Write-Host "PowerShell $($PSVersionTable.PSVersion) ($($PSVersionTable.PSEdition))"
if ($PSVersionTable.PSVersion.Major -lt 6) {
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
}

$text = if ($Url) { Invoke-RestMethod -UseBasicParsing -Uri $Url } else { Get-Content -Raw -LiteralPath $Installer }
if ($text -isnot [string]) { throw "Installer came back as $($text.GetType()), not text: irm | iex would fail." }

$dir = Join-Path $env:RUNNER_TEMP "resona-install-$([guid]::NewGuid().ToString('N').Substring(0, 8))"
$exe = Join-Path $dir 'Resona.exe'
$lnk = Join-Path ([Environment]::GetFolderPath('Programs')) 'Resona.lnk'
$desktopLnk = Join-Path ([Environment]::GetFolderPath('Desktop')) 'Resona.lnk'
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$uninstKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Resona'
$legacyDir = Join-Path $env:LOCALAPPDATA 'Programs\Resona'
$env:RESONA_DIR = $dir
# Unattended: VB-Audio's setup window would wait for a click (scripts/vbcable-test.ps1 covers it).
$env:RESONA_NO_CABLE = '1'
if ($Portable) { $env:RESONA_PORTABLE = '1' } else { Remove-Item Env:RESONA_PORTABLE -ErrorAction SilentlyContinue }
if (-not (Test-Path $runKey)) { New-Item -Path $runKey -Force | Out-Null } # absent on fresh runners

if ($ReleaseDir) {
    $ReleaseDir = (Resolve-Path $ReleaseDir).Path
    $env:RESONA_RELEASE_DIR = $ReleaseDir
    $want = (Get-FileHash -Algorithm SHA256 (Join-Path $ReleaseDir 'Resona.exe')).Hash.ToLowerInvariant()
    $hasSetup = Test-Path (Join-Path $ReleaseDir 'Resona-Setup.exe')
}
else {
    $rel = Invoke-RestMethod -UseBasicParsing -Headers @{ 'User-Agent' = 'resona-ci' } -Uri 'https://api.github.com/repos/granterogers/voice_enhancer_microphone/releases/latest'
    $want = [regex]::Match($rel.body, 'SHA-256 of `Resona\.exe`: `([0-9a-f]{64})`').Groups[1].Value
    if (-not $want) { throw 'Latest release lists no SHA-256' }
    $hasSetup = [bool](@($rel.assets | Where-Object { $_.name -eq 'Resona-Setup.exe' }).Count) -and
        ($rel.body -match 'SHA-256 of `Resona-Setup\.exe`')
}
$viaSetup = $hasSetup -and -not $Portable
Write-Host ("Mode: " + $(if ($viaSetup) { 'Resona-Setup.exe (silent)' } else { 'portable Resona.exe' }))
$expected = if ($viaSetup) { @('Resona.exe', 'uninstall.exe') } else { @('Resona.exe') }

# Each installer run happens in a fresh PowerShell of the same edition, the way a user pastes the
# one-liner into a new window (running it inside this script's scope would let its parameters
# collide with ours). Any error, or a changed $ErrorActionPreference, fails the run.
$psExe = (Get-Process -Id $PID).Path
$scriptFile = Join-Path $env:RUNNER_TEMP "install-under-test-$([guid]::NewGuid().ToString('N').Substring(0, 8)).ps1"
[IO.File]::WriteAllText($scriptFile, $text)
$fetch = if ($Url) { "Invoke-RestMethod -UseBasicParsing -Uri '$Url'" } else { "Get-Content -Raw -LiteralPath '$scriptFile'" }
# Windows PowerShell 5.1 may default to TLS 1.0, which GitHub refuses (users on 5.1 have the same
# default; the installer itself sets TLS 1.2 for its own downloads, but not for fetching itself).
$tls = "[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12; "
function Invoke-Installer([switch]$Uninstall) {
    $run = if ($Uninstall) { "& ([scriptblock]::Create(($fetch))) -Uninstall" } else { "($fetch) | Invoke-Expression" }
    $cmd = $tls + "`$ErrorActionPreference = 'Continue'; try { $run } catch { Write-Host `"INSTALLER ERROR: `$_`"; exit 1 }; " +
        "if (-not `$?) { exit 1 }; if (`$ErrorActionPreference -ne 'Continue') { Write-Host 'installer changed the caller''s ErrorActionPreference'; exit 2 }; exit 0"
    $out = & $psExe -NoProfile -NonInteractive -ExecutionPolicy Bypass -Command $cmd 2>&1 | Out-String
    Write-Host $out
    if ($LASTEXITCODE -ne 0) { throw "installer run failed (exit code $LASTEXITCODE)" }
    return $out
}

function Running { @(Get-Process -Name Resona -ErrorAction SilentlyContinue | Where-Object { $_.Path -ieq $exe }) }
function Sha([string]$p) { (Get-FileHash -Algorithm SHA256 -LiteralPath $p).Hash.ToLowerInvariant() }

try {
    if ($ReleaseDir) {
        Write-Host "`n== 0. an older one-line install (portable, start with Windows on) to move over"
        New-Item -ItemType Directory -Force $legacyDir | Out-Null
        Copy-Item (Join-Path $ReleaseDir 'Resona.exe') (Join-Path $legacyDir 'Resona.exe')
        New-ItemProperty -Path $runKey -Name 'Resona' -Value "`"$legacyDir\Resona.exe`" --minimized" -Force | Out-Null
    }

    Write-Host "`n== 1. fresh install, no launch"
    $hadDesktop = Test-Path $desktopLnk
    $env:RESONA_NO_LAUNCH = '1'
    $null = Invoke-Installer
    if ((Sha $exe) -ne $want) { throw 'installed exe has the wrong SHA-256' }
    $names = @(Get-ChildItem $dir | ForEach-Object { $_.Name } | Sort-Object)
    if (Compare-Object $names ($expected | Sort-Object)) { throw "install folder holds: $($names -join ', '); expected: $($expected -join ', ')" }
    if (-not (Test-Path $lnk)) { throw 'no Start menu shortcut' }
    $target = (New-Object -ComObject WScript.Shell).CreateShortcut($lnk).TargetPath
    if ($target -ine $exe) { throw "shortcut points at $target" }
    if (-not $hadDesktop -and (Test-Path $desktopLnk)) { throw 'a desktop shortcut was added' }
    if ((Running).Count -ne 0) { throw 'started despite RESONA_NO_LAUNCH' }
    if ($viaSetup) {
        $entry = Get-ItemProperty $uninstKey
        Write-Host "Settings > Apps: $($entry.DisplayName) $($entry.DisplayVersion) in $($entry.InstallLocation)"
        if ($entry.InstallLocation.Trim('"').TrimEnd('\') -ine $dir) { throw 'Settings > Apps entry points elsewhere' }
    }
    elseif (Test-Path $uninstKey) { throw 'portable install created a Settings > Apps entry' }
    if ($ReleaseDir) {
        if (Test-Path (Join-Path $legacyDir 'Resona.exe')) { throw 'the older one-line install is still there' }
        $run = (Get-ItemProperty $runKey).Resona
        if ($run -ne "`"$exe`" --minimized") { throw "start-with-Windows entry not moved: $run" }
    }

    Write-Host "`n== 2. run again: already installed, and this time it starts Resona"
    Remove-Item Env:RESONA_NO_LAUNCH
    $out = Invoke-Installer
    if ($out -notmatch 'already installed') { throw 'second run did not report "already installed"' }
    for ($i = 0; $i -lt 20 -and (Running).Count -eq 0; $i++) { Start-Sleep -Milliseconds 500 }
    if ((Running).Count -eq 0) { throw 'Resona was not started' }

    Write-Host "`n== 3. damaged exe: the installer replaces it and starts Resona"
    $pid0 = (Running)[0].Id
    Stop-Process -Id $pid0 -Force; Start-Sleep 1
    [IO.File]::WriteAllBytes($exe, [byte[]](1, 2, 3))
    $null = Invoke-Installer
    if ((Sha $exe) -ne $want) { throw 'corrupt exe was not replaced' }
    for ($i = 0; $i -lt 20 -and (Running).Count -eq 0; $i++) { Start-Sleep -Milliseconds 500 }
    if ((Running).Count -eq 0) { throw 'Resona was not started after the repair' }

    Write-Host "`n== 4. uninstall while running, with start-with-Windows on"
    New-ItemProperty -Path $runKey -Name 'Resona' -Value "`"$exe`" --minimized" -Force | Out-Null
    $null = Invoke-Installer -Uninstall
    if ((Running).Count -ne 0) { throw 'Resona still running after uninstall' }
    if (Test-Path $exe) { throw 'Resona.exe still there' }
    if (Test-Path $lnk) { throw 'shortcut still there' }
    if (Test-Path $uninstKey) { throw 'Settings > Apps entry still there' }
    if ((Get-ItemProperty -Path $runKey).PSObject.Properties.Name -contains 'Resona') { throw 'start-with-Windows entry still there' }
    Write-Host "`nInstaller test passed."
    $passed = $true
}
finally {
    Get-Process -Name Resona -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    Remove-ItemProperty -Path $runKey -Name 'Resona' -ErrorAction SilentlyContinue
    foreach ($v in 'RESONA_DIR', 'RESONA_PORTABLE', 'RESONA_RELEASE_DIR', 'RESONA_NO_LAUNCH') { Remove-Item "Env:$v" -ErrorAction SilentlyContinue }
    Remove-Item -LiteralPath $scriptFile -ErrorAction SilentlyContinue
}
# Never let a run that stopped early look like a pass (Windows PowerShell can exit 0 after an error).
if (-not $passed) { Write-Host 'Installer test did NOT pass.'; exit 1 }
exit 0
