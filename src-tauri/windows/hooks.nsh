; Speed Balancer NSIS hooks (bundle.windows.nsis.installerHooks, SECURITY.md §3 T014/T044): admin-only
; %ProgramData%\SpeedBalancer, magnet: under HKLM Classes, network restore by the helper before uninstall,
; Chrome/Edge/Firefox native-messaging host keys, own HKCU Run value cleanup.

!define SB_STATE_DIR "SpeedBalancer"
; Exactly what the helper creates and verifies (crates/winnet/src/statedir.rs DIR_SDDL).
!define SB_DIR_SDDL "O:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;BU)"
!define SB_MAGNET_KEY "Software\Classes\magnet"
; Bundled beside the exe by tauri.windows.conf.json resources; host name from contracts/native-messaging.md.
!define SB_NM_MANIFEST "com.speedbalancer.host.chromium.json"
!define SB_CHROME_NM_KEY "SOFTWARE\Google\Chrome\NativeMessagingHosts\com.speedbalancer.host"
!define SB_EDGE_NM_KEY "SOFTWARE\Microsoft\Edge\NativeMessagingHosts\com.speedbalancer.host"
; Firefox host manifest (allowed_extensions = geckoId, ARCHITECTURE §16.7), bundled beside the exe the same way.
!define SB_FIREFOX_NM_MANIFEST "com.speedbalancer.host.firefox.json"
!define SB_FIREFOX_NM_KEY "SOFTWARE\Mozilla\NativeMessagingHosts\com.speedbalancer.host"
; Same key and value name as crates/winnet/src/autostart.rs.
!define SB_RUN_KEY "Software\Microsoft\Windows\CurrentVersion\Run"
!define SB_RUN_VALUE "SpeedBalancer"
!define SB_ERROR_ALREADY_EXISTS 183
!define SB_SDDL_REVISION_1 1
; SECURITY_ATTRIBUTES size in this 32-bit installer.
!define SB_SA_BYTES 12
; READ_CONTROL | WRITE_DAC | WRITE_OWNER | FILE_READ_ATTRIBUTES
!define SB_ACL_ACCESS 0xE0080
!define SB_SHARE_ALL 7
!define SB_OPEN_EXISTING 3
; FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT: opens a link itself, never its target.
!define SB_OPEN_FLAGS 0x02200000
!define SB_INVALID_HANDLE -1
!define SB_BY_HANDLE_INFO_BYTES 52
!define SB_ATTR_DIRECTORY 0x10
!define SB_ATTR_REPARSE 0x400
!define SB_SE_FILE_OBJECT 1
!define SB_OWNER_INFO 1
; OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION
!define SB_OWNER_DACL_INFO 5
!define SB_SID_LOCAL_SYSTEM 22
!define SB_SID_BUILTIN_ADMINS 26
; sb-helper.exe exit codes (contracts/helper-pipe.md).
!define SB_EXIT_RESTORE_FAILED 12
!define SB_EXIT_UNSAFE_STATE_DIR 13
!define SB_EXIT_HELPER_RUNNING 14

; Inserted by installer.nsi after the language files, where ${LANG_*} exist.
!macro SB_LANG_STRINGS
  LangString sbDeleteAppData ${LANG_ENGLISH} "Also delete settings, download history, logs and torrent session data (it may hold tracker passkeys) in %LOCALAPPDATA%\${BUNDLEID}. Downloaded files are kept."
  LangString sbDeleteAppData ${LANG_UKRAINIAN} "Також видалити налаштування, історію завантажень, журнали й дані торрент-сесій (можуть містити ключі трекерів) у %LOCALAPPDATA%\${BUNDLEID}. Завантажені файли залишаться."
  LangString sbStateDirFailed ${LANG_ENGLISH} "Setup could not prepare the protected folder $APPDATA\${SB_STATE_DIR}. If another program or user created it, delete that folder and run Setup again."
  LangString sbStateDirFailed ${LANG_UKRAINIAN} "Інсталятор не зміг підготувати захищену папку $APPDATA\${SB_STATE_DIR}. Якщо її створила інша програма чи користувач, видаліть цю папку й запустіть інсталятор знову."
  LangString sbRestoreWarnInstall ${LANG_ENGLISH} "Network changes left by an earlier system-wide session could not be undone (code $0). Open Speed Balancer and use Restore network in Settings."
  LangString sbRestoreWarnInstall ${LANG_UKRAINIAN} "Не вдалося скасувати зміни мережі, лишені попередньою сесією «Уся система» (код $0). Відкрийте Speed Balancer і відновіть мережу в Налаштуваннях."
  LangString sbHelperRunning ${LANG_ENGLISH} "A system-wide session is still running, or its network changes could not be undone (code $0). Stop the session or close Speed Balancer, then click Retry. Cancel stops the uninstall so the network can still be restored."
  LangString sbHelperRunning ${LANG_UKRAINIAN} "Сесія «Уся система» ще працює або її зміни мережі не вдалося скасувати (код $0). Зупиніть сесію чи закрийте Speed Balancer і натисніть «Повторити». «Скасувати» зупинить видалення, щоб мережу ще можна було відновити."
  LangString sbRestoreFailed ${LANG_ENGLISH} "Restoring the network before uninstalling failed (code $0). Uninstall anyway? Network settings may then need a manual fix."
  LangString sbRestoreFailed ${LANG_UKRAINIAN} "Не вдалося відновити мережу перед видаленням (код $0). Усе одно видалити? Тоді мережеві налаштування, можливо, доведеться виправити вручну."
  LangString sbRestoreNotRun ${LANG_ENGLISH} "Could not start sb-helper.exe to restore the network before uninstalling. Uninstall anyway?"
  LangString sbRestoreNotRun ${LANG_UKRAINIAN} "Не вдалося запустити sb-helper.exe, щоб відновити мережу перед видаленням. Усе одно видалити?"
!macroend

; Runs the installed helper's restore by absolute path. Out: $0 = exit code; error flag if it did not start.
!macro SB_RUN_RESTORE
  ClearErrors
  ExecWait '"$INSTDIR\sb-helper.exe" restore' $0
!macroend

; Out: $R7 = the only command line any association of ours uses.
!macro SB_OPEN_COMMAND
  StrCpy $R7 "$\"$INSTDIR\${MAINBINARYNAME}.exe$\" $\"%1$\""
!macroend

!macro SB_REGISTER_MAGNET
  !insertmacro SB_OPEN_COMMAND
  WriteRegStr HKLM "${SB_MAGNET_KEY}" "" "URL:Magnet link"
  WriteRegStr HKLM "${SB_MAGNET_KEY}" "URL Protocol" ""
  WriteRegStr HKLM "${SB_MAGNET_KEY}\DefaultIcon" "" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\",0"
  WriteRegStr HKLM "${SB_MAGNET_KEY}\shell\open\command" "" "$R7"
!macroend

; Another torrent client's magnet: registration is left alone.
!macro SB_UNREGISTER_MAGNET
  !insertmacro SB_OPEN_COMMAND
  ReadRegStr $R6 HKLM "${SB_MAGNET_KEY}\shell\open\command" ""
  ${If} $R6 == $R7
    DeleteRegKey HKLM "${SB_MAGNET_KEY}"
  ${EndIf}
!macroend

; Only the three HKLM host defaults, in the 64-bit view; no HKCU, no policies. No branch between the two SetRegView.
; Firefox reads the 32-bit view first, then the native one, so the 64-bit key is found.
!macro SB_REGISTER_NATIVE_HOST
  SetRegView 64
  WriteRegStr HKLM "${SB_CHROME_NM_KEY}" "" "$INSTDIR\${SB_NM_MANIFEST}"
  WriteRegStr HKLM "${SB_EDGE_NM_KEY}" "" "$INSTDIR\${SB_NM_MANIFEST}"
  WriteRegStr HKLM "${SB_FIREFOX_NM_KEY}" "" "$INSTDIR\${SB_FIREFOX_NM_MANIFEST}"
  SetRegView lastused
!macroend

; Deletes only our subkey (never NativeMessagingHosts) and only while its default is still our MANIFEST
; (LogicLib == ignores case, like Windows paths); a foreign registration under the same name stays.
!macro SB_UNREGISTER_NATIVE_HOST_KEY KEY MANIFEST
  ReadRegStr $R6 HKLM "${KEY}" ""
  ${If} $R6 == "$INSTDIR\${MANIFEST}"
    DeleteRegKey HKLM "${KEY}"
  ${EndIf}
!macroend

!macro SB_UNREGISTER_NATIVE_HOST
  SetRegView 64
  !insertmacro SB_UNREGISTER_NATIVE_HOST_KEY "${SB_CHROME_NM_KEY}" "${SB_NM_MANIFEST}"
  !insertmacro SB_UNREGISTER_NATIVE_HOST_KEY "${SB_EDGE_NM_KEY}" "${SB_NM_MANIFEST}"
  !insertmacro SB_UNREGISTER_NATIVE_HOST_KEY "${SB_FIREFOX_NM_KEY}" "${SB_FIREFOX_NM_MANIFEST}"
  SetRegView lastused
!macroend

; Deletes HKCU Run SpeedBalancer only when it starts this install's exe: `"<exe>"` then end or a space, so
; `"...\speedbalancer.exe.old"` or another dir stays. StartupApproved is never touched. Kept on updates (as the template).
; Elevated, HKCU is the approving admin's hive: other users' values remain (SECURITY R17/R25).
!macro SB_REMOVE_OWN_RUN_VALUE
  ${If} $UpdateMode <> 1
    StrCpy $R7 "$\"$INSTDIR\${MAINBINARYNAME}.exe$\""
    StrLen $R5 $R7
    ReadRegStr $R6 HKCU "${SB_RUN_KEY}" "${SB_RUN_VALUE}"
    StrCpy $R4 $R6 $R5
    StrCpy $R3 $R6 1 $R5
    ${If} $R4 == $R7
      ${If} $R3 == ""
      ${OrIf} $R3 == " "
        DeleteRegValue HKCU "${SB_RUN_KEY}" "${SB_RUN_VALUE}"
      ${EndIf}
    ${EndIf}
  ${EndIf}
!macroend

; Out: $R6 = self-relative SB_DIR_SDDL descriptor (LocalFree it), $0 = 0 on failure.
Function SbStateDirSd
  StrCpy $R7 "${SB_DIR_SDDL}"
  System::Call 'advapi32::ConvertStringSecurityDescriptorToSecurityDescriptorW(w R7, i ${SB_SDDL_REVISION_1}, *p .R6, p 0) i .r0'
FunctionEnd

; Creates $R9 with SB_DIR_SDDL in one call, so it never exists with an inherited DACL.
; Out: $0 <> 0 on success, $1 = last error.
Function SbCreateStateDir
  StrCpy $1 0
  Call SbStateDirSd
  ${If} $0 = 0
    Return
  ${EndIf}
  System::Call '*(i ${SB_SA_BYTES}, p R6, i 0) p .R5'
  System::Call 'kernel32::CreateDirectoryW(w R9, p R5) i .r0 ?e'
  Pop $1
  System::Free $R5
  System::Call 'kernel32::LocalFree(p R6)'
FunctionEnd

; In: $R8 = handle of $R9 itself. Out: $0 = 1 for a real directory (no reparse point) owned by
; Administrators or SYSTEM, else 0.
Function SbIsAdminOwnedDir
  StrCpy $0 0
  System::Alloc ${SB_BY_HANDLE_INFO_BYTES}
  Pop $R5
  System::Call 'kernel32::GetFileInformationByHandle(i R8, p R5) i .r1'
  System::Call '*$R5(i .r2)'
  System::Free $R5
  IntOp $3 $2 & ${SB_ATTR_REPARSE}
  IntOp $4 $2 & ${SB_ATTR_DIRECTORY}
  ${If} $1 = 0
  ${OrIf} $3 <> 0
  ${OrIf} $4 = 0
    Return
  ${EndIf}
  System::Call 'advapi32::GetSecurityInfo(i R8, i ${SB_SE_FILE_OBJECT}, i ${SB_OWNER_INFO}, *p .r5, p 0, p 0, p 0, *p .r6) i .r1'
  ${If} $1 <> 0
    Return
  ${EndIf}
  System::Call 'advapi32::IsWellKnownSid(p r5, i ${SB_SID_BUILTIN_ADMINS}) i .r3'
  System::Call 'advapi32::IsWellKnownSid(p r5, i ${SB_SID_LOCAL_SYSTEM}) i .r4'
  System::Call 'kernel32::LocalFree(p r6)'
  ${If} $3 <> 0
  ${OrIf} $4 <> 0
    StrCpy $0 1
  ${EndIf}
FunctionEnd

; An existing admin-owned dir gets owner + DACL set on its handle (no path lookup, no propagation).
; In: $R8 (closed here). Out: $0 <> 0 on success.
Function SbApplyStateDirSd
  Call SbStateDirSd
  ${If} $0 <> 0
    System::Call 'advapi32::SetKernelObjectSecurity(i R8, i ${SB_OWNER_DACL_INFO}, p R6) i .r0'
    System::Call 'kernel32::LocalFree(p R6)'
  ${EndIf}
  System::Call 'kernel32::CloseHandle(i R8)'
FunctionEnd

; Removes a bad entry at $R9 without recursing or following links: the junction/symlink itself, an empty
; dir or a file. A non-empty foreign dir stays, and the create that follows fails the install.
Function SbDisplaceStateDir
  System::Call 'kernel32::RemoveDirectoryW(w R9) i .r0'
  ${If} $0 = 0
    System::Call 'kernel32::DeleteFileW(w R9) i .r0'
  ${EndIf}
FunctionEnd

; Out: $0 <> 0 when %ProgramData%\SpeedBalancer is the admin-only state dir.
Function SbPrepareStateDir
  SetShellVarContext all
  StrCpy $R9 "$APPDATA\${SB_STATE_DIR}"
  Call SbCreateStateDir
  ${If} $0 <> 0
  ${OrIf} $1 <> ${SB_ERROR_ALREADY_EXISTS}
    Return
  ${EndIf}
  System::Call 'kernel32::CreateFileW(w R9, i ${SB_ACL_ACCESS}, i ${SB_SHARE_ALL}, p 0, i ${SB_OPEN_EXISTING}, i ${SB_OPEN_FLAGS}, p 0) i .R8'
  ${If} $R8 <> ${SB_INVALID_HANDLE}
    Call SbIsAdminOwnedDir
    ${If} $0 = 1
      Call SbApplyStateDirSd
      Return
    ${EndIf}
    System::Call 'kernel32::CloseHandle(i R8)'
  ${EndIf}
  Call SbDisplaceStateDir
  Call SbCreateStateDir
FunctionEnd

!macro NSIS_HOOK_POSTINSTALL
  !insertmacro SB_REGISTER_MAGNET
  !insertmacro SB_REGISTER_NATIVE_HOST
  !insertmacro UPDATEFILEASSOC
  Call SbPrepareStateDir
  ${If} $0 = 0
    MessageBox MB_ICONSTOP "$(sbStateDirFailed)" /SD IDOK
    SetErrorLevel 2
    Abort
  ${EndIf}
  ; The helper re-checks the dir on its handle (owner, DACL, reparse): exit 13 = still unsafe.
  !insertmacro SB_RUN_RESTORE
  ${If} ${Errors}
  ${OrIf} $0 = ${SB_EXIT_UNSAFE_STATE_DIR}
    MessageBox MB_ICONSTOP "$(sbStateDirFailed)" /SD IDOK
    SetErrorLevel 2
    Abort
  ${ElseIf} $0 <> 0
    MessageBox MB_ICONEXCLAMATION "$(sbRestoreWarnInstall)" /SD IDOK
  ${EndIf}
!macroend

; Restore first: once the files are gone nothing can undo a captured network.
!macro NSIS_HOOK_PREUNINSTALL
  sb_restore_retry:
  !insertmacro SB_RUN_RESTORE
  ${If} ${Errors}
    MessageBox MB_OKCANCEL|MB_ICONEXCLAMATION "$(sbRestoreNotRun)" /SD IDOK IDOK sb_restore_done
    Abort
  ${ElseIf} $0 = ${SB_EXIT_RESTORE_FAILED}
  ${OrIf} $0 = ${SB_EXIT_HELPER_RUNNING}
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$(sbHelperRunning)" /SD IDCANCEL IDRETRY sb_restore_retry
    Abort
  ${ElseIf} $0 <> 0
    MessageBox MB_OKCANCEL|MB_ICONEXCLAMATION "$(sbRestoreFailed)" /SD IDCANCEL IDOK sb_restore_done
    Abort
  ${EndIf}
  sb_restore_done:
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  !insertmacro SB_UNREGISTER_MAGNET
  !insertmacro SB_UNREGISTER_NATIVE_HOST
  !insertmacro SB_REMOVE_OWN_RUN_VALUE
  !insertmacro UPDATEFILEASSOC
!macroend
