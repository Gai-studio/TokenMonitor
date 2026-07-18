!macro NSIS_HOOK_POSTINSTALL
  CreateShortCut "$DESKTOP\Token Monitor.lnk" "$INSTDIR\token-monitor.exe"
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  Delete "$DESKTOP\Token Monitor.lnk"
!macroend
