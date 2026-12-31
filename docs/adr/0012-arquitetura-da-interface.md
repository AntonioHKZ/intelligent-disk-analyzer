# ADR 0012 — Arquitetura da interface (Fase 2)

**Estado:** aceito em 12/12/2026. Aplica os ADRs 0001, 0002, 0004 e 0009.

## Decisão
- **Processos:** o executável `ida-app` (Tauri 2) é o núcleo (ADR 0002): faz as análises, guarda o índice e
  responde à interface. A interface (WebView2) não tem acesso ao sistema de arquivos: só chama uma lista
  fechada de comandos tipados.
- **Pastas:** `crates/ida-app` (Rust, Tauri) e `app/` (Svelte 5 + TypeScript + Vite). Ferramentas do
  front (Vite, CLI do Tauri) são dependências locais do projeto (`npm`), nada instalado no sistema.
- **Comandos (lista fechada):**
  - `listar_unidades` → letra, rótulo, sistema de arquivos, total, livre, SSD/HD.
  - `iniciar_analise { unidade }` → só uma letra de unidade listada; a análise roda numa thread do núcleo.
  - `progresso`, `cancelar`.
  - `filhos { no, ordem, inicio, quantidade }` → uma página de itens (a interface nunca recebe a árvore).
  - `trilha { no }` → caminho do nó até a raiz.
  - `treemap { no, largura, altura }` → retângulos já calculados no núcleo (squarified), com limite de quantidade.
- **Dados:** a pasta de dados (ADR 0004) também recebe os dados do WebView2 (`contas\<SID>\webview`), para não gravar em
  `%LocalAppData%`. Em desenvolvimento, `contas\` fica ao lado do executável.
- **Desempenho (critério da Fase 2):** fluido com 2 milhões de entradas: lista virtualizada (só a janela visível
  vem do núcleo), treemap limitado aos maiores retângulos visíveis.
- **Acessibilidade:** a árvore é um `tree`/`treegrid` ARIA, navegável por teclado; nada depende só de cor.

## Consequências
- O `ida-policy` continua valendo para `crates/ida-app` (sem APIs de escrita fora das exceções dos ADRs 0010 e 0011).
- A interface pode ser testada sem o núcleo (dados falsos) e o núcleo sem a interface (testes dos comandos).

## Adendo (12/12/2026): comandos acrescentados durante a Fase 2
A lista continua fechada; cada comando valida o que recebe.
- `analise_rapida` e `iniciar_analise { unidade, rapida }`: leitura pela MFT (direto se elevado; pelo `ida-broker` só com o executável em pasta protegida).
- `arvore { no, ordem, foco }`, `arvore_linhas { inicio, quantidade }`, `arvore_abrir { no, aberta }`: a árvore do Explorador, calculada no núcleo.
- `posicao { no, ordem, filho }`, `buscar { no, texto, tipo, minimo }`: posição de um item e busca na subárvore (até 500 resultados).
- `historico { unidade }`: uso ao longo do tempo (gravado pelo núcleo ao fim de cada análise).
- `anotar { no, ignorado, nota }`: exclusões e notas do usuário, guardadas pelo caminho na pasta de dados.
