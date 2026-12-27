; The Windows installer. tools/windows_installer.py runs this and defines PACK, FILES, BUILD, VERSION and OUTPUT.
; It installs for one user without administrator rights. It never changes or removes the data folder.
Unicode true
Target amd64-unicode
SetCompressor /SOLID lzma
AllowSkipFiles off ; A file that cannot be written ends Setup before it chooses the new build.
!include LogicLib.nsh
!include MUI2.nsh
!include x64.nsh

!define UNINSTALL "Software\Microsoft\Windows\CurrentVersion\Uninstall\Mist"
!define LINKS "Software\Classes\Mist.telnet"
!define WEBVIEW "Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"
!define WEBVIEW_PAGE "https://developer.microsoft.com/microsoft-edge/webview2/"

Name "M*st"
Caption "M*st ${VERSION} Setup"
OutFile "${OUTPUT}"
RequestExecutionLevel user
InstallDir "$LOCALAPPDATA\Programs\Mist"
InstallDirRegKey HKCU "${UNINSTALL}" "InstallLocation"
ManifestDPIAware true
VIProductVersion "${VERSION}.${BUILD}"
VIAddVersionKey "ProductName" "M*st"
VIAddVersionKey "FileDescription" "M*st Setup"
VIAddVersionKey "ProductVersion" "${VERSION} build ${BUILD}"
VIAddVersionKey "FileVersion" "${VERSION}.${BUILD}"
VIAddVersionKey "LegalCopyright" "GPL. See COPYING."

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_DIRECTORYPAGE_TEXT_TOP "Setup installs M*st in this folder. Your games and settings are kept in its data folder. If M*st is already in the folder, Setup updates it and keeps your games and settings."
!define MUI_FINISHPAGE_RUN "$INSTDIR\mist.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Start M*st"
!define MUI_UNCONFIRMPAGE_TEXT_TOP "This removes M*st. Your games, scripts, maps and settings stay in the data folder."
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Var Current
Var Highest
Var Previous

; Windows does not let anyone write to a program that is running.
!macro CLOSED un
Function ${un}IsClosed ; path on the stack -> 1 when it can be written
  Exch $0
  Push $1
  ${If} ${FileExists} "$0"
    ClearErrors
    FileOpen $1 "$0" a
    ${If} ${Errors}
      StrCpy $0 0
    ${Else}
      FileClose $1
      StrCpy $0 1
    ${EndIf}
  ${Else}
    StrCpy $0 1
  ${EndIf}
  Pop $1
  Exch $0
FunctionEnd

Function ${un}WaitUntilClosed
  again:
  StrCpy $3 1
  Push "$INSTDIR\mist.exe"
  Call ${un}IsClosed
  Pop $2
  IntOp $3 $3 & $2
  FindFirst $0 $1 "$INSTDIR\versions\*"
  ${DoWhile} $1 != ""
    Push "$INSTDIR\versions\$1\mist-desktop.exe"
    Call ${un}IsClosed
    Pop $2
    IntOp $3 $3 & $2
    Push "$INSTDIR\versions\$1\mist-client.exe"
    Call ${un}IsClosed
    Pop $2
    IntOp $3 $3 & $2
    FindNext $0 $1
  ${Loop}
  FindClose $0
  ${If} $3 = 0
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "M*st is open. Close all its windows and any AI assistant that is connected to it, then choose Retry." /SD IDCANCEL IDRETRY again
    SetErrorLevel 3
    Quit
  ${EndIf}
FunctionEnd
!macroend
!insertmacro CLOSED ""
!insertmacro CLOSED "un."

; The number after a name in active.json, or 0.
Function ReadNumber
  Exch $0
  Push $1
  Push $2
  Push $3
  Push $4
  Push $5
  Push $6
  StrCpy $6 ""
  StrLen $5 "$0"
  ClearErrors
  FileOpen $1 "$INSTDIR\active.json" r
  ${IfNot} ${Errors}
    StrCpy $4 ""
    ${Do}
      ClearErrors
      FileRead $1 $2
      ${If} ${Errors}
        ${ExitDo}
      ${EndIf}
      StrCpy $4 "$4$2"
    ${Loop}
    FileClose $1
    StrCpy $3 0
    ${Do}
      StrCpy $2 $4 $5 $3
      ${If} $2 == ""
        ${ExitDo}
      ${EndIf}
      ${If} $2 == "$0"
        IntOp $3 $3 + $5
        ${Do}
          StrCpy $2 $4 1 $3
          IntOp $3 $3 + 1
          ${If} $2 == ":"
          ${OrIf} $2 == " "
            ${Continue}
          ${EndIf}
          ${If} $2 == ""
          ${OrIf} $2 S< "0"
          ${OrIf} $2 S> "9"
            ${ExitDo}
          ${EndIf}
          StrCpy $6 "$6$2"
        ${Loop}
        ${ExitDo}
      ${EndIf}
      IntOp $3 $3 + 1
    ${Loop}
  ${EndIf}
  IntOp $0 $6 + 0
  Pop $6
  Pop $5
  Pop $4
  Pop $3
  Pop $2
  Pop $1
  Exch $0
FunctionEnd

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_OK|MB_ICONSTOP "M*st needs 64-bit Windows." /SD IDOK
    SetErrorLevel 2
    Quit
  ${EndIf}
FunctionEnd

Section
  Call WaitUntilClosed
  Push '"highest"'
  Call ReadNumber
  Pop $Highest
  Push '"current"'
  Call ReadNumber
  Pop $Current
  Push '"previous"'
  Call ReadNumber
  Pop $Previous
  ${If} $Highest > ${BUILD}
    MessageBox MB_OK|MB_ICONINFORMATION "This folder already has a newer M*st, build $Highest. Setup changed nothing." /SD IDOK
    SetErrorLevel 4
    Quit
  ${EndIf}

  SetOutPath "$INSTDIR\versions\${BUILD}"
  File "${PACK}/versions/${BUILD}/*"
  !insertmacro INSTALL_FILES
  SetOutPath "$INSTDIR"
  CreateDirectory "$INSTDIR\data"
  ${IfNot} ${FileExists} "$INSTDIR\updates.json"
    File "${PACK}/updates.json"
  ${EndIf}

  ; Choose the new build last, so that a Setup that stops half-way leaves the old one in use.
  ClearErrors
  FileOpen $0 "$INSTDIR\active.json.new" w
  ${If} $Current > 0
  ${AndIf} $Current < ${BUILD}
    StrCpy $Previous $Current
  ${EndIf}
  ${If} $Previous > 0
  ${AndIf} $Previous < ${BUILD}
    FileWrite $0 '{"current":${BUILD},"previous":$Previous,"highest":${BUILD}}'
  ${Else}
    FileWrite $0 '{"current":${BUILD},"previous":null,"highest":${BUILD}}'
  ${EndIf}
  FileClose $0
  ${IfNot} ${Errors}
    Delete "$INSTDIR\active.json"
    Rename "$INSTDIR\active.json.new" "$INSTDIR\active.json"
  ${EndIf}
  ${If} ${Errors}
    MessageBox MB_OK|MB_ICONSTOP "Setup cannot write to $INSTDIR." /SD IDOK
    SetErrorLevel 5
    Quit
  ${EndIf}

  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Mist.lnk" "$INSTDIR\mist.exe"
  WriteRegStr HKCU "${UNINSTALL}" "DisplayName" "M*st"
  WriteRegStr HKCU "${UNINSTALL}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL}" "DisplayIcon" "$INSTDIR\mist.exe"
  WriteRegStr HKCU "${UNINSTALL}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTALL}" "EstimatedSize" ${KILOBYTES}
  WriteRegDWORD HKCU "${UNINSTALL}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL}" "NoRepair" 1

  ReadRegStr $0 HKLM "SOFTWARE\WOW6432Node\${WEBVIEW}" "pv"
  ${If} $0 == ""
    ReadRegStr $0 HKCU "Software\${WEBVIEW}" "pv"
  ${EndIf}
  ${If} $0 == ""
  ${OrIf} $0 == "0.0.0.0"
    MessageBox MB_YESNO|MB_ICONINFORMATION "M*st needs the Microsoft Edge WebView2 Runtime, which this PC does not have. Open Microsoft's download page?" /SD IDNO IDNO done
    ExecShell "open" "${WEBVIEW_PAGE}"
    done:
  ${EndIf}
SectionEnd

Section Uninstall
  ; Only a folder that Setup filled.
  ${IfNot} ${FileExists} "$INSTDIR\mist.exe"
  ${AndIfNot} ${FileExists} "$INSTDIR\active.json"
    MessageBox MB_OK|MB_ICONSTOP "There is no M*st in $INSTDIR." /SD IDOK
    SetErrorLevel 2
    Quit
  ${EndIf}
  Call un.WaitUntilClosed
  SetOutPath "$TEMP"

  ; Name each file. A folder goes only when it is empty, so files of the player stay.
  FindFirst $0 $1 "$INSTDIR\versions\*"
  ${DoWhile} $1 != ""
    ${If} $1 != "."
    ${AndIf} $1 != ".."
      Delete "$INSTDIR\versions\$1\mist-client.exe"
      Delete "$INSTDIR\versions\$1\mist-desktop.exe"
      Delete "$INSTDIR\versions\$1\WebView2Loader.dll"
      RMDir "$INSTDIR\versions\$1"
    ${EndIf}
    FindNext $0 $1
  ${Loop}
  FindClose $0
  RMDir "$INSTDIR\versions"
  !insertmacro REMOVE_FILES
  Delete "$INSTDIR\active.json"
  Delete "$INSTDIR\active.json.new"
  Delete "$INSTDIR\updates.json"
  Delete "$INSTDIR\.update.lock"
  Delete "$INSTDIR\.download.lock"
  Delete "$INSTDIR\enable-debug.txt"
  Delete "$INSTDIR\disable-debug.txt"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR\data"
  RMDir "$INSTDIR"

  ; Another copy of M*st may own the telnet links, the shortcut or the entry in Windows' list.
  ReadRegStr $0 HKCU "${LINKS}\shell\open\command" ""
  ${If} $0 == '"$INSTDIR\mist.exe" "%1"'
    DeleteRegValue HKCU "Software\RegisteredApplications" "Mist.telnet"
    DeleteRegKey HKCU "${LINKS}"
  ${EndIf}
  ReadRegStr $0 HKCU "${UNINSTALL}" "InstallLocation"
  ${If} $0 == "$INSTDIR"
    Delete "$SMPROGRAMS\Mist.lnk"
    DeleteRegKey HKCU "${UNINSTALL}"
  ${EndIf}
  ${If} ${FileExists} "$INSTDIR\data\*"
    MessageBox MB_OK|MB_ICONINFORMATION "Your games and settings are still in $INSTDIR\data. Delete that folder if you do not need them." /SD IDOK
  ${EndIf}
SectionEnd
