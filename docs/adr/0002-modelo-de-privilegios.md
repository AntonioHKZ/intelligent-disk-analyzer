# ADR 0002 — Modelo de privilégios em três processos

**Estado:** aceito em 12/12/2026.

## Decisão
1. **Interface** (WebView2): nunca elevada, sem acesso ao sistema de arquivos; chama uma lista fechada de comandos tipados do núcleo.
2. **Núcleo** (processo do usuário): varredura por API, identificação, classificação, planejamento.
3. **Auxiliar privilegiado** (`ida-broker`, Fase 1 para leitura e Fase 5 para escrita): iniciado sob demanda via UAC, encerra ao terminar. Faz só duas coisas:
   - lê a MFT e o USN Journal;
   - executa planos já aprovados em locais protegidos, revalidando cada item com sua própria lista de proteções.

Comunicação núcleo ↔ auxiliar por pipe nomeado com ACL restrita ao usuário que iniciou a sessão,
mensagens versionadas e sem comandos genéricos (nada de "execute este caminho").

## Por que não elevar o app inteiro
- Conteúdo web com privilégio de administrador amplia muito o dano de qualquer falha.
- Arrastar e soltar entre janelas de níveis diferentes é bloqueado pelo Windows (UIPI).
- O usuário enxerga exatamente quando o administrador é pedido e para quê.

## Consequências
- Ver o ADR 0004: o executável do auxiliar precisa ficar numa pasta que só administradores alteram.
- O auxiliar é linkado estaticamente e restringe a busca de DLLs a System32 (`SetDefaultDllDirectories`).
