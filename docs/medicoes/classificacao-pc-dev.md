# Classificação — PC de desenvolvimento

Medições da Fase 3 nesta máquina (Windows 11, perfil em pt-BR). Só contagens; nenhum nome de
programa ou de pasta pessoal é registrado aqui.

## Etapa 2 — programas (12/12/2026)
`cargo test --release -p ida-core --test programas -- --ignored --nocapture`

| Fonte | Resultado |
|---|---|
| Leitura do Registro (3 visões + repositório MSIX) | 44–47 ms |
| Entradas de desinstalação com nome | 184 (115 marcadas como componente do sistema) |
| Pasta declarada (`InstallLocation`) | 48 |
| Pasta deduzida (ícone ou desinstalador) | 11 |
| Recusadas por serem amplas demais (raiz, Windows, perfil...) | 7 |
| Sem pasta | 125 (quase todas componentes e pacotes MSI) |
| Pacotes MSIX do usuário | 130 (50 em `Windows\SystemApps`, já protegidos) |

Pastas de primeiro nível de Arquivos de Programas (fora as do Windows, cobertas pelas proteções embutidas):

| Pasta | Do Windows | Com dono | Sem dono |
|---|---|---|---|
| `Program Files` | 15 (0,4 GB) | 20 (4,9 GB) | 1 (0,0 GB) |
| `Program Files (x86)` | 11 (0,2 GB) | 10 (8,1 GB) | 2 (0,1 GB) |

O que levou a cobertura de 13 + 4 para 20 + 10 pastas com dono:
- pasta com o nome do programa ou da editora (`nodejs` ↔ "Node.js", "NVIDIA Corporation");
- pasta do fabricante que contém programas declarados mais abaixo (instalador da NVIDIA em
  `Installer2\...`, navegador em `...\Application`);
- pastas conhecidas de runtimes e SDKs (`dotnet`, `Microsoft.NET`, `Windows Kits`, `MSBuild`), provisórias
  até o pacote de regras (etapa 6).

As que sobram sem dono são pastas temporárias ou de atualizadores sem entrada de desinstalação: ficam
como Desconhecido, como manda o ADR 0013.

## Etapa 3 — jogos de launchers (12/12/2026)
`cargo test --release -p ida-core --test programas jogos -- --ignored --nocapture`

| Launcher | Resultado |
|---|---|
| Steam (fora do caminho padrão, achado pelo Registro; 2 bibliotecas) | **13 de 13** apps registrados pelo Steam identificados (100%) |
| Epic Games, GOG, Xbox | não instalados nesta máquina; cobertos por dados sintéticos nos testes |
| Leitura de todos os launchers | 151 ms, 0 manifestos ilegíveis |

Achado para a Fase 4: uma das bibliotecas do Steam tem 3 pastas em `steamapps\common` sem manifesto
(provavelmente sobras de jogos desinstalados).

## Etapa 4 — launchers de confiança média e secundários (12/12/2026)
| Launcher | Resultado |
|---|---|
| Riot Client (metadados em `ProgramData\Riot Games\Metadata`) | **3 de 3** jogos (os mesmos das entradas de desinstalação), pasta do jogo acima da pasta da versão (`live`) |
| Battle.net | 1 entrada da Blizzard, sem pasta declarada: nada a ligar |
| EA app, Ubisoft Connect, Amazon Games, itch.io | não instalados; cobertos por dados sintéticos |
| Leitura de todos os launchers | 70–195 ms, 0 problemas |

Jogos com entrada de desinstalação (Steam, Riot) aparecem como **jogo**, não como programa: a entrada que
fica dentro da pasta do jogo é descartada.

## Etapa 5 — jogos sem launcher (12/12/2026)
Precisão medida **separada** da dos launchers (ADR 0006). Todas as fontes desta etapa têm confiança média.

**Assinaturas de motor** (`cargo test --release -p ida-core --test programas motores -- --ignored --nocapture`,
pastas em `IDA_PASTAS`):

| Pastas | Itens | Resultado |
|---|---|---|
| Jogos dos launchers (2 bibliotecas do Steam, Riot, 1 jogo avulso) | 30 mil | 8 de 8 jogos em motores suportados reconhecidos; os de motor próprio (6) ficam com o launcher, como esperado |
| Arquivos de Programas (64 e 32 bits) | 68 mil | **0 falsos positivos** |
| Código, projetos, downloads e AppData\Local | 400 mil | **0 falsos positivos**; 1 jogo Ren'Py em Downloads, corretamente reconhecido |
| Pastas de sobras (vazias ou só com saves) | — | não viram jogo (correto) |

No índice sintético de 1,97 milhão de entradas, a busca por assinaturas leva 0,22 s (uma vez por análise).

**Game Bar** (`GameConfigStore`): 116 entradas, 16 com executável, todas jogos (16 de 16). Com a regra "o
executável ainda existe", 12 continuam (as sobras de jogos desinstalados saem). Fora dos launchers, trouxe 4
jogos que nenhum launcher declara. A pasta do jogo sai do executável subindo `Win64`/`Binaries`/`bin`/`Game` e
indo à raiz do Unreal quando há `Engine` ao lado.

**Saves:** 4 pastas ligadas, todas corretas (uma em Documentos redirecionado ao OneDrive, duas no padrão do
Unity em `LocalLow`, uma no padrão do Unreal em `AppData\Local\<projeto>`). Em Saved Games e My Games não ficou
nada sem ligar. Regra estrita (nome igual depois de normalizado): melhor não ligar do que ligar errado.

**Confirmação do usuário:** "é um jogo" / "não é um jogo" (tecla J), guardada nas anotações e reaplicada nas
próximas análises; "não é" retira as alegações de jogo e mantém o resto (ex.: continua Programa).

## Mods dos jogos (13/12/2026, pedido do usuário)
`IDA_PASTA_MODS=<pasta> cargo test --release -p ida-core --test programas mods -- --ignored --nocapture`

| Onde | Resultado |
|---|---|
| Pastas conhecidas dos jogos instalados (catálogo provisório) | 7 pastas de 3 jogos: 5 dentro da pasta do jogo, 1 de mods em `AppData\Local` e 1 extensor de script |
| Gerenciador de mods em outra unidade (estrutura `games\<id da Nexus>\<id>.db`) | 2 pastas em D:, de dois jogos (29 GB e 0,2 GB) |

Na análise de D:, essas pastas aparecem como "Mods de <jogo>". Na tela Jogos, os mods de outra unidade são
medidos na análise salva daquela unidade (sem reler o disco), com a data da análise.

## Etapa 6, parte 1 — pacote de regras embutido (13/12/2026)
`cargo test --release -p ida-core --test programas regras -- --ignored --nocapture`

Unidade do Windows (749 mil itens), regras aplicadas em 18 ms:

| Grupo | Pastas | Espaço |
|---|---|---|
| Grande, mas esperado do Windows (WinSxS, DriverStore, Installer, SoftwareDistribution, Temp) | 5 | 22,9 GB |
| Caches do usuário (shaders da NVIDIA e do Direct3D, Temp, npm, pip, Gradle, navegadores, cargo) | 11 | 16,5 GB |
| Desenvolvimento (SDK e emuladores do Android, rustup) | 3 | 5,5 GB |
| Runtimes e SDKs (.NET, Windows Kits, MSBuild...) e Package Cache | 10 | 2,9 GB |

Achado de qualidade na revisão: a regra de `node_modules` marcava 26 pastas de **programas instalados** (VS Code,
npm global, extensões) como "dependências de projeto, recriável". O formato ganhou `fora_de` (a regra não vale
abaixo de `AppData`, `Program Files`, `resources`, `.vscode`...); depois disso, 0 pastas de programas e os 3
casos reais deste repositório (`target` de 7 GB, `fuzz\target` e `app\node_modules`) reconhecidos.

## Etapa 7 — espaço por categoria (13/12/2026)
`cargo test --release -p ida-core --test programas categorias -- --ignored --nocapture`

Unidade do Windows (749 mil itens): classificação completa em 0,17 s, categoria de cada item em 14 ms (filtro da
busca), espaço por categoria em 0,1 ms (só percorre as âncoras); a soma das categorias bate com o total da
unidade.

| Categoria | Parte do espaço usado | Blocos |
|---|---|---|
| Jogo | 83,2% | 35 |
| Sistema | 7,4% | 36 |
| Seus arquivos | 3,8% | 1 |
| Programa | 2,4% | 38 |
| Cache e temporários | 2,0% | 21 |
| Desenvolvimento | 0,9% | 9 |
| Componente compartilhado | 0,1% | 8 |
| **Sem identificação** | **0,2%** | — |

No índice sintético de 1,97 milhão de entradas, a categoria de todos os itens leva 24 ms.

## Epic: launcher novo (13/12/2026)
`cargo test --release -p ida-core --test programas jogos_desta -- --ignored --nocapture`

O launcher novo da Epic (`com.epicgames.eglv2`) não grava os manifestos clássicos em `ProgramData`; a lista das
instalações fica em `%LOCALAPPDATA%\com.epicgames.eglv2\installations.jsonl` (um registro por linha, a última
linha de cada instalação vale) e o título no cache do catálogo. Antes: 1 de 3 jogos da Epic reconhecido (por
outro caminho, sem o launcher). Depois: **3 de 3**, confiança alta (as três pastas têm `.egstore`). O
`installSize` dos resumos do launcher inclui componentes opcionais (166 GB declarados para 33 GB instalados) e
não é usado como tamanho declarado.
