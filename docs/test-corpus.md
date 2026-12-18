# Corpus de testes em disco virtual

Os testes de varredura e, mais tarde, de operações rodam **num disco virtual (VHDX)**, nunca
no disco real de quem desenvolve. O script `scripts/corpus/New-IdaTestCorpus.ps1` cria o disco,
formata, preenche os cenários e grava `expected.json` com os valores conhecidos por construção.

## Uso em disco virtual (PowerShell como administrador)
```powershell
.\scripts\corpus\New-IdaTestCorpus.ps1 -Path D:\ida-corpus\ntfs.vhdx -FileSystem NTFS
.\target\release\ida-bench.exe X:\ --backend all     # X: = letra informada pelo script
$env:IDA_CORPUS = "X:\"; cargo test -p ida-scan --test corpus -- --nocapture
.\scripts\corpus\Remove-IdaTestCorpus.ps1 -Path D:\ida-corpus\ntfs.vhdx
```
Repita com `-FileSystem exFAT` e, no Windows 11, `-FileSystem ReFS` (Dev Drive).

## Uso em pasta comum (sem administrador)
Para validar os testes no computador de quem desenvolve, o corpus também pode ser criado numa
pasta nova de um volume existente. O backend `mft` fica de fora (exige a raiz de um volume), e os
cenários que exigem privilégio (link simbólico) são pulados e saem do `expected.json`.
```powershell
.\scripts\corpus\New-IdaTestCorpus.ps1 -Folder $env:TEMP\ida-corpus
$env:IDA_CORPUS = "$env:TEMP\ida-corpus"; cargo test -p ida-scan --test corpus -- --nocapture
.\scripts\corpus\Remove-IdaTestCorpus.ps1 -Folder $env:TEMP\ida-corpus
```
A remoção só apaga pastas com o `expected.json` do modo pasta e remove os links (nunca seus alvos)
antes de apagar o resto.

## Teste automático
`crates/ida-scan/tests/corpus.rs` lê o `expected.json` e confere cada cenário em cada backend
disponível (`mft`, `win-api`, `portable`). Limitações de um backend que não são defeitos aparecem
como "diferença conhecida" e não reprovam o teste. O job `medicoes-windows` do CI (sob demanda)
roda esse teste nos três sistemas de arquivos, como administrador.

## Cenários
| Pasta | O que testa | Esperado |
|---|---|---|
| `hardlinks` | 1 arquivo de 8 MiB com 3 nomes | soma 8 MiB, 2 duplicados |
| `junction-loop` | junção apontando para a própria pasta-mãe | não seguir; sem laço |
| `symlink-out` | link simbólico para fora do corpus | não seguir |
| `sparse` | arquivo esparso de 1 GiB com 1 MiB escrito | lógico 1 GiB, alocado ≈ 1 MiB |
| `compressed` | pasta com compressão NTFS | alocado < lógico |
| `ads` | arquivo com fluxo alternativo de 64 KiB (o ReFS limita a 128 KiB) | ADS contabilizado no alocado (`mft`) |
| `long-paths` | caminho com mais de 300 caracteres | encontrado |
| `unicode` | nomes com acentos, emoji, ponto e espaço no fim | nomes corretos |
| `denied` | pasta sem permissão para o usuário | marcada inacessível, não 0 B |
| `many-small` | 50.000 arquivos de 1 KiB | contagem exata, mede throughput |
| `games\SteamLibrary` | biblioteca Steam sintética com `appmanifest` | jogo identificado (Fase 3) |
| `games\Unity Game` | estrutura de jogo Unity sem launcher | jogo por assinatura de motor (Fase 3) |
| `games\Unreal Game` | estrutura de jogo Unreal sem launcher | idem |
| `games\Epic Orphan` | pasta na biblioteca Epic sem manifesto, com `Saved` | resíduo, exige atenção (Fase 3) |
| `tiny-resident` | 1.000 arquivos de 100 bytes | alocado 0 na MFT (residentes) |
