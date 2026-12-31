# ADR 0004 — Instalação fora da unidade do Windows

**Estado:** aceito em 12/12/2026.

## Contexto
O app será instalado em outra unidade (ex.: `D:`), não em `C:`. Isso afeta segurança,
onde os dados ficam, o que o próprio app escreve em `C:` e como ele se comporta se a unidade sumir.

## Riscos identificados
1. **Escalada de privilégio.** Em volumes NTFS que não são do sistema, a ACL padrão costuma dar
   a "Usuários autenticados" permissão de **modificar**. Qualquer programa do usuário poderia
   trocar o executável do auxiliar (ou plantar uma DLL ao lado) e ganhar administrador quando o
   usuário aprovar o UAC.
2. **exFAT/FAT32 não têm permissões.** Nesses volumes a pasta do app é sempre gravável por todos.
3. **Unidade removível ou letra que muda.** O app pode perder acesso aos próprios arquivos em execução.
4. **Escrita silenciosa em `C:`.** WebView2 grava, por padrão, a pasta de dados do navegador em `%LocalAppData%`.
5. **Autoanálise.** O app aparece na própria análise e, mais tarde, não pode se oferecer para limpeza.

## Decisão
**Estrutura da instalação** (exemplo em `D:`):

```
D:\Intelligent Disk Analyzer\
  app\    executáveis e recursos   -> ACL: Administradores e SYSTEM controle total; Usuários leitura/execução
  data\   dados do usuário         -> ACL: usuário dono controle total; Administradores e SYSTEM
```

- O instalador (que já roda elevado) **remove a herança e aplica essas ACLs** em `app\`.
- Antes de pedir elevação, o núcleo verifica: (a) a pasta `app\` está em NTFS ou ReFS; (b) a ACL não permite escrita a não administradores; (c) a assinatura digital do `ida-broker.exe` é válida e do mesmo publicador. Se algo falhar, **os recursos que exigem administrador ficam desativados** com explicação e o app continua funcionando com o backend sem privilégio.
- Em exFAT/FAT32 o app funciona, mas sem elevação (leitura da MFT e operações protegidas indisponíveis).
- Os dados (snapshots, histórico, logs, regras baixadas, cache do WebView2) ficam em `data\`, com local configurável. O WebView2 é apontado para `data\webview` (`data_directory` no Tauri), para não gravar em `C:`.
- O que ainda vai para `C:` é só o que o Windows exige: entrada em "Aplicativos instalados" (Registro, gravada pelo instalador), atalho no Menu Iniciar e, se faltar, o WebView2 Runtime. Isso é listado na tela "Sobre".
- O núcleo detecta a remoção da unidade do app (evento de dispositivo) e encerra de forma limpa, sem corromper o snapshot em andamento (gravação atômica: arquivo temporário + troca).
- **Uma pasta de dados por conta (31/12/2026).** `data\` única só servia a quem instalou, e as outras contas liam as
  análises. Agora os dados ficam em `contas\<SID>\`. Em `contas\`, Usuários só podem listar e criar pastas; o programa cria
  a da conta já fechada (a própria conta, Administradores e SYSTEM) e recusa uma que seja junção ou tenha sido criada por
  outra conta. A antiga é passada para a conta do dono na primeira abertura sem administrador.
- Regra embutida de **autoproteção**: as pastas `app\` e `data\` aparecem como "Intelligent Disk Analyzer" e nunca são sugeridas para limpeza ou movimentação.
- Regras baixadas ficam em `data\` (gravável pelo usuário); por isso **a assinatura é verificada a cada carregamento**, não só no download (ADR 0005).

## Consequências
- O instalador precisa de testes para ACL, assinatura e volume sem permissões (corpus da Fase 0).
- Uma cópia "portátil" sem instalador funciona só no modo sem privilégio. Isso é intencional.
