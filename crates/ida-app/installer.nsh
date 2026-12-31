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
    ${AndIfNot} ${FileExists} "$INSTDIR\contas\*.*"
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
  ; Nada de /T: contas\ é dos usuários e pode conter junções.
  !insertmacro IDA_ICACLS '"$INSTDIR" /setowner *S-1-5-32-544'
  !insertmacro IDA_ICACLS '"$INSTDIR" /reset'
  !insertmacro IDA_ICACLS '"$INSTDIR" /inheritance:r /grant:r *S-1-5-32-544:(OI)(CI)F *S-1-5-18:(OI)(CI)F *S-1-5-32-545:(OI)(CI)RX'
  !insertmacro IDA_ICACLS '"$INSTDIR\ida-app.exe" /setowner *S-1-5-32-544'
  !insertmacro IDA_ICACLS '"$INSTDIR\ida-app.exe" /reset'
  !insertmacro IDA_ICACLS '"$INSTDIR\ida-broker.exe" /setowner *S-1-5-32-544'
  !insertmacro IDA_ICACLS '"$INSTDIR\ida-broker.exe" /reset'
  ; Os dados: contas\, onde cada conta do Windows só pode criar a própria
  ; pasta (o programa a cria fechada para as outras). Só quando ela não existe:
  ; com a pasta de cima já trancada, ninguém planta uma junção no lugar para o
  ; instalador abrir as permissões de outra pasta. A data\ da 0.1.0-beta.1 fica
  ; como está: o programa passa os dados dela para a conta do dono.
  System::Call 'kernel32::GetFileAttributes(t "$INSTDIR\contas") i .r1'
  ${If} $1 = -1
    CreateDirectory "$INSTDIR\contas"
    !insertmacro IDA_ICACLS '"$INSTDIR\contas" /setowner *S-1-5-32-544'
    !insertmacro IDA_ICACLS '"$INSTDIR\contas" /inheritance:r /grant:r *S-1-5-32-544:(OI)(CI)F *S-1-5-18:(OI)(CI)F *S-1-5-32-545:(RD,X,RA,REA,RC,S,AD)'
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ; Os dados ficam, a não ser que o usuário peça (padrão: manter). Numa
  ; atualização, nem pergunta. `rd` apaga junções sem entrar nelas.
  ${If} $UpdateMode <> 1
    MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "Apagar também os dados (análises, histórico e ajustes) de todas as contas deste computador?$\r$\n$\r$\n$INSTDIR\contas" /SD IDNO IDNO ida_manter
      nsExec::ExecToLog '"$SYSDIR\cmd.exe" /d /c rd /s /q "$INSTDIR\contas"'
      Pop $1
      nsExec::ExecToLog '"$SYSDIR\cmd.exe" /d /c rd /s /q "$INSTDIR\data"'
      Pop $1
    ida_manter:
  ${EndIf}
!macroend
