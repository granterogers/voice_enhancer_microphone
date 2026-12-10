# Resona installer for Windows.
#
#   irm https://granterogers.github.io/voice_enhancer_microphone/install.ps1 | iex
#
# Downloads the latest Resona.exe from GitHub Releases, checks its SHA-256 against the release
# notes (and GitHub's own digest), puts it in %LOCALAPPDATA%\Programs\Resona, adds a Start menu
# shortcut and starts it. No admin rights. Running it again updates in place (or does nothing if
# you already have the latest). Once installed, Resona keeps itself up to date.
#
# Options (when run as a script, or via environment variables when piped to iex):
#   -NoLaunch    / RESONA_NO_LAUNCH=1   install or update, but don't start Resona
#   -InstallDir <path> / RESONA_DIR=<path>  install somewhere else
#   -Uninstall                          remove Resona, its shortcut and its start-with-Windows entry:
#     & ([scriptblock]::Create((irm https://granterogers.github.io/voice_enhancer_microphone/install.ps1))) -Uninstall
#
# Works in Windows PowerShell 5.1 and PowerShell 7. ASCII only, on purpose (5.1 reads scripts
# without a BOM as ANSI).
param(
    [switch]$Uninstall,
    [switch]$NoLaunch,
    [string]$InstallDir
)

# Everything runs in a child scope, so `irm | iex` doesn't leave settings (or the
# error preference) behind in your PowerShell session, and errors never close the window.
& {
    param([bool]$Uninstall, [bool]$NoLaunch, [string]$Dir)
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue' # the 5.1 progress bar makes downloads ~10x slower

    if ([Environment]::OSVersion.Platform -ne 'Win32NT') { throw 'Resona runs on Windows 10/11 only.' }

    $repo = 'granterogers/voice_enhancer_microphone'
    if (-not $Dir) { $Dir = $env:RESONA_DIR }
    if (-not $Dir) { $Dir = Join-Path $env:LOCALAPPDATA 'Programs\Resona' }
    if ($env:RESONA_NO_LAUNCH -eq '1') { $NoLaunch = $true }
    $exe = Join-Path $Dir 'Resona.exe'
    $shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'Resona.lnk'
    $runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'

    function Stop-Installed {
        # Only copies running from this install folder.
        $running = @(Get-Process -Name Resona -ErrorAction SilentlyContinue |
                Where-Object { $_.Path -and ($_.Path -ieq $exe) })
        foreach ($p in $running) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }
        foreach ($p in $running) { $p.WaitForExit(10000) | Out-Null }
        return ($running.Count -gt 0)
    }

    function Move-WithRetry([string]$From, [string]$To) {
        for ($i = 0; ; $i++) {
            try { Move-Item -LiteralPath $From -Destination $To -Force; return }
            catch { if ($i -ge 20) { throw }; Start-Sleep -Milliseconds 500 }
        }
    }

    if ($Uninstall) {
        Stop-Installed | Out-Null
        $runEntries = Get-ItemProperty -Path $runKey -ErrorAction SilentlyContinue
        if ($runEntries) {
            foreach ($prop in $runEntries.PSObject.Properties) {
                $value = [string]$prop.Value
                if ($prop.Name -notlike 'PS*' -and $value.IndexOf($exe, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
                    Remove-ItemProperty -Path $runKey -Name $prop.Name
                }
            }
        }
        if (Test-Path -LiteralPath $shortcut) { Remove-Item -LiteralPath $shortcut -Force }
        if (Test-Path -LiteralPath $Dir) { Remove-Item -LiteralPath $Dir -Recurse -Force }
        Write-Host "Resona removed from $Dir."
        Write-Host "Your settings are still in $env:APPDATA\app.resona.desktop (delete that folder to remove them)."
        return
    }

    if ($PSVersionTable.PSVersion.Major -lt 6) {
        # Windows PowerShell 5.1 may default to TLS 1.0, which GitHub refuses.
        [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    }

    Write-Host 'Looking up the latest Resona release...'
    $headers = @{ 'User-Agent' = 'resona-installer'; 'Accept' = 'application/vnd.github+json' }
    $release = Invoke-RestMethod -UseBasicParsing -Headers $headers -Uri "https://api.github.com/repos/$repo/releases/latest"
    $asset = @($release.assets | Where-Object { $_.name -eq 'Resona.exe' })[0]
    if (-not $asset) { throw "Release $($release.tag_name) has no Resona.exe." }
    $prefix = "https://github.com/$repo/releases/download/"
    if (-not $asset.browser_download_url.StartsWith($prefix)) { throw "Unexpected download URL $($asset.browser_download_url)" }

    # Same rule as the app's own updater: the SHA-256 line in the release notes must be there.
    $m = [regex]::Match([string]$release.body, 'SHA-256 of `Resona\.exe`: `([0-9a-fA-F]{64})`')
    if (-not $m.Success) { throw "Release $($release.tag_name) doesn't list a SHA-256 for Resona.exe yet; try again in a few minutes." }
    $sha = $m.Groups[1].Value.ToLowerInvariant()
    if ($asset.digest -and ($asset.digest -ne "sha256:$sha")) {
        throw "The release notes and GitHub disagree about Resona.exe's SHA-256; not installing."
    }
    $version = ([string]$release.tag_name).TrimStart('v')

    New-Item -ItemType Directory -Force -Path $Dir | Out-Null
    $wasRunning = $false
    $current = if (Test-Path -LiteralPath $exe) { (Get-FileHash -Algorithm SHA256 -LiteralPath $exe).Hash.ToLowerInvariant() }
    if ($current -eq $sha) {
        Write-Host "Resona $version is already installed in $Dir."
    }
    else {
        $tmp = "$exe.download"
        Write-Host "Downloading Resona $version ($([math]::Round($asset.size / 1MB)) MB)..."
        Invoke-WebRequest -UseBasicParsing -Headers @{ 'User-Agent' = 'resona-installer' } -Uri $asset.browser_download_url -OutFile $tmp
        $got = (Get-FileHash -Algorithm SHA256 -LiteralPath $tmp).Hash.ToLowerInvariant()
        if ($got -ne $sha) {
            Remove-Item -LiteralPath $tmp -Force
            throw "Download failed its checksum (expected $sha, got $got); nothing was changed."
        }
        $wasRunning = Stop-Installed
        Move-WithRetry $tmp $exe
        Write-Host "Installed Resona $version to $exe (SHA-256 $sha)."
    }

    $shell = New-Object -ComObject WScript.Shell
    $lnk = $shell.CreateShortcut($shortcut)
    $lnk.TargetPath = $exe
    $lnk.WorkingDirectory = $Dir
    $lnk.Description = 'Resona: clean, clear call audio'
    $lnk.Save()

    $cable = @(Get-CimInstance -ClassName Win32_SoundDevice -ErrorAction SilentlyContinue |
            Where-Object { $_.Name -like '*VB-Audio*' })
    if ($cable.Count -eq 0) {
        Write-Host ''
        Write-Host 'VB-CABLE was not found. Resona needs it to reach Teams, Zoom and Meet:'
        Write-Host '  install it from https://vb-audio.com/Cable/ (free), then restart Resona.'
    }

    $others = @(Get-Process -Name Resona -ErrorAction SilentlyContinue |
            Where-Object { $_.Path -and ($_.Path -ine $exe) } | ForEach-Object { $_.Path } | Sort-Object -Unique)
    foreach ($o in $others) {
        Write-Host ''
        Write-Host "Another copy of Resona is running from $o."
        Write-Host '  Quit it from its tray icon (turn off Start with Windows in its Settings first), then delete it.'
    }

    $running = @(Get-Process -Name Resona -ErrorAction SilentlyContinue | Where-Object { $_.Path -ieq $exe })
    if (-not $NoLaunch -and ($running.Count -eq 0 -or $wasRunning)) {
        Start-Process -FilePath $exe -WorkingDirectory $Dir
        Write-Host 'Resona is starting. Find it in the Start menu or the system tray.'
    }
    Write-Host 'Resona updates itself from GitHub from now on; there is nothing else to run.'
} ([bool]$Uninstall) ([bool]$NoLaunch) $InstallDir
