# End-to-end test of site/public/install.ps1 on a Windows runner, run the way users run it
# (piped to Invoke-Expression), against the latest published release.
#   ./scripts/installer-test.ps1 [-Installer site/public/install.ps1] [-Url https://.../install.ps1]
# With -Url the script is fetched with Invoke-RestMethod first, exactly like the one-liner.
param(
    [string]$Installer = "$PSScriptRoot/../site/public/install.ps1",
    [string]$Url
)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
Write-Host "PowerShell $($PSVersionTable.PSVersion) ($($PSVersionTable.PSEdition))"
if ($PSVersionTable.PSVersion.Major -lt 6) {
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
}

$text = if ($Url) { Invoke-RestMethod -UseBasicParsing -Uri $Url } else { Get-Content -Raw -LiteralPath $Installer }
if ($text -isnot [string]) { throw "Installer came back as $($text.GetType()), not text: irm | iex would fail." }

$dir = Join-Path $env:RUNNER_TEMP "resona-install-$([guid]::NewGuid().ToString('N').Substring(0, 8))"
$exe = Join-Path $dir 'Resona.exe'
$lnk = Join-Path ([Environment]::GetFolderPath('Programs')) 'Resona.lnk'
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$env:RESONA_DIR = $dir

$rel = Invoke-RestMethod -UseBasicParsing -Headers @{ 'User-Agent' = 'resona-ci' } -Uri 'https://api.github.com/repos/granterogers/voice_enhancer_microphone/releases/latest'
$want = [regex]::Match($rel.body, 'SHA-256 of `Resona\.exe`: `([0-9a-f]{64})`').Groups[1].Value
if (-not $want) { throw 'Latest release lists no SHA-256' }

function Running { @(Get-Process -Name Resona -ErrorAction SilentlyContinue | Where-Object { $_.Path -ieq $exe }) }

try {
    Write-Host "`n== 1. fresh install, no launch"
    $env:RESONA_NO_LAUNCH = '1'
    $ErrorActionPreference = 'Continue'
    $text | Invoke-Expression
    if ($ErrorActionPreference -ne 'Continue') { throw 'installer changed the caller''s $ErrorActionPreference' }
    $ErrorActionPreference = 'Stop'
    if ((Get-FileHash -Algorithm SHA256 $exe).Hash.ToLowerInvariant() -ne $want) { throw 'installed exe has the wrong SHA-256' }
    if (@(Get-ChildItem $dir).Count -ne 1) { throw "install folder holds more than Resona.exe: $(Get-ChildItem $dir)" }
    if (-not (Test-Path $lnk)) { throw 'no Start menu shortcut' }
    $target = (New-Object -ComObject WScript.Shell).CreateShortcut($lnk).TargetPath
    if ($target -ine $exe) { throw "shortcut points at $target" }
    if ((Running).Count -ne 0) { throw 'started despite RESONA_NO_LAUNCH' }

    Write-Host "`n== 2. run again: already installed, and this time it starts Resona"
    Remove-Item Env:RESONA_NO_LAUNCH
    $out = $text | Invoke-Expression 6>&1 | Out-String
    Write-Host $out
    if ($out -notmatch 'already installed') { throw 'second run did not report "already installed"' }
    for ($i = 0; $i -lt 20 -and (Running).Count -eq 0; $i++) { Start-Sleep -Milliseconds 500 }
    if ((Running).Count -eq 0) { throw 'Resona was not started' }

    Write-Host "`n== 3. damaged exe: the installer replaces it and starts Resona"
    $pid0 = (Running)[0].Id
    Stop-Process -Id $pid0 -Force; Start-Sleep 1
    [IO.File]::WriteAllBytes($exe, [byte[]](1, 2, 3))
    $text | Invoke-Expression
    if ((Get-FileHash -Algorithm SHA256 $exe).Hash.ToLowerInvariant() -ne $want) { throw 'corrupt exe was not replaced' }
    for ($i = 0; $i -lt 20 -and (Running).Count -eq 0; $i++) { Start-Sleep -Milliseconds 500 }
    if ((Running).Count -eq 0) { throw 'Resona was not started after the repair' }

    Write-Host "`n== 4. uninstall (with a start-with-Windows entry to clean up)"
    if (-not (Test-Path $runKey)) { New-Item -Path $runKey -Force | Out-Null } # absent on fresh runners
    New-ItemProperty -Path $runKey -Name 'ResonaTest' -Value "`"$exe`" --minimized" -Force | Out-Null
    & ([scriptblock]::Create($text)) -Uninstall
    if ((Running).Count -ne 0) { throw 'Resona still running after uninstall' }
    if (Test-Path $dir) { throw 'install folder still there' }
    if (Test-Path $lnk) { throw 'shortcut still there' }
    if ((Get-ItemProperty -Path $runKey).PSObject.Properties.Name -contains 'ResonaTest') { throw 'Run entry still there' }
    Write-Host "`nInstaller test passed."
}
finally {
    Running | ForEach-Object { Stop-Process -Id $_.Id -Force -ErrorAction SilentlyContinue }
    Remove-ItemProperty -Path $runKey -Name 'ResonaTest' -ErrorAction SilentlyContinue
}
