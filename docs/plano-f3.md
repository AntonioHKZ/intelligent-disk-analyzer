# Plano da Fase 3 — Identificação e classificação

Decisões de arquitetura no [ADR 0013](adr/0013-identificacao-e-classificacao.md) (aceito em 12/12/2026). Regra da fase:
**desconhecido é melhor que errado**. Nada aqui altera o disco; os rótulos de segurança só orientam
(as operações são da Fase 5).

**Concluída quando** (do roadmap): ≥ 95% dos jogos de launchers suportados identificados na matriz de teste;
nenhum item protegido classificado como seguro; desconhecidos aparecem como desconhecidos.

## Etapas
Cada etapa termina com testes no CI, medição na matriz e uma versão utilizável do app.

### E1 — Modelo e proteções (base de tudo)  ✅ feita em 12/12/2026
- Crates `ida-classify` (modelo, precedência, herança) e `ida-identify` (interface `Fontes`, sem provedores ainda).
- Proteções embutidas: Windows, raízes de Arquivos de Programas, `ProgramData\Microsoft`, lixeira, pontos de
  restauração, paginação e hibernação, pastas de outros usuários, metadados do NTFS.
- `ida-policy`: recusa de escrita no Registro.
- Teste de propriedade "nenhum protegido como seguro".
- Interface: categoria e segurança em cada linha; painel **"Por que essa classificação?"** nos detalhes.
- **Pronto quando:** C: inteiro classificado em < 2 s, com tudo fora das proteções como Desconhecido.
- **Resultado:** alegações esparsas com herança do ancestral mais próximo; classificar 1,97 milhão de entradas
  leva 0,1 ms e o veredito de todos os itens 0,2 s (`crates/ida-core/tests/fluidez.rs`). Teste de propriedade
  com 300 árvores aleatórias. Fontes reais (`ida_identify::System`) testadas no Registro desta máquina.

### E2 — Programas (Registro e MSIX)  ✅ feita em 12/12/2026
- Entradas de desinstalação: `HKLM` (64 e 32 bits) e `HKCU`, com `InstallLocation`, editora, tamanho
  estimado e desinstalador; MSI (código do produto).
- Pacotes MSIX pelo repositório de pacotes no Registro (pasta do pacote, nome, editora), sem abrir
  `WindowsApps`.
- Componentes compartilhados (redistribuíveis, runtimes) como Componente compartilhado / Não recomendado modificar.
- Programas portáteis: só por regra ou confirmação do usuário.
- **Pronto quando:** cada entrada de desinstalação com pasta existente vira um Programa com dono; medido
  quantas não têm pasta (comum) e quantas pastas de Arquivos de Programas ficam sem dono.
- **Resultado:** [`docs/medicoes/classificacao-pc-dev.md`](medicoes/classificacao-pc-dev.md): 30 de 33
  pastas de Arquivos de Programas (fora as do Windows) com dono, 13 GB contra 0,1 GB sem dono. Pasta
  declarada vale confiança alta; deduzida, ligada pelo nome ou do fabricante, confiança média.

### E3 — Launchers de confiança alta  ✅ feita em 12/12/2026
| Provedor | Onde está a verdade | Formato |
|---|---|---|
| Steam | Registro (`SteamPath`) → `steamapps\libraryfolders.vdf` → `appmanifest_*.acf` em cada biblioteca | VDF/ACF (texto chave-valor) |
| Epic | `ProgramData\Epic\EpicGamesLauncher\Data\Manifests\*.item` | JSON |
| GOG | Registro `GOG.com\Games\<id>` (caminho, nome) | Registro |
| Xbox / Microsoft Store | pacotes MSIX de jogos e `<unidade>:\.GamingRoot` (pasta `XboxGames`) | binário pequeno + Registro |
- Intérpretes de VDF/ACF e `.GamingRoot` com limites e alvos de fuzzing.
- Tela **Jogos**: cada jogo com launcher, tamanho, onde está, saves ligados (quando já houver).
- **Pronto quando:** 100% dos jogos dos manifestos de teste e da matriz identificados, com tamanho batendo
  com o índice (diferença explicada).
- **Resultado:** Steam 13 de 13 nesta máquina; Epic, GOG e Xbox com dados sintéticos (manifesto quebrado,
  `installdir` tentando sair da biblioteca, instalação incompleta, DLC). Intérpretes de VDF e `.GamingRoot`
  com alvos de fuzzing (`vdf`, `launchers`). Mods (Oficina) e caches de shaders ligados ao jogo. Tela **Jogos**
  com tamanho medido na unidade analisada ou o informado pelo launcher. Saves ficam para a etapa 5.

### E4 — Launchers de confiança média e secundários  ✅ feita em 12/12/2026 (Playnite adiado)
EA app, Ubisoft Connect (Registro `Ubisoft\Launcher\Installs`), Battle.net, Riot Client (`ProgramData\Riot Games\Metadata`),
Amazon Games, itch.io, Playnite (biblioteca do usuário, só leitura).
- **Resultado:** Riot pelos metadados (confiança alta; 3 de 3 nesta máquina), Ubisoft e EA pelo Registro,
  Battle.net (editora Blizzard) e Amazon (desinstalador "Amazon Game Remover") pelas entradas de desinstalação,
  itch.io pela pasta padrão de apps; todos com confiança média, exceto a Riot. Entrada de desinstalação dentro da
  pasta de um jogo não vira programa.
- **Adiado: Playnite.** A biblioteca é um banco LiteDB binário (`library\games.db`); ler exige um intérprete
  próprio (com fuzzing) ou uma dependência nova. Como o Playnite só agrega jogos que os outros provedores já
  veem, fica para depois da etapa 5, se a matriz mostrar jogos que só ele conhece.

### E5 — Jogos sem launcher (ADR 0006)  ✅ feita em 12/12/2026
Assinaturas de motor (Unity, Unreal, Godot, Source, GameMaker, RPG Maker, Ren'Py), Game Bar
(`GameConfigStore`, validar a utilidade), instaladores conhecidos, catálogo local, confirmação do usuário
("é um jogo" / "não é"), saves em Saved Games, `Documentos\My Games` e AppData por nome e editora.
Precisão medida **separada** da dos launchers.
- **Resultado:** assinaturas de motor sobre o índice (Unity, Unreal, Godot, GameMaker, Source, RPG Maker, Ren'Py),
  com 0 falsos positivos em 470 mil itens de programas, código e downloads; Game Bar validado (16 de 16 eram
  jogos; só vale com o executável existente); instaladores offline da GOG; confirmação do usuário (tecla J);
  saves em Saved Games, My Games (com redirecionamento), `LocalLow` (Unity) e `AppData\Local\<projeto>`
  (Unreal), 4 de 4 corretos. Jogo heurístico fica em "Revisar"; com desinstalador próprio, "Não recomendado
  modificar". Ficam para a etapa 6 (pacote de regras): catálogo local de executáveis e editoras.

### E6 — Pacote de regras ✅ (13/12/2026: formato, intérprete, pacote embutido; assinatura Ed25519 e atualização pelas Releases)
- Formato TOML (ADR 0005), assinatura Ed25519, pacote embutido no binário; atualização pela internet a partir
  das Releases do GitHub do repositório (manifesto público + pacote assinado).
- **Resultado (parte 2):** assinatura Ed25519 conferida antes da leitura, no download e a cada carregamento;
  manifesto que só aponta para `regras-<versão>.toml` ao lado dele; versão só cresce; 3 versões guardadas,
  com escolha da versão em uso (reverter) e busca automática que pode ser desligada. Download por WinHTTP
  (sem dependência nova), só `GET`, sem cookies. Publicação em `docs/publicar-regras.md`. O canal só funciona
  quando o repositório (ou um espelho público) estiver aberto: hoje responde 404.
- ★ **"Grande, mas esperado"**: `WinSxS`, `Windows\Installer`, `Package Cache`, `DriverStore`, paginação e
  hibernação, com explicação e faixa típica de tamanho.
- ★ **Módulo de desenvolvimento**: `node_modules`, `target` (Rust), `.gradle`, caches de npm, pip, NuGet, Maven,
  discos de Docker/WSL (`.vhdx`), imagens de emuladores Android. Categoria Desenvolvimento, marcados como
  "recriável" (sem ação nesta fase).

### E7 — Interface ✅ (13/12/2026)
- Cores do treemap por categoria (com legenda e textura para quem não distingue cores), telas **Jogos** e
  **Aplicativos**, filtros por categoria na busca, recomendações informativas no Painel ("seus jogos ocupam
  X; o maior não é aberto há N meses" — só quando houver dado confiável).
- **Resultado:** `Classification::categories` (categoria de cada item numa passada) e `breakdown` (espaço por
  categoria pelas âncoras, com blocos que não se repetem uns dentro dos outros). Paleta: as 6 primeiras cores
  de uma paleta categórica validada (luminosidade, croma, daltonismo nos vizinhos da barra, contraste), sem o
  violeta da marca (ADR 0009); Componente usa a cor de Programa com hachura cruzada. Num mosaico nem todo par
  de cores se separa com daltonismo, então o mapa tem legenda que isola uma categoria, a categoria na dica e
  texturas opcionais escolhidas para os pares que se confundem (ligadas sozinhas no alto contraste do Windows).
  Observações do Painel só com fatos medidos e sem sugerir ação (a fase é só leitura).

## Testes
- **Sintéticos (CI):** para cada provedor, manifestos e Registro em memória, incluindo casos ruins
  (arquivo truncado, caminho para fora da biblioteca, junção, caminho relativo, nomes com Unicode).
- **Fuzzing:** VDF/ACF, `.GamingRoot`, YAML da Riot, pacote de regras.
- **Propriedade:** nenhum protegido como seguro; "Pode ser movido" só com evidência alta.
- **Matriz real:** precisão por provedor = jogos identificados ÷ jogos instalados (contagem manual do usuário),
  registrada em `docs/medicoes/classificacao-<computador>.md`.

### Matriz do PC de desenvolvimento
| Presente | Ausente (cobrir com dados sintéticos ou outra máquina) |
|---|---|
| Steam **fora do caminho padrão** (em D:), com biblioteca extra em C:; Epic | GOG, EA app, Ubisoft Connect, Battle.net, Xbox |
| Riot Client | Amazon Games, itch.io, Playnite |
| Pastas de jogos sem launcher em C: e D:; jogo com launcher próprio | |
| Ferramentas de desenvolvimento | |
| 216 entradas de desinstalação; 123 pacotes MSIX; `GameConfigStore` existe | |

## Decisões tomadas (12/12/2026)
1. ADR 0013 aprovado.
2. Dependências novas aprovadas: `serde_json`, `toml`, `ed25519-dalek`.
3. Matriz: Epic, GOG, Xbox e Battle.net entram na matriz desta máquina (instalados pelo usuário); até lá,
   esses provedores são testados com dados sintéticos.
4. Canal das regras: Releases do GitHub do repositório.
