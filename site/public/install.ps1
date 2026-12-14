# Resona installer for Windows.
#
#   irm https://granterogers.github.io/voice_enhancer_microphone/install.ps1 | iex
#
# Downloads the latest Resona-Setup.exe from GitHub Releases, checks its SHA-256 against the release
# notes (and GitHub's own digest), and runs it silently: Resona is installed for your Windows
# account in %LOCALAPPDATA%\Resona (no admin), appears in the Start menu and in Settings > Apps,
# and starts. Running this again repairs or updates it, or does nothing if you have the latest.
# Once installed, Resona keeps itself up to date.
#
# Options (as script parameters, or environment variables when piped to iex):
#   -NoLaunch          / RESONA_NO_LAUNCH=1   install or update, but don't start Resona
#   -Portable          / RESONA_PORTABLE=1    no installer: just put Resona.exe in the folder
#   -InstallDir <path> / RESONA_DIR=<path>    install somewhere else
#   -NoCable           / RESONA_NO_CABLE=1    don't set up VB-CABLE (normally, if it's missing,
#                                             Windows asks for admin rights and VB-Audio's own
#                                             setup opens: click Install Driver)
#   -Uninstall                                remove Resona (your settings are kept):
#     & ([scriptblock]::Create((irm https://granterogers.github.io/voice_enhancer_microphone/install.ps1))) -Uninstall
#   -ReleaseDir <dir>  / RESONA_RELEASE_DIR   (testing) use Resona.exe / Resona-Setup.exe from a
#                                             local folder instead of the latest GitHub release
#
# Works in Windows PowerShell 5.1 and PowerShell 7. ASCII only, on purpose (5.1 reads scripts
# without a BOM as ANSI).
param(
    [switch]$Uninstall,
    [switch]$NoLaunch,
    [switch]$Portable,
    [switch]$NoCable,
    [string]$InstallDir,
    [string]$ReleaseDir
)

# Everything runs in a child scope, so `irm | iex` doesn't leave settings (or the
# error preference) behind in your PowerShell session, and errors never close the window.
& {
    param([bool]$Uninstall, [bool]$NoLaunch, [bool]$Portable, [bool]$NoCable, [string]$Dir, [string]$ReleaseDir)
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue' # the 5.1 progress bar makes downloads ~10x slower

    if ([Environment]::OSVersion.Platform -ne 'Win32NT') { throw 'Resona runs on Windows 10/11 only.' }

    $repo = 'granterogers/voice_enhancer_microphone'
    $customDir = [bool]($Dir -or $env:RESONA_DIR)
    if (-not $Dir) { $Dir = $env:RESONA_DIR }
    if (-not $Dir) { $Dir = Join-Path $env:LOCALAPPDATA 'Resona' }
    $Dir = $Dir.TrimEnd('\')
    if (-not $ReleaseDir) { $ReleaseDir = $env:RESONA_RELEASE_DIR }
    if ($env:RESONA_NO_LAUNCH -eq '1') { $NoLaunch = $true }
    if ($env:RESONA_PORTABLE -eq '1') { $Portable = $true }
    $exe = Join-Path $Dir 'Resona.exe'
    # Where the one-line install put Resona before Resona-Setup.exe existed (Dec 2026).
    $legacyDir = Join-Path $env:LOCALAPPDATA 'Programs\Resona'
    $shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'Resona.lnk'
    $desktopLnk = Join-Path ([Environment]::GetFolderPath('Desktop')) 'Resona.lnk'
    $runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
    $uninstKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Resona'

    function Get-Sha([string]$Path) { (Get-FileHash -Algorithm SHA256 -LiteralPath $Path).Hash.ToLowerInvariant() }

    function Stop-Resona([string[]]$Folders) {
        # Only copies running from these folders. Returns whether any was running.
        $exes = @($Folders | ForEach-Object { Join-Path $_ 'Resona.exe' })
        $running = @(Get-Process -Name Resona -ErrorAction SilentlyContinue |
                Where-Object { $p = $_.Path; $p -and @($exes | Where-Object { $_ -ieq $p }).Count -gt 0 })
        foreach ($p in $running) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }
        foreach ($p in $running) { $p.WaitForExit(10000) | Out-Null }
        return ($running.Count -gt 0)
    }

    function Remove-PortableCopy([string]$Folder) {
        # A portable copy: its exe, the Start menu shortcut and start-with-Windows entries pointing at it.
        $target = Join-Path $Folder 'Resona.exe'
        $runEntries = Get-ItemProperty -Path $runKey -ErrorAction SilentlyContinue
        if ($runEntries) {
            foreach ($prop in $runEntries.PSObject.Properties) {
                if ($prop.Name -notlike 'PS*' -and ([string]$prop.Value).IndexOf($target, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
                    Remove-ItemProperty -Path $runKey -Name $prop.Name
                }
            }
        }
        if ((Test-Path -LiteralPath $shortcut) -and
            ((New-Object -ComObject WScript.Shell).CreateShortcut($shortcut).TargetPath -ieq $target)) {
            Remove-Item -LiteralPath $shortcut -Force
        }
        if (Test-Path -LiteralPath $Folder) { Remove-Item -LiteralPath $Folder -Recurse -Force }
    }

    function Wait-Until([scriptblock]$Cond, [int]$Seconds) {
        for ($i = 0; $i -lt $Seconds * 2; $i++) { if (& $Cond) { return $true }; Start-Sleep -Milliseconds 500 }
        return $false
    }

    if ($Uninstall) {
        $entry = Get-ItemProperty -Path $uninstKey -ErrorAction SilentlyContinue
        Stop-Resona @($Dir, $legacyDir) | Out-Null
        if ($entry -and $entry.UninstallString) {
            $un = ([string]$entry.UninstallString).Trim('"')
            $installed = Join-Path ([string]$entry.InstallLocation).Trim('"').TrimEnd('\') 'Resona.exe'
            if (Test-Path -LiteralPath $un) {
                Stop-Resona @((Split-Path $installed)) | Out-Null
                Start-Process -FilePath $un -ArgumentList '/S' -Wait
                # The uninstaller re-launches itself from %TEMP% and returns at once.
                if (-not (Wait-Until { -not (Test-Path -LiteralPath $installed) -and -not (Test-Path $uninstKey) } 120)) {
                    throw "The uninstaller didn't finish; remove Resona from Settings > Apps instead."
                }
                Write-Host "Resona uninstalled (it's gone from Settings > Apps too)."
            }
        }
        foreach ($d in @($Dir, $legacyDir)) {
            if (Test-Path -LiteralPath (Join-Path $d 'Resona.exe')) { Remove-PortableCopy $d; Write-Host "Removed Resona from $d." }
        }
        Write-Host "Your settings are still in $env:APPDATA\app.resona.desktop (delete that folder to remove them)."
        return
    }

    if ($PSVersionTable.PSVersion.Major -lt 6) {
        # Windows PowerShell 5.1 may default to TLS 1.0, which GitHub refuses.
        [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    }

    # What to install: name -> @{ Sha; Size; Get = scriptblock(dest) }.
    $assets = @{}
    if ($ReleaseDir) {
        $version = 'local build'
        foreach ($name in 'Resona.exe', 'Resona-Setup.exe') {
            $src = Join-Path $ReleaseDir $name
            if (Test-Path -LiteralPath $src) {
                $assets[$name] = @{ Sha = (Get-Sha $src); Size = (Get-Item $src).Length; Get = { param($d) Copy-Item -LiteralPath $src -Destination $d }.GetNewClosure() }
            }
        }
    }
    else {
        Write-Host 'Looking up the latest Resona release...'
        $headers = @{ 'User-Agent' = 'resona-installer'; 'Accept' = 'application/vnd.github+json' }
        $release = Invoke-RestMethod -UseBasicParsing -Headers $headers -Uri "https://api.github.com/repos/$repo/releases/latest"
        $version = ([string]$release.tag_name).TrimStart('v')
        $prefix = "https://github.com/$repo/releases/download/"
        foreach ($name in 'Resona.exe', 'Resona-Setup.exe') {
            $a = @($release.assets | Where-Object { $_.name -eq $name })[0]
            if (-not $a) { continue }
            if (-not $a.browser_download_url.StartsWith($prefix)) { throw "Unexpected download URL $($a.browser_download_url)" }
            # Same rule as the app's own updater: the SHA-256 line in the release notes must be there.
            $m = [regex]::Match([string]$release.body, ('SHA-256 of `' + [regex]::Escape($name) + '`: `([0-9a-fA-F]{64})`'))
            if (-not $m.Success) { continue }
            $sha = $m.Groups[1].Value.ToLowerInvariant()
            if ($a.digest -and ($a.digest -ne "sha256:$sha")) {
                throw "The release notes and GitHub disagree about $name's SHA-256; not installing."
            }
            $url = $a.browser_download_url
            $assets[$name] = @{ Sha = $sha; Size = $a.size; Get = { param($d) Invoke-WebRequest -UseBasicParsing -Headers @{ 'User-Agent' = 'resona-installer' } -Uri $url -OutFile $d }.GetNewClosure() }
        }
    }
    if (-not $assets['Resona.exe']) { throw "Release $version has no Resona.exe with a published SHA-256 yet; try again in a few minutes." }
    $useSetup = -not $Portable -and $assets.ContainsKey('Resona-Setup.exe')
    $want = $assets['Resona.exe'].Sha # the installer installs this same exe

    function Get-Verified([string]$Name, [string]$Dest) {
        $a = $assets[$Name]
        Write-Host "Downloading $Name ($([math]::Round($a.Size / 1MB)) MB)..."
        & $a.Get $Dest
        $got = Get-Sha $Dest
        if ($got -ne $a.Sha) {
            Remove-Item -LiteralPath $Dest -Force
            throw "$Name failed its checksum (expected $($a.Sha), got $got); nothing was changed."
        }
    }

    $wasRunning = $false
    $upToDate = (Test-Path -LiteralPath $exe) -and ((Get-Sha $exe) -eq $want) -and
        ((-not $useSetup) -or (Test-Path $uninstKey))
    if ($upToDate) {
        Write-Host "Resona $version is already installed in $Dir."
    }
    elseif ($useSetup) {
        $tmpDir = Join-Path ([IO.Path]::GetTempPath()) ("resona-setup-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
        New-Item -ItemType Directory -Force -Path $tmpDir | Out-Null
        try {
            $setup = Join-Path $tmpDir 'Resona-Setup.exe'
            Get-Verified 'Resona-Setup.exe' $setup
            $hadDesktopLnk = Test-Path -LiteralPath $desktopLnk
            $wasRunning = Stop-Resona @($Dir, $legacyDir)
            Write-Host "Installing Resona $version..."
            $setupArgs = @('/S')
            if ($customDir) { $setupArgs += "/D=$Dir" } # NSIS: must be last, unquoted
            $p = Start-Process -FilePath $setup -ArgumentList $setupArgs -PassThru -Wait
            if ($p.ExitCode -ne 0) { throw "Resona-Setup.exe failed (exit code $($p.ExitCode))." }
            if (-not (Test-Path -LiteralPath $exe) -or ((Get-Sha $exe) -ne $want)) { throw "Resona-Setup.exe finished but $exe isn't the expected build." }
            # A silent install adds a desktop shortcut; this command promises the Start menu only.
            if (-not $hadDesktopLnk -and (Test-Path -LiteralPath $desktopLnk)) { Remove-Item -LiteralPath $desktopLnk -Force }
        }
        finally { Remove-Item -LiteralPath $tmpDir -Recurse -Force -ErrorAction SilentlyContinue }
        Write-Host "Installed Resona $version to $Dir (also in Settings > Apps)."
    }
    else {
        New-Item -ItemType Directory -Force -Path $Dir | Out-Null
        $tmp = "$exe.download"
        Get-Verified 'Resona.exe' $tmp
        $wasRunning = Stop-Resona @($Dir, $legacyDir)
        for ($i = 0; ; $i++) {
            try { Move-Item -LiteralPath $tmp -Destination $exe -Force; break }
            catch { if ($i -ge 20) { throw }; Start-Sleep -Milliseconds 500 }
        }
        $lnk = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut)
        $lnk.TargetPath = $exe
        $lnk.WorkingDirectory = $Dir
        $lnk.Description = 'Resona: clean, clear call audio'
        $lnk.Save()
        Write-Host "Installed portable Resona $version to $exe (SHA-256 $want)."
    }

    # Move people off the older one-line location; keep start-with-Windows on if it was.
    if (($legacyDir -ine $Dir) -and (Test-Path -LiteralPath (Join-Path $legacyDir 'Resona.exe'))) {
        $runValue = [string](Get-ItemProperty -Path $runKey -ErrorAction SilentlyContinue).Resona
        if ($runValue.IndexOf($legacyDir, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
            Set-ItemProperty -Path $runKey -Name 'Resona' -Value "`"$exe`" --minimized"
        }
        if (Stop-Resona @($legacyDir)) { $wasRunning = $true }
        Remove-PortableCopy $legacyDir
        if (-not (Test-Path -LiteralPath $shortcut)) {
            $lnk = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut)
            $lnk.TargetPath = $exe
            $lnk.WorkingDirectory = $Dir
            $lnk.Save()
        }
        Write-Host "Moved Resona from $legacyDir to $Dir."
    }

    $cable = @(Get-CimInstance -ClassName Win32_SoundDevice -ErrorAction SilentlyContinue |
            Where-Object { $_.Name -like '*VB-Audio*' })
    $skipCable = $NoCable -or ($env:RESONA_NO_CABLE -eq '1')
    if ($cable.Count -eq 0 -and -not $skipCable) {
        Write-Host ''
        Write-Host 'Setting up VB-CABLE, the virtual microphone Teams, Zoom and Meet will use.'
        Write-Host '  Click Yes when Windows asks, then "Install Driver" in VB-Audio''s setup.'
        Write-Host '  (VB-CABLE is free donationware by VB-Audio Software: www.vb-cable.com)'
        $c = Start-Process -FilePath $exe -ArgumentList '--cable', 'install' -PassThru -Wait
        switch ($c.ExitCode) {
            0 { Write-Host 'VB-CABLE is installed. Pick "Resona Microphone" as the microphone in your call app.' }
            4 { Write-Host 'Skipped (Windows didn''t get admin rights). Click "Install VB-CABLE" in Resona to try again.' }
            3 { Write-Host 'VB-CABLE wasn''t installed. Click "Install VB-CABLE" in Resona to try again; if it''s there after a restart, Resona picks it up.' }
            default { Write-Host 'VB-CABLE could not be set up. Click "Install VB-CABLE" in Resona, or get it from https://vb-audio.com/Cable/.' }
        }
    }
    elseif ($cable.Count -eq 0) {
        Write-Host ''
        Write-Host 'VB-CABLE was not found. Resona needs it to reach Teams, Zoom and Meet:'
        Write-Host '  click "Install VB-CABLE" in Resona (it opens VB-Audio''s own installer),'
        Write-Host '  or get it from https://vb-audio.com/Cable/ (free donationware).'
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
} ([bool]$Uninstall) ([bool]$NoLaunch) ([bool]$Portable) ([bool]$NoCable) $InstallDir $ReleaseDir
