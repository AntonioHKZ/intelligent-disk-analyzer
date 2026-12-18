# Segurança

O programa tem um auxiliar que roda como administrador e um executor que altera o disco. Falhas nesses dois
são as que mais importam: elevar privilégio pelo `ida-broker`, fazer o `ida-exec` tocar um item que não foi
aprovado, ou aceitar regras sem assinatura válida.

## Como avisar
**Não abra uma Issue pública.** Use "Report a vulnerability" na aba Security do repositório no GitHub. Diga a
versão (cartão "Sobre"), os passos e o que acontece. Só a versão mais nova recebe correções.

## Como o programa se protege
- Só `ida-store` e `ida-exec` escrevem no disco, e isso é verificado a cada build ([ADR 0003](docs/adr/0003-somente-leitura-por-construcao.md)).
- O auxiliar só aceita pedidos de uma lista fechada, sem caminhos ([ADR 0011](docs/adr/0011-protocolo-do-broker.md)),
  e só é elevado de uma pasta que apenas administradores alteram ([ADR 0004](docs/adr/0004-instalacao-fora-da-unidade-do-windows.md)).
- O executor confere cada item de novo na hora, e apagar de vez não existe fora da Lixeira ([ADR 0015](docs/adr/0015-operacoes-seguras.md)).
- As regras baixadas são assinadas e não podem afrouxar uma proteção ([ADR 0005](docs/adr/0005-regras-assinadas-e-atualizacao.md)).

Houve uma [revisão interna](docs/revisao-seguranca.md) em 16/12/2026. Ainda não houve uma independente.
