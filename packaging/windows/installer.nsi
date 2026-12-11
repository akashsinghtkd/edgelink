; EdgeLink for Windows - per-user installer (no administrator rights needed).
; Build: makensis -DVERSION=0.6.0 -DEXE=path\to\edgelink.exe -DOUT=EdgeLink-Setup.exe installer.nsi

Unicode true
SetCompressor /SOLID lzma
RequestExecutionLevel user

!ifndef VERSION
  !define VERSION "0.0.0"
!endif
!ifndef EXE
  !define EXE "edgelink.exe"
!endif
!ifndef OUT
  !define OUT "EdgeLink-Setup.exe"
!endif

!define APP "EdgeLink"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\EdgeLink"
!define RUN_KEY "Software\Microsoft\Windows\CurrentVersion\Run"

Name "${APP}"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\EdgeLink"
InstallDirRegKey HKCU "${UNINST_KEY}" "InstallLocation"
BrandingText "EdgeLink ${VERSION}"

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "EdgeLink"
VIAddVersionKey "FileDescription" "EdgeLink Setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "CompanyName" "EdgeLink"
VIAddVersionKey "LegalCopyright" "EdgeLink"

!include "MUI2.nsh"
!define MUI_ICON "edgelink.ico"
!define MUI_UNICON "edgelink.ico"
!define MUI_ABORTWARNING

!define MUI_WELCOMEPAGE_TITLE "Install EdgeLink"
!define MUI_WELCOMEPAGE_TEXT "EdgeLink lets your Mac's mouse and keyboard control this PC, and shares the clipboard between them.$\r$\n$\r$\nIt installs just for you and doesn't need administrator rights.$\r$\n$\r$\nClick Install to continue."
!insertmacro MUI_PAGE_WELCOME
!define MUI_PAGE_CUSTOMFUNCTION_SHOW HideDetails
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_TITLE "EdgeLink is installed"
!define MUI_FINISHPAGE_TEXT "EdgeLink starts by itself when you sign in and lives in the system tray.$\r$\n$\r$\nNext, open EdgeLink on your Mac and click + Add device. If Windows asks whether EdgeLink may use the network, choose Private networks and click Allow."
!define MUI_FINISHPAGE_RUN "$INSTDIR\edgelink.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Open EdgeLink now"
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

Function HideDetails
  SetDetailsView hide
FunctionEnd

; Stop a running copy so its file can be replaced.
!macro StopEdgeLink
  nsExec::Exec 'taskkill /IM edgelink.exe /F'
  Pop $0
  Sleep 800
!macroend

Section "Install"
  SetShellVarContext current
  !insertmacro StopEdgeLink
  SetOutPath "$INSTDIR"
  SetOverwrite on
  File "/oname=edgelink.exe" "${EXE}"
  File "edgelink.ico"
  WriteUninstaller "$INSTDIR\Uninstall EdgeLink.exe"

  CreateShortCut "$SMPROGRAMS\EdgeLink.lnk" "$INSTDIR\edgelink.exe" "" "$INSTDIR\edgelink.exe" 0 SW_SHOWNORMAL "" "Share your Mac's mouse and keyboard with this PC"

  ; Start at sign-in, quietly in the tray (also replaces any older copy's entry).
  WriteRegStr HKCU "${RUN_KEY}" "EdgeLink" '"$INSTDIR\edgelink.exe" client --background'

  ; Settings > Apps entry.
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayName" "EdgeLink"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINST_KEY}" "Publisher" "EdgeLink"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\edgelink.exe,0"
  WriteRegStr HKCU "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "UninstallString" '"$INSTDIR\Uninstall EdgeLink.exe"'
  WriteRegStr HKCU "${UNINST_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall EdgeLink.exe" /S'
  WriteRegStr HKCU "${UNINST_KEY}" "URLInfoAbout" "https://akashsinghtkd.github.io/edgelink/"
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoRepair" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "EstimatedSize" 11000
SectionEnd

; Silent installs (/S) still start EdgeLink afterwards.
Function .onInstSuccess
  IfSilent 0 +2
    Exec '"$INSTDIR\edgelink.exe" client --background'
FunctionEnd

Section "Uninstall"
  SetShellVarContext current
  !insertmacro StopEdgeLink
  Delete "$INSTDIR\edgelink.exe"
  Delete "$INSTDIR\edgelink.ico"
  Delete "$INSTDIR\Uninstall EdgeLink.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\EdgeLink.lnk"
  DeleteRegValue HKCU "${RUN_KEY}" "EdgeLink"
  DeleteRegKey HKCU "${UNINST_KEY}"
  ; Pairings in %APPDATA%\EdgeLink are kept, so a reinstall reconnects without asking again.
SectionEnd
