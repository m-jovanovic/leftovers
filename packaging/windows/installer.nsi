; The Windows installer. For the current user only, so it asks for no rights.
; package.sh passes in VERSION, BIN (folder with the programs) and OUT.

Unicode true
SetCompressor /SOLID lzma
!include MUI2.nsh

!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Leftovers"

Name "Leftovers"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\Leftovers"
InstallDirRegKey HKCU "${UNINSTALL_KEY}" "InstallLocation"
RequestExecutionLevel user
ManifestDPIAware true

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "Leftovers"
VIAddVersionKey "FileDescription" "Leftovers installer"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "MIT licence"

!define MUI_ICON "..\..\crates\app\icons\icon.ico"
!define MUI_UNICON "..\..\crates\app\icons\icon.ico"
!define MUI_FINISHPAGE_RUN "$INSTDIR\leftovers-app.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Open Leftovers"

!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

; Windows does not let anyone write to a program that runs. The app is never
; closed from here: it may be in the middle of a cleanup.
!macro WaitUntilClosed
  ClearErrors
  ${If} ${FileExists} "$INSTDIR\leftovers-app.exe"
    ${Do}
      ClearErrors
      FileOpen $0 "$INSTDIR\leftovers-app.exe" a
      ${IfNot} ${Errors}
        FileClose $0
        ${ExitDo}
      ${EndIf}
      MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION \
        "Leftovers is still running. Right-click its icon in the taskbar corner and choose Quit Leftovers, then try again." \
        /SD IDCANCEL IDRETRY +2
      Abort
    ${Loop}
  ${EndIf}
!macroend

; Terminals that open from here on know the new PATH.
!macro ChangePath ACTION
  InitPluginsDir
  File "/oname=$PLUGINSDIR\path.ps1" "path.ps1"
  nsExec::Exec 'powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$PLUGINSDIR\path.ps1" ${ACTION} "$INSTDIR\bin"'
  Pop $0
  SendMessage ${HWND_BROADCAST} ${WM_SETTINGCHANGE} 0 "STR:Environment" /TIMEOUT=5000
!macroend

Section
  !insertmacro WaitUntilClosed
  SetOutPath "$INSTDIR"
  File "${BIN}\leftovers-app.exe"
  ; In a folder of its own, because everything in a folder on PATH is a command.
  SetOutPath "$INSTDIR\bin"
  File "${BIN}\leftovers.exe"
  SetOutPath "$INSTDIR"
  ; Where it was until 0.1.1.
  Delete "$INSTDIR\leftovers.exe"
  !insertmacro ChangePath add
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Leftovers.lnk" "$INSTDIR\leftovers-app.exe"

  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "Leftovers"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\leftovers-app.exe"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "Milan Jovanović"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
  SectionGetSize 0 $0
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "EstimatedSize" $0
SectionEnd

; Leaves the settings in %APPDATA% alone.
Section Uninstall
  !insertmacro WaitUntilClosed
  !insertmacro ChangePath remove
  Delete "$INSTDIR\leftovers-app.exe"
  Delete "$INSTDIR\bin\leftovers.exe"
  RMDir "$INSTDIR\bin"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Leftovers.lnk"
  ; The results of the last scan, and what the last update said.
  Delete "$LOCALAPPDATA\tech.milanjovanovic.leftovers\last-scan"
  Delete "$LOCALAPPDATA\tech.milanjovanovic.leftovers\update.log"
  RMDir "$LOCALAPPDATA\tech.milanjovanovic.leftovers"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
SectionEnd
