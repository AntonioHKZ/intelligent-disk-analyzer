# Registros de decisão (ADRs)

Cada decisão técnica importante tem um registro curto: contexto, decisão, consequências.
Um ADR aceito só muda por outro ADR que o substitua.

| Nº | Decisão | Estado |
|----|---------|--------|
| [0001](0001-rust-e-tauri.md) | Núcleo em Rust, interface em Tauri 2 sobre WebView2 | Aceito |
| [0002](0002-modelo-de-privilegios.md) | Três processos: interface, núcleo e auxiliar elevado efêmero | Aceito |
| [0003](0003-somente-leitura-por-construcao.md) | Somente leitura verificado no build até a Fase 5 | Aceito |
| [0004](0004-instalacao-fora-da-unidade-do-windows.md) | O app pode ser instalado fora da unidade do Windows | Aceito |
| [0005](0005-regras-assinadas-e-atualizacao.md) | Regras declarativas assinadas, atualizadas pela internet | Aceito |
| [0006](0006-jogos-sem-launcher.md) | Identificação de jogos instalados sem launcher | Aceito |
| [0007](0007-indice-em-memoria.md) | Índice em arena compacta e dois backends de leitura | Aceito |
| [0008](0008-distribuicao-gratuita.md) | Gratuito, código aberto (MIT OU Apache-2.0), assinatura via SignPath | Aceito |
| [0009](0009-direcao-visual.md) | Identidade "Nébula" com a densidade da "Cartografia" | Aceito |
| [0010](0010-gravacao-so-na-pasta-de-dados.md) | Gravação só na pasta de dados, por uma única porta (`ida-store`) | Aceito |
| [0011](0011-protocolo-do-broker.md) | Protocolo do `ida-broker`: pipe restrito, segredo de sessão, pedidos fechados | Aceito |
| [0012](0012-arquitetura-da-interface.md) | Arquitetura da interface: núcleo Tauri, comandos fechados, Svelte 5 | Aceito |
| [0013](0013-identificacao-e-classificacao.md) | Identificação e classificação: provedores, regras e decisão separados; desconhecido antes de errado | Aceito |
| [0014](0014-diagnostico.md) | Diagnóstico: comparação pelo caminho, alerta só com referência, duplicados sem baixar da nuvem | Aceito |
| [0015](0015-operacoes-seguras.md) | Operações seguras: lista fechada, plano com simulação, oito validadores, escrita só no `ida-exec` | Aceito |
| [0016](0016-transferencias.md) | Transferências: o dono move, o app guia; cópia verificada só onde nada se perde | Aceito |
| [0017](0017-distribuicao.md) | Distribuição: instalador NSIS com ACLs, SignPath, atualização assinada, beta | Proposto |
