# Intelligent Disk Analyzer

Analisador de armazenamento para Windows que entende **o que** ocupa o disco (jogos, aplicativos,
Windows, arquivos pessoais), classifica cada item por segurança e orienta o que pode ser removido,
movido ou mantido. Gratuito e de código aberto. A análise é local; nenhum arquivo pessoal sai do computador.

> Estado: **0.1.0-beta.1**, beta público. Analisa, identifica e diagnostica; com a opção ligada por você, move
> para a Lixeira, limpa e copia jogos entre unidades. Ainda sem assinatura de código: o Windows mostra "editor
> desconhecido".
>
> **[Baixar o instalador](https://github.com/AntonioHKZ/intelligent-disk-analyzer/releases/tag/v0.1.0-beta.1)**

[Guia do usuário](docs/guia.md) · [Privacidade](docs/privacidade.md) · [Segurança](SECURITY.md)

## Princípios
Qualidade antes da quantidade. Segurança antes da conveniência. Precisão antes de automação.

- Escrita **confinada por construção**: `cargo test` falha se código de produção usar APIs de escrita fora de `ida-store` (dados do app) e `ida-exec` (operações aprovadas) ([ADR 0003](docs/adr/0003-somente-leitura-por-construcao.md)).
- Nada muda no disco sem simulação, confirmação e uma nova conferência na hora ([ADR 0015](docs/adr/0015-operacoes-seguras.md)).
- Três processos com privilégios diferentes ([ADR 0002](docs/adr/0002-modelo-de-privilegios.md)).
- Pode ser instalado fora da unidade do Windows, com ACLs endurecidas ([ADR 0004](docs/adr/0004-instalacao-fora-da-unidade-do-windows.md)).

## Estrutura
| Caminho | Conteúdo |
|---|---|
| `crates/ida-index` | Índice compacto em memória (arena), tamanhos lógico/alocado, hard links, órfãos |
| `crates/ida-ntfs` | Interpretador de registros da MFT e runlists, sem `unsafe` |
| `crates/ida-scan` | Backends de varredura: `mft`, `win-api`, `portable` |
| `crates/ida-bench` | Ferramenta de medição dos backends |
| `crates/ida-policy` | Verificação de onde o código pode escrever, ler conteúdo e iniciar programas |
| `crates/ida-store` | Única porta de escrita dos dados do app, só na pasta de dados (ADR 0010) |
| `crates/ida-exec` | Executor: Lixeira, limpeza e cópia verificada; só o app o usa (ADR 0015 e 0016) |
| `crates/ida-rules` | Pacotes de regras: formato, assinatura e o pacote embutido (ADR 0005) |
| `crates/ida-core` | Núcleo da interface: unidades, sessão de análise, árvore, busca, treemap e classificação (ADR 0012) |
| `crates/ida-classify` | Classificação: categorias, rótulos de segurança, precedência e proteções embutidas (ADR 0013) |
| `crates/ida-identify` | Provedores de identificação, só leitura de arquivos e Registro (ADR 0013) |
| `crates/ida-app` | Executável do app (Tauri 2) com os comandos fechados da interface |
| `app` | Interface em Svelte 5 + TypeScript |
| `crates/ida-broker` | Auxiliar privilegiado efêmero: MFT, USN e limpeza do WinSxS, por pipe restrito (ADR 0011) |
| `fuzz` | Alvos de fuzzing de `ida-ntfs` (`cargo +nightly fuzz run registro`), rodados toda semana no CI |
| `docs/adr` | Decisões técnicas |
| `docs/roadmap.md` | Fases, entregáveis e critérios |
| `docs/test-corpus.md`, `scripts/corpus` | Corpus de testes em disco virtual |
| `docs/design/tokens.css` | Tokens de design v0 |

## Compilar e medir (Windows)
Requisitos: [Rust](https://rustup.rs) estável com o alvo MSVC e o Visual Studio Build Tools (C++).

```powershell
cargo test --all
cargo build --release -p ida-bench
# Sem administrador (qualquer sistema de arquivos):
.\target\release\ida-bench.exe D:\ --backend win-api
# Como administrador, comparando os três backends numa unidade NTFS:
.\target\release\ida-bench.exe C:\ --backend all
# Saída em JSON para registrar em docs/medicoes/:
.\target\release\ida-bench.exe C:\ --backend all --json > medicao-c.json
```
`ida-bench` só lê. O redirecionamento `>` é feito pelo PowerShell, não pelo programa.

## Abrir o app
Requisitos adicionais: Node.js (as ferramentas da interface ficam locais em `app/node_modules`).

```powershell
cd app; npm ci --ignore-scripts; npm run build; cd ..
cargo build --release -p ida-app -p ida-broker
.\target\release\ida-app.exe
```
A pasta de dados do app (incluindo a do WebView2, o histórico de uso, as anotações e as 2 últimas análises de cada
unidade, para reabrir sem reler o disco) fica em `contas\<SID>\`, ao lado do executável: uma por conta do Windows.
A análise padrão usa o backend `win-api` (sem administrador). A **análise rápida (MFT)**, em unidades NTFS,
funciona com o app aberto como administrador; sem isso, ela só pede a elevação pelo `ida-broker` quando o app
está numa pasta que só administradores alteram (instalação da Fase 7), e fica desabilitada fora dela.

## Licença
Licença dupla, à sua escolha: [MIT](LICENSE-MIT) ou [Apache-2.0](LICENSE-APACHE).
Contribuições são aceitas sob os mesmos termos.
