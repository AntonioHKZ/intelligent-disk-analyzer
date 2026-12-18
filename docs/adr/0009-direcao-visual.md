# ADR 0009 — Direção visual

**Estado:** aceito em 12/12/2026.

- Identidade "Nébula" (escura, cartões grandes, herói violeta, pilha de unidades) para Painel, Jogos, Aplicativos, Limpeza, Transferências e Histórico.
- Densidade "Cartografia" no Explorador e no Diagnóstico: linhas compactas, caminhos em fonte mono, números tabulares.
- Tema escuro primeiro; tema claro derivado da paleta Cartografia.
- O violeta é exclusivo da marca: nunca usado como cor de categoria ou de segurança.
- Tokens em `docs/design/tokens.css`.

## Adendo (13/12/2026): cores de categoria
A paleta v0 de categorias foi trocada na etapa 7 da Fase 3: era clara demais para o fundo escuro e duas
categorias ficavam iguais com deuteranopia. Valem as 6 primeiras cores de uma paleta categórica validada
(`docs/design/tokens.css`), sem violeta; Componente compartilhado usa a cor de Programa com hachura cruzada.
Cor nunca é o único sinal: legenda que isola a categoria, nome na dica e texturas opcionais.
