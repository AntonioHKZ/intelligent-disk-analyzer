# ADR 0010 — Gravação só na pasta de dados (`ida-store`)

**Estado:** aceito em 12/12/2026. Detalha a exceção da Fase 1 prevista no ADR 0003.

## Contexto
Snapshots, histórico e configurações precisam ser gravados (Fase 1), mas o app continua
somente leitura em relação aos arquivos do usuário até a Fase 5. A pasta de dados é a do ADR 0004
(`data\`, com local configurável).

## Decisão
1. Só o crate `ida-store` pode gravar. Ele entra em `ida_policy::ALLOWED_WRITERS`.
2. Dentro do `ida-store`, todas as chamadas de escrita ficam num único arquivo, `src/guarded.rs`.
   O `cargo test` falha se uma API de escrita aparecer em qualquer outro arquivo do crate.
3. A porta de escrita (`DataDir`) recusa, antes de tocar no disco:
   - caminhos absolutos, `..`, prefixos de unidade e nomes vazios;
   - `:` no nome (fluxos alternativos do NTFS) e nomes reservados do Windows (`CON`, `NUL`, `COM1`...);
   - nomes terminados em ponto ou espaço (o Windows os altera em silêncio);
   - qualquer componente já existente que seja ponto de reanálise (junção ou link poderia levar a escrita para fora).
4. Toda gravação é atômica: arquivo temporário na mesma pasta, gravado e sincronizado, depois
   trocado pelo destino. Uma falha no meio nunca deixa um snapshot pela metade.
5. Nada é apagado fora da pasta de dados; dentro dela, só pela mesma porta.

## Consequências
- A exceção fica pequena e revisável: um arquivo, uma porta, uma lista de recusas testada.
- O resto do app continua verificado como somente leitura pelo mesmo teste do ADR 0003.
