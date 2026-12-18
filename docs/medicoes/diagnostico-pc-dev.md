# Diagnóstico — PC de desenvolvimento

Medições da Fase 4 nesta máquina (Windows 11, i7-12700F, C: NVMe). Só contagens e tamanhos agregados.

## E1 — O que mudou desde a última análise (13/12/2026)
`IDA_SNAPSHOT=<snapshot de C:> cargo test --release -p ida-core --test diff real -- --ignored --nocapture`

Snapshot de C: salvo pelo app (45 MB) contra uma análise nova, algumas horas depois:

| | Primeira versão | Com hard links contados em todos os nomes |
|---|---|---|
| Mudanças a partir de 50 MB | 27 | 2 |
| Falsas (espaço "trocando" de pasta entre WinSxS, System32, SysWOW64, DriverStore e `lxss`) | 25 | 0 |
| Comparação | 19 ms | 69 ms |
| Pastas visitadas (de 749 mil) | 14,7 mil | 15,4 mil |

Leitura do snapshot: 0,09 s. As 2 mudanças restantes são reais (caches do npm e do pip cresceram 0,62 GB).

**Achado:** o índice conta um arquivo com vários nomes (hard link) uma vez só, no primeiro nome encontrado, e
essa escolha muda entre análises. Para o total da unidade isso está certo; para comparar pastas, não. A
comparação passou a medir cada pasta com todos os nomes de cada arquivo.

## E2 — Alertas com referência (13/12/2026)
`IDA_MOSTRAR_NOMES=1 cargo test --release -p ida-core --test programas alertas -- --ignored --nocapture`

Unidade do Windows: 8 jogos com tamanho declarado pelo launcher, 5 regras com faixa numérica; alertas em 26 ms.

| Alerta | Resultado | Revisão |
|---|---|---|
| Jogo maior que o declarado | 1 (26,6 GB medidos, 16,1 GB declarados pelo Steam) | Verdadeiro: mods dentro da pasta do jogo |
| Acima da faixa típica | 0 (WinSxS com 18,2 GB, 21% acima de 15 GB) | Margem de 25% escolhida por causa dos hard links (±0,9 GB entre análises) |
| Dados de programas sem dono | 0 | — |
| Arquivos grandes sem alteração há 2 anos | 0 | — |
| Crescimento rápido | depende do histórico de semanas; testado com dados sintéticos | — |

**Achado nos testes:** uma subtração podia transbordar no cálculo do ritmo semanal quando havia medidas
depois da referência de 7 dias; em release isso daria um número errado em silêncio. Corrigido antes de
chegar à interface.

## E3 — Duplicados (13/12/2026)
`cargo test --release -p ida-core --test programas duplicados -- --ignored --nocapture` (lê conteúdo)

| | C: |
|---|---|
| Candidatas (≥ 1 MB, tamanho repetido, fora de Sistema/Programa/Componente/Jogo) | 1.182 arquivos, 13,8 GB, escolhidas em 3 ms |
| Lido no funil | 2,1 GB em 25 s (E/S em segundo plano) |
| Grupos de arquivos iguais | 141 |
| Espaço em cópias (mantendo uma de cada) | 1,27 GB |
| Por categoria | Cache 0,63 GB (58 grupos), Seus arquivos 0,59 GB (63), Desenvolvimento 0,06 GB (20) |
| Arquivos que não puderam ser lidos (em uso) | 13 |

Os grupos são cópias de verdade (o hash do arquivo inteiro confere), mas quase todos estão em caches e pastas
temporárias que os próprios programas recriam. Por isso a tela mostra a categoria de cada grupo.

## F5 E1 — Simulação do plano (13/12/2026)
`IDA_MOSTRAR_NOMES=1 cargo test --release -p ida-core --test programas simulacao -- --ignored --nocapture`

Plano de teste com os 5 maiores blocos de cada categoria (menos a pasta do perfil inteira, que engoliria os
outros) e os 10 maiores arquivos sem categoria ou do usuário: 40 itens, simulados em 10 ms.

| Resultado | Itens |
|---|---|
| Passariam (caches de shaders, Gradle, navegador, Temp, imagens de emulador, instaladores antigos) | 10 |
| Recusados por proteção (Windows, programas instalados, componentes, SDKs, jogos de launcher) | 29 |
| Recusados porque não cabem na Lixeira de C: (o Windows apagaria de vez) | 5 |

**Achados:**
- A detecção de gerenciador de mods reconhecia uma pasta de teste dentro de `AppData\Local\Temp` e travava a
  pasta Temp inteira como "mods". Corrigido: estruturas dentro de `Temp` e da Lixeira não contam.
- Dois arquivos de jogos de um launcher que o app ainda não conhece (pasta `Epic Games\<jogo>` fora da Epic)
  passariam, porque só uma subpasta é reconhecida como jogo. Pelo desenho, desconhecido é "revisar" e a decisão
  é do usuário; reconhecer esse launcher fica como melhoria.

**Depois do launcher novo da Epic** (mesma medição): os jogos da Epic passaram a ser recusados como "jogo do Epic
Games". Apareceu também uma recusa do validador de caminho que está certa: o teste roda dentro de um processo
empacotado (MSIX), e o Windows redireciona um arquivo de `AppData\Local` para a pasta virtual do pacote; o
validador viu que "o Windows abriu outro lugar" e recusou. É o tipo de desvio que ele existe para pegar.
