# ADR 0008 — Distribuição gratuita e atualizações do app

**Estado:** aceito em 12/12/2026; pendência resolvida no mesmo dia.

## Decisão
- O app é **gratuito**, sem anúncios, sem telemetria por padrão.
- Instalador NSIS gerado pelo Tauri, com escolha de pasta (ADR 0004). MSI opcional para empresas.
- Atualização do app pelo `tauri-plugin-updater`: manifesto e pacotes assinados (chave do updater separada da chave das regras). O pacote é um instalador que pede elevação, porque `app\` é protegida.
- Hospedagem de versões e regras: GitHub Releases (gratuito), com espelho possível depois.
- Relatórios de falha só com consentimento explícito, revisáveis antes do envio.

## Código aberto e assinatura (decidido em 12/12/2026)
- O projeto é **código aberto**, licença dupla **MIT OU Apache-2.0** (padrão do ecossistema Rust; permite contribuições e uso amplo, e a Apache-2.0 traz concessão de patentes). Trocar para GPL-3.0 ainda é possível antes da primeira contribuição externa, se quisermos impedir versões fechadas.
- **Assinatura digital**: pedir o programa gratuito da SignPath Foundation para projetos de código aberto, assim que houver uma versão beta pública. Requisitos que já atendemos por desenho: licença OSI, build reproduzível no CI, nenhuma chave no repositório.
- Plano B, se o pedido for negado ou demorar: Azure Trusted Signing (pago, baixo custo mensal).
- Três chaves separadas, nenhuma no repositório: assinatura de código (SignPath/Azure), updater do Tauri e pacotes de regras (Ed25519).
