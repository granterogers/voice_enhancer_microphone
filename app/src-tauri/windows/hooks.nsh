; Resona-Setup.exe hooks, included by Tauri's NSIS template (bundle > windows > nsis > installerHooks).

!macro NSIS_HOOK_POSTINSTALL
  ; Before Resona-Setup.exe existed (Dec 2026), the one-line PowerShell install put a portable
  ; copy in %LOCALAPPDATA%\Programs\Resona. Move it over to this install: keep start-with-Windows
  ; on if it was on, pointing here, and remove the old copy (unless it's still running).
  ${If} ${FileExists} "$LOCALAPPDATA\Programs\Resona\Resona.exe"
    Push $R0
    ReadRegStr $R0 HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Resona"
    ${If} $R0 != ""
      WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Resona" '"$INSTDIR\${MAINBINARYNAME}.exe" --minimized'
    ${EndIf}
    Pop $R0
    Delete "$LOCALAPPDATA\Programs\Resona\Resona.exe"
    RMDir "$LOCALAPPDATA\Programs\Resona"
  ${EndIf}

  ; VB-CABLE is part of installing Resona: if it's missing, Resona asks Windows for admin rights
  ; once, downloads VB-Audio's pack (pinned SHA-256), opens VB-Audio's setup (click Install
  ; Driver; its licence doesn't allow a silent install from another installer) and renames the
  ; devices to "Resona Microphone". With VB-CABLE already there it only renames. Skipped for
  ; silent installs (/S: the one-line installer runs this step itself; tests stay unattended).
  ${IfNot} ${Silent}
  ${AndIf} $UpdateMode <> 1
    DetailPrint "Setting up VB-CABLE, the virtual microphone call apps use..."
    ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --cable install'
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ; Give VB-CABLE its own names back ("CABLE Output", "CABLE Input", "CABLE In 16 Ch" on) so it
  ; doesn't keep showing as "Resona Microphone" once Resona is gone. Not when the uninstaller only
  ; runs as part of an update. Resona asks Windows for admin rights itself if it needs them.
  ${If} $UpdateMode <> 1
  ${AndIf} ${FileExists} "$INSTDIR\${MAINBINARYNAME}.exe"
    ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --cable restore'
  ${EndIf}
!macroend
