# ADR 0016 — Transferências assistidas

**Estado:** aceito pelo usuário em 13/12/2026.

## Contexto
Liberar espaço numa unidade muitas vezes é mudar algo de lugar: um jogo grande do SSD cheio para o HD vazio,
a pasta Vídeos para outra unidade. Copiar por conta própria é arriscado: o launcher perde o jogo, atalhos e
Registro apontam para o lugar antigo, uma cópia interrompida deixa duas metades. Os launchers e o Windows já
têm caminhos oficiais para quase tudo.

## Decisões propostas
1. **Caminho oficial primeiro.** Para cada item, o app mostra o fluxo do dono: o gerenciador de
   armazenamento do Steam, "Gerenciar → Arquivos → Mover" do app Xbox, a aba "Local" das pastas do Windows
   (Documentos, Downloads, Vídeos...). O app guia; quem move é o dono.
2. **Sem caminho oficial, reinstalar é o padrão** (Riot, EA, Ubisoft, Battle.net, Epic sem "Mover"): o guia diz
   como desinstalar e instalar de novo escolhendo a outra unidade.
3. **Cópia feita pelo app só para o que não tem dono que se perca:** jogos sem launcher e programas portáteis,
   e jogos cujo launcher sabe "localizar" uma pasta existente (GOG Galaxy, Battle.net, EA app). A cópia é
   **verificada** (SHA-256 de cada arquivo no destino contra a origem), e só depois de verificada a origem vai
   para a Lixeira pelo executor da Fase 5, com os validadores de sempre. Uma cópia interrompida apaga só o que
   ela mesma criou no destino.
4. **Destino aceito:** espaço livre com 10% de folga, NTFS (exFAT não tem permissões nem hard links), unidade
   fixa (não removível) para jogos e programas; aviso quando o destino é HD e a origem é SSD.
5. **Nunca:** programas instalados por instalador (Registro e serviços apontam para a pasta: reinstale), pastas
   do Windows, o perfil inteiro.

## Detalhe da implementação (13/12/2026)
Se a origem não cabe na Lixeira da unidade (comum com jogos grandes), ela **fica no lugar**: a Fase 5 não apaga
de vez. A cópia já está pronta e conferida; o app explica que, depois de conferir que o jogo abre pela pasta
nova, a original pode ser apagada pelo Explorador.

## Aprovado pelo usuário (13/12/2026)
- A cópia verificada (item 3): é a primeira escrita **fora** do lugar original do item, numa pasta que o
  usuário escolhe em outra unidade.
- A lista de destinos aceitos (item 4).

## O que já pode existir sem aprovação
O **planejador** só lê: para cada jogo grande, as unidades onde ele cabe (com a folga), o tipo de disco e o
caminho oficial do launcher, em texto. Nada é copiado nem movido.
