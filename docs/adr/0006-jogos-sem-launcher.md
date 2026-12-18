# ADR 0006 — Jogos instalados sem launcher

**Estado:** aceito em 12/12/2026.

## Contexto
Os provedores principais são Steam, Epic, GOG, Xbox/Microsoft Store (confiança alta) e EA app,
Ubisoft Connect e Battle.net (confiança média). Mas muitos jogos são instalados por instaladores
próprios, cópias DRM-free, itch.io, emuladores ou simplesmente descompactados numa pasta.

## Decisão: identificação em camadas, cada uma com confiança declarada
| Camada | Evidência | Confiança |
|---|---|---|
| Launchers suportados | manifestos e APIs oficiais | Alta |
| Launchers secundários presentes no PC | Amazon Games, itch.io, Riot Client, Rockstar Games Launcher, Playnite (biblioteca do usuário) | Média ou alta, por provedor |
| Game Bar do Windows | registro `GameConfigStore` lista executáveis que o Windows reconheceu como jogo | Média (validar na Fase 3) |
| Instaladores conhecidos | entradas de desinstalação de instaladores GOG offline, editoras de jogos conhecidas | Média |
| Assinatura de motor | Unity (`UnityPlayer.dll` + `*_Data`), Unreal (`Engine\Binaries`, `Content\Paks\*.pak`), Godot (`.pck`), Source, GameMaker (`data.win`), RPG Maker, Ren'Py | Média |
| Catálogo local | nomes de executáveis conhecidos, distribuído nos pacotes de regras (sem consulta online) | Média ou baixa |
| Confirmação do usuário | "É um jogo" / "Não é um jogo", salvo localmente | Alta (vence as heurísticas) |

Também ligamos o jogo aos **saves** fora da pasta (Saved Games, Documentos\My Games, AppData) por
nome e editora, para mostrar o tamanho total e alertar antes de qualquer remoção.

## Classificação de segurança
- Jogo sem launcher **com** entrada de desinstalação: "Não recomendado modificar" para mover (reinstalar); remoção pelo desinstalador dele.
- Jogo sem launcher **sem** entrada de desinstalação (portátil): "Pode ser movido" por cópia verificada (Fase 6), desde que não haja saves dentro da pasta sem backup e nenhum processo em execução.
- Nunca "seguro para remover" automaticamente.

## Consequências
- O corpus da Fase 0 inclui pastas sintéticas com estrutura de Unity, Unreal e jogo sem launcher.
- A precisão dessas camadas é medida separadamente da dos launchers na Fase 3.
