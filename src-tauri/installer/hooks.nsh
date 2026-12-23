; Tephra registers its name and icon for notifications. Take that away with it, but not when a new version replaces an old one.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    DeleteRegKey HKCU "Software\Classes\AppUserModelId\com.summonlabs.tephra"
  ${EndIf}
!macroend
