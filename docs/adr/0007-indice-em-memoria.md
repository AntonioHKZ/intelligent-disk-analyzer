# ADR 0007 — Índice em arena e dois backends de leitura

**Estado:** aceito em 12/12/2026.

## Decisão
- `ida-index`: nós de tamanho fixo (48 bytes + 16 de totais) numa arena, nomes num único buffer UTF-8. Construção a partir de entradas em qualquer ordem (chave + chave do pai), tolerante a pais ausentes e ciclos (vão para "<sem pasta pai>").
- Tamanhos lógico e alocado sempre separados; ordenação pelo alocado.
- Hard links: cada ID de arquivo conta uma vez; os outros nomes ficam visíveis, marcados `HARDLINK_DUP`.
- Backends:
  - `mft` (NTFS, administrador): lê a MFT em blocos de 4 MB; inclui metadados do NTFS ($MFT, $LogFile...).
  - `win-api` (qualquer sistema de arquivos, sem administrador): `GetFileInformationByHandleEx(FileIdBothDirectoryInfo)` em paralelo.
  - `portable` (`std::fs`): referência de testes no Linux.
- Pontos de reanálise nunca são seguidos; pastas sem permissão ficam marcadas, não zeradas.

## Pendências medidas na Fase 0 e resolvidas na Fase 1
- ~~O construtor guardava uma `String` por entrada.~~ Resolvido: nomes vão direto para um buffer compartilhado e chaves densas usam tabela direta. Pico de memória no teste de referência (103 mil entradas) caiu de 25,1 para 18,5 MB.
- ~~Os totais ocupavam 24 bytes por nó (o contador de arquivos forçava alinhamento), 72 bytes fixos em vez de 64.~~ Resolvido: o contador fica no alinhamento que sobrava no nó. Em hardware real (C:, 704 mil entradas), de 102,8 para 94,8 bytes por entrada; o pico do processo segue em ~190 bytes por entrada, dominado pelo construtor.
- ~~Pico da construção: entradas pendentes de 72 bytes e um vetor de chaves dos pais (8 bytes por entrada).~~ Resolvido: entradas pendentes com 56 bytes (o `file_id` presente vira um bit) e a chave do pai guardada nos campos de ligação do nó até a ligação. Pico em C: de ~190 para ~168 bytes por entrada; em D:, de ~197 para ~175.
- O backend `win-api` envia o ID de todos os arquivos (não há contagem de links nessa consulta): um conjunto transitório de IDs. Medir.
- ~~Nomes com UTF-16 inválido eram convertidos com perdas.~~ Resolvido de outro jeito que o previsto (WTF-8): o nome de exibição segue em UTF-8 válido (`name() -> &str`, com U+FFFD) e o original em UTF-16 fica numa tabela à parte, só para os nós `NAME_LOSSY` (`exact_name`, `path_wide`). Motivo: custo zero para os nomes normais e nenhuma mudança na API de leitura. Os três backends entregam o nome exato, e pastas com nome inválido passam a ser lidas pelo nome real (antes eram abertas pelo nome de exibição, que não existe no disco).
- ~~ReFS usa IDs de 128 bits; usávamos os 64 bits baixos, que não são únicos no volume (risco de esconder arquivos como hard links).~~ Resolvido: o `win-api` usa `FileIdExtdDirectoryInfo` (ID de 128 bits), com recuo para `FileIdBothDirectoryInfo` e `std::fs`; o índice guarda IDs que não cabem em 64 bits numa tabela à parte, sem custo no NTFS. Tempo no NVMe igual ao anterior (medianas 4,8 × 5,0 s). Validado no corpus ReFS do CI (hard links deduplicados, 0 divergências).
- ~~MFT com `$ATTRIBUTE_LIST` no registro 0 (muito fragmentada) não era suportada.~~ Resolvido: `ida_ntfs::layout::mft_runlist` junta os trechos do `$DATA` da MFT a partir dos registros de extensão (lista residente ou não), exige trechos contíguos e tem alvo de fuzzing próprio. Falta validar num volume real com a MFT fragmentada.
- A pasta do próprio índice de diretório (alocação de `$I30`) entra no tamanho das pastas só no backend `mft`.
