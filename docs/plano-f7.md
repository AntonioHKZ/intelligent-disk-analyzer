# Plano da Fase 7 — Distribuição

Decisões no [ADR 0017](adr/0017-distribuicao.md) (proposto; pasta padrão aprovada em 13/12/2026). Regra da fase: **o que o usuário instala é
o que o CI construiu e testou**; nada que eleva privilégio roda de uma pasta que não seja protegida.

**Concluída quando** (do roadmap): instalador com as ACLs do ADR 0004, assinatura de código, atualização
assinada, regras publicadas, documentação e beta fechado.

## Etapas
### E1 — Build de release no CI ✅ (13/12/2026)
- Versão `0.1.0-beta.1`, ícones e metadados; tela "Sobre" com a versão, as licenças de terceiros e o que o
  app grava fora da pasta dele (ADR 0004).
- Autoproteção: `app\` e `data\` nas proteções embutidas.
- O CI gera o instalador (sem assinatura ainda) como artefato.
- **Resultado:** versão `0.1.0-beta.1`; autoproteção nas proteções embutidas (`self_claims`) e no executor
  (recusa a pasta do programa e o que está dentro e acima dela); cartão "Sobre" na tela inicial.

### E2 — Instalador NSIS com as ACLs ✅ (15/12/2026)
- Script NSIS próprio: pasta padrão, `app\` e `data\`, ACLs aplicadas e conferidas, atalho, desinstalação.
- Testes no CI: instalar numa pasta e num VHD NTFS, conferir as ACLs com a mesma rotina do `ida-broker`
  (`trust::check_executable`), conferir que o auxiliar aceita pedir elevação; instalar em exFAT e conferir que
  os recursos de administrador ficam desligados com explicação.
- **Feito:** empacotamento NSIS (instalação para todos os usuários), `ida-broker.exe` incluído
  (`tauri.instalador.json`, usado só na geração do instalador), ganchos que tiram a herança e deixam a pasta do
  programa só alterável por Administradores e SYSTEM, com `data\` gravável pelo usuário que instalou;
  desinstalação pergunta se apaga os dados (padrão: manter). Job `instalador` no CI (sob demanda): gera,
  instala em silêncio e confere as permissões.
- **Simplificação do layout:** em vez de `app\` e `data\` irmãs, a pasta do programa inteira é protegida e só
  `data\` é aberta ao usuário (é o layout que o app já usa: dados ao lado do executável).
- **Pasta padrão (15/12/2026):** a janela do instalador sugere a primeira unidade fixa NTFS que não é a do
  Windows, por um gancho (sem copiar o modelo NSIS do Tauri). O modo silencioso continua em Arquivos de
  Programas. A raiz de unidades de dados ganhou regra própria em `trust`: o Windows dá Modificar a Usuários
  autenticados nela, e só conta o direito de apagar filhos.
- **Endurecimento (15/12/2026):** `data\` plantada como junção, DLL plantada ao lado do auxiliar, pasta já
  ocupada, raiz da unidade e programas do Windows chamados pelo caminho completo. `.github/instalador.ps1`
  confere tudo isso, mais exFAT e desinstalação.
- **Dados por conta (31/12/2026):** `contas\<SID>\` no lugar de `data\` (ADR 0004). O CI confere com duas contas de
  verdade e com a atualização a partir da 0.1.0-beta.1 publicada.

### E3 — Auxiliar com escrita fechada (DISM) ✅ (13/12/2026)
- Pedido `LimparComponentes` no protocolo do `ida-broker` (ADR 0011), sem caminhos; o núcleo usa o auxiliar
  quando o app não está elevado.
- **Resultado:** pedido `CleanComponents` (tipo 4, sem nenhum dado; qualquer byte a mais é recusado) e resposta
  `Cleaned { restart }` (tipo 5) no protocolo, cobertos pelo fuzzing do protocolo. O auxiliar roda o
  `Dism.exe` da pasta de sistema com argumentos fixos e um tempo-limite próprio de 2 horas. O app usa o executor
  quando está elevado e o auxiliar (com a conferência de permissões antes do UAC) quando não está. O
  `ida-policy` passa a aceitar processos também no `server.rs` do auxiliar.
- **Não testado de verdade:** o caminho pelo auxiliar precisa do app instalado numa pasta protegida e de um
  UAC aprovado; aqui o auxiliar recusa antes do UAC, como deve.

### E4 — Assinatura de código (depende do repositório público e da SignPath)
- Assinatura no CI pela SignPath; `trust::check_executable` passa a conferir o publicador (ADR 0004 c).

### E5 — Atualização do próprio app
- **Implementado (15/12/2026)** com o mecanismo próprio, aprovado pelo usuário, sem dependência nova. Falta o
  teste de ponta a ponta, que exige uma versão publicada. Ver [atualizacoes.md](atualizacoes.md).
- Manifesto e instalador assinados nas Releases; busca uma vez por dia, desligável, sem identificador;
  instalação com UAC; testes de manifesto adulterado e versão antiga.

### E6 — Publicação, documentação e beta
- **Feito (15/12/2026):** [guia](guia.md), [privacidade](privacidade.md), [segurança](../SECURITY.md), modelos de
  Issue e licenças de terceiros no instalador (`scripts/licencas.py`).
- **Revisão do histórico (15/12/2026):** nenhuma chave, senha, e-mail ou nome de usuário do Windows, mas as
  primeiras medições traziam nomes de pastas pessoais. Decisão do usuário (18/12/2026): o repositório público
  começa da versão atual, num commit só, assinado como `AntonioHKZ`; o histórico fica num repositório privado.
- Release `regras` com o pacote assinado (docs/publicar-regras.md); guia do usuário, privacidade e segurança;
  modelos de Issue; revisão do histórico antes de tornar o repositório público; convite ao beta fechado.

## Situação em 18/12/2026
- **Publicado:** repositório público (um commit inicial, assinado como `AntonioHKZ`; o histórico fica num repositório
  privado), a versão [0.1.0-beta.1](https://github.com/AntonioHKZ/intelligent-disk-analyzer/releases/tag/v0.1.0-beta.1)
  com o instalador gerado no CI público, e os canais `app` e `regras`, conferidos com o código do próprio programa
  (`crates/ida-core/tests/canais.rs`).
- **Falta para concluir a fase:** o beta fechado, a assinatura de código (E4: a SignPath só aceita projetos já
  publicados e com alguma reputação) e o teste da atualização de ponta a ponta, que precisa de uma segunda versão.

## O que só o usuário pode fazer
- Inscrever o projeto na SignPath; convidar o beta.
- Guardar as chaves (regras, atualização) fora do computador.
