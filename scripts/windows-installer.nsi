Unicode true
!include "MUI2.nsh"
!include "x64.nsh"

!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Bear.Desktop"

Name "Bear"
OutFile "bear-desktop-installer.exe"
InstallDir "$LOCALAPPDATA\Programs\Bear"
RequestExecutionLevel user
SetCompressor /SOLID lzma
VIProductVersion "${BEAR_VERSION}.0"
VIAddVersionKey "ProductName" "Bear"
VIAddVersionKey "FileDescription" "Bear Setup"
VIAddVersionKey "FileVersion" "${BEAR_VERSION}"
VIAddVersionKey "ProductVersion" "${BEAR_VERSION}"
VIAddVersionKey "LegalCopyright" "Bear contributors"

!define MUI_ICON "bear.ico"
!define MUI_UNICON "bear.ico"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Function .onInit
  !if "${BEAR_ARCH}" == "arm64"
    ${IfNot} ${IsNativeARM64}
  !else
    ${IfNot} ${IsNativeAMD64}
  !endif
    MessageBox MB_OK|MB_ICONSTOP "This Bear installer is for ${BEAR_ARCH} Windows. Download the build matching your PC." /SD IDOK
    SetErrorLevel 1
    Abort
  ${EndIf}
FunctionEnd

Section "Bear"
  SetRegView 64
  SetShellVarContext current
  SetOutPath "$INSTDIR"
  File "bear.exe"
  File "LICENSE.txt"
  File "Rust-library.html"
  File "Third-party notices.txt"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Bear.lnk" "$INSTDIR\bear.exe"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "Bear"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${BEAR_VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\bear.exe"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '$\"$INSTDIR\Uninstall.exe$\"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '$\"$INSTDIR\Uninstall.exe$\" /S'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
SectionEnd

Section "Uninstall"
  SetRegView 64
  SetShellVarContext current
  ; Remove installed files only. Keep Bear user data and any other files.
  Delete "$INSTDIR\bear.exe"
  IfFileExists "$INSTDIR\bear.exe" 0 +4
    MessageBox MB_OK|MB_ICONSTOP "Close Bear before uninstalling it, then run the uninstaller again." /SD IDOK
    SetErrorLevel 1
    Abort
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\Rust-library.html"
  Delete "$INSTDIR\Third-party notices.txt"
  Delete "$INSTDIR\Uninstall.exe"
  Delete "$SMPROGRAMS\Bear.lnk"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  RMDir "$INSTDIR"
SectionEnd
