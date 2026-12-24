; Loadtune. Copyright (C) 2026 Crocbyte. SPDX-License-Identifier: GPL-3.0-only
; Additional terms under section 7 apply, including credit: see NOTICE.md.
;
; The Windows installer, built by package-windows.sh. Installs for the current user only, so it needs no
; administrator rights.
Unicode true
ManifestDPIAware true
SetCompressor /SOLID lzma
!include MUI2.nsh
!include LogicLib.nsh
!include WinVer.nsh
!include x64.nsh

!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Loadtune"
Name "Loadtune"
OutFile "${OUT}"
RequestExecutionLevel user
InstallDir "$LOCALAPPDATA\Programs\Loadtune"
InstallDirRegKey HKCU "${KEY}" "InstallLocation"
BrandingText "Loadtune ${VERSION} by Crocbyte"
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "Loadtune"
VIAddVersionKey "CompanyName" "Crocbyte"
VIAddVersionKey "FileDescription" "Loadtune Setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "(C) 2026 Crocbyte, GPL-3.0"

!define MUI_ICON "${ROOT}\desktop\assets\icon.ico"
!define MUI_UNICON "${ROOT}\desktop\assets\icon.ico"
!define MUI_WELCOMEFINISHPAGE_BITMAP "${ROOT}\packaging\installer-side.bmp"
!define MUI_UNWELCOMEFINISHPAGE_BITMAP "${ROOT}\packaging\installer-side.bmp"
!define MUI_HEADERIMAGE
!define MUI_HEADERIMAGE_RIGHT
!define MUI_HEADERIMAGE_BITMAP "${ROOT}\packaging\installer-top.bmp"
!define MUI_ABORTWARNING

!define MUI_WELCOMEPAGE_TITLE "Welcome to Loadtune"
!define MUI_WELCOMEPAGE_TEXT "Loadtune plays your phone's music in your PC's headphones.$\r$\n$\r$\nYou also need the free Loadtune app on an Android phone.$\r$\n$\r$\nClick Next to continue."
!insertmacro MUI_PAGE_WELCOME

!define MUI_PAGE_HEADER_TEXT "Licence"
!define MUI_PAGE_HEADER_SUBTEXT "Loadtune is free software, with no warranty."
!define MUI_LICENSEPAGE_TEXT_TOP "The terms for sharing or changing Loadtune:"
!define MUI_LICENSEPAGE_TEXT_BOTTOM "You don't have to accept these terms to use Loadtune. They apply if you share or change it."
!define MUI_LICENSEPAGE_BUTTON "&Next >"
!insertmacro MUI_PAGE_LICENSE "${TERMS}"

!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES

!define MUI_FINISHPAGE_TITLE "Loadtune is installed"
!define MUI_FINISHPAGE_TEXT "Next, open Loadtune on your phone and follow its setup steps."
!define MUI_FINISHPAGE_RUN "$INSTDIR\Loadtune.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Open Loadtune now"
!define MUI_FINISHPAGE_SHOWREADME
!define MUI_FINISHPAGE_SHOWREADME_TEXT "Add a desktop shortcut"
!define MUI_FINISHPAGE_SHOWREADME_FUNCTION DesktopShortcut
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

; Windows won't replace or delete a program that's running.
!macro WaitUntilClosed UN
Function ${UN}WaitUntilClosed
  ${DoWhile} ${FileExists} "$INSTDIR\Loadtune.exe"
    ClearErrors
    FileOpen $0 "$INSTDIR\Loadtune.exe" a
    ${IfNot} ${Errors}
      FileClose $0
      ${ExitDo}
    ${EndIf}
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Loadtune is open. Close it, then choose Retry." /SD IDCANCEL IDRETRY +2
    Abort
  ${Loop}
FunctionEnd
!macroend
!insertmacro WaitUntilClosed ""
!insertmacro WaitUntilClosed "un."

Function .onInit
  ${IfNot} ${RunningX64}
  ${OrIfNot} ${AtLeastWin10}
    MessageBox MB_OK|MB_ICONSTOP "Loadtune needs 64-bit Windows 10 or 11." /SD IDOK
    Abort
  ${EndIf}
FunctionEnd

Function DesktopShortcut
  CreateShortcut "$DESKTOP\Loadtune.lnk" "$INSTDIR\Loadtune.exe"
FunctionEnd

Section
  Call WaitUntilClosed
  SetOutPath "$INSTDIR"
  File "${FILES}\Loadtune.exe"
  File "${FILES}\LICENSE.txt"
  File "${FILES}\NOTICE.txt"
  File "${FILES}\THIRD-PARTY-NOTICES.txt"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Loadtune.lnk" "$INSTDIR\Loadtune.exe"
  WriteRegStr HKCU "${KEY}" "DisplayName" "Loadtune"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${KEY}" "Publisher" "Crocbyte"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\Loadtune.exe"
  WriteRegStr HKCU "${KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${KEY}" "URLInfoAbout" "https://github.com/crocbyte-dev/Loadtune"
  WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${KEY}" "NoRepair" 1
  SectionGetSize 0 $0
  WriteRegDWORD HKCU "${KEY}" "EstimatedSize" $0
SectionEnd

Section Uninstall
  Call un.WaitUntilClosed
  ; Only what was installed, in case the folder holds anything else.
  Delete "$INSTDIR\Loadtune.exe"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\NOTICE.txt"
  Delete "$INSTDIR\THIRD-PARTY-NOTICES.txt"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Loadtune.lnk"
  Delete "$DESKTOP\Loadtune.lnk"
  DeleteRegKey HKCU "${KEY}"
  ${If} ${FileExists} "$APPDATA\Loadtune\*.*"
    MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "Also remove your settings and paired phones?" /SD IDNO IDNO keep
    Delete "$APPDATA\Loadtune\settings"
    Delete "$APPDATA\Loadtune\identity"
    Delete "$APPDATA\Loadtune\paired"
    RMDir "$APPDATA\Loadtune"
    keep:
  ${EndIf}
SectionEnd
