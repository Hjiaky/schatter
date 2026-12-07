; The Windows installer: makensis /DVERSION=<version> /DBIN=<schatter-native.exe> /DOUT=<installer.exe> schatter.nsi
; Installs for the current user only (no administrator needed), with a
; Start menu entry and an uninstaller. What the program keeps (identity,
; servers, settings) is in %APPDATA%\Schatter\native and stays on uninstall.
;
; The program updating itself runs this with /S --updated (src/update.rs):
; without windows, into the folder it was installed to, once the program it
; replaces has ended, and then starts it again.

Unicode true
!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "LogicLib.nsh"

!ifndef VERSION
  !error "VERSION is not set"
!endif
!ifndef BIN
  !error "BIN is not set"
!endif
!ifndef OUT
  !define OUT "schatter-native-${VERSION}-setup.exe"
!endif

Name "Schatter"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\Schatter Native"
InstallDirRegKey HKCU "Software\Schatter Native" "Dir"
RequestExecutionLevel user
SetCompressor /SOLID lzma

!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\SchatterNative"

!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\schatter-native.exe"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "German"

Section "Schatter"
  SetOutPath "$INSTDIR"
  ; An update starts while the program it replaces is still ending, and
  ; Windows does not let a running program be written over: it waits until
  ; the file can go, 30 seconds at most.
  StrCpy $0 0
  free:
  ClearErrors
  Delete "$INSTDIR\schatter-native.exe"
  ${If} ${Errors}
  ${AndIf} $0 < 60
    IntOp $0 $0 + 1
    Sleep 500
    Goto free
  ${EndIf}
  File "/oname=schatter-native.exe" "${BIN}"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortCut "$SMPROGRAMS\Schatter (native).lnk" "$INSTDIR\schatter-native.exe"
  WriteRegStr HKCU "Software\Schatter Native" "Dir" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "Schatter (native)"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\schatter-native.exe"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
  ; Started by the program updating itself: it is started again.
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "--updated" $R1
  ${IfNot} ${Errors}
    Exec '"$INSTDIR\schatter-native.exe"'
  ${EndIf}
SectionEnd

Section "Uninstall"
  Delete "$SMPROGRAMS\Schatter (native).lnk"
  Delete "$INSTDIR\schatter-native.exe"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  DeleteRegKey HKCU "Software\Schatter Native"
  ; The identity the program gives itself for its toasts (src/desktop/windows.rs).
  DeleteRegKey HKCU "Software\Classes\AppUserModelId\de.schatter.native"
SectionEnd
