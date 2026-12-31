; Installs zx for the current user, without administrator rights.
; Build it with scripts/package.sh. NAME can be changed to test it next to a real install.

!ifndef NAME
  !define NAME "zx"
!endif
!define UNINSTALL "Software\Microsoft\Windows\CurrentVersion\Uninstall\${NAME}"
!define RUN "Software\Microsoft\Windows\CurrentVersion\Run"

Unicode true
SetCompressor /SOLID lzma
!include MUI2.nsh
!include LogicLib.nsh

Name "${NAME}"
OutFile "${OUTPUT}"
InstallDir "$LOCALAPPDATA\Programs\${NAME}"
RequestExecutionLevel user
BrandingText "zx ${VERSION}"
ShowInstDetails nevershow
ShowUninstDetails nevershow

VIProductVersion "${VERSION}.0"
VIAddVersionKey ProductName "zx"
VIAddVersionKey FileDescription "zx setup"
VIAddVersionKey FileVersion "${VERSION}"
VIAddVersionKey ProductVersion "${VERSION}"
VIAddVersionKey LegalCopyright "MIT licensed"

!define MUI_ICON "zx.ico"
!define MUI_UNICON "zx.ico"
!define MUI_COMPONENTSPAGE_NODESC
!define MUI_FINISHPAGE_RUN "$INSTDIR\zx.exe"
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
; The first one is used when Windows is in any other language.
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Spanish"

LangString AUTOSTART ${LANG_ENGLISH} "Start with Windows"
LangString AUTOSTART ${LANG_SPANISH} "Iniciar con Windows"
LangString IN_USE ${LANG_ENGLISH} "zx is still running. Quit it from the tray and try again."
LangString IN_USE ${LANG_SPANISH} "zx sigue abierto. Ciérralo desde la bandeja y vuelve a intentarlo."

Section "zx"
  SectionIn RO
  ; The new exe closes the zx that is running, if any, and waits for it.
  InitPluginsDir
  File "/oname=$PLUGINSDIR\zx.exe" "${EXE}"
  ExecWait '"$PLUGINSDIR\zx.exe" --quit'

  SetOutPath "$INSTDIR"
  SetOverwrite try
  ClearErrors
  File "/oname=zx.exe" "${EXE}"
  ${If} ${Errors}
    SetErrorLevel 2
    MessageBox MB_ICONSTOP "$(IN_USE)" /SD IDOK
    Abort
  ${EndIf}
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\${NAME}.lnk" "$INSTDIR\zx.exe"

  WriteRegStr HKCU "${UNINSTALL}" "DisplayName" "${NAME}"
  WriteRegStr HKCU "${UNINSTALL}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL}" "DisplayIcon" "$INSTDIR\zx.exe"
  WriteRegStr HKCU "${UNINSTALL}" "Publisher" "zelkru"
  WriteRegStr HKCU "${UNINSTALL}" "URLInfoAbout" "https://github.com/zelkru/zx"
  WriteRegStr HKCU "${UNINSTALL}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTALL}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL}" "NoRepair" 1
  SectionGetSize 0 $0
  WriteRegDWORD HKCU "${UNINSTALL}" "EstimatedSize" $0
SectionEnd

Section "$(AUTOSTART)" SEC_AUTOSTART
  WriteRegStr HKCU "${RUN}" "${NAME}" '"$INSTDIR\zx.exe" --background'
SectionEnd

Section "-autostart off"
  ${IfNot} ${SectionIsSelected} ${SEC_AUTOSTART}
    DeleteRegValue HKCU "${RUN}" "${NAME}"
  ${EndIf}
SectionEnd

Function .onInit
  ; An update keeps the choice made before.
  ReadRegStr $0 HKCU "${UNINSTALL}" "UninstallString"
  ReadRegStr $1 HKCU "${RUN}" "${NAME}"
  ${If} $0 != ""
  ${AndIf} $1 == ""
    !insertmacro UnselectSection ${SEC_AUTOSTART}
  ${EndIf}
FunctionEnd

; Removes everything except the config file, which people write by hand.
Section "Uninstall"
  ExecWait '"$INSTDIR\zx.exe" --quit'
  Delete "$INSTDIR\zx.exe"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${NAME}.lnk"
  Delete "$LOCALAPPDATA\${NAME}\index.bin"
  Delete "$LOCALAPPDATA\${NAME}\usage.tsv"
  RMDir "$LOCALAPPDATA\${NAME}"
  DeleteRegKey HKCU "${UNINSTALL}"
  ; A portable copy may have set this for itself.
  ReadRegStr $0 HKCU "${RUN}" "${NAME}"
  ${If} $0 == '"$INSTDIR\zx.exe" --background'
    DeleteRegValue HKCU "${RUN}" "${NAME}"
  ${EndIf}
SectionEnd
