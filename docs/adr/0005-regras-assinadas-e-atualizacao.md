# ADR 0005 — Regras declarativas, assinadas e atualizadas pela internet

**Estado:** aceito em 12/12/2026.

## Decisão
- Identificação e classificação vêm de **pacotes de regras declarativos** (formato TOML, ver proposta) e de provedores em código (launchers, Registro, MSIX).
- Pacotes são assinados com Ed25519. A chave pública fica embutida no app; a privada fica fora do repositório.
- **Atualização pela internet** ligada por padrão, com opção de desligar. O app faz apenas um `GET` de um manifesto público e do pacote; não envia identificador, lista de arquivos, nomes ou telemetria.
- A assinatura é verificada no download **e a cada carregamento** (o pacote fica em pasta gravável pelo usuário).
- Mantém as 3 últimas versões; uma versão com problema pode ser revertida localmente.
- **Proteções embutidas no binário não podem ser rebaixadas por pacote**: um pacote pode acrescentar proteções e novas regras, mas nunca transformar algo protegido em "seguro para remover".
- Todo pacote passa pelo corpus de testes antes de publicar, incluindo o teste de propriedade "nenhum item protegido classificado como seguro".

## Consequências
- Precisamos de um canal de publicação (ADR 0008) e de um processo de assinatura com a chave fora do CI público.

## Implementação (13/12/2026)
- **O que se assina:** o prefixo `intelligent-disk-analyzer/regras/v1\n` seguido dos bytes exatos do pacote
  (`ida_rules::sign`). A assinatura é conferida **antes** de o TOML ser lido. A chave pública fica em
  `sign::PUBLIC_KEY`; a privada, gerada pela ferramenta `ida-regras`, fica fora do repositório (`*.chave` está
  no `.gitignore`).
- **Versão:** todo pacote tem `versao` (inteiro que só cresce). O app só baixa versão maior que todas as que
  conhece (embutida e guardadas), o que impede servir de novo um pacote antigo e legítimo.
- **Manifesto** (`manifesto.json`, sem assinatura, até 16 KB): `formato`, `versao`, `pacote`, `tamanho` e
  `assinatura` (hex). O nome do pacote precisa ser `regras-<versao>.toml` e fica ao lado do manifesto: o
  manifesto não consegue levar o app a outro endereço. O pacote baixado precisa ter o tamanho e a versão
  anunciados.
- **Canal:** Release `regras` do repositório; o app pede
  `…/releases/download/regras/manifesto.json` e, se houver versão nova, o pacote. Download pelo WinHTTP do
  Windows (sem dependência nova): só `https://`, TLS 1.2 ou 1.3, certificado conferido, redirecionamento de
  HTTPS para HTTP recusado, cookies desligados, limite de tamanho. Fora do Windows não há busca.
- **Guarda:** `contas\<SID>\regras\regras-<v>.toml` + `regras-<v>.assinatura`; ficam as 3 versões mais novas.
  Ajustes em `contas\<SID>\regras\ajustes.txt` (atualizar, versão fixada, última busca e último erro).
- **Qual vale:** a versão fixada pelo usuário, se conferir; senão a de número mais alto entre a embutida e as
  guardadas que conferem. Um arquivo alterado na pasta de dados deixa de valer na próxima leitura e o app
  volta para a anterior ou para a embutida.
- **Busca automática:** uma vez por dia, 5 s depois de abrir, se ligada. Na tela inicial: versão em uso,
  "Procurar agora", ligar/desligar e escolher a versão (reverter).
- Publicação passo a passo: `docs/publicar-regras.md`.
