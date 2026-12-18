# ADR 0011 — Protocolo do `ida-broker` (Fase 1, somente leitura)

**Estado:** aceito em 12/12/2026. Detalha o auxiliar privilegiado do ADR 0002.

## Contexto
Ler a MFT e o USN Journal exige administrador (medido: até `FSCTL_READ_USN_JOURNAL` pela pasta raiz
devolve acesso negado). O app não roda elevado (ADR 0002); um auxiliar efêmero faz só essas leituras.

## Decisão
### Canal
- O **núcleo cria** o pipe `\\.\pipe\ida-broker-<128 bits aleatórios>` com `FILE_FLAG_FIRST_PIPE_INSTANCE`
  (ninguém pode tê-lo criado antes), uma única instância, `PIPE_REJECT_REMOTE_CLIENTS` e DACL que só
  permite o usuário da sessão (SID do token). Depois inicia o auxiliar.
- O auxiliar recebe na linha de comando o nome do pipe, um **segredo de sessão** (128 bits aleatórios) e o
  PID do núcleo. Ao conectar, confere que o servidor do pipe é esse PID (`GetNamedPipeServerProcessId`) e
  envia o segredo. Se outro processo conectar primeiro, o segredo não confere e o núcleo encerra o canal
  (falha fechada).
- Processos de integridade média não leem a linha de comando de um processo elevado; o segredo não vaza
  para quem não poderia já ler a memória do próprio núcleo.

### Mensagens
- Quadro: `u32` tamanho + corpo; corpo começa com versão do protocolo e tipo. Tamanho máximo 512 MB
  (o índice de C: tem ~50 MB). Tudo é validado na leitura, dos dois lados; erro encerra a sessão.
- Pedidos (lista fechada, sem caminhos nem comandos genéricos):
  - `Ola { versão, segredo }`
  - `LerMft { unidade: letra A–Z }` → índice no formato dos snapshots (`Index::encode`) + contadores
  - `Tchau`
  - `LerUsn { unidade, diário, próximo USN }` → posição atual e alterações consolidadas por arquivo;
    `Erro { Desatualizado }` se o diário foi recriado ou truncado (é preciso analisar de novo)
- Respostas: `Ok…` correspondente ou `Erro { código, mensagem }`.

### Ciclo de vida
- O auxiliar encerra ao receber `Tchau`, quando o pipe fecha ou após 60 s sem pedido.
- Somente leitura (Fase 1): o auxiliar não grava em disco. A única escrita é no pipe, isolada em
  `src/guarded.rs`; o `ida-policy` só aceita ali as APIs de pipe.

### Elevação
- `Session::start_elevated` confere o executável, a pasta dele e as pastas acima (`trust::check_executable`,
  ADR 0004): volume com ACLs; dono e direitos de alterar, apagar, renomear ou mudar a ACL só para SYSTEM,
  Administradores ou TrustedInstaller; ACL nula ou entrada desconhecida recusam. Só então pede o UAC (`runas`).
- UAC cancelado vira recusa clara; o processo elevado também é conferido pelo PID do cliente do pipe.
- Pendente: assinatura digital do executável (Fase 7).

## Consequências
- O protocolo é testável sem administrador (o auxiliar responde `Erro { exige administrador }`) e de
  ponta a ponta no CI.
- O mesmo formato serve para snapshot e transporte: nada de segundo serializador.

## Adendo (13/12/2026): primeiro pedido de escrita
`CleanComponents` (tipo 4) não carrega nenhum dado: o auxiliar decide sozinho o programa (`Dism.exe` da pasta de
sistema), os argumentos (`/Online /Cleanup-Image /StartComponentCleanup /NoRestart`) e o tempo-limite. A
resposta é `Cleaned { restart }` (tipo 5) ou `Error`. Continua não existindo pedido com caminho (ADR 0015).
