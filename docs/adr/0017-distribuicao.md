# ADR 0017 — Distribuição: instalador, assinatura, atualização e beta

**Estado:** proposto em 13/12/2026, aprovado em parte (ver "Decidido pelo usuário"). Detalha a Fase 7 a partir dos ADRs 0004 (instalação fora de C: e pasta
`app\` protegida) e 0008 (gratuito, código aberto, SignPath, GitHub Releases).

## Contexto
O app funciona compilado pelo próprio desenvolvedor, rodando de uma pasta que o usuário pode alterar. Por
isso o auxiliar elevado (ADR 0002) se recusa a pedir administrador: a análise rápida pela MFT e o DISM só
funcionam com o app inteiro aberto como administrador. Para outras pessoas usarem, faltam: um instalador
que ponha o app numa pasta protegida, a assinatura do executável (sem ela o Windows SmartScreen bloqueia e a
conferência (c) do ADR 0004 não fecha), atualizações do próprio app e a publicação das regras.

## Decisões propostas
1. **Instalador NSIS gerado pelo Tauri**, com um script próprio para o que o Tauri não faz: escolher a
   pasta (padrão: `<primeira unidade fixa NTFS que não é a do Windows>:\Intelligent Disk Analyzer`; sem outra
   unidade, `C:\Program Files\Intelligent Disk Analyzer`), criar `app\` e `data\`, **remover a herança e
   aplicar as ACLs** do ADR 0004 em `app\` (Administradores e SYSTEM: controle total; Usuários: leitura e
   execução), atalho no Menu Iniciar, entrada em "Aplicativos instalados". A desinstalação pergunta se apaga
   `data\` (padrão: manter).
2. **WebView2 pelo instalador pequeno da Microsoft** (baixa só se faltar; o Windows 10 e 11 já trazem).
3. **Assinatura de código pela SignPath Foundation** (gratuita para código aberto). Exige o repositório
   **público** e uma versão publicada. Plano B: Azure Trusted Signing (pago, cerca de US$ 10 por mês). Com a
   assinatura, o `ida-broker` passa a conferir que o executável é do mesmo publicador antes do UAC (ADR 0004 c).
4. **Atualização do próprio app** — duas opções:
   | Opção | Prós | Contras |
   |---|---|---|
   | **Mecanismo próprio**, recomendado: o mesmo das regras (manifesto + instalador assinado com Ed25519, baixados por WinHTTP das Releases), com uma **chave separada**; o instalador novo roda com UAC | Nenhuma dependência nova; código já testado e com fuzzing | Mais código nosso para manter |
   | `tauri-plugin-updater` (o que o ADR 0008 citava) | Pronto | Dependência nova com várias dependências próprias (HTTP, compressão) |
5. **Autoproteção** (ADR 0004): as pastas `app\` e `data\` entram nas proteções embutidas como
   "Intelligent Disk Analyzer" e nunca são sugeridas para limpeza, cópia ou Lixeira.
6. **Pedidos de escrita do auxiliar**: com a pasta protegida, o DISM passa a rodar pelo `ida-broker`
   (pedido fechado, sem caminhos), sem precisar abrir o app inteiro como administrador (ADR 0015).
7. **Versão do beta**: `0.1.0-beta.1`. Build reproduzível no CI; o instalador sai como artefato das
   Releases, junto do manifesto assinado.
8. **Beta fechado**: retorno pelas Issues do GitHub, com modelos para "erro" e "classificação errada" (sem
   telemetria, como no ADR 0008). Relatório de falha só com consentimento, revisável antes do envio, fica para
   depois do beta (exige um destino para os relatórios).

## Antes de tornar o repositório público
Uma revisão do histórico do Git atrás de dados pessoais (caminhos com nome de usuário, nomes de pastas,
chaves). As medições gravam só contagens (corrigido em 15/12/2026: as duas primeiras traziam nomes de pastas, ver o
plano), e as chaves nunca entraram no repositório, mas a revisão é
barata e o histórico público não tem volta.

## Decidido pelo usuário
- Pasta padrão da instalação (13/12/2026): a primeira unidade fixa NTFS que não é a do Windows.
- Atualização do app (15/12/2026): mecanismo próprio. Substitui o `tauri-plugin-updater` citado no ADR 0008.

## Pendente de decisão do usuário
1. Tornar o repositório público (e quando).
2. Pedir o programa da SignPath (é o usuário quem se inscreve) ou ir direto ao Azure Trusted Signing.
3. O padrão da desinstalação (implementado: manter `data\`).
4. Quantas pessoas no beta fechado e como serão convidadas.
