# ADR 0003 — Somente leitura verificado no build

**Estado:** aceito em 12/12/2026.

## Decisão
Até a Fase 5, nenhum crate de produção pode usar APIs que criam, alteram, movem ou apagam
arquivos, nem escrever no Registro. O crate `ida-policy` verifica isso em `cargo test` e no CI:

- procura chamadas proibidas em `crates/*/src` (lista em `crates/ida-policy/src/lib.rs`);
- garante que nenhum crate depende de `ida-exec`.

Código de teste (`tests/`) pode criar arquivos temporários.

## Exceções planejadas
- Fase 1: `ida-store` gravará snapshots, histórico e configurações **apenas na pasta de dados do app** (ADR 0004). Ele entrará em `ALLOWED_WRITERS` com um teste que confirma que todo caminho de escrita passa por uma única função que recusa destinos fora da pasta de dados.
- Fase 5: `ida-exec` e `ida-broker`.

## Consequências
"Somente leitura" deixa de ser promessa e vira propriedade verificável. Qualquer mudança nessa
lista aparece em revisão de código.

## Fase 5 (13/12/2026)
`ida-exec` entrou em `ALLOWED_WRITERS`, com as APIs de escrita só em `src/guarded.rs`. A verificação "nenhum crate
depende de `ida-exec`" virou "só o `ida-app` depende de `ida-exec`, e o `ida-exec` não depende de nenhum outro
crate do projeto" (ADR 0015).
