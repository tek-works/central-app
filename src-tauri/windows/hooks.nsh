; NSIS installer hooks (docs/contract.md, "Windows: the former name").
;
; Version 0.1.0 installed as "TekWorks": another folder, uninstall entry and
; shortcuts, so installing "TekWorks Central" leaves it behind. The binary name,
; the identifier (hence the member's data) and the start-on-login value's name
; ("TekWorks", src/lib.rs) did not change.
;
; This file is included before the template's defines: they exist where the
; macros are inserted, not here. The shell macros clobber $0 to $5.

!define TW_OLD_NAME "TekWorks"
!define TW_RUN_KEY "Software\Microsoft\Windows\CurrentVersion\Run"

; $R3 = 1 when the start-on-login command $R2 starts the program `exe`, quoted
; or not. Clobbers $R3, $R4, $R5.
!macro TW_STARTS exe
  StrCpy $R3 0
  StrLen $R4 "${exe}"
  StrCpy $R5 $R2 $R4
  ${If} $R5 == "${exe}"
    StrCpy $R3 1
  ${EndIf}
  IntOp $R4 $R4 + 2
  StrCpy $R5 $R2 $R4
  ${If} $R5 == '"${exe}"'
    StrCpy $R3 1
  ${EndIf}
!macroend

; A shortcut named for the old product that opens the old program ($R1) gives
; way to one named for this product.
!macro TW_REPLACE_SHORTCUT folder
  !insertmacro IsShortcutTarget "${folder}\${TW_OLD_NAME}.lnk" "$R1"
  Pop $R3
  ${If} $R3 = 1
    !insertmacro UnpinShortcut "${folder}\${TW_OLD_NAME}.lnk"
    Delete "${folder}\${TW_OLD_NAME}.lnk"
    CreateShortcut "${folder}\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
    !insertmacro SetLnkAppUserModelId "${folder}\${PRODUCTNAME}.lnk"
  ${EndIf}
!macroend

; After the new files are in place, so a failed install leaves the old one.
!macro NSIS_HOOK_POSTINSTALL
  Push $R0
  Push $R1
  Push $R2
  Push $R3
  Push $R4
  Push $R5

  ; $R0: the old install folder, as the old installer recorded it.
  ReadRegStr $R0 HKCU "Software\${MANUFACTURER}\${TW_OLD_NAME}" ""
  ReadRegStr $R2 HKCU "${WINDOWSUNINSTKEY}\${TW_OLD_NAME}" "Publisher"

  ${If} "${PRODUCTNAME}" != "${TW_OLD_NAME}"
  ${AndIf} $R0 != ""
  ${AndIf} $R2 == "${TW_OLD_NAME}"
    StrCpy $R1 "$R0\${MAINBINARYNAME}.exe"

    ${If} $R0 == $INSTDIR
      ; Installed over it: its uninstaller would remove the new program.
      DeleteRegKey HKCU "${WINDOWSUNINSTKEY}\${TW_OLD_NAME}"
      DeleteRegKey HKCU "Software\${MANUFACTURER}\${TW_OLD_NAME}"
    ${Else}
      ; /UPDATE keeps app data, shortcuts and start-on-login. _?= makes the
      ; wait real, and leaves uninstall.exe for us to delete.
      ${If} ${FileExists} "$R0\uninstall.exe"
        ExecWait '"$R0\uninstall.exe" /S /UPDATE _?=$R0'
      ${EndIf}
      ; Still there: leave its entry, so the member can remove it by hand.
      ${IfNot} ${FileExists} "$R1"
        Delete "$R0\uninstall.exe"
        RMDir "$R0"
        DeleteRegKey HKCU "${WINDOWSUNINSTKEY}\${TW_OLD_NAME}"
        DeleteRegKey HKCU "Software\${MANUFACTURER}\${TW_OLD_NAME}"
      ${EndIf}
      !insertmacro TW_REPLACE_SHORTCUT "$SMPROGRAMS"
      !insertmacro TW_REPLACE_SHORTCUT "$DESKTOP"
    ${EndIf}

    ReadRegStr $R2 HKCU "${TW_RUN_KEY}" "${TW_OLD_NAME}"
    !insertmacro TW_STARTS "$R1"
    ${If} $R3 = 1
      WriteRegStr HKCU "${TW_RUN_KEY}" "${TW_OLD_NAME}" '"$INSTDIR\${MAINBINARYNAME}.exe"'
    ${EndIf}
  ${EndIf}

  Pop $R5
  Pop $R4
  Pop $R3
  Pop $R2
  Pop $R1
  Pop $R0
!macroend

; Delete the "TekWorks engine <tool>" values that start this installation
; (engine/system.rs writes them). A running engine stays until sign-out.
!macro TW_REMOVE_ENGINE_VALUES
  Push $R1
  Push $R2
  Push $R3
  Push $R4
  Push $R5
  Push $R6
  StrCpy $R6 0
  ${Do}
    ClearErrors
    EnumRegValue $R1 HKCU "${TW_RUN_KEY}" $R6
    ${If} ${Errors}
      ${ExitDo}
    ${EndIf}
    StrCpy $R2 $R1 16
    StrCpy $R3 0
    ${If} $R2 == "TekWorks engine "
      ReadRegStr $R2 HKCU "${TW_RUN_KEY}" "$R1"
      !insertmacro TW_STARTS "$INSTDIR\${MAINBINARYNAME}.exe"
    ${EndIf}
    ${If} $R3 = 1
      ; The values after it move down: look at the same index again.
      DeleteRegValue HKCU "${TW_RUN_KEY}" "$R1"
    ${Else}
      IntOp $R6 $R6 + 1
    ${EndIf}
  ${Loop}
  Pop $R6
  Pop $R5
  Pop $R4
  Pop $R3
  Pop $R2
  Pop $R1
!macroend

; The template removes the start-on-login value named for the product, which is
; not the name the app writes.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    Push $R2
    Push $R3
    Push $R4
    Push $R5
    ReadRegStr $R2 HKCU "${TW_RUN_KEY}" "${TW_OLD_NAME}"
    !insertmacro TW_STARTS "$INSTDIR\${MAINBINARYNAME}.exe"
    ${If} $R3 = 1
      DeleteRegValue HKCU "${TW_RUN_KEY}" "${TW_OLD_NAME}"
    ${EndIf}
    Pop $R5
    Pop $R4
    Pop $R3
    Pop $R2

    ; Engines set to run in the background start through this program.
    !insertmacro TW_REMOVE_ENGINE_VALUES
  ${EndIf}
!macroend
