# Medições — PC de desenvolvimento (11/12/2026)

Primeira medição da Fase 0 em hardware real, em duas sessões:
1. **Sem administrador**: só `win-api` em C: e D: (o `mft` responde `"este modo de leitura exige administrador"`).
2. **Como administrador**: `cargo test --all` com `IDA_MFT_TEST=1` e `--backend all` em C:. D: ainda não foi medida como administrador.

## Máquina
| Item | Valor |
|---|---|
| Processador | 12th Gen Intel Core i7-12700F (12 núcleos, 20 threads) |
| Memória | 31,8 GB |
| Sistema | Windows 11 Pro 10.0.26300 |
| Compilação | `ida-bench` release, commit `570409c`, rustc 1.100.1 (MSVC) |

## Unidades
| Unidade | Disco físico | Tipo (MediaType / BusType) | Sistema de arquivos | Cluster | Tamanho | Usado |
|---|---|---|---|---|---|---|
| C: | Kingston SNV3S1000G (NV3, 1 TB) | SSD / NVMe | NTFS | 4 KiB | 998,9 GB | 844,0 GB |
| D: | WDC WD20SPZX-75UA7T0 (2 TB, 2,5″) | HDD / SATA | NTFS | 4 KiB | 2000,4 GB | 436,2 GB |

A partição de recuperação sem letra (NTFS, 1 GB) não foi medida. Não há unidades exFAT, ReFS ou USB nesta máquina.

## Arquivos
- `pc-dev-C.jsonl`: 3 execuções de `--backend win-api --top 10 --json`, com o cache provavelmente quente (a unidade já estava em uso).
- `pc-dev-D.jsonl`: linha 1 com o cache frio (primeira leitura do HDD na sessão); linhas 2 e 3 com o cache quente.

A sessão como administrador foi registrada só em texto (saída legível do `ida-bench`, sem `--json`); seus números estão na seção
"C: como administrador".

## Resultados sem administrador (`win-api`)
| | C: (NVMe) | D: (HDD) frio | D: (HDD) quente |
|---|---|---|---|
| Tempo | 3,17–3,55 s | 42,18 s | 0,34 s |
| Entradas | 703 748 | 292 755 | 292 756 |
| Entradas/s | ~200 mil | ~6,9 mil | ~870 mil |
| Arquivos | 516 050 | 266 592 | 266 593 |
| Memória do índice | 72,4 MB | 27,6 MB | 27,6 MB |
| **Bytes por entrada** (meta F1 ≤ 100) | **102,8** ✗ | 94,4 ✓ | 94,4 ✓ |
| Pico do processo | 133–137 MB (~190 B/entrada) | 57,2 MB | 57–58 MB |
| Lógico | 817,54 GB | 418,59 GB | 418,59 GB |
| Alocado | 817,47 GB | 419,06 GB | 419,06 GB |
| Hard links extras (contados uma vez) | 68 194 | 6 | 6 |
| Reparse ignorados | 143 | 0 | 0 |
| Pastas com acesso negado | 179 | 11 | 11 |
| Órfãos / em ciclo / corrompidos / outros erros | 0 / 0 / 0 / 0 | 0 / 0 / 0 / 0 | 0 / 0 / 0 / 0 |
| Placeholders de nuvem | 0 | 0 | 0 |

## C: como administrador (`--backend all`)
Uma execução, nesta ordem: `mft`, `win-api`, `portable`. O pico de memória é do processo inteiro (o mesmo valor para os três),
então só vale para o maior deles.

| | `mft` | `win-api` | `portable` |
|---|---|---|---|
| Tempo | 0,58 s | 1,61 s | 5,61 s |
| Entradas/s | ~1,28 milhão | ~463 mil | ~133 mil |
| Entradas | 746 067 | 744 999 | 744 998 |
| Arquivos | 554 663 | 551 801 | 620 485 |
| Lógico | 842,69 GB | 825,91 GB | 844,64 GB |
| Alocado | **1842,20 GB** (843,26 sem `$BadClus`) | 825,91 GB | 844,64 GB |
| Hard links extras | 68 624 | 68 623 | 0 (não deduplica) |
| Reparse ignorados | 0 | 149 | 149 |
| Pastas com acesso negado | 0 | 22 | 22 |
| Placeholders de nuvem | **164 038** | 0 | 0 |
| Órfãos / em ciclo / corrompidos / outros erros | **7 881** / 0 / 0 / 0 | 0 / 0 / 0 / 0 | 0 / 0 / 0 / 1 |
| Memória do índice | 76,6 MB (102,6 B/entrada) | 76,5 MB (102,7 B/entrada) | 76,5 MB (102,7 B/entrada) |
| Pico do processo | 142,0 MB | (mesmo processo) | (mesmo processo) |

Maiores pastas na raiz (alocado):

| Pasta | `mft` | `win-api` | Diferença |
|---|---|---|---|
| `$BadClus` | 998,94 GB | — | defeito, ver abaixo |
| `SteamLibrary` | 416,46 | 416,46 | 0 |
| `Users` | 235,16 | 234,54 | +0,62 |
| `Riot Games` | 94,85 | 94,84 | +0,01 |
| `Windows` | 26,68 | 30,01 | **−3,33** |
| `System Volume Information` | 16,09 | (negada) | +16,09 |
| `Program Files` | 12,04 | 11,99 | +0,05 |
| `Program Files (x86)` | 8,38 | 8,29 | +0,09 |

### Defeitos encontrados no backend `mft`
1. **`$BadClus` conta o volume inteiro (998,94 GB) como alocado.** O fluxo `$BadClus:$Bad` tem tamanho lógico igual ao do volume, mas
   é um único trecho esparso, sem a flag de atributo esparso. `parse_record` (`crates/ida-ntfs/src/record.rs`) usa o tamanho alocado do
   cabeçalho (offset 40) e só troca pelo total comprimido quando a flag está marcada. O alocado de fluxos não residentes deveria vir da
   soma dos trechos com LCN do runlist (ou, no mínimo, ignorar trechos esparsos). Falta um teste com esse registro.
2. **164 038 "placeholders de nuvem" falsos.** `flags_from_attributes` trata `0x40000` como `RECALL_ON_OPEN`, mas no
   `$STANDARD_INFORMATION` gravado em disco esse bit é `FILE_ATTRIBUTE_EA` (o arquivo tem atributos estendidos: binários do sistema
   com `$KERNEL.PURGE.*`/`$CI.CATALOGHINT`, arquivos do WSL). A API do Windows filtra esse bit; a MFT não. Hipótese a confirmar
   com a presença do atributo `$EA_INFORMATION` (0xD0) nesses registros.
3. **7 881 órfãos.** Hipótese principal: quando o `$FILE_NAME` de uma pasta fica num registro de extensão, `finish_extensions`
   (`crates/ida-scan/src/mft.rs`) cria a entrada com a chave `base | (0x8000 + i) << 48`, e os filhos, que apontam para `base`,
   não encontram o pai. Também não há conferência do número de sequência da referência ao pai. Para diagnosticar, falta listar
   o conteúdo de `<sem pasta pai>`.

### Diferenças `mft` × `win-api` a investigar
- `Windows` tem 3,33 GB **a menos** na MFT. Hipótese: arquivos com compressão WOF (CompactOS), em que o `$DATA` sem nome é esparso
  e os dados comprimidos ficam no fluxo `WofCompressedData`; a MFT soma o comprimido, a enumeração reporta o alocado sem compressão.
- Os 1 068 registros a mais na MFT são metadados do NTFS e o conteúdo das pastas negadas (`System Volume Information`).
- `portable` não deduplica hard links (`Windows` com 42,15 GB, 68 mil arquivos a mais): esperado, é só referência de testes.

## Espaço não contabilizado (usado no volume − alocado no índice)
| Unidade | Backend | Usado no volume | Alocado no índice | Diferença |
|---|---|---|---|---|
| C: | `win-api` sem admin | 843 967 897 600 | 817 467 241 056 | 26,5 GB (3,1%) |
| C: | `win-api` como admin | ~844,07 GB | 825,91 GB | ~18,2 GB (2,2%) |
| C: | `mft` sem `$BadClus` | ~844,07 GB | 843,26 GB | **~0,8 GB (0,1%)** |
| D: | `win-api` sem admin | 436 164 521 984 | 419 063 538 232 | 17,1 GB (3,9%) |

Em C:, descontado o defeito do `$BadClus`, a MFT explica o volume quase inteiro (os valores da sessão elevada vêm da saída em texto,
arredondados a 10 MB). O que a enumeração não vê é sobretudo `System Volume Information` (16,09 GB, cópias de sombra) e metadados do NTFS.
Em D:, as pastas negadas incluem `DATA`, `Log` e `Backup` de uma instância do SQL Server, além de `System Volume Information`;
falta confirmar com a MFT.

## Pastas com acesso negado
Origem: enumeração separada com `Get-ChildItem -Recurse -Directory` (o `ida-bench` só dá a contagem).
- **D: (11, igual ao `ida-bench`)**: `System Volume Information`, 2 subpastas de `$RECYCLE.BIN` (SYSTEM e outro usuário),
  5 de `SqlServer\MSSQL17.MSSQLSERVER\MSSQL`, `SQL2025`, `MySQL` e um `.pytest_cache`.
- **C: (109 no PowerShell × 179 no `ida-bench`)**: 71 em `ProgramData\Microsoft`, 19 no perfil do usuário,
  11 em `ProgramData\Norton`, além de `System Volume Information`, `Program Files\WindowsApps`,
  `Windows Defender Advanced Threat Protection`, `PerfLogs` e `$Recycle.Bin\S-1-5-18`.
  A diferença de 70 pastas entre as duas contagens precisa ser investigada: o .NET do PowerShell 5.1 classifica alguns erros de outro jeito.

## Observações
- **C: passa da meta de 100 bytes por entrada (102,8).** D: fica abaixo (94,4). O custo fixo do nó é de 64 bytes; o resto são nomes,
  e C: tem nomes mais longos (WinSxS, pacotes). Extrapolando, 2 milhões de entradas dariam ~206 MB de índice e ~380 MB de pico.
- O pico do processo é ~1,9–2,1× a memória do índice: conjunto transitório de IDs do `win-api` e buffers de construção (ADR 0007, pendência "Medir").
- C: tem lógico > alocado (75 MB): arquivos comprimidos do Windows (`Windows`, `Program Files`). D: tem alocado > lógico (472 MB): sobra de cluster.
- No HDD, o primeiro passe é limitado pelo disco (42 s, ~6,9 mil entradas/s); com o cache quente, a mesma varredura leva 0,34 s.
  Ainda falta medir C: com o cache frio (requer reinicialização).
- Variação entre execuções em C: ±6% no tempo; o número de entradas oscila em 1 (arquivos temporários do sistema).
- `cargo test --all` passou nas duas sessões (34 testes). Sem administrador, `mft_backend_finds_scenario` retorna cedo;
  como administrador e com `IDA_MFT_TEST=1`, ele rodou de verdade (5,6 s no arquivo de testes do Windows) e passou.
  O cenário do teste não cobre nenhum dos três defeitos acima.
- Como administrador, `win-api` vê 22 pastas negadas em C: (179 sem administrador).

## Depois da redução dos totais para 16 bytes (`win-api`, sem administrador)
Nó de 48 bytes com o contador de arquivos no alinhamento, totais de 16 bytes (antes 24). 3 execuções por unidade, cache quente.

| | C: (NVMe) | D: (HDD) |
|---|---|---|
| Entradas | 703 946 | 293 112 |
| Memória do índice | 66,7 MB (antes 72,4) | 25,3 MB (antes 27,6) |
| **Bytes por entrada** (meta F1 ≤ 100) | **94,8** ✓ (antes 102,8) | **86,4** ✓ (antes 94,4) |
| Pico do processo | 133–134 MB (~190 B/entrada) | 57–58 MB (~197 B/entrada) |
| Tempo | 3,07–3,46 s | 0,25–0,28 s |

O pico não mudou: ele vem do construtor (entradas pendentes, tabela de chaves e conjunto de IDs), não do índice final.

## Depois da redução do pico do construtor (`win-api`, sem administrador)
Entradas pendentes de 72 para 56 bytes e sem o vetor de chaves dos pais. 3 execuções por unidade, cache quente.

| | C: (NVMe) | D: (HDD) |
|---|---|---|
| Bytes por entrada (índice) | 94,8 | 86,4 |
| **Pico do processo** | **117,8–118,8 MB (~168 B/entrada)**, antes ~134 MB | **51,3–52,5 MB (~175 B/entrada)**, antes ~58 MB |
| Tempo | 3,04–3,17 s | 0,22–0,28 s |

Extrapolando para 2 milhões de entradas (meta da F2): ~190 MB de índice e ~340 MB de pico.

## Tipo de disco e E/S em segundo plano (`win-api`, cache quente, 12/12/2026)
Detecção pela penalidade de busca do driver, sem administrador: C: = SSD, D: = HD.
`--segundo-plano` põe as threads em modo de segundo plano do Windows (CPU e E/S de prioridade muito baixa).
4 execuções alternadas por modo, computador ocioso:

| | normal | segundo plano |
|---|---|---|
| C: (SSD) | 2,77–2,97 s (mediana 2,83) | 2,81–3,23 s (mediana 2,99, +6%) |
| D: (HD) | 0,24–0,25 s | 0,22–0,26 s (igual) |

O número de threads no HD segue o mesmo do SSD: escolher outro exige medir com o cache frio,
o que pede reinicialização ou administrador para esvaziar o cache.

## Como administrador, depois das correções do `mft` (12/12/2026, commit dd14dda)
Uma execução de `--backend all` em cada unidade (saída em texto, colada pelo usuário).

| | C: `mft` | C: `win-api` | D: `mft` | D: `win-api` |
|---|---|---|---|---|
| Disco | SSD | SSD | HD | HD |
| Tempo | 0,76 s | 1,62 s | 7,49 s (MFT de 299 MB lida do HD) | 0,35 s (cache quente) |
| Entradas | 747 941 | 746 872 | 303 745 | 303 712 |
| Alocado no índice | 845,11 GB | 826,28 GB | 436,37 GB | 435,84 GB |
| Usado no volume | 845,17 GB | 845,17 GB | 436,38 GB | 436,38 GB |
| **Fora do índice** | **0,07 GB (0,008%)** | 18,89 GB (0,87 medidos) | **0,01 GB** | 0,54 GB (0,37 medidos) |
| Órfãos / corrompidos | 0 / 0 | 0 / 0 | 0 / 0 | 0 / 0 |
| Placeholders de nuvem | 50 | 0 | 0 | 0 |
| Bytes por entrada | 94,6 | 94,6 | 86,3 | 86,3 |

Correções confirmadas em hardware real: `$BadClus` não aparece mais, os 164 038 placeholders falsos caíram para 50,
os 7 881 órfãos caíram para 0 e a diferença de `Windows` entre `mft` e `win-api` caiu de 3,33 GB para 0,07 GB
(eram os órfãos). Com a MFT, os totais batem com o volume (critério da Fase 1).

A investigar: os 50 placeholders de nuvem da `mft` que o `win-api` não vê (provavelmente dentro das 22 pastas que ele não abre).

## Snapshots do índice (`win-api`, `--snapshot`, gravados em D:, 12/12/2026)
| | Entradas | Arquivo | Bytes/entrada | Gravar | Ler e conferir |
|---|---|---|---|---|---|
| C: | 707 245 | 44,4 MB | 62,7 | 0,59 s | 0,14 s |
| D: | 295 595 | 16,1 MB | 54,3 | 0,23 s | 0,06 s |

O arquivo guarda só pai, nome, atributos, tamanhos e data de cada nó; totais e listas de filhos são recalculados na leitura.

## Ritmo do USN Journal (sem administrador, 12/12/2026)
- C: (sistema), computador ocioso: o diário avançou 59 160 bytes em 60 s (~600 registros/min, de 2,8 a 17,8 KB a cada 10 s).
  Um snapshot de meia hora atrás já tinha ~20 mil registros de diferença.
- D: (dados): sem diário ativo (`FSCTL_QUERY_USN_JOURNAL` responde `ERROR_JOURNAL_NOT_ACTIVE`).

Consequência: "reusar o snapshot se nada mudou" quase nunca vale em C: e nunca em D:. O `--reusar` informa o quanto o
snapshot está desatualizado e relê o volume; remendar o índice com as alterações fica como proposta (exige guardar o
número de registro de cada nó no snapshot e ler os registros alterados pelo `ida-broker`).

## Pendente
- C: e D: em JSON como administrador, para completar os `.jsonl`:
```powershell
.\target\release\ida-bench.exe C:\ --backend all --top 10 --json
.\target\release\ida-bench.exe D:\ --backend all --top 10 --json
```
