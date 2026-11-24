; The Windows installer: makensis /DVERSION=<version> /DBIN=<schatter-native.exe> /DOUT=<installer.exe> schatter.nsi
; Installs for the current user only (no administrator needed), with a
; Start menu entry and an uninstaller. What the program keeps (identity,
; servers, settings) is in %APPDATA%\Schatter\native and stays on uninstall.

Unicode true
!include "MUI2.nsh"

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
SectionEnd

Section "Uninstall"
  Delete "$SMPROGRAMS\Schatter (native).lnk"
  Delete "$INSTDIR\schatter-native.exe"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  DeleteRegKey HKCU "Software\Schatter Native"
SectionEnd
