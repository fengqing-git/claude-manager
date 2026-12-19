; With PATCH_FROM defined this builds a patch's setup program instead
; (scripts/windows/patch_package.py, docs/release.md 〈增量更新〉): it carries cm-patch and a
; .cmpatch instead of the files, updates only an installation of PATCH_FROM, and only for the app
; (/UPDATE). The changed files are written beside the installed ones while the app still runs,
; checked, and swapped in once everything from the folder has stopped.
; PATCH_TEST_ROOT (patch_package.py build --test-root, which release.sh never passes) makes a test
; build that runs only the patch steps against the folder it names, a copy of an installation; it
; reads and writes nothing else of the computer (no registry, service, shortcut or app).
Unicode true
RequestExecutionLevel admin
ManifestDPIAware true
Name "Claude Manager"
BrandingText "Claude Manager ${APP_VERSION}"
OutFile "${OUTPUT}"
InstallDir "$PROGRAMFILES64\Claude Manager"
ShowInstDetails show
ShowUninstDetails show
; A file that can't be written stops the installation (see PayloadWritten) instead of being
; skipped: a skipped file leaves an installation that no longer matches its signed inventory.
AllowSkipFiles off
Var ExistingInstallDir
; 1 while the app updates itself: only the progress page shows, failures end the setup program
; at once with a record for the app, and nothing waits for a click.
Var UpdateMode
; Names this run in update-status.txt and in the control files' backups.
Var Attempt
Var ServiceRemoved
; 1 once files in the installation folder are being replaced.
Var Changed
Var SwapFailed
; 1 when the person agreed to reinstall over an installation whose programs no longer match its
; signed inventory (left by an interrupted update of 0.1.31 or earlier).
Var RepairMode
; sc.exe's answer about the runtime service: 0 when it exists, 1060 when it doesn't.
Var ServiceQuery
Var FailStage
Var FailMessage
Var FailDetail
Var StatusResult
Var StatusFile
; Where the running app's programs are: the existing installation, or the chosen folder.
Var AppDir
; How --prepare-install refused the folder (see FolderRefused), and what the message names.
Var FolderCode
Var RefusedFolder
Var DefaultFolder
Var AltFolder
Var Suggestion
!ifdef PATCH_FROM
; 1 while files staged by cm-patch wait beside the installed ones.
Var PatchStaged
!define PATCH_ARGS '--platform windows-x64 --from ${PATCH_FROM} --to ${APP_VERSION} --patch "$PLUGINSDIR\update.cmpatch" --dir "$INSTDIR" --tag $Attempt'
!endif
SetCompressor /SOLID lzma
!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "x64.nsh"
!include "WinVer.nsh"
!include "FileFunc.nsh"
!include "TextFunc.nsh"

!macro Execute Command
  ClearErrors
  StrCpy $0 999
  ExecWait '${Command}' $0
  ${If} ${Errors}
    StrCpy $0 999
  ${EndIf}
!macroend

; Started from PowerShell 7, this program inherits its PSModulePath, with which the Windows
; PowerShell it starts loads PowerShell 7's modules and fails (Get-Acl among others). Without the
; variable, Windows PowerShell builds it from the registry, as in a new window.
!macro WithoutInheritedModulePath
  System::Call 'kernel32::SetEnvironmentVariable(t "PSModulePath", p 0)'
!macroend

; Xray-core runs in the daemon's job object and ends with it; wait until no xray.exe from Folder
; is left (Windows needs a moment), and leave $0 at 0 when none is.
!macro WaitForProxyCores Folder
  System::Call 'kernel32::SetEnvironmentVariable(t "CM_INSTALL_ROOT", t "${Folder}")i'
  ${For} $1 1 20
    nsExec::ExecToLog `"$WINDIR\Sysnative\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -Command "if (Get-Process -Name xray -ErrorAction SilentlyContinue | Where-Object { $$_.Path -eq (Join-Path $$env:CM_INSTALL_ROOT 'xray.exe') }) { exit 2 }"`
    Pop $0
    ${IfThen} $0 == 0 ${|} ${Break} ${|}
    Sleep 500
  ${Next}
!macroend

; Waits up to Seconds for the programs from Folder to end (only those named in the comma-separated
; Names, or all when it is empty). Leaves 0 in $0 when none is left, otherwise nonzero with what
; still runs in $1.
!macro WaitForFolder Folder Names Seconds
  !if "${Names}" == ""
    nsExec::ExecToStack '"$WINDIR\Sysnative\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$PLUGINSDIR\wait-for-folder.ps1" -Root "${Folder}" -Seconds ${Seconds}'
  !else
    nsExec::ExecToStack '"$WINDIR\Sysnative\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$PLUGINSDIR\wait-for-folder.ps1" -Root "${Folder}" -Names "${Names}" -Seconds ${Seconds}'
  !endif
  Pop $0
  Pop $1
  ${TrimNewLines} $1 $1
!macroend

; Stops the installation with Stage as the reason the app shows. In update mode the setup program
; ends at once; otherwise Message shows (skipped when silent) and the installation aborts.
!macro Fail Stage Message
  StrCpy $FailStage "${Stage}"
  StrCpy $FailMessage "${Message}"
  Call Fail
!macroend

; Shows a step in the status line and keeps the commands that follow in the details list, so the
; window says what happens in words rather than in command lines.
!macro Step Text
  SetDetailsPrint both
  DetailPrint "${Text}"
  SetDetailsPrint listonly
!macroend

!macro Status Result
  StrCpy $StatusResult "${Result}"
  Call WriteStatus
!macroend

; The payload is written with `SetOverwrite try`, so a file in use is skipped without a dialog
; nobody may see; the error flag it leaves stops the installation here instead.
!macro PayloadWritten
  ${If} ${Errors}
    !insertmacro Fail files "$(FilesInUse)"
  ${EndIf}
!macroend

; The programs that make an installation verifiable are written as <name>.cm-new and swapped in
; together after everything else (package.py generates these calls), so an interrupted update
; leaves the previous release's control files and inventory in place.
!macro ControlNew Name Source
  SetOutPath "$INSTDIR"
  File "/oname=${Name}.cm-new" "${Source}"
!macroend

!macro ControlSwap Name
  ${If} $SwapFailed == 0
    ClearErrors
    ${If} ${FileExists} "$INSTDIR\${Name}"
      Rename "$INSTDIR\${Name}" "$INSTDIR\${Name}.cm-old-$Attempt"
    ${EndIf}
    ${IfNot} ${Errors}
      Rename "$INSTDIR\${Name}.cm-new" "$INSTDIR\${Name}"
    ${EndIf}
    ${If} ${Errors}
      StrCpy $SwapFailed 1
      StrCpy $FailDetail "${Name}"
    ${EndIf}
  ${EndIf}
!macroend

!macro SealInstall
  nsExec::ExecToLog '"$PLUGINSDIR\cm-setup-helper.exe" --seal-install "$INSTDIR"'
  Pop $0
  ${If} $0 != 0
    !insertmacro Fail seal "$(SealFailed)"
  ${EndIf}
!macroend

!macro ControlUndo Name
  ${If} ${FileExists} "$INSTDIR\${Name}.cm-old-$Attempt"
    Delete "$INSTDIR\${Name}"
    Rename "$INSTDIR\${Name}.cm-old-$Attempt" "$INSTDIR\${Name}"
  ${EndIf}
!macroend

!macro ControlDone Name
  ClearErrors
  Delete "$INSTDIR\${Name}.cm-old-$Attempt"
  ${If} ${Errors}
    Delete /REBOOTOK "$INSTDIR\${Name}.cm-old-$Attempt"
  ${EndIf}
!macroend

; The app quits once the setup program runs; it stops its accounts first.
!macro WaitForApp
  !insertmacro Step "$(StepWaitApp)"
  check_gui:
  ${If} $UpdateMode == 1
    !insertmacro WaitForFolder "$AppDir" "claude-manager.exe" 180
  ${ElseIf} ${Silent}
    !insertmacro WaitForFolder "$AppDir" "claude-manager.exe" 30
  ${Else}
    !insertmacro WaitForFolder "$AppDir" "claude-manager.exe" 0
  ${EndIf}
  ${If} $0 != 0
    StrCpy $FailDetail $1
    ${If} $UpdateMode != 1
    ${AndIfNot} ${Silent}
      MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$(CloseWindows)" /SD IDCANCEL IDRETRY check_gui
      Abort
    ${EndIf}
    !insertmacro Fail app_running "$(CloseWindows)"
  ${EndIf}
!macroend

!ifdef PATCH_FROM
; Before anything stops: the installation must be PATCH_FROM with the Visual C++ runtime the full
; setup program installed (cm-patch and the helper need it), and cm-patch must make every changed
; file beside the installed one and check it, and find every kept file as the patch expects. A
; failure here is the patch's own: the app installs the whole release instead (stage "patch").
!macro PatchStage
  !insertmacro Step "$(StepPatch)"
  !ifndef PATCH_TEST_ROOT
  ReadRegStr $0 HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\ClaudeManager" "DisplayVersion"
  ${If} $0 != "${PATCH_FROM}"
    StrCpy $FailDetail "installed $0"
    !insertmacro Fail patch "$(PatchFailed)"
  ${EndIf}
  !endif
  ${IfNot} ${FileExists} "$WINDIR\Sysnative\vcruntime140.dll"
    StrCpy $FailDetail "vcruntime140.dll"
    !insertmacro Fail patch "$(PatchFailed)"
  ${EndIf}
  nsExec::ExecToLog '"$PLUGINSDIR\cm-patch.exe" stage ${PATCH_ARGS}'
  Pop $0
  ${If} $0 != 0
    StrCpy $FailDetail "cm-patch $0"
    !insertmacro Fail patch "$(PatchFailed)"
  ${EndIf}
  StrCpy $PatchStaged 1
  ; The app waits for this record before it quits.
  StrCpy $FailStage staged
  !insertmacro Status running
  StrCpy $FailStage ""
!macroend

; Renames the staged files in, the control files last; cm-patch puts every file back when one
; can't move.
!macro PatchSwap
  nsExec::ExecToLog '"$PLUGINSDIR\cm-patch.exe" swap ${PATCH_ARGS} --last ${PATCH_LAST}'
  Pop $0
  StrCpy $PatchStaged 0
  ${If} $0 == 4
    SetRebootFlag true
  ${ElseIf} $0 == 1
    StrCpy $Changed 0
    StrCpy $FailDetail "cm-patch 1"
    !insertmacro Fail swap "$(SwapFailed)"
  ${ElseIf} $0 != 0
    StrCpy $FailDetail "cm-patch $0"
    !insertmacro Fail swap "$(SwapFailed)"
  ${EndIf}
!macroend
!endif

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_ABORTWARNING
!ifndef PATCH_FROM
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipWhenUpdating
!insertmacro MUI_PAGE_WELCOME
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipWhenUpdating
!insertmacro MUI_PAGE_LICENSE "${LICENSE}"
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipWhenUpdating
!insertmacro MUI_PAGE_COMPONENTS
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipWhenUpdating
!insertmacro MUI_PAGE_DIRECTORY
!endif
!define MUI_PAGE_CUSTOMFUNCTION_SHOW ShowUpdateProgress
!insertmacro MUI_PAGE_INSTFILES
!ifndef PATCH_FROM
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipWhenUpdating
!insertmacro MUI_PAGE_FINISH
!endif
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "TradChinese"
!insertmacro MUI_LANGUAGE "SimpChinese"
!insertmacro MUI_LANGUAGE "Japanese"
!include /CHARSET=UTF8 "installer-text.nsh"

; Update mode: `/UPDATE` (with `/LANG=<language id>` and `/ATTEMPT=<id>`) from the app, or
; `/S` from an older app, which starts the setup program it downloaded into
; ...\dev.zoe.claude-manager\updates\<version>\ silently; both get the visible progress window.
Function .onInit
  !insertmacro WithoutInheritedModulePath
  StrCpy $UpdateMode 0
  StrCpy $ServiceRemoved 0
  StrCpy $Changed 0
  StrCpy $SwapFailed 0
  StrCpy $RepairMode 0
  ${GetTime} "" "LS" $0 $1 $2 $3 $4 $5 $6
  StrCpy $Attempt "$2$1$0$4$5$6"
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/UPDATE" $R1
  ${IfNot} ${Errors}
    StrCpy $UpdateMode 1
  ${EndIf}
  ${If} ${Silent}
    ${GetParent} $EXEDIR $R2
    ${GetFileName} $R2 $R3
    ${GetParent} $R2 $R4
    ${GetFileName} $R4 $R5
    ${If} $R3 == "updates"
    ${AndIf} $R5 == "dev.zoe.claude-manager"
      StrCpy $UpdateMode 1
      SetSilent normal
    ${EndIf}
  ${EndIf}
  ClearErrors
  ${GetOptions} $R0 "/ATTEMPT=" $R1
  ${IfNot} ${Errors}
    Push $R1
    Call IsAttempt
    Pop $R2
    ${If} $R2 == 1
      StrCpy $Attempt $R1
    ${EndIf}
  ${EndIf}
  ${If} $UpdateMode == 1
    ClearErrors
    ${GetOptions} $R0 "/LANG=" $R1
    ${IfNot} ${Errors}
      ${If} $R1 == ${LANG_ENGLISH}
      ${OrIf} $R1 == ${LANG_TRADCHINESE}
      ${OrIf} $R1 == ${LANG_SIMPCHINESE}
      ${OrIf} $R1 == ${LANG_JAPANESE}
        StrCpy $LANGUAGE $R1
      ${EndIf}
    ${EndIf}
  ${Else}
    !ifndef PATCH_FROM
    !insertmacro MUI_LANGDLL_DISPLAY
    !endif
  ${EndIf}
  ; One setup program at a time: two would replace the same files and service, and the second
  ; would overwrite the first one's record. Windows releases the mutex when this program ends.
  System::Call 'kernel32::CreateMutexW(p 0, i 0, w "Global\ClaudeManagerSetup") p .R1 ?e'
  Pop $R2
  ${If} $R2 == 183
    ${If} $UpdateMode != 1
      MessageBox MB_ICONEXCLAMATION "$(SetupRunning)" /SD IDOK
    ${EndIf}
    SetErrorLevel 4
    Quit
  ${EndIf}
  ${IfNot} ${IsNativeAMD64}
    MessageBox MB_ICONSTOP "$(NeedsAmd64)" /SD IDOK
    Abort
  ${EndIf}
  SetRegView 64
  ReadRegStr $ExistingInstallDir HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\ClaudeManager" "InstallLocation"
  ${If} $ExistingInstallDir != ""
    StrCpy $INSTDIR $ExistingInstallDir
    StrCpy $StatusFile "$ExistingInstallDir\installer\update-status.txt"
  ${Else}
    ; Nothing to update: a first installation shows every page.
    StrCpy $UpdateMode 0
  ${EndIf}
  !ifdef PATCH_TEST_ROOT
  StrCpy $ExistingInstallDir "${PATCH_TEST_ROOT}"
  StrCpy $INSTDIR "${PATCH_TEST_ROOT}"
  StrCpy $StatusFile "${PATCH_TEST_ROOT}\installer\update-status.txt"
  StrCpy $UpdateMode 1
  !endif
  !ifdef PATCH_FROM
  StrCpy $PatchStaged 0
  ${If} $UpdateMode != 1
    MessageBox MB_ICONSTOP "$(PatchOnlyUpdates)" /SD IDOK
    SetErrorLevel 2
    Quit
  ${EndIf}
  !endif
  ; 21H2 (19044, also LTSC 2021) has the same system files and monthly updates as 22H2 (19045),
  ; which only adds an enablement package. Builds 19041 to 19043 are out of support.
  ReadRegStr $0 HKLM "SOFTWARE\Microsoft\Windows NT\CurrentVersion" "CurrentBuildNumber"
  ${If} $0 < 19044
    MessageBox MB_ICONSTOP "$(NeedsBuild)" /SD IDOK
    Abort
  ${EndIf}
  SetShellVarContext all
FunctionEnd

; Pops a string and pushes 1 when it is 1 to 32 lowercase hexadecimal digits, otherwise 0.
Function IsAttempt
  Exch $0
  Push $1
  Push $2
  Push $3
  Push $4
  Push $5
  StrCpy $5 0
  StrLen $1 $0
  ${If} $1 >= 1
  ${AndIf} $1 <= 32
    StrCpy $5 1
    StrCpy $2 0
    ${Do}
      StrCpy $1 $0 1 $2
      ${IfThen} $1 == "" ${|} ${Break} ${|}
      StrCpy $3 0
      ${Do}
        StrCpy $4 "0123456789abcdef" 1 $3
        ${If} $4 == ""
          StrCpy $5 0
          ${Break}
        ${EndIf}
        ${IfThen} $4 S== $1 ${|} ${Break} ${|}
        IntOp $3 $3 + 1
      ${Loop}
      ${IfThen} $5 == 0 ${|} ${Break} ${|}
      IntOp $2 $2 + 1
    ${Loop}
  ${EndIf}
  StrCpy $0 $5
  Pop $5
  Pop $4
  Pop $3
  Pop $2
  Pop $1
  Exch $0
FunctionEnd

!ifndef PATCH_FROM
Function SkipWhenUpdating
  ${If} $UpdateMode == 1
    Abort
  ${EndIf}
FunctionEnd
!endif

Function ShowUpdateProgress
  ${If} $UpdateMode == 1
    SendMessage $HWNDPARENT ${WM_SETTEXT} 0 "STR:$(UpdateCaption)"
    !insertmacro MUI_HEADER_TEXT "$(UpdateTitle)" "$(UpdateSubtitle)"
    ; The app that started it has just quit, or an older app started it from the background.
    BringToFront
  ${EndIf}
FunctionEnd

; update-status.txt tells the app (and the helper that reopens it) how this update ended. Only an
; update writes it, into the existing installation's installer folder.
Function WriteStatus
  ${If} $UpdateMode != 1
    Return
  ${EndIf}
  Push $R6
  Push $R7
  Push $R8
  Push $R9
  ; Removing the runtime service is a change too, until it is put back.
  StrCpy $R6 $Changed
  ${If} $ServiceRemoved == 1
    StrCpy $R6 1
  ${EndIf}
  ClearErrors
  FileOpen $R9 "$StatusFile.tmp" w
  ${IfNot} ${Errors}
    FileWrite $R9 "attempt=$Attempt$\r$\n"
    FileWrite $R9 "version=${APP_VERSION}$\r$\n"
    FileWrite $R9 "result=$StatusResult$\r$\n"
    FileWrite $R9 "stage=$FailStage$\r$\n"
    FileWrite $R9 "changed=$R6$\r$\n"
    FileWrite $R9 "detail=$FailDetail$\r$\n"
    FileClose $R9
    ; One step, so the record is never missing; the helper reading it can be in the way for a
    ; moment, so try again for up to five seconds.
    StrCpy $R8 0
    ${Do}
      System::Call 'kernel32::MoveFileExW(w "$StatusFile.tmp", w "$StatusFile", i 9) i .R7'
      ${If} $R7 != 0
      ${OrIf} $R8 >= 20
        ${Break}
      ${EndIf}
      IntOp $R8 $R8 + 1
      Sleep 250
    ${Loop}
  ${EndIf}
  Pop $R9
  Pop $R8
  Pop $R7
  Pop $R6
FunctionEnd

; The folder failed the installation check. When a person runs the setup program and the folder
; is still a trusted Claude Manager installation whose programs only differ from its signed
; inventory, they may reinstall over it; updates and silent installations stay strict.
Function OfferRepair
  ${If} $UpdateMode != 1
  ${AndIfNot} ${Silent}
  ${AndIf} $INSTDIR == $ExistingInstallDir
    nsExec::ExecToLog '"$PLUGINSDIR\cm-setup-helper.exe" --prepare-repair "$INSTDIR"'
    Pop $R7
    ${If} $R7 == 0
      MessageBox MB_YESNO|MB_ICONEXCLAMATION|MB_DEFBUTTON2 "$(RepairQuestion)" /SD IDNO IDYES repair
      Abort
      repair:
      StrCpy $RepairMode 1
      DetailPrint "$(RepairStarted)"
      Return
    ${EndIf}
  ${EndIf}
  Call FolderRefused
FunctionEnd

; Says which folder --prepare-install refused, why, and what to choose instead. Its exit code is
; the reason (crates/cm-runtime-service/src/install_refusal.rs) times 100 plus how many folders
; above $INSTDIR the refused one is; anything else is a failure without a known reason.
Function FolderRefused
  IntOp $R1 $FolderCode / 100
  IntOp $R2 $FolderCode % 100
  ${If} $FolderCode < 100
    StrCpy $R1 0
    StrCpy $R2 0
  ${EndIf}
  StrCpy $RefusedFolder $INSTDIR
  ${For} $R3 1 $R2
    ${GetParent} $RefusedFolder $RefusedFolder
  ${Next}
  StrLen $R3 $RefusedFolder
  ${If} $R3 == 2
    StrCpy $RefusedFolder "$RefusedFolder\"
  ${EndIf}
  StrCpy $DefaultFolder "$PROGRAMFILES64\Claude Manager"
  StrCpy $R4 $INSTDIR 2
  StrCpy $AltFolder "$R4\Claude Manager"
  StrCpy $R4 "$R4\"
  ${If} $R1 >= 2
  ${AndIf} $R1 <= 8
    StrCpy $Suggestion "$(SuggestDefault)"
  ${ElseIf} $RefusedFolder == $R4
    ${If} $INSTDIR == $DefaultFolder
      StrCpy $Suggestion "$(SuggestAdmin)"
    ${Else}
      StrCpy $Suggestion "$(SuggestDefault)"
    ${EndIf}
  ${ElseIf} $INSTDIR == $DefaultFolder
    StrCpy $Suggestion "$(SuggestDrive)"
  ${ElseIf} $INSTDIR == $AltFolder
    StrCpy $Suggestion "$(SuggestDefault)"
  ${Else}
    StrCpy $Suggestion "$(SuggestBoth)"
  ${EndIf}
  ${Select} $R1
    ${Case} 1
      StrCpy $R5 "$(FolderNotAdmin)"
      StrCpy $R6 not_administrator
    ${Case} 2
      StrCpy $R5 "$(FolderNotLocal)"
      StrCpy $R6 not_local_path
    ${Case} 3
      StrCpy $R5 "$(FolderTooLong)"
      StrCpy $R6 path_too_long
    ${Case} 4
      StrCpy $R5 "$(FolderBadName)"
      StrCpy $R6 ambiguous_name
    ${Case} 5
      StrCpy $R5 "$(FolderNoDrive)"
      StrCpy $R6 drive_missing
    ${Case} 6
      StrCpy $R5 "$(FolderDriveAlias)"
      StrCpy $R6 drive_alias
    ${Case} 7
      StrCpy $R5 "$(FolderNotFixed)"
      StrCpy $R6 not_fixed_drive
    ${Case} 8
      StrCpy $R5 "$(FolderNoAcl)"
      StrCpy $R6 no_permissions
    ${Case} 9
      StrCpy $R5 "$(FolderLink)"
      StrCpy $R6 link
    ${Case} 10
      StrCpy $R5 "$(FolderIsFile)"
      StrCpy $R6 not_folder
    ${Case} 11
      StrCpy $R5 "$(FolderChangeable)"
      StrCpy $R6 changeable_by_others
    ${Case} 12
      StrCpy $R5 "$(FolderOwner)"
      StrCpy $R6 foreign_owner
    ${Case} 13
      StrCpy $R5 "$(FolderNotEmpty)"
      StrCpy $R6 not_empty
    ${Case} 14
      StrCpy $R5 "$(FolderInUse)"
      StrCpy $R6 in_use
    ${Case} 15
      StrCpy $R5 "$(FolderDenied)"
      StrCpy $R6 access_denied
    ${Case} 16
      StrCpy $R5 "$(FolderAclUnknown)"
      StrCpy $R6 unsupported_permissions
    ${CaseElse}
      StrCpy $R5 "$(FolderUnsafe)"
      StrCpy $R6 unknown
  ${EndSelect}
  ; The app's record keeps only the last name of a path, so the reason comes after the folder.
  StrCpy $FailDetail "$RefusedFolder reason=$R6 code=$FolderCode"
  !insertmacro Fail folder "$R5"
FunctionEnd

; The runtime service of an installation whose files are unchanged comes back, so a failed update
; leaves the previous version working.
Function RestoreService
  ${If} $ServiceRemoved == 1
  ${AndIf} $Changed == 0
    !insertmacro Step "$(StepRestore)"
    nsExec::ExecToLog '"$WINDIR\Sysnative\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$ExistingInstallDir\installer\install-runtime.ps1" -InstallRoot "$ExistingInstallDir"'
    Pop $R8
    ${If} $R8 == 0
      StrCpy $ServiceRemoved 0
    ${EndIf}
  ${EndIf}
FunctionEnd

Function Fail
  SetDetailsPrint both
  DetailPrint "$FailMessage $FailDetail"
  !ifdef PATCH_FROM
  ${If} $PatchStaged == 1
    nsExec::ExecToLog '"$PLUGINSDIR\cm-patch.exe" discard ${PATCH_ARGS}'
    Pop $R8
    StrCpy $PatchStaged 0
  ${EndIf}
  !endif
  Call RestoreService
  !insertmacro Status failed
  ${If} $UpdateMode == 1
    SetErrorLevel 3
    Quit
  ${EndIf}
  MessageBox MB_ICONSTOP "$FailMessage" /SD IDOK
  Abort
FunctionEnd

; A file could not be written (or the person cancelled after an error).
Function .onInstFailed
  ${If} $FailStage == ""
    StrCpy $FailStage files
    !insertmacro Status failed
  ${EndIf}
FunctionEnd

Function un.onInit
  !insertmacro WithoutInheritedModulePath
  SetRegView 64
  SetShellVarContext all
  System::Call 'kernel32::CreateMutexW(p 0, i 0, w "Global\ClaudeManagerSetup") p .R1 ?e'
  Pop $R2
  ${If} $R2 == 183
    MessageBox MB_ICONEXCLAMATION "$(SetupRunning)" /SD IDOK
    SetErrorLevel 4
    Quit
  ${EndIf}
  ReadRegStr $ExistingInstallDir HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\ClaudeManager" "InstallLocation"
  ${If} $ExistingInstallDir != ""
  ${AndIf} $ExistingInstallDir != $INSTDIR
    MessageBox MB_ICONSTOP "$(UninstallOtherFolder)" /SD IDOK
    Abort
  ${EndIf}
FunctionEnd

!ifdef PATCH_TEST_ROOT
Section "Claude Manager" Main
  SectionIn RO
  SetAutoClose true
  InitPluginsDir
  SetOutPath "$PLUGINSDIR"
  File "/oname=wait-for-folder.ps1" "wait-for-folder.ps1"
  File /oname=cm-patch.exe "${PATCH_TOOL}"
  File /oname=update.cmpatch "${PATCH_FILE}"
  !insertmacro Status running
  StrCpy $AppDir $INSTDIR
  !insertmacro PatchStage
  !insertmacro WaitForApp
  !insertmacro Step "$(StepFiles)"
  StrCpy $Changed 1
  !insertmacro Status running
  !insertmacro PatchSwap
  WriteUninstaller "$INSTDIR\Uninstall.exe"
SectionEnd
!else
Section "Claude Manager" Main
  SectionIn RO
  ${If} $UpdateMode == 1
    SetAutoClose true
  ${EndIf}
  InitPluginsDir
  SetOutPath "$PLUGINSDIR"
  File "/oname=wait-for-folder.ps1" "wait-for-folder.ps1"
  !insertmacro Status running
  ${If} $UpdateMode == 1
    SetDetailsView hide
  ${EndIf}
  ${If} $ExistingInstallDir != ""
    StrCpy $AppDir $ExistingInstallDir
  ${Else}
    StrCpy $AppDir $INSTDIR
  ${EndIf}
  !ifndef PATCH_FROM
  !insertmacro WaitForApp
  !endif
  !insertmacro Step "$(StepPrepare)"
  SetOutPath "$PLUGINSDIR"
  !ifdef PATCH_FROM
  File /oname=cm-setup-helper.exe "${BOOTSTRAP}"
  File /oname=cm-patch.exe "${PATCH_TOOL}"
  File /oname=update.cmpatch "${PATCH_FILE}"
  !else
  File /oname=vc_redist.x64.exe "${BOOTSTRAP_VC}"
  File /oname=cm-setup-helper.exe "${BOOTSTRAP}"
  !insertmacro Execute '"$PLUGINSDIR\vc_redist.x64.exe" /install /quiet /norestart'
  ; Burn may return HRESULT_FROM_WIN32(ERROR_PRODUCT_VERSION).
  ${If} $0 == -2147023258
  ${OrIf} $0 == 2147944038
    StrCpy $0 1638
  ${EndIf}
  ${If} $0 == 3010
    SetRebootFlag true
  ${ElseIf} $0 != 0
  ${AndIf} $0 != 1638
    StrCpy $FailDetail $0
    !insertmacro Fail vc_runtime "$(VcRuntime)"
  ${EndIf}
  !endif
  nsExec::ExecToLog '"$PLUGINSDIR\cm-setup-helper.exe" --prepare-install "$INSTDIR"'
  Pop $0
  ${If} $0 != 0
    StrCpy $FolderCode $0
    Call OfferRepair
  ${EndIf}
  nsExec::ExecToStack '"$SYSDIR\sc.exe" query ClaudeManagerRuntime'
  Pop $ServiceQuery
  Pop $1
  ${If} $ServiceQuery == 0
    ${If} $ExistingInstallDir == ""
      !insertmacro Fail folder "$(LocationMissing)"
    ${EndIf}
    ; A repair was already agreed to, with what it stops.
    ${If} $UpdateMode != 1
    ${AndIf} $RepairMode != 1
      MessageBox MB_OKCANCEL|MB_ICONEXCLAMATION "$(VmStop)" /SD IDOK IDOK +2
      Abort
    ${EndIf}
    ${If} $RepairMode != 1
      nsExec::ExecToLog '"$PLUGINSDIR\cm-setup-helper.exe" --verify-installed-control "$ExistingInstallDir"'
      Pop $0
      ${If} $0 != 0
        !insertmacro Fail verify "$(VerifyFailed)"
      ${EndIf}
    ${EndIf}
  ${ElseIf} $ServiceQuery != 1060
    !insertmacro Fail stop_service "$(ScmQuery)"
  ${EndIf}
  !ifdef PATCH_FROM
  !insertmacro PatchStage
  !insertmacro WaitForApp
  !endif
  ${If} $ExistingInstallDir != ""
    !insertmacro Step "$(StepStop)"
    ; The app stops its own background service before it quits; this stops the one of whoever
    ; approved the administrator prompt, also when an earlier update already removed the runtime
    ; service. Whatever still runs is caught below.
    ${If} ${FileExists} "$ExistingInstallDir\cm.exe"
      nsExec::ExecToLog '"$ExistingInstallDir\cm.exe" daemon stop --force'
      Pop $0
      DetailPrint "cm daemon stop: $0"
    ${EndIf}
    !insertmacro WaitForFolder "$ExistingInstallDir" "cm-daemon.exe, claude-manager.exe" 60
    ${If} $0 != 0
      StrCpy $FailDetail $1
      !insertmacro Fail in_use "$(DaemonStillRunning)"
    ${EndIf}
  ${EndIf}
  ${If} $ServiceQuery == 0
    ${If} $RepairMode == 1
      ; The installed service program may itself be one that no longer matches.
      nsExec::ExecToLog '"$PLUGINSDIR\cm-setup-helper.exe" --uninstall-for-repair "$ExistingInstallDir"'
    ${Else}
      nsExec::ExecToLog '"$ExistingInstallDir\cm-runtime-service.exe" --uninstall'
    ${EndIf}
    Pop $0
    StrCpy $ServiceRemoved 1
    ; Should the setup program stop here, the record already says the previous version changed.
    !insertmacro Status running
    ${If} $0 != 0
      !insertmacro Fail stop_service "$(ServiceStopFailed)"
    ${EndIf}
  ${EndIf}
  ${If} $ExistingInstallDir != ""
    ; The daemon's proxies (and an earlier release's browsers) end with it, and QEMU with the
    ; service; give Windows a moment, then nothing from the folder may run while its files are
    ; replaced.
    !insertmacro WaitForFolder "$ExistingInstallDir" "" 60
    ${If} $0 != 0
      StrCpy $FailDetail $1
      !insertmacro Fail in_use "$(ProgramStillRunning)"
    ${EndIf}
  ${EndIf}
  !insertmacro Step "$(StepFiles)"
  StrCpy $Changed 1
  !insertmacro Status running
  !ifdef PATCH_FROM
  !insertmacro PatchSwap
  !else
  ClearErrors
  SetOverwrite try
  !include "${PAYLOAD}"
  SetOverwrite on
  ${If} $SwapFailed == 1
    !insertmacro Fail swap "$(SwapFailed)"
  ${EndIf}
  !endif
  ; Where Windows makes the creator the owner of what an administrator writes ("Default owner for
  ; objects created by members of the Administrators group" set to "Object creator", as on some
  ; machines that sign in as the built-in Administrator), the files just written are this
  ; account's; every installed path must be owned by Administrators.
  !insertmacro SealInstall
  ; Only the new release's files were written; what earlier releases (or anything else) left in
  ; the folders a release owns goes now that the new inventory is in place, the browser core and
  ; DevTools MCP of releases up to 0.1.62 among it. Interrupted, the next run finishes it. A file
  ; in use goes at the next restart; a failure leaves the rest in place.
  nsExec::ExecToLog '"$PLUGINSDIR\cm-setup-helper.exe" --prune-install "$INSTDIR"'
  Pop $0
  ${If} $0 == 2
    SetRebootFlag true
  ${ElseIf} $0 != 0
    DetailPrint "Files from an earlier release could not all be removed: $0"
  ${EndIf}
  ; QEMU is linked statically now; releases that bundled the stock QEMU left its DLLs here.
  Delete "$INSTDIR\linux\qemu\*.dll"
  ${If} $ExistingInstallDir != ""
  ${AndIf} $ExistingInstallDir != $INSTDIR
    IfFileExists "$ExistingInstallDir\Uninstall.exe" 0 previous_uninstaller_done
    nsExec::ExecToLog '"$PLUGINSDIR\cm-setup-helper.exe" --verify-installed-control "$ExistingInstallDir"'
    Pop $0
    ${If} $0 != 0
      MessageBox MB_ICONSTOP "$(PreviousUnverified)" /SD IDOK
      Abort
    ${EndIf}
    ClearErrors
    Delete "$ExistingInstallDir\Uninstall.exe"
    ${If} ${Errors}
      MessageBox MB_ICONSTOP "$(PreviousUninstaller)" /SD IDOK
      Abort
    ${EndIf}
    previous_uninstaller_done:
  ${EndIf}
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateDirectory "$SMPROGRAMS\Claude Manager"
  CreateShortcut "$SMPROGRAMS\Claude Manager\Claude Manager.lnk" "$INSTDIR\claude-manager.exe"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\ClaudeManager" "DisplayName" "Claude Manager"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\ClaudeManager" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\ClaudeManager" "InstallLocation" "$INSTDIR"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\ClaudeManager" "UninstallString" '$\"$INSTDIR\Uninstall.exe$\"'
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\ClaudeManager" "DisplayIcon" "$INSTDIR\claude-manager.exe"
  WriteRegDWORD HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\ClaudeManager" "NoModify" 1
  WriteRegDWORD HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\ClaudeManager" "NoRepair" 1
  !insertmacro SealInstall
  !insertmacro Step "$(StepRuntime)"
  ; The script writes its log only once the folder passed its checks. A log that kept its time
  ; (an earlier run's, or none) says nothing of this run; what the script printed is in the list
  ; of details.
  GetFileTime "$INSTDIR\installer\runtime-install.log" $1 $2
  nsExec::ExecToLog '"$WINDIR\Sysnative\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$INSTDIR\installer\install-runtime.ps1" -InstallRoot "$INSTDIR"'
  Pop $0
  ${If} $0 != 0
    GetFileTime "$INSTDIR\installer\runtime-install.log" $3 $4
    ${If} "$3 $4" != "$1 $2"
      StrCpy $FailDetail "$INSTDIR\installer\runtime-install.log"
      !insertmacro Fail runtime "$(RuntimeFailed)"
    ${Else}
      StrCpy $FailDetail "install-runtime.ps1 $0"
      !insertmacro Fail runtime "$(RuntimeFailedNoLog)"
    ${EndIf}
  ${EndIf}
  StrCpy $ServiceRemoved 0
  ; Microsoft's check for an installed WebView2 Runtime: a version in EdgeUpdate's client key.
  ReadRegStr $0 HKLM "SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" "pv"
  ${If} $0 == ""
  ${OrIf} $0 == "0.0.0.0"
    ReadRegStr $0 HKCU "Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" "pv"
  ${EndIf}
  ${If} $0 == ""
  ${OrIf} $0 == "0.0.0.0"
    !insertmacro Step "$(StepWebView)"
    !insertmacro Execute '"$INSTDIR\installer\MicrosoftEdgeWebview2Setup.exe" /silent /install'
    ${If} $0 != 0
      StrCpy $FailDetail $0
      !insertmacro Fail webview2 "$(WebView2Failed)"
    ${EndIf}
  ${EndIf}

SectionEnd
!endif

!ifndef PATCH_TEST_ROOT
Section "Windows Hypervisor Platform (required for virtual machines)" Hypervisor
  SectionIn RO
  !insertmacro Step "$(StepHypervisor)"
  ${DisableX64FSRedirection}
  nsExec::ExecToLog '"$SYSDIR\dism.exe" /Online /Enable-Feature /FeatureName:HypervisorPlatform /All /NoRestart /Quiet'
  Pop $0
  ${EnableX64FSRedirection}
  ${If} $0 == 3010
    SetRebootFlag true
  ${ElseIf} $0 != 0
  ${AndIf} $UpdateMode != 1
    MessageBox MB_ICONEXCLAMATION "$(HypervisorManual)" /SD IDOK
  ${EndIf}
SectionEnd
!endif

; Last, so the helper waiting for this record opens the app only once everything is in place.
Section "-Finish"
  !insertmacro Status ok
  ${If} $UpdateMode == 1
    !insertmacro Step "$(StepDone)"
    Sleep 1500
  ${EndIf}
SectionEnd

Section "Uninstall"
  SetRegView 64
  SetShellVarContext all
  nsExec::ExecToLog '"$WINDIR\Sysnative\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -Command "if (Get-Process -Name claude-manager -ErrorAction SilentlyContinue) { exit 2 }"'
  Pop $0
  ${If} $0 != 0
    MessageBox MB_ICONSTOP "$(CloseWindowsUninstall)" /SD IDOK
    Abort
  ${EndIf}
  InitPluginsDir
  SetOutPath "$PLUGINSDIR"
  File /oname=cm-setup-helper.exe "${BOOTSTRAP}"
  nsExec::ExecToLog '"$PLUGINSDIR\cm-setup-helper.exe" --prepare-install "$INSTDIR"'
  Pop $0
  ${If} $0 != 0
    MessageBox MB_ICONSTOP "$(FolderUnverified)" /SD IDOK
    Abort
  ${EndIf}
  nsExec::ExecToLog '"$PLUGINSDIR\cm-setup-helper.exe" --verify-installed-control "$INSTDIR"'
  Pop $0
  ${If} $0 != 0
    MessageBox MB_ICONSTOP "$(ControlUnverified)" /SD IDOK
    Abort
  ${EndIf}
  nsExec::ExecToStack '"$SYSDIR\sc.exe" query ClaudeManagerRuntime'
  Pop $0
  Pop $1
  ${If} $0 == 0
    nsExec::ExecToLog '"$INSTDIR\cm.exe" daemon stop --force'
    Pop $0
    ${If} $0 != 0
      MessageBox MB_ICONSTOP "$(DaemonStopFailed)" /SD IDOK
      Abort
    ${EndIf}
    !insertmacro Execute '"$INSTDIR\cm-runtime-service.exe" --uninstall'
    ${If} $0 != 0
      MessageBox MB_ICONSTOP "$(ServiceRemoveFailed)" /SD IDOK
      Abort
    ${EndIf}
  ${ElseIf} $0 != 1060
    Abort
  ${EndIf}
  ; Updates keep the hidden accounts Linux runs as for work-account users; uninstalling removes
  ; them with their sign-in rights, sign-in screen entries and record. A failure doesn't stop it.
  nsExec::ExecToLog '"$INSTDIR\cm-runtime-service.exe" --remove-linux-helpers'
  Pop $0
  ${If} $0 != 0
    MessageBox MB_ICONEXCLAMATION "$(HelperRemoveFailed)" /SD IDOK
  ${EndIf}
  nsExec::ExecToLog '"$WINDIR\Sysnative\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -Command "if (Get-Process -Name cm-daemon -ErrorAction SilentlyContinue) { exit 2 }"'
  Pop $0
  ${If} $0 != 0
    MessageBox MB_ICONSTOP "$(DaemonRunning)" /SD IDOK
    Abort
  ${EndIf}
  !insertmacro WaitForProxyCores "$INSTDIR"
  ${If} $0 != 0
    MessageBox MB_ICONSTOP "$(ProxyRunning)" /SD IDOK
    Abort
  ${EndIf}
  ; The folders a release owns go whole, with whatever else was left in them; it needs the signed
  ; inventory, which the list below removes.
  nsExec::ExecToLog '"$PLUGINSDIR\cm-setup-helper.exe" --remove-release-folders "$INSTDIR"'
  Pop $0
  ${If} $0 == 2
    SetRebootFlag true
  ${EndIf}
  Delete "$INSTDIR\installer\runtime-install.log"
  Delete "$INSTDIR\installer\update-status.txt"
  Delete "$INSTDIR\installer\update-status.txt.tmp"
  Delete "$INSTDIR\linux\qemu\*.dll"
  !include "${REMOVE_PAYLOAD}"
  Delete "$SMPROGRAMS\Claude Manager\Claude Manager.lnk"
  RMDir "$SMPROGRAMS\Claude Manager"
  DeleteRegKey HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\ClaudeManager"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
SectionEnd
