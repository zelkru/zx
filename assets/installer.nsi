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
SpaceTexts none
ShowInstDetails nevershow
ShowUninstDetails nevershow

VIProductVersion "${VERSION}.0"
VIAddVersionKey ProductName "zx"
VIAddVersionKey FileDescription "zx setup"
VIAddVersionKey FileVersion "${VERSION}"
VIAddVersionKey ProductVersion "${VERSION}"
VIAddVersionKey LegalCopyright "MIT licensed"

; The version already installed, if any, and what the pages say because of it.
Var Installed
Var Intro
Var Button
Var Done

!define MUI_ICON "zx.ico"
!define MUI_UNICON "zx.ico"
!define MUI_WELCOMEFINISHPAGE_BITMAP "installer.bmp"
!define MUI_COMPONENTSPAGE_NODESC
!define MUI_COMPONENTSPAGE_TEXT_COMPLIST " "
!define MUI_PAGE_HEADER_TEXT "zx ${VERSION}"
!define MUI_PAGE_HEADER_SUBTEXT "$(TAGLINE)"
!define MUI_COMPONENTSPAGE_TEXT_TOP "$Intro"
!define MUI_PAGE_CUSTOMFUNCTION_SHOW NameButton
!define MUI_FINISHPAGE_TITLE "$Done"
!define MUI_FINISHPAGE_TEXT "$(READY)"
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
LangString TAGLINE ${LANG_ENGLISH} "A tiny launcher for Windows"
LangString TAGLINE ${LANG_SPANISH} "Un lanzador diminuto para Windows"
LangString NEW_INTRO ${LANG_ENGLISH} "This installs zx ${VERSION} for you. No administrator rights needed."
LangString NEW_INTRO ${LANG_SPANISH} "Esto instala zx ${VERSION} para ti. No hacen falta permisos de administrador."
LangString NEW_BUTTON ${LANG_ENGLISH} "Install"
LangString NEW_BUTTON ${LANG_SPANISH} "Instalar"
LangString NEW_DONE ${LANG_ENGLISH} "zx is installed"
LangString NEW_DONE ${LANG_SPANISH} "zx está instalado"
LangString UPDATE_INTRO ${LANG_ENGLISH} "You have zx $Installed. This updates it to ${VERSION} and keeps your settings. If zx is open, it closes by itself."
LangString UPDATE_INTRO ${LANG_SPANISH} "Tienes zx $Installed. Esto lo actualiza a la ${VERSION} y conserva tu configuración. Si zx está abierto, se cierra solo."
LangString UPDATE_BUTTON ${LANG_ENGLISH} "Update"
LangString UPDATE_BUTTON ${LANG_SPANISH} "Actualizar"
LangString UPDATE_DONE ${LANG_ENGLISH} "zx is updated"
LangString UPDATE_DONE ${LANG_SPANISH} "zx está actualizado"
LangString AGAIN_INTRO ${LANG_ENGLISH} "zx ${VERSION} is already installed. This installs it again and keeps your settings."
LangString AGAIN_INTRO ${LANG_SPANISH} "zx ${VERSION} ya está instalado. Esto lo instala de nuevo y conserva tu configuración."
LangString READY ${LANG_ENGLISH} "Press Win+S to open it, and type ? to see every shortcut."
LangString READY ${LANG_SPANISH} "Presiona Win+S para abrirlo y escribe ? para ver todos los atajos."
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
  ReadRegStr $Installed HKCU "${UNINSTALL}" "DisplayVersion"
  ${If} $Installed == ""
    StrCpy $Intro "$(NEW_INTRO)"
    StrCpy $Button "$(NEW_BUTTON)"
    StrCpy $Done "$(NEW_DONE)"
    Return
  ${EndIf}

  ${If} $Installed == "${VERSION}"
    StrCpy $Intro "$(AGAIN_INTRO)"
    StrCpy $Button "$(NEW_BUTTON)"
    StrCpy $Done "$(NEW_DONE)"
  ${Else}
    StrCpy $Intro "$(UPDATE_INTRO)"
    StrCpy $Button "$(UPDATE_BUTTON)"
    StrCpy $Done "$(UPDATE_DONE)"
  ${EndIf}
  ; The choice made before stays.
  ReadRegStr $0 HKCU "${RUN}" "${NAME}"
  ${If} $0 == ""
    !insertmacro UnselectSection ${SEC_AUTOSTART}
  ${EndIf}
FunctionEnd

Function NameButton
  GetDlgItem $0 $HWNDPARENT 1
  SendMessage $0 ${WM_SETTEXT} 0 "STR:$Button"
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
