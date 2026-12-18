# ADR 0015 — Operações seguras: a primeira escrita

**Estado:** aceito pelo usuário em 13/12/2026. Detalha a Fase 5 do roadmap e as exceções previstas nos
ADRs 0002 e 0003.

## Contexto
Até a Fase 4 o app só lê. A Fase 5 deixa o usuário **agir**: liberar espaço com o que o diagnóstico mostrou.
Uma ação errada aqui apaga o que não devia, e a classe de bugs mais perigosa é conhecida: o item muda entre
a conferência e a ação (troca de pasta por junção, arquivo substituído, item em uso), ou a ação vale para mais
do que o usuário pensou (hard links, placeholders de nuvem, Lixeira cheia que vira exclusão definitiva).

## Decisões propostas
1. **Lista fechada de operações**, sem "apagar" genérico:
   | Operação | Como | Reversível | Quem executa |
   |---|---|---|---|
   | Mover para a Lixeira | `SHFileOperationW` com `FOF_ALLOWUNDO` (o "mover para a Lixeira" do Windows), um item por vez | Sim (Lixeira) | Núcleo, com os privilégios do usuário |
   | Limpeza oficial do Windows | Manipuladores da Limpeza de Disco (`IEmptyVolumeCache`), ex.: arquivos temporários, otimização de entrega | Não (o Windows decide o quê) | Núcleo; os que exigem administrador, o auxiliar |
   | Limpeza do repositório de componentes | `DISM /Online /Cleanup-Image /StartComponentCleanup` (sem `/ResetBase`) | Não | Auxiliar (`ida-broker`), elevado |
   | Esvaziar a Lixeira | `SHEmptyRecycleBinW` de uma unidade, depois de confirmação própria | Não | Núcleo |

   Exclusão definitiva fora da Lixeira não existe na Fase 5. Se a Lixeira de uma unidade não comporta um
   item (o Windows apagaria de vez), a operação é **recusada**, não convertida.
2. **Plano antes de qualquer ação.** O usuário monta um plano, vê a **simulação** (cada item com os
   validadores e o espaço que de fato volta) e confirma o plano inteiro. O modo análise continua sendo o
   padrão; executar exige uma opção ligada pelo usuário nas configurações.
3. **Oito validadores**, rodados na simulação e de novo imediatamente antes de cada item:
   1. **Mesmo item**: identificador do arquivo (NTFS file ID), tamanho e data de modificação iguais aos da
      simulação.
   2. **Caminho sem desvio**: nenhuma parte do caminho é junção ou link simbólico, e o caminho final aberto
      pelo Windows (`GetFinalPathNameByHandleW`) é o esperado.
   3. **Não protegido**: a classificação no momento (proteções embutidas reavaliadas) não é Protegido nem
      Não recomendado modificar.
   4. **Não está na nuvem**: placeholders do OneDrive e similares nunca entram (apagar um placeholder apaga
      a cópia da nuvem).
   5. **Não está em uso**: o item abre com acesso de exclusão sem conflito; se estiver em uso, fica para
      depois, nunca é forçado.
   6. **A Lixeira comporta**: a Lixeira da unidade existe e tem espaço para o item.
   7. **Dentro do que foi aprovado**: o item está no plano confirmado; nada fora dele é tocado, nem dentro
      de pastas (pastas vão inteiras para a Lixeira, sem percorrer o conteúdo item a item).
   8. **Ganho honesto**: hard links com outros nomes fora do plano não liberam espaço; o ganho mostrado
      desconta isso e a compressão.
4. **Onde a escrita mora**: novo crate `ida-exec`, o único em `ALLOWED_WRITERS` além do `ida-store`, com as
   APIs de escrita só em `src/guarded.rs`. O `ida-broker` ganha pedidos fechados de escrita (DISM e
   manipuladores elevados), nunca "apague este caminho" (ADR 0011). O auxiliar elevado **não opera em
   pastas graváveis pelo usuário**, para que uma junção plantada sem privilégio não vire escrita elevada.
5. **Histórico e registro**: cada execução grava na pasta de dados o plano, o resultado de cada validador
   e o desfecho de cada item (feito, pulado e por quê), visível na interface.
6. **Revisão antes de liberar**: suíte de ataques automatizada (junção trocada entre simulação e execução,
   arquivo substituído, arquivo em uso, placeholder, Lixeira pequena, hard link), fuzzing do plano e uma
   revisão de segurança independente, como diz o roadmap.

## Ajuste na implementação (13/12/2026)
A tabela citava `IFileOperation`. Em Rust, ela exige o crate `windows` (dependência nova); `SHFileOperationW`
faz a mesma operação e já vem no `windows-sys`. Limitação: caminhos com 260 caracteres ou mais não são
aceitos por ela e são **pulados** com o motivo, nunca apagados de outro jeito. Também se proíbe `*` e `?` no
caminho (a função expandiria curingas). Como última barreira, `FOF_WANTNUKEWARNING` faz o Windows perguntar
antes de qualquer exclusão definitiva.

## Aprovado pelo usuário (13/12/2026)
- A lista de operações (item 1), em especial a Limpeza de Disco e o DISM.
- Executar só com a opção ligada nas configurações (item 2).
- O desenho de onde a escrita mora (item 4).

## O que já pode existir sem aprovação
A **simulação** só lê: monta o plano, roda os validadores que não precisam de acesso de escrita (1, 2, 3, 4,
6, 7 e 8; o 5 só faz sentido na hora de executar) e mostra o resultado. Ela é feita antes, para o usuário
ver como a Fase 5 se comporta sem risco.
