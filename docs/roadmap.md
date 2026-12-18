# Roadmap

Regra principal: qualidade antes da quantidade, segurança antes da conveniência, precisão antes de automação.
Cada fase termina com testes passando e revisão do responsável pelo produto.
**A primeira escrita no disco do usuário só acontece na Fase 5.**

Todos os recursos extras aprovados estão distribuídos abaixo (marcados com ★).

## F0 — Fundação e provas técnicas  ← em andamento
- [x] ADRs 0001–0009 com as decisões tomadas
- [x] Índice compacto (`ida-index`) com hard links, órfãos e ciclos
- [x] Interpretador de registros da MFT e runlists (`ida-ntfs`), sem `unsafe`, com testes de mutação
- [x] Backends `portable`, `win-api` e `mft` (`ida-scan`)
- [x] Ferramenta de medição `ida-bench`
- [x] Política "somente leitura por construção" (`ida-policy`) no `cargo test` e no CI
- [x] Script do corpus de testes em disco virtual (`scripts/corpus`)
- [x] Tokens de design v0
- [x] Testes dos backends Windows e medições automáticas no CI (runner Windows, corpus NTFS/exFAT/ReFS)
- [x] **Medições em hardware real**: NVMe (C:) e HD SATA (D:), com os três backends, em `docs/medicoes/pc-dev.md`. Com a MFT, os totais batem com o volume (0,008% em C:). SATA SSD e exFAT não existem nesta máquina (o corpus do CI cobre exFAT)
- [x] Corpus conferido automaticamente contra o `expected.json` (`tests/corpus.rs`); diferenças entre backends no NTFS em `docs/medicoes/corpus.md` (disco virtual como administrador: NTFS, exFAT e ReFS com 0 divergências no CI)
- [x] Fuzzing contínuo com `cargo fuzz` (7 alvos na Fase 0, 9 desde a Fase 3 com `vdf` e `launchers`: registro, registro mutado, runlist, layout da MFT, snapshot, protocolo do auxiliar, USN; toda semana no CI). Primeira rodada achou um estouro de soma no interpretador de registros, corrigido com testes de regressão; depois, 7 alvos limpos (ex.: 41 milhões de entradas em 3 min no `registro`)

**Concluída quando:** números medidos em hardware real registrados em `docs/medicoes/` e decisões aprovadas.

## F1 — Motor de varredura  ← iniciada
- [x] Correções das pendências do ADR 0007: nomes direto no buffer, IDs de 128 bits no ReFS, nomes exatos (UTF-16 inválido), MFT fragmentada, ≤ 100 bytes por entrada (94,8 em C:) e pico de construção menor. Validado em discos virtuais no CI (16/12/2026): ReFS (corpus e executor) e MFT em 858 pedaços
- `ida-broker` só leitura: MFT e USN Journal com elevação sob demanda (ADR 0002, 0004). Feito: ADR 0011, protocolo validado (fuzzing), pipe com DACL do usuário e instância única, segredo de sessão, conferência de PID dos dois lados, pedido `LerMft` de ponta a ponta. Elevação por UAC só depois de conferir as ACLs do executável e das pastas acima (ADR 0004); `ida-bench --via-auxiliar`. Pedido `LerUsn` de ponta a ponta. Falta: assinatura do executável (Fase 7)
- ★ Atualização incremental pelo USN Journal. Feito: interpretador de registros V2/V3 (`ida_ntfs::usn`, fuzzing), posição do diário sem administrador guardada em cada snapshot, leitura das alterações desde uma posição (`ida_scan::usn::read_changes`, administrador) com recusa se o diário foi recriado ou truncado. Pedido `LerUsn` pelo `ida-broker`. Reusar ou reler: `ida_scan::freshness` diz se o snapshot segue igual ao volume, quanto mudou ou se o diário não cobre mais o intervalo (`ida-bench --reusar`). Medido: em C: o diário avança ~600 registros/min mesmo ocioso, e D: não tem diário, então reusar como está é raro; remendar o índice com as alterações fica proposto para depois
- [x] ★ Espaço não contabilizado: diferença entre o volume e a soma, explicada (`ida_scan::space`, no `ida-bench`). Sem administrador: MFT, `$Bitmap`, USN Journal e reserva do NTFS medidos; o resto atribuído a pastas negadas, cópias de sombra e ADS. Em C:, 0,87 GB medidos e 26,4 GB não medidos (exigem a MFT)
- Snapshots persistidos (`ida-store`, só na pasta de dados), progresso, cancelamento. Feito: ADR 0010 e a porta de escrita (`DataDir`: validação de caminhos, recusa de junções, gravação atômica, escrita só em `src/guarded.rs` verificada pelo `ida-policy`). Formato do snapshot (`Index::encode`/`decode`, `ida_store::snapshot`): só o essencial de cada nó, totais recalculados na leitura, validação completa e alvo de fuzzing; C: = 44 MB (63 B/entrada), gravado em 0,6 s e lido em 0,14 s. Falta: progresso e cancelamento expostos à interface
- Paralelismo adaptado a HDD × SSD; I/O em prioridade baixa. Feito: detecção de SSD/HD sem administrador (`ida_scan::storage`) e E/S em segundo plano opcional (+6% de tempo no SSD ocioso). Falta: threads para HD medidas com o cache frio

**Concluída quando:** totais batem com o volume com diferença explicada; ≤ 100 bytes por entrada; zero escritas fora da pasta de dados (auditado); corpus inteiro passando.

## F2 — Interface: Painel e Explorador  ← desenvolvimento concluído; falta a validação do usuário
- Feito: ADR 0012 e o núcleo da interface (`crates/ida-core`): unidades, sessão de análise com progresso e cancelamento, páginas de filhos ordenadas (até 1 000 por pedido, ordem guardada entre páginas), trilha e treemap squarified calculado no núcleo (até 400 retângulos, o resto agrupado)
- Feito: app Tauri 2 + Svelte 5 com a identidade Nébula: menu lateral, unidades, análise com progresso, Painel (destaque com anel, "Para onde foi o espaço", cartões com nomes compreensíveis, maiores arquivos, uso ao longo do tempo a partir do histórico de cada unidade em `historico/<unidade>.csv` na pasta de dados)
- Feito: Explorador com lista virtualizada (só as linhas visíveis existem; testado com 120 mil itens numa pasta), treemap com o item selecionado em destaque, detalhes do item, trilha, busca na pasta atual (texto, tipo, tamanho mínimo; os 500 maiores)
- Feito: árvore virtualizada (`crates/ida-core/src/tree.rs`): pastas abertas no lugar, linhas calculadas no núcleo; `role=tree` com `aria-level`, `aria-expanded`, posição entre irmãos e `aria-activedescendant`; teclado no padrão de árvore (↑ ↓ PageUp/PageDown Home/End, → abre ou vai ao filho, ← fecha ou vai ao pai, Enter ou duplo clique entra na pasta, Backspace volta com o item de origem selecionado, Ctrl+F ou / busca, Esc limpa); a busca mostra uma lista (`role=listbox`)
- Feito: tela inicial com todas as unidades (pilha do armazenamento total e um cartão por unidade)
- Feito (retorno do usuário, 12/12/2026): análise com porcentagem e tempo estimado; comandos fora da thread da janela; reabrir na hora a última análise salva de cada unidade (snapshot gravado ao fim de cada análise, 2 por unidade), com aviso de que pode estar desatualizada; o HD lê ~6 mil itens/s com o cache frio sem administrador (a MFT lê o mesmo disco ~10 vezes mais rápido)
- Medido (`crates/ida-core/tests/fluidez.rs`, release, 1,97 milhão de entradas): página no meio de uma pasta de 150 mil itens 0,1 ms; abrir essa pasta 22 ms; treemap 5 ms; busca no índice inteiro 42 ms; abrir na árvore a pasta de 150 mil 20 ms
- Feito: ★ exclusões e anotações: "ignorar este item" e nota pessoal (teclas I e N ou botões nos detalhes), guardadas pelo caminho em `anotacoes/<unidade>.tsv` na pasta de dados e reaplicadas nas próximas análises; itens ignorados saem de "Maiores arquivos" e aparecem esmaecidos
- Feito: análise rápida (MFT) na interface: direto quando o app está como administrador, pelo `ida-broker` com UAC quando o executável está numa pasta protegida; fora disso, o interruptor fica desabilitado com o motivo
- Falta: confirmar a análise rápida como administrador e pelo broker numa pasta protegida; teste com leitor de tela real (Narrador/NVDA); a estrutura foi auditada em 16/12/2026 (nomes, papéis, títulos, anúncios, contraste e alto contraste)

**Concluída quando:** fluido com 2 milhões de entradas; navegação completa por teclado; árvore acessível a leitor de tela.

## F3 — Identificação e classificação  ← 7 etapas feitas; falta a validação do usuário no app real
- Plano: [`docs/plano-f3.md`](plano-f3.md) (7 etapas) e [ADR 0013](adr/0013-identificacao-e-classificacao.md) (aceito)
- Feito (E1): `ida-classify` (categorias, rótulos de segurança, precedência, herança, proteções embutidas, teste de propriedade "nada dentro de um protegido sai sem proteção"), `ida-identify` (fontes só de leitura: arquivos e Registro com `KEY_READ`, e fontes em memória para testes), `ida-policy` recusando direitos de escrita no Registro; na interface, rótulos "protegido"/"não modificar", categoria e segurança nos detalhes e o painel "Por que essa classificação?" (tecla P)
- Feito (E2): programas pelas entradas de desinstalação (HKLM 64/32 bits e HKCU) e pacotes MSIX; pasta declarada, deduzida do ícone ou do desinstalador, ligada pelo nome do programa ou da editora, ou pasta do fabricante; pastas amplas recusadas; nesta máquina, 30 de 33 pastas de Arquivos de Programas com dono (`docs/medicoes/classificacao-pc-dev.md`)
- Feito (E3): Steam (bibliotecas pelo Registro e `libraryfolders.vdf`, manifestos ACF, Oficina e caches de shaders), Epic (manifestos JSON), GOG (Registro) e Xbox (`.GamingRoot` e pacotes MSIX); intérpretes com fuzzing; tela Jogos; nesta máquina, 13 de 13 apps do Steam identificados
- Feito (E4): Riot (metadados; 3 de 3 nesta máquina), Ubisoft e EA (Registro), Battle.net e Amazon (entradas de desinstalação), itch.io (pasta de apps), com a confiança de cada fonte; Playnite adiado (banco LiteDB binário)
- Feito (E5): jogos sem launcher por assinatura de motor (0 falsos positivos em 470 mil itens desta máquina), Game Bar validado (16 de 16), instaladores offline da GOG, confirmação "é / não é um jogo" (tecla J) e saves ligados com regra estrita (4 de 4 corretos)
- Feito (pedido do usuário): mods dos jogos dentro da pasta do jogo, em AppData e em gerenciadores de mods em qualquer unidade (Vortex, Mod Organizer 2 e gerenciadores com pastas por jogo da Nexus); nesta máquina, 7 pastas conhecidas e 29 GB de mods em outra unidade
- Feito (E6, parte 1): `crates/ida-rules` — pacote de regras TOML validado na leitura (recusa "pode ser movido"), embutido no executável, com "grande, mas esperado" do Windows, runtimes e SDKs, módulo de desenvolvimento (`node_modules`, `target`, `.venv`, caches de npm/pip/NuGet/Gradle/Maven/cargo, Docker/WSL, Android) e caches do usuário; fuzzing do formato. Feito (E6, parte 2): assinatura Ed25519 (conferida no download e a cada carregamento), atualização pelas Releases do GitHub com WinHTTP (só `GET`, sem cookies, uma vez por dia, desligável), 3 versões guardadas com escolha da versão em uso, ferramenta `ida-regras` de publicação
- Feito (E7): cores por categoria no mapa (paleta validada para daltonismo, legenda que isola uma categoria, texturas opcionais e hachura fixa em Componente), filtro por categoria na busca, Painel com o espaço por categoria e observações só com dados medidos (jogos parados há mais de 3 meses segundo o launcher, maior cache, maior pasta de desenvolvimento, Lixeira, espaço sem identificação) e tela Aplicativos; nesta máquina, 0,2% de C: fica sem identificação
- Provedores: Steam, Epic, GOG, Xbox/Store (alta); EA app, Ubisoft Connect, Battle.net (média)
- ★ Jogos sem launcher (ADR 0006): launchers secundários, Game Bar, motores, catálogo local, confirmação do usuário, saves
- Programas: desinstalação, MSI, MSIX, portáteis, componentes compartilhados
- Motor de regras assinadas e atualização online (ADR 0005)
- ★ Painel "Por que essa classificação?"
- ★ "Grande, mas esperado" (Windows\Installer, Package Cache, WinSxS)
- ★ Módulo de desenvolvimento (node_modules, caches npm/pip/NuGet/Gradle, Docker/WSL vhdx, emuladores)
- Telas Jogos e Aplicativos

**Concluída quando:** ≥ 95% dos jogos de launchers suportados identificados na matriz de teste; nenhum item protegido classificado como seguro; desconhecidos aparecem como desconhecidos.

## F4 — Diagnóstico  ← 5 etapas feitas; falta revisar falsos positivos com o usuário no app real
- Plano: [`docs/plano-f4.md`](plano-f4.md) (5 etapas) e [ADR 0014](adr/0014-diagnostico.md) (aceito: SHA-256 do Windows nos duplicados, relatório por download)
- Feito (E1): "o que mudou desde a última análise" pelo caminho, só nas pastas que mudaram, sem confundir hard links (WinSxS × System32) com mudança; em C:, 69 ms
- Feito (E2): alertas com referência (jogo maior que o declarado pelo launcher, pasta acima da faixa típica da regra, crescimento rápido contra o ritmo da unidade, dados de programas sem dono, arquivos grandes sem alteração há 2 anos) e tela Diagnóstico; nesta máquina, 1 alerta, verdadeiro
- Feito (E3–E5): duplicados por tamanho, começo e fim e arquivo inteiro (SHA-256 do Windows, sem baixar da nuvem, E/S em segundo plano, cancelável); relatório HTML e CSV por download da janela; tela Diagnóstico com alertas, duplicados e relatório
- Anomalias com referência (manifesto × medido, histórico, faixa típica, órfãos, idade)
- ★ Comparação de snapshots ("o que cresceu")
- Duplicados (tamanho → hash parcial → BLAKE3), sem tocar arquivos de nuvem
- ★ Relatório local exportável (HTML/CSV)

**Concluída quando:** todo alerta traz explicação numérica e referência; falsos positivos revisados em máquinas reais.

## F5 — Operações seguras (primeira escrita)  ← iniciada; ADR 0015 aceito
- Plano: [`docs/plano-f5.md`](plano-f5.md) e [ADR 0015](adr/0015-operacoes-seguras.md) (aceito)
- Feito (E1, só leitura): plano de operações em simulação com 7 dos 8 validadores, tela "Plano (simulação)"; teste de ataque com junção real
- Feito (E2): `ida-exec` move itens aprovados para a Lixeira, conferindo tudo de novo (pastas do caminho travadas, mesmo arquivo, fora da nuvem, sem uso, Lixeira que comporta); execução desligada por padrão, com confirmação e histórico
- Feito (E3, em parte): esvaziar a Lixeira e limpeza do repositório de componentes pelo DISM (só com o programa como administrador); a Limpeza de Disco do Windows fica para depois
- Feito (E4, em parte): ataques reais no CI, fuzzing do executor, política para processos e para esvaziar a Lixeira. Revisão interna feita ([revisao-seguranca.md](revisao-seguranca.md)); falta a independente
- `ida-exec` e `ida-broker` com escrita; planejador; 8 validadores
- ★ Plano de operações revisável (simulação) antes de qualquer ação
- Lixeira, handlers oficiais de limpeza, DISM
- Histórico e logs

**Concluída quando:** suíte de ataques (junção, troca de item, arquivo em uso, nuvem) 100%; fuzzing; revisão de segurança independente; modo análise continua padrão.

## F6 — Transferências assistidas  ← iniciada; ADR 0016 aceito
- Plano: [`docs/plano-f6.md`](plano-f6.md) e [ADR 0016](adr/0016-transferencias.md) (aceito)
- Feito (E1, só leitura): planejador de destinos (onde cada jogo cabe, com folga, NTFS e unidade fixa) e o caminho oficial de cada launcher
- Feito (E3): cópia verificada para jogos sem launcher e de launchers que localizam pasta (SHA-256 de cada arquivo, desfaz o que criou se falhar, origem para a Lixeira só depois de conferida; origem alterada durante a cópia desfaz tudo)
- Feito (E2): guia das pastas do Windows (Documentos, Downloads, Vídeos...) com o local real, o tamanho e onde caberiam
- Fluxos oficiais (Steam, Xbox/Store, pastas conhecidas), guias de reinstalação
- Cópia verificada só para jogos e apps portáteis

## F7 — Distribuição  ← em andamento: falta o que depende do repositório público (assinatura, Releases, beta)
- Plano: [`docs/plano-f7.md`](plano-f7.md) e [ADR 0017](adr/0017-distribuicao.md) (aprovado em parte)
- Instalador NSIS com ACLs da ADR 0004, assinatura de código, atualização assinada
- Publicação de regras assinadas; documentação; beta fechado
