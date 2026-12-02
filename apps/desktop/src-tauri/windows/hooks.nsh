; C2's additions to the Windows installer (Tauri NSIS hooks).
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
