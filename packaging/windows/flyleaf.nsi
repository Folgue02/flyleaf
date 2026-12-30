; NSIS script for the Windows installer of Flyleaf (https://nsis.sourceforge.io,
; version 3.08 or newer). packaging/release.sh runs it on Linux, and
; packaging\windows\build-installer.ps1 on Windows. By hand:
;   makensis -DVERSION=1.2.0 -DPROGRAM=<path of flyleaf.exe> packaging/windows/flyleaf.nsi
; The result is packaging/windows/out/Flyleaf-<version>-setup.exe
;
; It installs for the current user only, so it never asks for an administrator.

Unicode true
!include MUI2.nsh
!include LogicLib.nsh
!include FileFunc.nsh
!include x64.nsh

!ifndef VERSION | PROGRAM
  !error "Give the version and the program: -DVERSION=1.2.0 -DPROGRAM=<path>"
!endif

!define ROOT "../.."
!define UNINSTALL "Software\Microsoft\Windows\CurrentVersion\Uninstall"
!define ENTRY "${UNINSTALL}\Flyleaf"
; Versions up to 0.2.0 had an installer made with Inno Setup. This is its entry.
!define OLD_ENTRY "${UNINSTALL}\{7744EC41-FD6D-4011-9954-323981121317}_is1"
!define DEFAULT_FOLDER "$LOCALAPPDATA\Programs\Flyleaf"

Name "Flyleaf"
OutFile "out/Flyleaf-${VERSION}-setup.exe"
InstallDir "${DEFAULT_FOLDER}"
InstallDirRegKey HKCU "${ENTRY}" "InstallLocation"
RequestExecutionLevel user
SetCompressor /SOLID lzma
ManifestDPIAware true
BrandingText "Flyleaf ${VERSION}"

VIProductVersion "${VERSION}.0"
VIAddVersionKey /LANG=0 "ProductName" "Flyleaf"
VIAddVersionKey /LANG=0 "ProductVersion" "${VERSION}"
VIAddVersionKey /LANG=0 "FileVersion" "${VERSION}"
VIAddVersionKey /LANG=0 "FileDescription" "Flyleaf Setup"
VIAddVersionKey /LANG=0 "LegalCopyright" "Flyleaf License 1.0"

; --------------------------------------------------------------------- pages

!define MUI_ICON "${ROOT}/packaging/icons/flyleaf.ico"
!define MUI_UNICON "${ROOT}/packaging/icons/flyleaf.ico"
!define MUI_WELCOMEFINISHPAGE_BITMAP "side.bmp"
!define MUI_ABORTWARNING

!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\flyleaf.exe"
; NSIS has one more tick box here, meant for a read-me file.
!define MUI_FINISHPAGE_SHOWREADME ""
!define MUI_FINISHPAGE_SHOWREADME_NOTCHECKED
!define MUI_FINISHPAGE_SHOWREADME_TEXT "$(DesktopIcon)"
!define MUI_FINISHPAGE_SHOWREADME_FUNCTION AddDesktopIcon
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

; The language of Windows is used; the first one if it is none of these.
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "German"
!insertmacro MUI_LANGUAGE "Spanish"
!insertmacro MUI_LANGUAGE "SpanishInternational"
!insertmacro MUI_LANGUAGE "Italian"

!macro TEXT name en de es it
  LangString ${name} ${LANG_ENGLISH} "${en}"
  LangString ${name} ${LANG_GERMAN} "${de}"
  LangString ${name} ${LANG_SPANISH} "${es}"
  LangString ${name} ${LANG_SPANISHINTERNATIONAL} "${es}"
  LangString ${name} ${LANG_ITALIAN} "${it}"
!macroend

!insertmacro TEXT DesktopIcon \
  "Put an icon on the desktop" \
  "Symbol auf dem Desktop anlegen" \
  "Poner un icono en el escritorio" \
  "Metti un'icona sul desktop"
!insertmacro TEXT CloseFlyleaf \
  "Flyleaf is still open. Please close it, then click OK to continue." \
  "Flyleaf ist noch geöffnet. Bitte schließe es und klicke dann auf OK, um fortzufahren." \
  "Flyleaf sigue abierto. Ciérralo y haz clic en Aceptar para continuar." \
  "Flyleaf è ancora aperto. Chiudilo, poi fai clic su OK per continuare."
!insertmacro TEXT Needs64Bit \
  "Flyleaf needs a 64-bit version of Windows." \
  "Flyleaf benötigt eine 64-Bit-Version von Windows." \
  "Flyleaf necesita una versión de Windows de 64 bits." \
  "Flyleaf richiede una versione di Windows a 64 bit."
!insertmacro TEXT RemoveOld \
  "An older Flyleaf is installed for everyone on this computer. It is removed first, and Windows will ask for permission. Your books are kept." \
  "Auf diesem Computer ist ein älteres Flyleaf für alle installiert. Es wird zuerst entfernt, und Windows fragt dafür um Erlaubnis. Deine Bücher bleiben erhalten." \
  "Hay un Flyleaf anterior instalado para todos en este ordenador. Primero se quitará, y Windows pedirá permiso. Tus libros se conservan." \
  "Su questo computer è installato un Flyleaf precedente per tutti. Verrà prima rimosso e Windows chiederà il permesso. I tuoi libri restano."
!insertmacro TEXT OldStays \
  "The older Flyleaf could not be removed, so nothing was changed." \
  "Das ältere Flyleaf konnte nicht entfernt werden, daher wurde nichts geändert." \
  "No se pudo quitar el Flyleaf anterior, así que no se ha cambiado nada." \
  "Non è stato possibile rimuovere il Flyleaf precedente, quindi non è cambiato nulla."
!insertmacro TEXT NotWritten \
  "Flyleaf could not be installed in this folder. Please try another one." \
  "Flyleaf konnte in diesem Ordner nicht installiert werden. Bitte versuche es mit einem anderen." \
  "No se pudo instalar Flyleaf en esta carpeta. Prueba con otra." \
  "Non è stato possibile installare Flyleaf in questa cartella. Provane un'altra."

; ------------------------------------------------------------------- install

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_OK|MB_ICONSTOP "$(Needs64Bit)" /SD IDOK
    Abort
  ${EndIf}
  ; Stay where the older installer put it, unless told otherwise.
  ${If} $INSTDIR == "${DEFAULT_FOLDER}"
    ReadRegStr $0 HKCU "${OLD_ENTRY}" "InstallLocation"
    ${If} $0 != ""
      ${GetParent} "$0\flyleaf.exe" $INSTDIR
      ; The folder is written with a backslash at its end.
      StrCpy $1 $INSTDIR 1 -1
      ${If} $1 == "\"
        StrCpy $INSTDIR $INSTDIR -1
      ${EndIf}
    ${EndIf}
  ${EndIf}
FunctionEnd

; Remove a program. If Claude is still running it, it cannot be deleted, but it
; can be moved to where Windows cleans up.
!macro DROP file
  Delete "${file}"
  ${If} ${FileExists} "${file}"
    GetTempFileName $R7
    Delete "$R7"
    Rename "${file}" "$R7"
  ${EndIf}
!macroend

!macro DROP_PROGRAMS folder
  !insertmacro DROP "${folder}\flyleaf.exe"
  FindFirst $R8 $R9 "${folder}\flyleaf.old-*.exe"
  ${DoWhile} $R9 != ""
    !insertmacro DROP "${folder}\$R9"
    FindNext $R8 $R9
  ${Loop}
  FindClose $R8
!macroend

; Remove what was installed in another folder than the one chosen now.
Function LeaveFolder
  Exch $0
  Push $1
  ; The same folder can be written in several ways, so try it out.
  FileOpen $1 "$INSTDIR\here.tmp" w
  FileClose $1
  ${IfNot} ${FileExists} "$0\here.tmp"
  ${AndIf} ${FileExists} "$INSTDIR\here.tmp"
    !insertmacro DROP_PROGRAMS "$0"
    Delete "$0\LICENSE.txt"
    Delete "$0\licenses\PatrickHand-OFL.txt"
    RMDir "$0\licenses"
    Delete "$0\uninstall.exe"
    RMDir "$0"
  ${EndIf}
  Delete "$INSTDIR\here.tmp"
  Pop $1
  Pop $0
FunctionEnd

; Asked once only: a folder window called "Flyleaf" looks the same from here.
!macro ASK_TO_CLOSE
  FindWindow $0 "" "Flyleaf"
  ${If} $0 <> 0
    MessageBox MB_OKCANCEL|MB_ICONINFORMATION "$(CloseFlyleaf)" /SD IDOK IDOK +2
    Quit
  ${EndIf}
!macroend

; One that is installed for everyone is only removed by its own uninstaller,
; which asks for permission.
Function RemoveOldForEveryone
  SetRegView 64
  ReadRegStr $0 HKLM "${OLD_ENTRY}" "InstallLocation"
  ${If} $0 != ""
  ${AndIf} ${FileExists} "$0\unins000.exe"
    MessageBox MB_OKCANCEL|MB_ICONINFORMATION "$(RemoveOld)" /SD IDOK IDOK +2
    Quit
    ; Its icon on the desktop goes with it.
    SetShellVarContext all
    ${If} ${FileExists} "$DESKTOP\Flyleaf.lnk"
      StrCpy $R1 "yes"
    ${EndIf}
    SetShellVarContext current
    ExecShell "" "$0\unins000.exe" "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART"
    ; It carries on in a second program, so wait for its entry to go.
    StrCpy $1 0
    ${Do}
      Sleep 500
      ReadRegStr $2 HKLM "${OLD_ENTRY}" "InstallLocation"
      IntOp $1 $1 + 1
      ${If} $2 == ""
        ${Break}
      ${EndIf}
    ${LoopUntil} $1 >= 240
    ${If} $2 != ""
      MessageBox MB_OK|MB_ICONSTOP "$(OldStays)" /SD IDOK
      Quit
    ${EndIf}
  ${EndIf}
  SetRegView lastused
FunctionEnd

Section
  !insertmacro ASK_TO_CLOSE
  StrCpy $R1 ""
  Call RemoveOldForEveryone
  ReadRegStr $R2 HKCU "${ENTRY}" "InstallLocation"

  SetOutPath "$INSTDIR"
  ; Claude keeps Flyleaf running in the background while it is connected.
  ; Windows cannot replace a program that is running, but it can rename it. So
  ; the old one is moved aside, and the one that Claude runs then starts the
  ; new one by itself. Those still running cannot be deleted yet and stay
  ; until the next update.
  Delete "$INSTDIR\flyleaf.old-*.exe"
  StrCpy $R0 ""
  ${If} ${FileExists} "$INSTDIR\flyleaf.exe"
    StrCpy $1 1
    ${While} ${FileExists} "$INSTDIR\flyleaf.old-$1.exe"
      IntOp $1 $1 + 1
    ${EndWhile}
    ClearErrors
    Rename "$INSTDIR\flyleaf.exe" "$INSTDIR\flyleaf.old-$1.exe"
    ${IfNot} ${Errors}
      StrCpy $R0 "$INSTDIR\flyleaf.old-$1.exe"
    ${EndIf}
  ${EndIf}

  ClearErrors
  SetOverwrite try
  File "/oname=flyleaf.exe" "${PROGRAM}"
  ${If} ${Errors}
    ; Better the old one than none.
    ${If} $R0 != ""
      Delete "$INSTDIR\flyleaf.exe"
      Rename "$R0" "$INSTDIR\flyleaf.exe"
    ${EndIf}
    MessageBox MB_OK|MB_ICONSTOP "$(NotWritten)" /SD IDOK
    Abort
  ${EndIf}
  ${If} $R0 != ""
    Delete "$R0"
  ${EndIf}
  File "/oname=LICENSE.txt" "${ROOT}/LICENSE"
  SetOutPath "$INSTDIR\licenses"
  File "/oname=PatrickHand-OFL.txt" "${ROOT}/assets/fonts/patrick-hand/OFL.txt"
  SetOutPath "$INSTDIR"

  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Flyleaf.lnk" "$INSTDIR\flyleaf.exe"
  ${If} $R1 != ""
  ${OrIf} ${FileExists} "$DESKTOP\Flyleaf.lnk"
    CreateShortcut "$DESKTOP\Flyleaf.lnk" "$INSTDIR\flyleaf.exe"
  ${EndIf}
  ${If} $R2 != ""
    Push $R2
    Call LeaveFolder
  ${EndIf}

  ; The list of installed apps in Windows.
  WriteRegStr HKCU "${ENTRY}" "DisplayName" "Flyleaf"
  WriteRegStr HKCU "${ENTRY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${ENTRY}" "DisplayIcon" "$INSTDIR\flyleaf.exe"
  WriteRegStr HKCU "${ENTRY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${ENTRY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${ENTRY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${ENTRY}" "NoModify" 1
  WriteRegDWORD HKCU "${ENTRY}" "NoRepair" 1
  SectionGetSize 0 $0
  WriteRegDWORD HKCU "${ENTRY}" "EstimatedSize" $0

  ; This installation takes over from the older installer's: without its entry
  ; and uninstaller, Flyleaf is listed once.
  ReadRegStr $0 HKCU "${OLD_ENTRY}" "InstallLocation"
  ${If} $0 != ""
    Delete "$0\unins000.exe"
    Delete "$0\unins000.dat"
    Delete "$0\unins000.msg"
    Push $0
    Call LeaveFolder
    DeleteRegKey HKCU "${OLD_ENTRY}"
  ${EndIf}
SectionEnd

Function AddDesktopIcon
  CreateShortcut "$DESKTOP\Flyleaf.lnk" "$INSTDIR\flyleaf.exe"
FunctionEnd

; ----------------------------------------------------------------- uninstall

; Only ever these named files, never a whole folder. Books are kept.
Section "Uninstall"
  !insertmacro ASK_TO_CLOSE

  ; Takes Flyleaf out of Claude's settings again.
  ${If} ${FileExists} "$INSTDIR\flyleaf.exe"
    nsExec::Exec '"$INSTDIR\flyleaf.exe" disconnect'
    Pop $0
  ${EndIf}

  !insertmacro DROP_PROGRAMS "$INSTDIR"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\licenses\PatrickHand-OFL.txt"
  RMDir "$INSTDIR\licenses"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Flyleaf.lnk"
  Delete "$DESKTOP\Flyleaf.lnk"
  DeleteRegKey HKCU "${ENTRY}"
SectionEnd
