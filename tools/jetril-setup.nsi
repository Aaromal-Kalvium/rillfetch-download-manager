Unicode true
!include "MUI2.nsh"
!include "x64.nsh"
!include "LogicLib.nsh"
!define UNKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Jetril"
Name "Jetril Preview ${PREVIEW}"
OutFile "${OUTDIR}\Jetril-Preview-${PREVIEW}-Windows-x64-Setup.exe"
InstallDir "$LOCALAPPDATA\Programs\Jetril"
RequestExecutionLevel user
SetCompressor /SOLID lzma
SetCompressorDictSize 32
VIProductVersion "0.5.2.${PREVIEW}"
VIAddVersionKey "ProductName" "Jetril"
VIAddVersionKey "FileDescription" "Jetril Download Manager Setup"
VIAddVersionKey "FileVersion" "0.5.2.${PREVIEW}"
VIAddVersionKey "LegalCopyright" "GPL-3.0-or-later. See LICENSE and NOTICE.md."
!define MUI_ICON "..\crates\app\assets\icons\app\jetril.ico"
!define MUI_UNICON "..\crates\app\assets\icons\app\jetril.ico"
!define MUI_WELCOMEPAGE_TITLE "Install Jetril Preview ${PREVIEW}"
!define MUI_WELCOMEPAGE_TEXT "Install Jetril Download Manager for your Windows account.$\r$\n$\r$\nExit any running copy from the notification area before updating. Your downloads and profile are kept when uninstalling."
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\Jetril.exe"
!define MUI_FINISHPAGE_RUN_NOTCHECKED
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "Jetril requires 64-bit Windows." /SD IDOK
    Abort
  ${EndIf}
FunctionEnd

Section "Jetril"
  SetShellVarContext current
  SetOutPath "$INSTDIR"
  SetOverwrite on
  File "${OUTDIR}\Jetril\Jetril.exe"
  File "${OUTDIR}\Jetril\jetril-bridge.exe"
  File "${OUTDIR}\Jetril\org.jetril.grabber.json"
  WriteRegStr HKCU "Software\Google\Chrome\NativeMessagingHosts\org.jetril.grabber" "" "$INSTDIR\org.jetril.grabber.json"
  WriteRegStr HKCU "Software\Microsoft\Edge\NativeMessagingHosts\org.jetril.grabber" "" "$INSTDIR\org.jetril.grabber.json"
  File "${OUTDIR}\Jetril\LICENSE"
  File "${OUTDIR}\Jetril\NOTICE.md"
  File "${OUTDIR}\Jetril\ATTRIBUTION.md"
  File "${OUTDIR}\Jetril\THIRD-PARTY.txt"
  File "${OUTDIR}\Jetril\START-HERE.txt"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Jetril.lnk" "$INSTDIR\Jetril.exe"
  WriteRegStr HKCU "${UNKEY}" "DisplayName" "Jetril Download Manager"
  WriteRegStr HKCU "${UNKEY}" "DisplayVersion" "0.5.2.${PREVIEW}"
  WriteRegStr HKCU "${UNKEY}" "Publisher" "Jetril contributors"
  WriteRegStr HKCU "${UNKEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNKEY}" "DisplayIcon" "$INSTDIR\Jetril.exe"
  WriteRegStr HKCU "${UNKEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegDWORD HKCU "${UNKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNKEY}" "NoRepair" 1
SectionEnd

Section "Uninstall"
  SetShellVarContext current
  ClearErrors
  Delete "$INSTDIR\Jetril.exe"
  IfErrors 0 +3
    MessageBox MB_ICONSTOP "Exit Jetril from the notification area and try again." /SD IDOK
    Abort
  ReadRegStr $0 HKCU "Software\Google\Chrome\NativeMessagingHosts\org.jetril.grabber" ""
  ${If} $0 == "$INSTDIR\org.jetril.grabber.json"
    DeleteRegKey HKCU "Software\Google\Chrome\NativeMessagingHosts\org.jetril.grabber"
  ${EndIf}
  ReadRegStr $0 HKCU "Software\Microsoft\Edge\NativeMessagingHosts\org.jetril.grabber" ""
  ${If} $0 == "$INSTDIR\org.jetril.grabber.json"
    DeleteRegKey HKCU "Software\Microsoft\Edge\NativeMessagingHosts\org.jetril.grabber"
  ${EndIf}
  Delete "$INSTDIR\org.jetril.grabber.json"
  Delete "$INSTDIR\jetril-bridge.exe"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\NOTICE.md"
  Delete "$INSTDIR\ATTRIBUTION.md"
  Delete "$INSTDIR\THIRD-PARTY.txt"
  Delete "$INSTDIR\START-HERE.txt"
  Delete "$SMPROGRAMS\Jetril.lnk"
  DeleteRegKey HKCU "${UNKEY}"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
SectionEnd
