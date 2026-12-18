# Guia do usuário

## Instalar
Abra o instalador e aceite o pedido de administrador. A pasta sugerida fica em outra unidade, se houver uma
fixa em NTFS; senão, em Arquivos de Programas. Enquanto a versão beta não for assinada, o Windows mostra
"editor desconhecido".

A pasta do programa fica trancada (só administradores alteram). É isso que permite usar a análise rápida e a
limpeza do Windows com um único pedido de administrador, sem abrir o programa inteiro assim. Em unidades
exFAT o programa funciona, mas sem esses dois recursos.

## Primeira análise
Escolha uma unidade na tela inicial. Com a análise rápida ligada, o Windows pede administrador uma vez; sem
ela, a análise demora mais, principalmente em HD. Depois, "Abrir análise" reabre a última sem ler o disco.

## As telas
| Tela | Para quê |
|---|---|
| Painel | Para onde foi o espaço, o que chama atenção, o que mudou desde a última análise |
| Explorador | Pastas em árvore, mapa colorido e busca. `P` explica a classificação, `J` corrige um jogo, `A` põe no plano |
| Jogos | Jogos de cada launcher e sem launcher, com mods e saves |
| Aplicativos | Programas instalados e o espaço de cada um |
| Diagnóstico | Alertas com número e referência, duplicados e relatório |
| Transferências | Onde cada jogo caberia e como mudá-lo de unidade |
| Plano | O que você quer tirar, conferido antes de acontecer |

## Os rótulos de segurança
- **Protegido:** o Windows ou o próprio programa. Nunca entra no plano.
- **Não recomendado modificar:** remova pelo desinstalador ou launcher, não apagando a pasta.
- **Revisar:** o programa não tem como garantir; a decisão é sua.
- **Pode ser movido:** há prova forte de que é seguro mudar de lugar.

## Liberar espaço
1. No Explorador ou nos duplicados, ponha itens no plano.
2. Na tela Plano, simule. Cada recusa diz o motivo.
3. Ligue "Permitir mover itens do plano para a Lixeira" e confirme.

Mover para a Lixeira tem volta. **Esvaziar a Lixeira** e a **limpeza do repositório de componentes** não têm, e
cada uma pede confirmação própria.

## Se algo der errado
- Um item foi para a Lixeira por engano: abra a Lixeira do Windows e restaure.
- Classificação errada: tecla `P` no item mostra o porquê. Mande pela Issue "Classificação errada".
- Tela travada ou com faixa vermelha: copie o texto da faixa e abra uma Issue "Erro".
