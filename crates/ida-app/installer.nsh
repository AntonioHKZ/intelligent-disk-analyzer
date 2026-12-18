; Ganchos do instalador (ADR 0004 e 0017). O instalador roda elevado: nada aqui
; confia em arquivos que o usuário possa ter criado antes, e os programas do
; Windows são chamados pelo caminho completo.

!define IDA_PASTA "Intelligent Disk Analyzer"

; Pasta sugerida: a primeira unidade fixa NTFS que não é a do Windows; sem
; outra, Arquivos de Programas (o padrão do modelo do Tauri). Só muda a
; sugestão: instalação anterior, /D= e o modo silencioso ficam como estão.
!define MUI_CUSTOMFUNCTION_GUIINIT IdaPastaPadrao

Function IdaUnidade
  StrCpy $R1 $WINDIR 3
  ${If} $9 != $R1
    System::Call 'kernel32::GetVolumeInformation(t r9, i 0, i 0, i 0, i 0, i 0, t .R2, i 1024) i .R3'
    ${If} $R3 <> 0
    ${AndIf} $R2 == "NTFS"
      StrCpy $R0 $9
      StrCpy $0 "StopGetDrives"
    ${EndIf}
  ${EndIf}
  Push $0
FunctionEnd

Function IdaPastaPadrao
  ${If} $INSTDIR == "$PROGRAMFILES64\${IDA_PASTA}"
  ${AndIfNot} ${FileExists} "$INSTDIR\ida-app.exe"
    StrCpy $R0 ""
    StrCpy $0 ""
    ${GetDrives} "HDD" "IdaUnidade"
    ${If} $R0 != ""
      StrCpy $INSTDIR "$R0${IDA_PASTA}"
    ${EndIf}
  ${EndIf}
FunctionEnd

!macro IDA_ICACLS ARGS
  nsExec::ExecToLog '"$SYSDIR\icacls.exe" ${ARGS}'
  Pop $1
  ${If} $1 != 0
    DetailPrint "icacls: código $1 (recursos de administrador podem ficar desligados)"
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREINSTALL
  ; A pasta escolhida será trancada: se for a raiz da unidade ou já tiver
  ; arquivos de outra coisa, o programa vai para uma subpasta própria.
  StrCpy $2 0
  StrLen $1 $INSTDIR
  ${If} $1 <= 3
    StrCpy $INSTDIR $INSTDIR 2
    StrCpy $2 1
  ${Else}
    ${DirState} "$INSTDIR" $1
    ${If} $1 = 1
    ${AndIfNot} ${FileExists} "$INSTDIR\ida-app.exe"
    ${AndIfNot} ${FileExists} "$INSTDIR\data\*.*"
      StrCpy $2 1
    ${EndIf}
  ${EndIf}
  ${If} $2 = 1
    StrCpy $INSTDIR "$INSTDIR\${IDA_PASTA}"
    SetOutPath $INSTDIR
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; A pasta do programa: só Administradores e SYSTEM alteram; Usuários leem e
  ; executam. Sem isso, qualquer programa do usuário poderia trocar o
  ; ida-broker.exe e ganhar administrador no próximo UAC. Dono e permissões
  ; antigos saem primeiro (a pasta podia já existir, criada pelo usuário).
  ; Nada de /T: data\ é do usuário e pode conter junções.
  !insertmacro IDA_ICACLS '"$INSTDIR" /setowner *S-1-5-32-544'
  !insertmacro IDA_ICACLS '"$INSTDIR" /reset'
  !insertmacro IDA_ICACLS '"$INSTDIR" /inheritance:r /grant:r *S-1-5-32-544:(OI)(CI)F *S-1-5-18:(OI)(CI)F *S-1-5-32-545:(OI)(CI)RX'
  !insertmacro IDA_ICACLS '"$INSTDIR\ida-app.exe" /setowner *S-1-5-32-544'
  !insertmacro IDA_ICACLS '"$INSTDIR\ida-app.exe" /reset'
  !insertmacro IDA_ICACLS '"$INSTDIR\ida-broker.exe" /setowner *S-1-5-32-544'
  !insertmacro IDA_ICACLS '"$INSTDIR\ida-broker.exe" /reset'
  ; Os dados: data\, gravável só pelo usuário que instalou. Só quando ela não
  ; existe: com a pasta de cima já trancada, ninguém planta uma junção no lugar
  ; para o instalador abrir as permissões de outra pasta.
  System::Call 'kernel32::GetFileAttributes(t "$INSTDIR\data") i .r1'
  ${If} $1 = -1
    CreateDirectory "$INSTDIR\data"
    ReadEnvStr $0 USERNAME
    !insertmacro IDA_ICACLS '"$INSTDIR\data" /grant:r "$0":(OI)(CI)F'
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ; Os dados ficam, a não ser que o usuário peça (padrão: manter). Numa
  ; atualização, nem pergunta. `rd` apaga junções sem entrar nelas.
  ${If} $UpdateMode <> 1
    MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "Apagar também os seus dados (análises, histórico e ajustes)?$\r$\n$\r$\n$INSTDIR\data" /SD IDNO IDNO ida_manter
      nsExec::ExecToLog '"$SYSDIR\cmd.exe" /d /c rd /s /q "$INSTDIR\data"'
      Pop $1
    ida_manter:
  ${EndIf}
!macroend
