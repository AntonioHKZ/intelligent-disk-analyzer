# ADR 0014 — Diagnóstico: comparação, anomalias, duplicados e relatório

**Estado:** aceito em 13/12/2026 (as duas escolhas pendentes foram aprovadas pelo usuário: SHA-256 do
Windows e download pela janela).

## Contexto
A Fase 4 mostra o que é anormal ou mudou, sempre com número e referência. Até aqui o app só lê metadados
(MFT ou API do Windows). Os duplicados exigem, pela primeira vez, **ler o conteúdo** de arquivos, e o
relatório exige **entregar um arquivo** ao usuário, o que esbarra na regra de gravar só na pasta de dados
(ADR 0010).

## Decisões
1. **Comparação pelo caminho**, não pelo número do registro na MFT: funciona igual com análise pela MFT ou
   pela API e entre snapshots de métodos diferentes. Nomes comparados sem diferença de maiúsculas.
2. **Alerta só com referência**: manifesto do launcher, faixa `esperado` do pacote de regras, histórico da
   unidade ou data de modificação. A data de último acesso não é usada (o Windows não a mantém por padrão).
3. **Leitura de conteúdo só para duplicados**, com `FILE_FLAG_OPEN_NO_RECALL` (nunca baixa um arquivo da
   nuvem), pulando placeholders, pontos de reanálise, hard links repetidos e metadados; E/S de prioridade
   baixa; só arquivos ≥ 1 MB; cancelável. A política somente leitura (`ida-policy`) continua valendo:
   abrir para leitura não é escrita.

## Escolhas aprovadas (13/12/2026)
Foram aprovadas as opções recomendadas: **A = SHA-256 do Windows (CNG)** e **B = download pela janela**.

**A. Função de hash dos duplicados**
| Opção | Prós | Contras |
|---|---|---|
| **SHA-256 do Windows (CNG, `BCryptHash`)**, recomendada | Nenhuma dependência nova (o `windows-sys` já tem o recurso ligado); acelerada por hardware nos processadores atuais (este i7-12700F tem as instruções SHA) | Só no Windows (o app já é); um pouco mais lenta que o BLAKE3, mas o gargalo é o disco |
| BLAKE3 (crate `blake3`) | A mais rápida; citada no roadmap | Dependência nova (com código SIMD próprio) |

**B. Onde o relatório é gravado**
| Opção | Prós | Contras |
|---|---|---|
| **Download pela janela** (o WebView2 salva em Downloads, com a barra de download dele), recomendada | O código do app continua sem gravar fora da pasta de dados; o usuário vê e escolhe o arquivo | O local é o padrão do WebView2 (Downloads), sem caixa "Salvar como" |
| Pasta `data\relatorios\` e botão "Abrir pasta" | Tudo dentro da regra do ADR 0010 | O usuário precisa achar o arquivo numa pasta do programa |
| Caixa "Salvar como" do Windows | Escolha livre do local | Primeira gravação fora da pasta de dados: exige exceção no `ida-policy` antes da Fase 5 |

## Consequências
- O `ida-policy` confere que o único leitor de conteúdo (`crates/ida-core/src/conteudo.rs`) usa
  `FILE_FLAG_OPEN_NO_RECALL` e que nenhum outro arquivo calcula hash de conteúdo (feito em 13/12/2026).
- Os duplicados entram no CI com arquivos de teste reais (criados pelos testes em `tests/`, fora de `src/`).
