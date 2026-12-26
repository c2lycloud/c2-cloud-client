; C2's additions to the Windows installer (Tauri NSIS hooks).
;
; Before installing: c2ly-client.exe may be open in a terminal, and Windows writes over no
; running program (a silent update would stop half-way). It may be renamed, though: it goes
; on under another name, which is removed at the next installation, or when uninstalling.
!macro C2_OLD_CLIENTS
  Push $0
  Push $1
  FindFirst $0 $1 "$INSTDIR\c2ly-client.old*.exe"
  ${DoWhile} $1 != ""
    Delete "$INSTDIR\$1"
    FindNext $0 $1
  ${Loop}
  FindClose $0
  Pop $1
  Pop $0
!macroend
!macro NSIS_HOOK_PREINSTALL
  !insertmacro C2_OLD_CLIENTS
  ; Only when it is running (it cannot be opened to write then), and a copy takes its place at
  ; once: also an installation that is given up after this leaves the command as it was.
  ${If} ${FileExists} "$INSTDIR\c2ly-client.exe"
    Push $0
    Push $1
    ClearErrors
    FileOpen $0 "$INSTDIR\c2ly-client.exe" a
    ${If} ${Errors}
      System::Call "kernel32::GetTickCount()i.r1"
      ClearErrors
      Rename "$INSTDIR\c2ly-client.exe" "$INSTDIR\c2ly-client.old$1.exe"
      ${If} ${Errors}
        DetailPrint "c2ly-client.exe is in use and could not be renamed"
      ${Else}
        CopyFiles /SILENT "$INSTDIR\c2ly-client.old$1.exe" "$INSTDIR\c2ly-client.exe"
        ${If} ${Errors}
          Delete "$INSTDIR\c2ly-client.exe"
          Rename "$INSTDIR\c2ly-client.old$1.exe" "$INSTDIR\c2ly-client.exe"
        ${EndIf}
      ${EndIf}
    ${Else}
      FileClose $0
    ${EndIf}
    ClearErrors
    Pop $1
    Pop $0
  ${EndIf}
!macroend
!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro C2_OLD_CLIENTS
!macroend
;
; The company's join page saves the installer as C2_setup_<code>.exe, the invite or
; seat card in its name. After installing, the installer's own file name is written
; where the app keeps its settings; on its first start the app reads the code from it
; (and removes the file), so the new employee does not type it.
!macro NSIS_HOOK_POSTINSTALL
  CreateDirectory "$APPDATA\com.c2ly.cloud"
  FileOpen $0 "$APPDATA\com.c2ly.cloud\installer-name.txt" w
  FileWrite $0 "$EXEFILE"
  FileClose $0
!macroend
