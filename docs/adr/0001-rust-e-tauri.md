# ADR 0001 — Núcleo em Rust, interface em Tauri 2 sobre WebView2

**Estado:** aceito em 12/12/2026.

## Contexto
O app lê milhões de entradas, interpreta estruturas binárias não confiáveis (MFT, manifestos,
Registro) e, a partir da Fase 5, parte dele roda como administrador. Também precisa de
identidade visual própria e de um instalador pequeno.

## Decisão
- Núcleo, varredura, identificação e executor em **Rust** (crate `windows`/`windows-sys` para Win32, COM e WinRT).
- Interface em **Tauri 2** com WebView2, TypeScript e Svelte 5 (ou SolidJS). Treemap e gráficos desenhados por nós (Canvas/SVG), sem bibliotecas pesadas.
- A interface nunca recebe a árvore inteira: só a janela visível e retângulos do treemap já calculados no núcleo.

## Alternativas
- .NET 9 + WPF: segunda opção; integração excelente, mas sem garantia de memória no código elevado e com GC para milhões de objetos.
- C++/Qt: desempenho máximo, sem segurança de memória e com licença LGPL/comercial.
- Electron: 150–300 MB de RAM de base.

## Consequências
- Memória previsível: orçamento de até 100 bytes por entrada no índice (medido em `ida-bench`).
- WebView2 soma 80–150 MB à interface; aceitável.
- Interpretadores binários ficam em crates `#![forbid(unsafe_code)]` e recebem testes de mutação/fuzzing.
