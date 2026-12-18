# Plano da Fase 4 — Diagnóstico

Decisões de arquitetura no [ADR 0014](adr/0014-diagnostico.md) (aceito em 13/12/2026). Regra da fase: **todo alerta
traz o número e a referência** ("cresceu 12 GB desde a análise de 10/12", "o Steam declara 40 GB, medimos
62 GB"). Sem referência confiável, não há alerta. Continua só leitura: nada é apagado nem movido (Fase 5).

**Concluída quando** (do roadmap): todo alerta traz explicação numérica e referência; falsos positivos
revisados em máquinas reais.

## Etapas

### E1 — O que mudou desde a última análise ✅ (13/12/2026)
- Comparação do índice atual com o snapshot anterior da mesma unidade, pelo caminho (nomes sem diferença de
  maiúsculas, como no NTFS). Só desce nas pastas cujo total mudou, então pastas paradas custam nada.
- Itens: cresceu, diminuiu, novo, removido; mostra a pasta mais específica que explica a mudança, não a
  cadeia inteira de pastas-mãe.
- Painel: "O que mudou desde a análise de <data>", com o total e as maiores mudanças, cada uma com
  "Ver no Explorador".
- **Pronto quando:** C: comparada em menos de 1 s depois de lido o snapshot; teste sintético com
  crescimento, arquivo novo, pasta removida e renomeação de maiúsculas.

### E2 — Anomalias com referência ✅ (13/12/2026)
| Anomalia | Referência | Exemplo |
|---|---|---|
| Jogo maior que o declarado | Tamanho do manifesto do launcher (Steam `SizeOnDisk`, Epic) | "medimos 62 GB, o Steam declara 40 GB" |
| Pasta "grande, mas esperada" acima da faixa | `esperado` da regra (ex.: WinSxS 5 a 15 GB) | "WinSxS com 24 GB, típico 5 a 15 GB" |
| Crescimento rápido da unidade | Histórico (`ida_store::history`) | "+30 GB nos últimos 7 dias; antes, +2 GB por semana" |
| Restos de programa desinstalado (órfãos) | Pasta com nome de editora/programa em AppData/ProgramData sem entrada de desinstalação | confiança baixa, só "Revisar" |
| Arquivos grandes antigos | Data de modificação (não a de acesso, que o Windows não mantém por padrão) | "8 GB em vídeos sem alteração há 2 anos" |

- **Resultado:** `ida_core::alerts` (5 tipos, limites e margens nos testes) e a tela Diagnóstico. "Restos de
  programa" virou "dados de programas sem dono": o app não tem como provar que o programa foi desinstalado,
  então diz só o que sabe (nada reconhece a pasta). Nesta máquina: 1 alerta, verdadeiro
  ([medições](medicoes/diagnostico-pc-dev.md)).

### E3 — Duplicados ✅ (13/12/2026)
- Funil: mesmo tamanho (no índice, sem ler nada) → hash de 64 KB do início e do fim → hash completo.
- Nunca lê: arquivos de nuvem (placeholders; abrir com `FILE_FLAG_OPEN_NO_RECALL` e pular se offline),
  pontos de reanálise, hard links do mesmo arquivo, metadados do NTFS, arquivos abaixo de 1 MB.
- E/S em segundo plano (prioridade baixa, como a análise), cancelável, com progresso.
- Grupos de duplicados com o espaço que sobraria mantendo uma cópia; arquivos de jogos e de programas
  marcados como "não mexer" (cópias iguais dentro de um jogo são normais).
- Hash: SHA-256 do Windows (CNG), aprovado (ADR 0014).
- **Resultado:** `ida_core::dups` (funil, testado com leitor simulado) e `ida_core::conteudo` (o único leitor de
  conteúdo: `FILE_FLAG_OPEN_NO_RECALL`, recusa arquivos offline ou a buscar na nuvem; SHA-256 conferido com o
  vetor conhecido). O `ida-policy` confere que só esse arquivo calcula hash de conteúdo e que ele usa a flag.
  Ficam de fora arquivos de Sistema, Programa, Componente e Jogo. Nesta máquina, em C:: 1.182 candidatas, 2,1 GB
  lidos em 25 s com E/S em segundo plano, 141 grupos, 1,27 GB em cópias (quase tudo cache e temporários).

### E4 — Relatório exportável ✅ (13/12/2026)
- HTML (uma página só, sem script externo) e CSV, com resumo por categoria, mudanças, anomalias e
  duplicados. Caminhos completos só se o usuário marcar a opção (padrão: até a pasta do perfil abreviada).
- Entrega: download pela janela (o WebView2 salva em Downloads), aprovado (ADR 0014); o código do app
  continua sem gravar fora da pasta de dados.
- **Resultado:** HTML de uma página, sem script, e CSV com `;` e BOM (abre direto no Excel em português). A
  janela só aceita download de `blob:` gerado pela própria página e avisa a interface quando o arquivo foi
  salvo. Por padrão, `C:\Users\<nome>` vira `%USERPROFILE%`.

### E5 — Tela Diagnóstico ✅ (13/12/2026)
- Densidade "Cartografia" (ADR 0009): lista de alertas por tipo, cada um com número, referência, "Por quê?"
  e "Ver no Explorador"; duplicados agrupados; botão de relatório.

## Testes
- Sintéticos: comparação (crescimento, novo, removido, maiúsculas), anomalias com referências inventadas,
  funil de duplicados com arquivos iguais, iguais no começo e diferentes no fim, hard links e placeholders.
- Fuzzing: nada novo de formato externo, exceto o que vier dos launchers (já coberto).
- Máquina real: falsos positivos revisados com o usuário nesta máquina, contados em
  `docs/medicoes/diagnostico-pc-dev.md` (só contagens).
