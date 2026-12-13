; Switchboard installer hooks (Tauri NSIS).

!macro NSIS_HOOK_PREINSTALL
  ; Stop a running copy so its files can be replaced. It restarts from the finish page.
  nsExec::Exec 'taskkill /IM Switchboard.exe /F'
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  nsExec::Exec 'taskkill /IM Switchboard.exe /F'
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    ; Switchboard registers itself to start with Windows; don't leave a dead entry behind.
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Switchboard"
    ; "Delete the application data" also removes settings, hotkeys and logs.
    ${If} $DeleteAppDataCheckboxState = 1
      RMDir /r "$APPDATA\Switchboard"
    ${EndIf}
  ${EndIf}
!macroend
