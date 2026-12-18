# Corpus de testes: diferenças entre backends

Resultados do teste `crates/ida-scan/tests/corpus.rs` (`expected.json` × índice de cada backend).

## NTFS, modo pasta, sem administrador (PC de desenvolvimento, 12/12/2026)
Corpus criado em C: (NVMe) com `New-IdaTestCorpus.ps1 -Folder`. 51 082 entradas.
Link simbólico pulado (exige administrador ou Modo de Desenvolvedor); `mft` pulado (o corpus não é a raiz de um volume).

| Cenário | `win-api` | `portable` |
|---|---|---|
| `many-small` (50 000 × 1 KiB) | ✓ | ✓ |
| `tiny-resident` (1 000 × 100 B) | ✓ | ✓ |
| `unicode` (acentos, emoji, ponto e espaço no fim) | ✓ | ✓ |
| `long-paths` (> 300 caracteres) | ✓ | ✓ |
| `hardlinks` (1 arquivo, 3 nomes) | ✓ 2 duplicados | ✓ conta os 3 nomes (esperado: não deduplica) |
| `junction-loop` | ✓ não segue | ✓ não segue |
| `ads` (fluxo de 64 KiB) | ✓ lógico; **ADS fora do alocado** | ✓ lógico; ADS fora do alocado |
| `sparse` (1 GiB lógico, 1 MiB escrito) | ✓ alocado 1 MiB | alocado = lógico (1 GiB) |
| `compressed` | ✓ alocado < lógico | compressão invisível |
| `denied` (sem permissão) | ✓ marcada inacessível, 0 arquivos | ✓ marcada inacessível |
| Órfãos / ciclos | 0 | 0 |

Diferenças conhecidas (não são defeitos do backend, mas limites da fonte):
- `win-api` e `portable` não enxergam fluxos alternativos: a enumeração de diretório só informa o fluxo principal.
  Só a `mft` os soma. Na Fase 1, a diferença entra no relatório de espaço não contabilizado.
- `portable` não conhece o espaço alocado nem hard links no Windows: é só a referência de testes.

## Disco virtual como administrador (CI, runner Windows, 12/12/2026)
Execução sob demanda `48989033966`: `New-IdaTestCorpus.ps1 -Path` em NTFS, exFAT e ReFS (Dev Drive), teste
`corpus_matches_expected` em todos os backends disponíveis. **0 divergências em todos.**

| Sistema | `mft` | `win-api` | `portable` |
|---|---|---|---|
| NTFS (51 109 entradas) | ✓ 0,50 s | ✓ 0,17 s | ✓ 0,12 s |
| exFAT (51 051) | não se aplica | ✓ 0,17 s | ✓ 0,14 s |
| ReFS (51 060) | não se aplica | ✓ 0,26 s | ✓ 0,09 s |

- NTFS com a MFT: ADS contabilizado, arquivos residentes sem clusters (`tiny-resident`), hard links deduplicados,
  junção e link simbólico não seguidos, esparso e comprimido corretos, sem órfãos nem registros corrompidos.
- ReFS: hard links deduplicados pelo ID de 128 bits (valida a correção do ADR 0007 em volume real).
- exFAT: o `win-api` funciona pela classe de consulta de recuo.
- Diferenças conhecidas, iguais às do modo pasta: ADS fora do alocado no `win-api` e no `portable`; compressão e
  esparso invisíveis ao `portable`.

## MFT fragmentada e executor em ReFS (CI, 16/12/2026)
Execução `49962800151`, `.github/volumes.ps1`, a cada envio:
- **MFT fragmentada:** volume NTFS de 300 MB cheio e depois esburacado, com 60 000 arquivos residentes. A MFT ficou em
  **858 pedaços** e foi lida inteira: todos os nomes e tamanhos iguais aos esperados e aos do `win-api`, sem órfãos nem
  registros corrompidos.
- **ReFS:** 2 000 identificadores distintos; pasta trocada por outra de mesmo nome é recusada; um arquivo vai para a
  Lixeira e continua lá; copiar jogo para ReFS é recusado.
