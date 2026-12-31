# Plano da Fase 6 — Transferências assistidas

Decisões no [ADR 0016](adr/0016-transferencias.md) (aceito pelo usuário em 13/12/2026). Regra da fase: **o dono move; o app guia**.
Cópia feita pelo app só onde nada se perde, e sempre verificada antes de a origem sair.

## Etapas
### E1 — Planejador de destinos (só leitura) ✅ (13/12/2026)
- Para cada jogo dos launchers e sem launcher na análise atual: tamanho, unidade atual, unidades onde cabe
  (espaço livre com 10% de folga, NTFS, fixa), tipo de disco, e o caminho oficial do launcher em passos.
- Tela "Transferências".
- **Resultado:** `ida_core::transfer` (destinos ordenados: os que servem primeiro, SSD antes de HD; motivo de cada
  recusa) e o caminho de cada um dos 10 launchers em passos (Steam e Xbox movem; GOG, Battle.net e EA "localizam"
  uma pasta copiada; os outros, reinstalar). Tela "Transferências" com os jogos de 1 GB ou mais.

### E2 — Pastas conhecidas do Windows (só guia) ✅ (13/12/2026)
- Documentos, Downloads, Vídeos, Imagens, Músicas: tamanho e o passo a passo da aba "Local".
- **Resultado:** o local real de cada pasta vem do Windows (`SHGetKnownFolderPath`: ela pode ter sido movida
  ou estar no OneDrive), o tamanho da análise atual e as unidades onde caberia; seção "Pastas do Windows" na
  tela Transferências, com os passos da aba "Local".

### E3 — Cópia verificada ✅ (13/12/2026)
- No `ida-exec`: copiar uma pasta para o destino, conferir cada arquivo por SHA-256, e só então a origem vai
  para a Lixeira. Interrupção: o que a cópia criou no destino é removido.
- **Resultado:** `ida_exec::copy_verified`: origem com pastas travadas e o mesmo identificador; recusa junção
  ou arquivo da nuvem dentro da origem, destino existente, mesma unidade, destino que não é NTFS e falta de
  espaço com 10% de folga; copia resumindo a origem e relê o destino para conferir (SHA-256 do Windows); falha
  ou cancelamento apaga só o que a cópia criou (inclusive `X:\Jogos`, se ela criou). Depois, a origem vai para
  a Lixeira pelo `recycle` (validadores de sempre); se não couber, fica no lugar e o app explica. No app: só
  jogos sem launcher e de launchers que localizam pasta, destino `X:\Jogos\<pasta>`, confirmação, progresso,
  cancelar e histórico. Testes reais com destino em outra unidade (no CI, `D:`).

- **Datas e atributos (31/12/2026):** a cópia mantém as datas de criação e modificação e os atributos (somente leitura,
  oculto, sistema, arquivamento) dos arquivos e das pastas. **Não** copia fluxos alternativos (ADS), permissões nem
  compressão; a origem continua na Lixeira.

### E4 — Ataques e medição (em parte, 13/12/2026)
- Destino que some no meio, disco cheio no meio, origem alterada durante a cópia, junção no destino.
- **Feito:** origem alterada durante a cópia (a cópia relista a origem no fim; qualquer arquivo novo, apagado
  ou com tamanho ou data diferentes desfaz a cópia), com teste real; junção dentro da origem; destino
  existente.
- **Feito (15/12/2026):** disco cheio, arquivo alheio no destino e disco virtual desconectado no meio
  (`.github/copia-falhas.ps1`, a cada envio). A revisão corrigiu três falhas: a conferência podia ler o cache do
  Windows em vez do disco; ao desfazer, um arquivo de outro programa no destino podia ser apagado; e uma cópia
  que não pôde ser desfeita não era avisada.
