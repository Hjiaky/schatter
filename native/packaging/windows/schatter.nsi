; The Windows installer (packaging/windows/installer.sh runs this):
;   makensis -DVERSION=<version> -DNUMBERS=<n.n.n.0> -DBIN=<schatter-native.exe> -DNOTICES=<THIRD-PARTY-NOTICES.txt> -DOUT=<installer.exe> schatter.nsi
; Installs for the current user only (no administrator needed), with an
; entry in the Start menu and on the desktop and an uninstaller. What the
; program keeps (identity, servers, settings) is in %APPDATA%\Schatter\native
; and stays on uninstall.
;
; For a program that replaces itself: `setup.exe /S /RUN` installs without
; a window, waits up to 30 seconds for the running program to end (it
; cannot be written over before), and starts the new one. It ends with 0
; when the program is in place, with 2 when the old one never ended.
; `/S --updated` does the same: the program updating itself runs it so
; (src/update.rs).

Unicode true
!include "MUI2.nsh"
!include "FileFunc.nsh"

!ifndef VERSION
  !error "VERSION is not set"
!endif
!ifndef NUMBERS
  !error "NUMBERS is not set"
!endif
!ifndef BIN
  !error "BIN is not set"
!endif
!ifndef NOTICES
  !error "NOTICES is not set"
!endif
!ifndef OUT
  !define OUT "schatter-native-${VERSION}-windows-x86_64-setup.exe"
!endif

Name "Schatter"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\Schatter Native"
InstallDirRegKey HKCU "Software\Schatter Native" "Dir"
RequestExecutionLevel user
SetCompressor /SOLID lzma

; What the installer's own properties say.
VIProductVersion "${NUMBERS}"
VIAddVersionKey "ProductName" "Schatter"
VIAddVersionKey "CompanyName" "Schatter"
VIAddVersionKey "FileDescription" "Schatter setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "AGPL-3.0-or-later"

!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\SchatterNative"
!define EXE "$INSTDIR\schatter-native.exe"
!define ENTRY "Schatter (native).lnk"

!define MUI_ICON "schatter.ico"
!define MUI_UNICON "schatter.ico"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "${EXE}"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "German"

LangString Running ${LANG_ENGLISH} "Schatter is running. Quit it (the tray icon's menu, or Ctrl+Q), then try again."
LangString Running ${LANG_GERMAN} "Schatter läuft noch. Beende es (im Menü des Symbols in der Taskleiste, oder Strg+Q) und versuche es dann erneut."

; Until the installed program can be written over: Windows lets nobody
; write to a program that runs. Without a window it waits, 30 seconds at
; most; with one it asks.
!macro WaitForProgram un
Function ${un}WaitForProgram
  StrCpy $1 0
  again:
    IfFileExists "${EXE}" 0 done
    ClearErrors
    FileOpen $0 "${EXE}" a
    IfErrors 0 free
    IfSilent quiet
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$(Running)" IDRETRY again
    Abort
  quiet:
    IntOp $1 $1 + 1
    IntCmp $1 60 0 wait 0
    SetErrorLevel 2
    Quit
  wait:
    Sleep 500
    Goto again
  free:
    FileClose $0
  done:
FunctionEnd
!macroend
!insertmacro WaitForProgram ""
!insertmacro WaitForProgram "un."

Section "Schatter"
  Call WaitForProgram
  SetOutPath "$INSTDIR"
  File "/oname=schatter-native.exe" "${BIN}"
  ; The notices of the libraries in the program, where it looks for them (Settings -> About).
  File "/oname=THIRD-PARTY-NOTICES.txt" "${NOTICES}"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortCut "$SMPROGRAMS\${ENTRY}" "${EXE}"
  CreateShortCut "$DESKTOP\${ENTRY}" "${EXE}"
  WriteRegStr HKCU "Software\Schatter Native" "Dir" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "Schatter (native)"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "${EXE}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "Schatter"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "URLInfoAbout" "https://github.com/hjiaky/schatter"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "EstimatedSize" "$0"
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
  ; An identity's file (.schatter-identity) opens with the program, which
  ; asks whether to keep it (src/ui/settings.rs, files_opened).
  WriteRegStr HKCU "Software\Classes\.schatter-identity" "" "Schatter.Identity"
  WriteRegStr HKCU "Software\Classes\Schatter.Identity" "" "Schatter identity"
  WriteRegStr HKCU "Software\Classes\Schatter.Identity\DefaultIcon" "" '"${EXE}",0'
  WriteRegStr HKCU "Software\Classes\Schatter.Identity\shell\open\command" "" '"${EXE}" "%1"'
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
SectionEnd

; `/S /RUN`, or `/S --updated` from the program updating itself: the
; program that asked for the installer wants its successor started.
Function .onInstSuccess
  IfSilent 0 done
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} "$0" "/RUN" $1
  IfErrors 0 run
  ClearErrors
  ${GetOptions} "$0" "--updated" $1
  IfErrors done
  run:
  Exec '"${EXE}"'
  done:
FunctionEnd

Section "Uninstall"
  Call un.WaitForProgram
  Delete "$SMPROGRAMS\${ENTRY}"
  Delete "$DESKTOP\${ENTRY}"
  Delete "${EXE}"
  Delete "$INSTDIR\THIRD-PARTY-NOTICES.txt"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  DeleteRegKey HKCU "Software\Schatter Native"
  ; The identity the program gives itself for its toasts (src/desktop/windows.rs).
  DeleteRegKey HKCU "Software\Classes\AppUserModelId\de.schatter.native"
  ; The identity's file type, if it is still this program's.
  ReadRegStr $0 HKCU "Software\Classes\.schatter-identity" ""
  StrCmp $0 "Schatter.Identity" 0 +2
  DeleteRegKey HKCU "Software\Classes\.schatter-identity"
  DeleteRegKey HKCU "Software\Classes\Schatter.Identity"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
SectionEnd
