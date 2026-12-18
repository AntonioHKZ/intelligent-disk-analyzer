# Revisão de segurança (16/12/2026)

Feita pelo mesmo autor do código (Claude Code). **Não é a revisão independente** que a Fase 5 exige: essa continua
pendente (outra pessoa, ou `/code-review ultra`).

**O que foi lido:** auxiliar elevado (`ida-broker`: canal, protocolo, conferência antes do UAC, DISM), executor
(`ida-exec`), gravação (`ida-store`), atualização e download, comandos da janela, instalador e relatório.

**Contra quem:** um programa sem administrador, na mesma conta, que tenta ganhar administrador pelo nosso auxiliar
ou fazer o executor alterar um item que o usuário não aprovou.

## Corrigido
| # | Gravidade | Problema | Correção |
|---|---|---|---|
| 1 | Média | Antes do Windows 11 24H2, o DISM executa o `DismHost.exe` elevado a partir da pasta temporária do usuário, que poderia trocar a subpasta dele. Medido no CI: no 24H2 ele roda da `System32`; antes, a subpasta já é fechada, então a exploração é teórica | Usa `Windows\SystemTemp`, com permissões conferidas na hora, e ambiente limpo |
| 2 | Alta | As travas das pastas no executor não travavam: abertas só com `FILE_READ_ATTRIBUTES`, o Windows não aplica o compartilhamento. Uma pasta podia virar junção entre a conferência e a operação | A trava pede também a leitura da lista; teste que falha sem isso |
| 3 | Média | Nome terminado em ponto ou espaço: a conferência via `Docs.`, e a Lixeira abria `Docs` | Recusado |
| 4 | Média | No ReFS, o identificador de 64 bits não é garantido: uma pasta trocada podia passar por igual | Identificador de 128 bits; teste em ReFS |
| 5 | Média | O caminho conferido antes do UAC não era o iniciado (o original podia passar por uma junção trocada depois) | Inicia o caminho conferido |
| 6 | Baixa | Nome curto (`PROGRA~1`) passava pela lista de pastas proibidas do executor | Confere também o nome longo |
| 7 | Baixa | Unidade de rede ou removível que se diz NTFS era aceita para elevar | Só disco fixo |
| 8 | Baixa | O auxiliar abria o canal sem limitar a personificação (o Windows já reduzia) | Só identificação |
| 9 | Baixa | Uma junção no caminho do instalador baixado podia ser trocada depois de conferir o arquivo | Pastas travadas até iniciar |
| 10 | Baixa | Operações no mesmo segundo apagavam o registro uma da outra no histórico | Acrescenta ao arquivo |
| 11 | Baixa | Um nome de programa começado por `=` viraria fórmula na planilha | Vira texto |

Também: com o UAC autorizado pela senha de **outra** conta, o auxiliar não conseguia abrir o canal. Corrigido, ainda
sem teste real.

Nada indica que algum destes problemas tenha sido explorado; o programa nunca foi distribuído.

## Verificado sem achados
Protocolo fechado e sem caminhos; assinatura conferida antes de interpretar regras e anúncios; nomes de arquivo
montados por nós, e não pelo servidor; só HTTPS; nenhuma página remota com acesso aos comandos; HTML do relatório
com tudo escapado; sem segredos no repositório.

## Riscos que ficam
- **Abrir o app inteiro como administrador** a partir de uma pasta que o usuário altera expõe o app a DLLs plantadas.
  O caminho recomendado é o instalador, com o pedido só na hora.
- O instalador baixado roda elevado a partir da pasta de dados ([atualizacoes.md](atualizacoes.md)).
- Pastas vazias do destino de uma cópia ainda podem virar junção no meio dela; o estrago se limita a arquivos novos.
- Sem assinatura de código, o usuário não tem como distinguir no UAC o nosso auxiliar de uma imitação.
